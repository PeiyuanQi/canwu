#![allow(clippy::too_many_lines)]

use canwu_api::{
    BoundaryPhase, BoundaryRequest, Canwu, Command, CommandEnvelope, CommandRequest,
    CommandRequestId, DecisionAuthority, DecisionControllerBinding, DecisionEvaluation,
    DecisionIngressRequest, DecisionMutation, DecisionPolicyIdentity, DecisionPolicyKind,
    DecisionRequestId, DomainRecordType, DomainRecordVersionRef, DomainRecordVersionSource,
    EntityRef, EvidenceRef, Government, GovernmentId, Issuer, KnowledgeHolderRef,
    KnowledgeSnapshot, MapPoint, Person, PersonId, PluginIngressRequest, RandomDrawAddress,
    Scenario, SimTime, Territory, TerritoryId, TypedDomainRecordRef, UtilityProfile,
    WeightedUtilityPolicy, WorldSnapshot,
};
use canwu_production::*;
use canwu_resource::{
    AllocationLegStatus, CompleteExternalCompletionParticipantGrantV1, CompletionCapacityGrantId,
    CompletionCapacityGrantV1, CompletionCapacityPartitionV1, CompletionCapacityRecipeV1,
    CompletionGrantStateV1, CompletionLeaseAcquisitionId, CompletionLockedTargetV1,
    CompletionPolicyClassV1, ConsumeExternalCompletionParticipantGrantV1, ConsumptionStatus,
    EligibilityEnvelopeV1, GrantCompletionCapacityV1, MAX_COMPLETION_RECEIPTS_PER_LIFECYCLE,
    PrepareCompletionCapacityV1, PrepareExternalCompletionParticipantGrantV1,
    RequestCompletionLeaseV1, RequestExternalCompletionParticipantGrantV1, ResourceAccount,
    ResourceAccountId, ResourceAllocationLeg, ResourceAllocationLegId,
    ResourceAllocationLegVersionV1, ResourceArchiveRetentionHandleV1,
    ResourceArchiveRetentionPhaseV1, ResourceArchiveStore, ResourceCompletionOperationV1,
    ResourceConsumption, ResourceConsumptionId, ResourceConsumptionVersionV1, ResourceDefinitionId,
    ResourceDefinitionRevision, ResourceDefinitionRevisionId, ResourceDemandId,
    ResourceIngressSkipReasonV1, ResourceIngressSkipV1, ResourceLimitsV1, ResourceOperationKey,
    ResourceOperationKind, ResourceOperationOutcome, ResourceOperationOutcomeId,
    ResourceOperationOutcomeVersionV1, ResourceOperationRequestV1, ResourceOperationStatus,
    ResourcePlugin, ResourceQualityId, ResourceReportGrantId, ResourceReportGrantV1,
    ResourceReservationId, ResourceRevision, ResourceRuntimeRecord, ResourceScopeId, ResourceState,
    ResourceTieBreakKey, ResourceUnitRevision, ResourceUnitRevisionId, RunBudgetRevisionV1,
    enqueue_resource_completion_operation,
};
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::{Arc, RwLock},
};

type ArchiveObjectMap = BTreeMap<(String, String), Vec<u8>>;

#[derive(Clone, Default)]
struct TestProductionArchiveStore {
    objects: Arc<RwLock<ArchiveObjectMap>>,
    retentions: Arc<RwLock<BTreeMap<String, ProductionArchiveRetentionHandleV1>>>,
    resource_retentions: Arc<RwLock<BTreeMap<String, ResourceArchiveRetentionHandleV1>>>,
}

impl TestProductionArchiveStore {
    fn tamper_production_blob_for_directory(&self, directory_root: &str) {
        let directory_key = (
            PRODUCTION_ARCHIVE_INDEX_DIRECTORY_NAMESPACE.to_owned(),
            directory_root.to_owned(),
        );
        let blob_id = {
            let objects = self.objects.read().unwrap();
            let directory: ProductionArchiveIndexDirectoryV1 = serde_json::from_slice(
                objects
                    .get(&directory_key)
                    .expect("production archive directory bytes"),
            )
            .expect("production archive directory JSON");
            directory
                .blob_ids
                .first()
                .cloned()
                .expect("production blob")
        };
        let blob_key = (PRODUCTION_ARCHIVE_BLOB_NAMESPACE.to_owned(), blob_id);
        let mut objects = self.objects.write().unwrap();
        let bytes = objects
            .get_mut(&blob_key)
            .expect("production archive blob bytes");
        let mut blob: serde_json::Value =
            serde_json::from_slice(bytes).expect("production archive blob JSON");
        blob["records"][0]["non_recoverable_waste_quantity"] = serde_json::json!(999);
        *bytes = serde_json::to_vec(&blob).expect("tampered production archive blob");
    }

    fn tamper_first_resource_blob(&self) {
        let key = self
            .objects
            .read()
            .unwrap()
            .keys()
            .find(|(namespace, _)| namespace == canwu_resource::RESOURCE_ARCHIVE_BLOB_NAMESPACE)
            .cloned()
            .expect("resource archive blob");
        let mut objects = self.objects.write().unwrap();
        let bytes = objects.get_mut(&key).expect("resource archive blob bytes");
        let mut blob: serde_json::Value =
            serde_json::from_slice(bytes).expect("resource blob JSON");
        blob["records"][0]["quantity"] = serde_json::json!(999);
        *bytes = serde_json::to_vec(&blob).expect("tampered resource archive blob");
    }

    fn tamper_resource_blob_for_directory(&self, directory_root: &str) {
        let directory_key = (
            canwu_resource::RESOURCE_ARCHIVE_INDEX_DIRECTORY_NAMESPACE.to_owned(),
            directory_root.to_owned(),
        );
        let blob_id = {
            let objects = self.objects.read().unwrap();
            let directory: canwu_resource::ResourceArchiveIndexDirectoryV1 =
                serde_json::from_slice(
                    objects
                        .get(&directory_key)
                        .expect("resource archive directory bytes"),
                )
                .expect("resource archive directory JSON");
            directory
                .blob_ids
                .first()
                .cloned()
                .expect("resource archive directory blob")
        };
        let blob_key = (
            canwu_resource::RESOURCE_ARCHIVE_BLOB_NAMESPACE.to_owned(),
            blob_id,
        );
        let mut objects = self.objects.write().unwrap();
        let bytes = objects
            .get_mut(&blob_key)
            .expect("resource archive blob bytes");
        let mut blob: serde_json::Value =
            serde_json::from_slice(bytes).expect("resource blob JSON");
        blob["records"][0]["quantity"] = serde_json::json!(999);
        *bytes = serde_json::to_vec(&blob).expect("tampered resource archive blob");
    }

    fn sever_production_archive_prior_chain(&self, directory_root: &str) {
        let key = (
            PRODUCTION_ARCHIVE_INDEX_DIRECTORY_NAMESPACE.to_owned(),
            directory_root.to_owned(),
        );
        let mut objects = self.objects.write().unwrap();
        let bytes = objects.get_mut(&key).expect("production directory bytes");
        let mut directory: serde_json::Value =
            serde_json::from_slice(bytes).expect("production directory JSON");
        directory["previous_root"] = serde_json::Value::Null;
        *bytes = serde_json::to_vec(&directory).expect("tampered production directory");
    }
}

impl ProductionArchiveStore for TestProductionArchiveStore {
    fn store_production_archive_object(
        &self,
        namespace: &str,
        object_id: &str,
        bytes: &[u8],
    ) -> Result<(), canwu_api::CanwuError> {
        self.objects
            .write()
            .unwrap()
            .insert((namespace.to_owned(), object_id.to_owned()), bytes.to_vec());
        Ok(())
    }

    fn load_production_archive_object(
        &self,
        namespace: &str,
        object_id: &str,
    ) -> Result<Option<Vec<u8>>, canwu_api::CanwuError> {
        Ok(self
            .objects
            .read()
            .unwrap()
            .get(&(namespace.to_owned(), object_id.to_owned()))
            .cloned())
    }

    fn persist_production_archive_retention(
        &self,
        handle: &ProductionArchiveRetentionHandleV1,
    ) -> Result<(), canwu_api::CanwuError> {
        self.retentions
            .write()
            .unwrap()
            .insert(handle.handle_id.clone(), handle.clone());
        Ok(())
    }

    fn finalize_production_archive_retention(
        &self,
        handle_id: &str,
        phase: ProductionArchiveRetentionPhaseV1,
    ) -> Result<(), canwu_api::CanwuError> {
        let mut retentions = self.retentions.write().unwrap();
        let handle = retentions
            .get_mut(handle_id)
            .expect("retention handle should exist");
        handle.phase = phase;
        Ok(())
    }
}

impl canwu_api::PluginArchiveObjectProvider for TestProductionArchiveStore {
    fn load_plugin_archive_object(
        &self,
        namespace: &str,
        object_id: &str,
    ) -> Result<Option<Vec<u8>>, canwu_api::CanwuError> {
        self.load_production_archive_object(namespace, object_id)
    }
}

impl ResourceArchiveStore for TestProductionArchiveStore {
    fn store_resource_archive_object(
        &self,
        namespace: &str,
        object_id: &str,
        bytes: &[u8],
    ) -> Result<(), canwu_resource::ResourceError> {
        self.objects
            .write()
            .unwrap()
            .insert((namespace.to_owned(), object_id.to_owned()), bytes.to_vec());
        Ok(())
    }

    fn load_resource_archive_object(
        &self,
        namespace: &str,
        object_id: &str,
    ) -> Result<Option<Vec<u8>>, canwu_resource::ResourceError> {
        Ok(self
            .objects
            .read()
            .unwrap()
            .get(&(namespace.to_owned(), object_id.to_owned()))
            .cloned())
    }

    fn persist_resource_archive_retention(
        &self,
        handle: &ResourceArchiveRetentionHandleV1,
    ) -> Result<(), canwu_resource::ResourceError> {
        self.resource_retentions
            .write()
            .unwrap()
            .insert(handle.id.clone(), handle.clone());
        Ok(())
    }

    fn finalize_resource_archive_retention(
        &self,
        handle_id: &str,
        phase: ResourceArchiveRetentionPhaseV1,
    ) -> Result<(), canwu_resource::ResourceError> {
        let mut retentions = self.resource_retentions.write().unwrap();
        let handle = retentions.get_mut(handle_id).ok_or_else(|| {
            canwu_resource::ResourceError::NotFound(
                "resource retention handle is unavailable".to_owned(),
            )
        })?;
        handle.phase = phase;
        Ok(())
    }
}

fn version<T: DomainRecordType>(id: &str) -> DomainRecordVersionRef {
    DomainRecordVersionRef {
        record: TypedDomainRecordRef::<T>::new(id).into_untyped(),
        version: 1,
        established_by: DomainRecordVersionSource::InitialScenario,
    }
}

fn resource_revision() -> ResourceRevision {
    ResourceRevision::new(1).expect("revision")
}

fn evidence(
    kind: ProductionRequirementKind,
    capability: &str,
    available_quantity: u64,
) -> ProductionEvidenceBinding {
    ProductionEvidenceBinding {
        kind,
        capability: capability.to_owned(),
        version: version::<canwu_technology::AssetBinding>(&format!(
            "technology:test-evidence:{capability}"
        )),
        semantic_digest: format!("digest-{capability}"),
        available_quantity,
    }
}

fn requirement(
    id: &str,
    kind: ProductionRequirementKind,
    capability: &str,
    quantity: u64,
) -> ProductionRequirementGroup {
    ProductionRequirementGroup {
        id: format!("production:requirement:{id}"),
        kind,
        any_of: vec![ProductionRequirementAlternative {
            id: format!("production:requirement-alternative:{id}:primary"),
            capability: capability.to_owned(),
            minimum_quantity: quantity,
        }],
    }
}

fn process(id: &str, industrial: bool) -> ProcessRevision {
    let grain = ResourceDefinitionRevisionId::new("resource:grain:v1").expect("resource ID");
    let flour = ResourceDefinitionRevisionId::new("resource:flour:v1").expect("resource ID");
    let unit = ResourceUnitRevisionId::new("resource:mass-unit:v1").expect("resource ID");
    let requirements = if industrial {
        vec![
            requirement(
                "machine",
                ProductionRequirementKind::ToolsMachines,
                "steam-mill",
                1,
            ),
            requirement(
                "fuel",
                ProductionRequirementKind::Energy,
                "coal-grade-a",
                10,
            ),
            requirement(
                "implementation",
                ProductionRequirementKind::TechnologyImplementation,
                "steam-mill-installed",
                1,
            ),
            requirement(
                "maintenance",
                ProductionRequirementKind::Maintenance,
                "mill-maintained",
                1,
            ),
            requirement(
                "access",
                ProductionRequirementKind::Access,
                "coal-route-open",
                1,
            ),
            requirement(
                "organization",
                ProductionRequirementKind::FinanceOrganization,
                "organized-shift",
                1,
            ),
        ]
    } else {
        vec![
            requirement(
                "household-skill",
                ProductionRequirementKind::LaborCapability,
                "customary-hand-milling",
                1,
            ),
            requirement(
                "household-access",
                ProductionRequirementKind::Authorization,
                "household-authority",
                1,
            ),
        ]
    };
    ProcessRevision {
        id: ProcessRevisionId::new(id).expect("process ID"),
        label: if industrial {
            "machine and fuel mill"
        } else {
            "household hand mill"
        }
        .to_owned(),
        semantic_digest: format!("digest-{id}"),
        effective_from: SimTime::EPOCH,
        effective_until: None,
        work_units: if industrial { 20 } else { 10 },
        requirements,
        inputs: vec![ResourceRequirement {
            resource: grain,
            unit: unit.clone(),
            quantity: 10,
        }],
        outputs: vec![ProductionOutputSpec {
            resource: flour,
            unit,
            quantity: 8,
            quality_class: "ordinary".to_owned(),
        }],
        capacity: vec![CapacityRequirement {
            capability: if industrial { "machine" } else { "bench" }.to_owned(),
            quantity: 1,
        }],
        adoption_required: industrial,
        max_realized_per_mille: NOMINAL_REALIZED_OUTPUT_PER_MILLE,
        realization_evidence_kinds: BTreeSet::new(),
    }
}

fn base_state() -> (
    ProductionState,
    KnowledgeHolderRef,
    ProductionSiteId,
    FacilityAssetId,
) {
    let holder = KnowledgeHolderRef::Person(PersonId::new(1));
    let site_id = ProductionSiteId::new("production:test-site").expect("site ID");
    let facility_id = FacilityAssetId::new("production:test-facility").expect("facility ID");
    let mut state = ProductionState {
        revision: 1,
        ..ProductionState::default()
    };
    for process in [
        process("production:household-process:v1", false),
        process("production:industrial-process:v1", true),
    ] {
        state.processes.insert(process.id.clone(), process);
    }
    state.sites.insert(
        site_id.clone(),
        ProductionSite {
            id: site_id.clone(),
            holder: holder.clone(),
            place: EntityRef::Territory(TerritoryId::new(1)),
            form: ProductionSiteForm::DistributedWorkshop,
            active: true,
        },
    );
    state.facilities.insert(
        facility_id.clone(),
        FacilityAsset {
            id: facility_id.clone(),
            site: site_id.clone(),
            generation: 1,
            lifecycle: FacilityLifecycle::Operational,
            condition_per_mille: 1_000,
            capacity: BTreeMap::from([("bench".to_owned(), 1), ("machine".to_owned(), 1)]),
            maintenance_evidence: Vec::new(),
            operational_stage_capacity_per_mille: 0,
            incident_risk_per_mille: 0,
            incident_max_severity_per_mille: 0,
        },
    );
    let operator_grant_id =
        ProductionObserverGrantId::new("production:observer-grant:operator").expect("grant ID");
    state.observer_grants.insert(
        operator_grant_id.clone(),
        ProductionObserverGrant {
            id: operator_grant_id,
            holder: holder.clone(),
            sites: BTreeSet::from([site_id.clone()]),
            role: ProductionObservationRole::Operator,
            delay_minutes: 0,
        },
    );
    (state, holder, site_id, facility_id)
}

fn scenario_with_production(state: ProductionState) -> Scenario {
    let actor = PersonId::new(1);
    let government = GovernmentId::new(1);
    let territory = TerritoryId::new(1);
    let world = WorldSnapshot {
        people: vec![Person {
            id: actor,
            name: "Workshop operator".to_owned(),
            government,
            current_location: territory,
            roles: Vec::new(),
            transit: None,
        }],
        governments: vec![Government {
            id: government,
            name: "Workshop authority".to_owned(),
            capital: territory,
        }],
        territories: vec![Territory {
            id: territory,
            name: "Workshop district".to_owned(),
            controller: government,
            position: MapPoint::default(),
        }],
        routes: Vec::new(),
        armies: Vec::new(),
        letters: Vec::new(),
    };
    Scenario {
        start_time: SimTime::EPOCH,
        entities: world.entities(),
        world,
        knowledge: KnowledgeSnapshot::default(),
        domain_records: vec![state.into_initial_record().expect("production root")],
    }
}

fn production_state(canwu: &Canwu) -> ProductionState {
    canwu
        .typed_domain_record(&production_runtime_reference())
        .expect("production runtime")
        .decode_payload::<ProductionRuntimeRecord>()
        .expect("production state")
}

fn current_record_version<T: DomainRecordType>(
    canwu: &Canwu,
    reference: TypedDomainRecordRef<T>,
) -> DomainRecordVersionRef {
    let current = canwu
        .typed_domain_record(&reference)
        .expect("current typed record");
    if current.version == 1 {
        return DomainRecordVersionRef {
            record: reference.into_untyped(),
            version: 1,
            established_by: DomainRecordVersionSource::InitialScenario,
        };
    }
    for boundary in canwu.boundaries().iter().rev() {
        for (change_index, change) in boundary.record_changes.iter().enumerate().rev() {
            if change.current.reference == current.reference
                && change.current.version == current.version
            {
                return DomainRecordVersionRef {
                    record: current.reference.clone(),
                    version: current.version,
                    established_by: DomainRecordVersionSource::BoundaryChange {
                        boundary: boundary.id,
                        change_index: u64::try_from(change_index).expect("change index"),
                    },
                };
            }
        }
    }
    panic!("current record version provenance is unavailable")
}

/// A copy of `state` for seeding a new run, in which no boundary of the run
/// it came from exists. Its observation heads, sealed over the old run's
/// versions, are dropped (the next boundary that observes rebuilds them), and
/// every other boundary-established record version it cites becomes the
/// initial-scenario version 1 that the new run seeds.
fn cite_seeded_versions(state: &ProductionState) -> ProductionState {
    fn rewrite(value: &mut serde_json::Value) {
        match value {
            serde_json::Value::Object(fields) => {
                if fields.contains_key("record")
                    && fields
                        .get("established_by")
                        .and_then(|source| source.get("type"))
                        .and_then(serde_json::Value::as_str)
                        == Some("boundary_change")
                {
                    fields.insert(
                        "established_by".to_owned(),
                        serde_json::json!({ "type": "initial_scenario" }),
                    );
                    fields.insert("version".to_owned(), serde_json::json!(1));
                }
                fields.values_mut().for_each(rewrite);
            }
            serde_json::Value::Array(items) => items.iter_mut().for_each(rewrite),
            _ => {}
        }
    }
    let mut state = state.clone();
    state.observation_heads.clear();
    state.observation_rollover.clear();
    state.observation_dirty_index.clear();
    state.observation_due_index.clear();
    let mut value = serde_json::to_value(&state).expect("production state JSON");
    rewrite(&mut value);
    let mut copy: ProductionState = serde_json::from_value(value).expect("seeded production state");
    copy.rebuild_runtime_indexes().expect("seeded indexes");
    copy.validate().expect("the seeded copy validates");
    copy
}

fn next_boundary(canwu: &Canwu) -> u64 {
    canwu
        .boundaries()
        .last()
        .map_or(1, |boundary| boundary.id.get().saturating_add(1))
}

fn settle_at_epoch(canwu: &mut Canwu, label: &str) {
    canwu
        .settle_boundary(BoundaryRequest::at(SimTime::EPOCH))
        .unwrap_or_else(|error| panic!("{label}: {error}"));
}

#[test]
fn canonical_cross_plugin_completion_coordinator_uses_real_ingress_and_exact_grants() {
    let (mut production, holder, _, _) = base_state();
    let recipe = CompletionCapacityRecipeV1 {
        receipts: MAX_COMPLETION_RECEIPTS_PER_LIFECYCLE,
        mutations: 4,
        reports_per_holder: 1,
        holders: 1,
        bytes: 4_096,
    };
    let units = recipe.canonical_units().expect("recipe units");
    let budget = RunBudgetRevisionV1 {
        revision: ResourceRevision::INITIAL,
        total_completion_units: units.saturating_mul(4),
        shared_pending_slots: 0,
        partitions: vec![CompletionCapacityPartitionV1 {
            authority: holder.clone(),
            operation_namespace: PRODUCTION_COMPLETION_OPERATION_NAMESPACE.to_owned(),
            guaranteed_units: units.saturating_mul(2),
            reserved_pending_slots: 2,
            maximum_burst_units: units,
            request_token_capacity: 2,
            request_token_refill_minutes: 1,
            reacquire_cooldown_minutes: 1,
            root_acquisition_cap_per_sim_time: 2,
            guaranteed_max_wait_boundaries: 4,
        }],
        semantic_digest: String::new(),
    }
    .seal()
    .expect("run budget");
    production.production_run_budget = Some(budget.clone());
    let mut resource = ResourceState::empty(ResourceLimitsV1::canonical()).expect("resource");
    resource
        .install_run_budget(budget)
        .expect("resource run budget");
    resource
        .install_report_grant(ResourceReportGrantV1 {
            id: ResourceReportGrantId::new("resource:canonical-completion-report")
                .expect("report grant ID"),
            holder: holder.clone(),
            scope: ResourceScopeId::new("resource:canonical-completion-scope")
                .expect("report scope ID"),
            accounts: BTreeSet::new(),
            demands: BTreeSet::new(),
            include_transfer_details: false,
            confidence_per_mille: 1_000,
            cadence_minutes: 60,
            delay_minutes: 0,
        })
        .expect("completion report grant");
    resource.report_dirty_grants.clear();
    let mut scenario = scenario_with_production(production);
    scenario
        .domain_records
        .extend(resource.into_records().expect("resource root"));
    let production_plugin = ProductionPlugin;
    let resource_plugin = ResourcePlugin::default();
    let mut canwu = Canwu::new_with_plugins(211, scenario, &[&production_plugin, &resource_plugin])
        .expect("cross-plugin runtime");
    let acquisition =
        CompletionLeaseAcquisitionId::new("production:completion-acquisition:canonical-ingress")
            .expect("acquisition");
    let operation_key = ResourceOperationKey::new("resource:production-output:canonical-ingress")
        .expect("operation key");
    let eligibility = EligibilityEnvelopeV1::new(
        Vec::new(),
        BTreeMap::new(),
        BTreeSet::new(),
        Vec::new(),
        Vec::new(),
    )
    .expect("eligibility");
    let request = RequestCompletionLeaseV1 {
        id: acquisition.clone(),
        operation_key: operation_key.clone(),
        holder: holder.clone(),
        operation_namespace: PRODUCTION_COMPLETION_OPERATION_NAMESPACE.to_owned(),
        eligibility_time: SimTime::EPOCH,
        eligibility_envelope: eligibility.clone(),
        recipe: recipe.clone(),
        expected_participants: BTreeSet::from([
            canwu_production::PLUGIN_NAME.to_owned(),
            canwu_resource::PLUGIN_NAME.to_owned(),
        ]),
        policy_class: CompletionPolicyClassV1::Guaranteed,
    };
    let expected_runtime_revision = production_state(&canwu).revision;
    canwu
        .enqueue_command(
            SimTime::EPOCH,
            0,
            CommandRequest::new(
                CommandRequestId::new(1),
                canwu.revision(),
                CommandEnvelope::new(
                    Issuer::Actor(PersonId::new(1)),
                    Command::Plugin {
                        plugin: canwu_production::PLUGIN_NAME.to_owned(),
                        command: PRODUCTION_COMMAND.to_owned(),
                        payload: serde_json::to_value(ProductionCommandEnvelope {
                            operation_id: ProductionOperationOutcomeId::new(
                                "production:operation:request-canonical-completion",
                            )
                            .expect("outcome ID"),
                            holder: holder.clone(),
                            expected_runtime_revision,
                            operation: ProductionOperation::RequestCompletionLease { request },
                            scope: None,
                        })
                        .expect("production command payload"),
                    },
                )
                .at_time(SimTime::EPOCH),
            ),
        )
        .expect("tracked completion request ingress");
    settle_at_epoch(&mut canwu, "completion command boundary");
    settle_at_epoch(&mut canwu, "completion request boundary");
    let requested_state = production_state(&canwu);
    let requested = requested_state
        .completion_acquisitions
        .get(&acquisition)
        .unwrap_or_else(|| {
            panic!(
                "completion acquisition was rejected: {:#?}",
                requested_state.operation_outcomes
            )
        });
    assert_eq!(
        requested.state,
        canwu_resource::CompletionLeaseAcquisitionStateV1::Requested
    );

    let production_grant =
        CompletionCapacityGrantId::new("production:completion-grant:canonical-ingress")
            .expect("production grant");
    // A root's local grant may lock only that root's own record: one locking
    // another production record, here the boundary activity record, is
    // refused with a trace and leaves the acquisition requested.
    let foreign = current_record_version(&canwu, production_boundary_activity_reference());
    let boundary = next_boundary(&canwu);
    let events = canwu.events().len();
    enqueue_production_completion_operation(
        &mut canwu,
        SimTime::EPOCH,
        &ProductionCompletionIngressV1::GrantLocal(GrantCompletionCapacityV1 {
            grant_id: production_grant.clone(),
            acquisition: acquisition.clone(),
            expected_acquisition_revision: ResourceRevision::INITIAL,
            owner_plugin: canwu_production::PLUGIN_NAME.to_owned(),
            target_versions: vec![CompletionLockedTargetV1::ExternalRecord { version: foreign }],
            current_boundary: boundary,
        }),
    )
    .expect("foreign lock grant ingress");
    settle_at_epoch(&mut canwu, "foreign lock grant boundary");
    assert_eq!(production_state(&canwu), requested_state);
    assert!(
        canwu.events()[events..].iter().any(|event| {
            event.kind.plugin_identity()
                == Some((
                    canwu_production::PLUGIN_NAME,
                    "canwu.production.ingress_refused.v1",
                ))
                && event.summary.contains("may lock only its own root")
        }),
        "a foreign lock is refused with a trace"
    );
    let production_source = current_record_version(&canwu, production_runtime_reference());
    let boundary = next_boundary(&canwu);
    enqueue_production_completion_operation(
        &mut canwu,
        SimTime::EPOCH,
        &ProductionCompletionIngressV1::GrantLocal(GrantCompletionCapacityV1 {
            grant_id: production_grant.clone(),
            acquisition: acquisition.clone(),
            expected_acquisition_revision: ResourceRevision::INITIAL,
            owner_plugin: canwu_production::PLUGIN_NAME.to_owned(),
            target_versions: vec![CompletionLockedTargetV1::ExternalRecord {
                version: production_source,
            }],
            current_boundary: boundary,
        }),
    )
    .expect("production grant ingress");
    settle_at_epoch(&mut canwu, "production grant boundary");

    let resource_grant =
        CompletionCapacityGrantId::new("resource:completion-grant:canonical-ingress")
            .expect("resource grant");
    let coordinator_source = current_record_version(&canwu, production_runtime_reference());
    let boundary = next_boundary(&canwu);
    enqueue_resource_completion_operation(
        &mut canwu,
        SimTime::EPOCH,
        &ResourceCompletionOperationV1::GrantExternalParticipant(
            RequestExternalCompletionParticipantGrantV1 {
                coordinator_plugin: canwu_production::PLUGIN_NAME.to_owned(),
                coordinator_source: coordinator_source.clone(),
                coordinator_acquisition_revision: ResourceRevision::new(2).expect("revision"),
                acquisition: acquisition.clone(),
                operation_key: operation_key.clone(),
                holder: holder.clone(),
                operation_namespace: PRODUCTION_COMPLETION_OPERATION_NAMESPACE.to_owned(),
                eligibility_time: SimTime::EPOCH,
                eligibility_envelope_digest: eligibility.digest.clone(),
                recipe: recipe.clone(),
                policy_class: CompletionPolicyClassV1::Guaranteed,
                grant_id: resource_grant.clone(),
                target_versions: vec![CompletionLockedTargetV1::ExternalRecord {
                    version: coordinator_source,
                }],
                current_boundary: boundary,
            },
        ),
    )
    .expect("resource participant grant ingress");
    settle_at_epoch(&mut canwu, "resource participant grant boundary");
    let (_, resource_state) = canwu_resource::resource_state(&canwu)
        .expect("resource query")
        .expect("resource state");
    let held = resource_state.external_completion_participants.grants[&acquisition]
        .grant
        .clone();
    let resource_source =
        current_record_version(&canwu, canwu_resource::resource_runtime_reference());
    enqueue_production_completion_operation(
        &mut canwu,
        SimTime::EPOCH,
        &ProductionCompletionIngressV1::AcknowledgeParticipantGrant {
            acquisition: acquisition.clone(),
            expected_acquisition_revision: ResourceRevision::new(2).expect("revision"),
            participant: canwu_resource::PLUGIN_NAME.to_owned(),
            provider_source: resource_source,
            grant: held,
        },
    )
    .expect("resource grant acknowledgement ingress");
    settle_at_epoch(&mut canwu, "resource grant acknowledgement boundary");

    let boundary = next_boundary(&canwu);
    enqueue_production_completion_operation(
        &mut canwu,
        SimTime::EPOCH,
        &ProductionCompletionIngressV1::PrepareLocal(PrepareCompletionCapacityV1 {
            acquisition: acquisition.clone(),
            expected_acquisition_revision: ResourceRevision::new(3).expect("revision"),
            grant: production_grant,
            expected_grant_revision: ResourceRevision::INITIAL,
            current_boundary: boundary,
            eligibility_envelope_digest: eligibility.digest.clone(),
        }),
    )
    .expect("production prepare ingress");
    settle_at_epoch(&mut canwu, "production prepare boundary");

    let coordinator_source = current_record_version(&canwu, production_runtime_reference());
    let boundary = next_boundary(&canwu);
    enqueue_resource_completion_operation(
        &mut canwu,
        SimTime::EPOCH,
        &ResourceCompletionOperationV1::PrepareExternalParticipant(
            PrepareExternalCompletionParticipantGrantV1 {
                coordinator_source,
                acquisition: acquisition.clone(),
                expected_grant_revision: ResourceRevision::INITIAL,
                current_boundary: boundary,
                eligibility_envelope_digest: eligibility.digest,
            },
        ),
    )
    .expect("resource prepare ingress");
    settle_at_epoch(&mut canwu, "resource prepare boundary");
    let (_, resource_state) = canwu_resource::resource_state(&canwu)
        .expect("resource query")
        .expect("resource state");
    let prepared = resource_state.external_completion_participants.grants[&acquisition]
        .grant
        .clone();
    let resource_source =
        current_record_version(&canwu, canwu_resource::resource_runtime_reference());
    enqueue_production_completion_operation(
        &mut canwu,
        SimTime::EPOCH,
        &ProductionCompletionIngressV1::AcknowledgeParticipantPrepared {
            acquisition: acquisition.clone(),
            expected_acquisition_revision: ResourceRevision::new(4).expect("revision"),
            participant: canwu_resource::PLUGIN_NAME.to_owned(),
            provider_source: resource_source,
            grant: prepared,
        },
    )
    .expect("resource prepare acknowledgement ingress");
    settle_at_epoch(&mut canwu, "resource prepare acknowledgement boundary");

    let boundary = next_boundary(&canwu);
    enqueue_production_completion_operation(
        &mut canwu,
        SimTime::EPOCH,
        &ProductionCompletionIngressV1::Activate {
            acquisition: acquisition.clone(),
            expected_acquisition_revision: ResourceRevision::new(5).expect("revision"),
            current_boundary: boundary,
        },
    )
    .expect("activation ingress");
    settle_at_epoch(&mut canwu, "activation boundary");
    let certificate =
        production_state(&canwu).production_completion_certificates[&acquisition].clone();

    let coordinator_source = current_record_version(&canwu, production_runtime_reference());
    enqueue_resource_completion_operation(
        &mut canwu,
        SimTime::EPOCH,
        &ResourceCompletionOperationV1::ConsumeExternalParticipant(
            ConsumeExternalCompletionParticipantGrantV1 {
                coordinator_source,
                certificate,
                at: SimTime::EPOCH,
            },
        ),
    )
    .expect("resource consume ingress");
    settle_at_epoch(&mut canwu, "resource consume boundary");
    let (_, resource_state) = canwu_resource::resource_state(&canwu)
        .expect("resource query")
        .expect("resource state");
    let consumed = resource_state.external_completion_participants.grants[&acquisition]
        .grant
        .clone();
    assert_eq!(consumed.state, CompletionGrantStateV1::Consumed);
    let resource_source =
        current_record_version(&canwu, canwu_resource::resource_runtime_reference());
    enqueue_production_completion_operation(
        &mut canwu,
        SimTime::EPOCH,
        &ProductionCompletionIngressV1::AcknowledgeParticipantConsumed {
            acquisition: acquisition.clone(),
            expected_acquisition_revision: ResourceRevision::new(6).expect("revision"),
            participant: canwu_resource::PLUGIN_NAME.to_owned(),
            provider_source: resource_source,
            grant: consumed,
        },
    )
    .expect("resource consumption acknowledgement ingress");
    settle_at_epoch(&mut canwu, "resource consumption acknowledgement boundary");
    let state = production_state(&canwu);
    let status = state
        .completion_status_for(&holder, &acquisition)
        .expect("holder completion status");
    assert_eq!(
        status.state,
        canwu_resource::CompletionLeaseAcquisitionStateV1::Activated
    );
    assert_eq!(
        status.grant_states[canwu_resource::PLUGIN_NAME],
        CompletionGrantStateV1::Consumed
    );
    assert!(
        state
            .completion_target_locks
            .values()
            .any(|(_, grant)| grant.as_str().contains("production:completion-grant"))
    );
}

/// A production completion lease whose resource participant is granted and
/// acknowledged held, in a live run of both plugins, for the E-50 tests of a
/// participant that ends without completing.
struct HeldResourceParticipant {
    canwu: Canwu,
    store: TestProductionArchiveStore,
    holder: KnowledgeHolderRef,
    acquisition: CompletionLeaseAcquisitionId,
    held: CompletionCapacityGrantV1,
}

/// Builds [`HeldResourceParticipant`]. With `account`, the resource root
/// holds that account, custodied by the production holder, and the resource
/// participant also locks it at its initial revision, so a later change to
/// the account makes the participant's prepare a rejection.
fn held_resource_participant(
    seed: u64,
    suffix: &str,
    account: Option<&ResourceAccountId>,
) -> HeldResourceParticipant {
    held_resource_participant_in(seed, suffix, account, ResourceLimitsV1::canonical())
}

/// [`held_resource_participant`] with the resource root's `limits`.
fn held_resource_participant_in(
    seed: u64,
    suffix: &str,
    account: Option<&ResourceAccountId>,
    limits: ResourceLimitsV1,
) -> HeldResourceParticipant {
    let (mut production, holder, _, _) = base_state();
    // Production refuses a completion lease that does not reserve the full
    // production/resource terminal path, reports included, and the resource
    // plugin grants its participant only when the holder has the named
    // report grant that reservation counts.
    let recipe = CompletionCapacityRecipeV1 {
        receipts: MAX_COMPLETION_RECEIPTS_PER_LIFECYCLE,
        mutations: 4,
        reports_per_holder: 1,
        holders: 1,
        bytes: 4_096,
    };
    let units = recipe.canonical_units().expect("recipe units");
    let budget = RunBudgetRevisionV1 {
        revision: ResourceRevision::INITIAL,
        total_completion_units: units.saturating_mul(4),
        shared_pending_slots: 0,
        partitions: vec![CompletionCapacityPartitionV1 {
            authority: holder.clone(),
            operation_namespace: PRODUCTION_COMPLETION_OPERATION_NAMESPACE.to_owned(),
            guaranteed_units: units.saturating_mul(2),
            reserved_pending_slots: 2,
            maximum_burst_units: units,
            request_token_capacity: 2,
            request_token_refill_minutes: 1,
            reacquire_cooldown_minutes: 1,
            root_acquisition_cap_per_sim_time: 2,
            guaranteed_max_wait_boundaries: 4,
        }],
        semantic_digest: String::new(),
    }
    .seal()
    .expect("run budget");
    production.production_run_budget = Some(budget.clone());
    let mut resource = ResourceState::empty(limits).expect("resource");
    resource
        .install_run_budget(budget)
        .expect("resource run budget");
    resource
        .install_report_grant(ResourceReportGrantV1 {
            id: ResourceReportGrantId::new(format!("resource:completion-report:{suffix}"))
                .expect("report grant ID"),
            holder: holder.clone(),
            scope: ResourceScopeId::new(format!("resource:completion-report-scope:{suffix}"))
                .expect("report scope ID"),
            accounts: BTreeSet::new(),
            demands: BTreeSet::new(),
            include_transfer_details: false,
            confidence_per_mille: 1_000,
            cadence_minutes: 60,
            delay_minutes: 0,
        })
        .expect("completion report grant");
    resource.report_dirty_grants.clear();
    if let Some(account) = account {
        let unit = ResourceUnitRevisionId::new(format!("resource:unit:{suffix}")).expect("unit");
        let definition =
            ResourceDefinitionRevisionId::new(format!("resource:definition-revision:{suffix}"))
                .expect("definition revision");
        resource
            .install_unit(ResourceUnitRevision {
                id: unit.clone(),
                revision: ResourceRevision::INITIAL,
                symbol: "u".to_owned(),
                scale_numerator: 1,
                scale_denominator: 1,
                semantic_digest: format!("{:064x}", 1),
            })
            .expect("account unit");
        resource
            .install_definition(ResourceDefinitionRevision {
                id: definition.clone(),
                resource: ResourceDefinitionId::new(format!("resource:definition:{suffix}"))
                    .expect("definition"),
                revision: ResourceRevision::INITIAL,
                canonical_unit: unit.clone(),
                quality: ResourceQualityId::new(format!("resource:quality:{suffix}"))
                    .expect("quality"),
                scope: ResourceScopeId::new(format!("resource:scope:{suffix}")).expect("scope"),
                effective_from: SimTime::EPOCH,
                effective_until: None,
                process_suitability: BTreeSet::new(),
                semantic_digest: format!("{:064x}", 2),
            })
            .expect("account definition");
        resource.accounts.insert(
            account.clone(),
            ResourceAccount {
                id: account.clone(),
                revision: ResourceRevision::INITIAL,
                custodian: holder.clone(),
                resource_revision: definition,
                unit_revision: unit,
                balance: 0,
                capacity: None,
                protected_floor_policy: None,
                closed: false,
                place_scope: None,
            },
        );
        resource.refresh_custodian_index();
    }
    let mut scenario = scenario_with_production(production);
    scenario
        .domain_records
        .extend(resource.into_records().expect("resource root"));
    let production_plugin = ProductionPlugin;
    let resource_plugin = ResourcePlugin::default();
    let store = TestProductionArchiveStore::default();
    let mut canwu =
        Canwu::new_with_plugins(seed, scenario, &[&production_plugin, &resource_plugin])
            .expect("cross-plugin runtime");
    canwu.set_plugin_archive_object_provider(Arc::new(store.clone()));
    let acquisition =
        CompletionLeaseAcquisitionId::new(format!("production:completion-acquisition:{suffix}"))
            .expect("acquisition");
    let operation_key = ResourceOperationKey::new(format!("resource:production-output:{suffix}"))
        .expect("operation key");
    let eligibility = EligibilityEnvelopeV1::new(
        Vec::new(),
        BTreeMap::new(),
        BTreeSet::new(),
        Vec::new(),
        Vec::new(),
    )
    .expect("eligibility");
    let request = RequestCompletionLeaseV1 {
        id: acquisition.clone(),
        operation_key: operation_key.clone(),
        holder: holder.clone(),
        operation_namespace: PRODUCTION_COMPLETION_OPERATION_NAMESPACE.to_owned(),
        eligibility_time: SimTime::EPOCH,
        eligibility_envelope: eligibility.clone(),
        recipe: recipe.clone(),
        expected_participants: BTreeSet::from([
            canwu_production::PLUGIN_NAME.to_owned(),
            canwu_resource::PLUGIN_NAME.to_owned(),
        ]),
        policy_class: CompletionPolicyClassV1::Guaranteed,
    };
    let expected_runtime_revision = production_state(&canwu).revision;
    canwu
        .enqueue_command(
            SimTime::EPOCH,
            0,
            CommandRequest::new(
                CommandRequestId::new(1),
                canwu.revision(),
                CommandEnvelope::new(
                    Issuer::Actor(PersonId::new(1)),
                    Command::Plugin {
                        plugin: canwu_production::PLUGIN_NAME.to_owned(),
                        command: PRODUCTION_COMMAND.to_owned(),
                        payload: serde_json::to_value(ProductionCommandEnvelope {
                            operation_id: ProductionOperationOutcomeId::new(format!(
                                "production:operation:request-{suffix}"
                            ))
                            .expect("outcome ID"),
                            holder: holder.clone(),
                            expected_runtime_revision,
                            operation: ProductionOperation::RequestCompletionLease { request },
                            scope: None,
                        })
                        .expect("production command payload"),
                    },
                )
                .at_time(SimTime::EPOCH),
            ),
        )
        .expect("tracked completion request ingress");
    settle_at_epoch(&mut canwu, "completion command boundary");
    settle_at_epoch(&mut canwu, "completion request boundary");
    let requested_state = production_state(&canwu);
    assert!(
        requested_state
            .completion_acquisitions
            .contains_key(&acquisition),
        "completion acquisition was rejected: {:#?}",
        requested_state.operation_outcomes
    );

    let production_source = current_record_version(&canwu, production_runtime_reference());
    let boundary = next_boundary(&canwu);
    enqueue_production_completion_operation(
        &mut canwu,
        SimTime::EPOCH,
        &ProductionCompletionIngressV1::GrantLocal(GrantCompletionCapacityV1 {
            grant_id: CompletionCapacityGrantId::new(format!(
                "production:completion-grant:{suffix}"
            ))
            .expect("production grant"),
            acquisition: acquisition.clone(),
            expected_acquisition_revision: ResourceRevision::INITIAL,
            owner_plugin: canwu_production::PLUGIN_NAME.to_owned(),
            target_versions: vec![CompletionLockedTargetV1::ExternalRecord {
                version: production_source,
            }],
            current_boundary: boundary,
        }),
    )
    .expect("production grant ingress");
    settle_at_epoch(&mut canwu, "production grant boundary");

    let coordinator_source = current_record_version(&canwu, production_runtime_reference());
    let boundary = next_boundary(&canwu);
    let mut target_versions = vec![CompletionLockedTargetV1::ExternalRecord {
        version: coordinator_source.clone(),
    }];
    if let Some(account) = account {
        target_versions.push(CompletionLockedTargetV1::Account {
            id: account.clone(),
            revision: ResourceRevision::INITIAL,
        });
        target_versions.sort();
    }
    enqueue_resource_completion_operation(
        &mut canwu,
        SimTime::EPOCH,
        &ResourceCompletionOperationV1::GrantExternalParticipant(
            RequestExternalCompletionParticipantGrantV1 {
                coordinator_plugin: canwu_production::PLUGIN_NAME.to_owned(),
                coordinator_source,
                coordinator_acquisition_revision: ResourceRevision::new(2).expect("revision"),
                acquisition: acquisition.clone(),
                operation_key,
                holder: holder.clone(),
                operation_namespace: PRODUCTION_COMPLETION_OPERATION_NAMESPACE.to_owned(),
                eligibility_time: SimTime::EPOCH,
                eligibility_envelope_digest: eligibility.digest,
                recipe,
                policy_class: CompletionPolicyClassV1::Guaranteed,
                grant_id: CompletionCapacityGrantId::new(format!(
                    "resource:completion-grant:{suffix}"
                ))
                .expect("resource grant"),
                target_versions,
                current_boundary: boundary,
            },
        ),
    )
    .expect("resource participant grant ingress");
    let events = canwu.events().len();
    settle_at_epoch(&mut canwu, "resource participant grant boundary");
    let (_, resource_state) = canwu_resource::resource_state(&canwu)
        .expect("resource query")
        .expect("resource state");
    let held = resource_state
        .external_completion_participants
        .grants
        .get(&acquisition)
        .unwrap_or_else(|| {
            panic!(
                "the resource participant was not granted: {:#?} {:#?} {:#?}",
                canwu.events()[events..]
                    .iter()
                    .map(|event| &event.summary)
                    .collect::<Vec<_>>(),
                resource_state
                    .outcomes
                    .iter()
                    .filter(|(key, _)| key.as_str().contains(acquisition.as_str()))
                    .collect::<Vec<_>>(),
                resource_state
                    .external_completion_participants
                    .participant(&acquisition)
            )
        })
        .grant
        .clone();
    let resource_source =
        current_record_version(&canwu, canwu_resource::resource_runtime_reference());
    enqueue_production_completion_operation(
        &mut canwu,
        SimTime::EPOCH,
        &ProductionCompletionIngressV1::AcknowledgeParticipantGrant {
            acquisition: acquisition.clone(),
            expected_acquisition_revision: ResourceRevision::new(2).expect("revision"),
            participant: canwu_resource::PLUGIN_NAME.to_owned(),
            provider_source: resource_source,
            grant: held.clone(),
        },
    )
    .expect("resource grant acknowledgement ingress");
    settle_at_epoch(&mut canwu, "resource grant acknowledgement boundary");
    assert_eq!(
        production_state(&canwu).completion_participant_grants[&acquisition]
            [canwu_resource::PLUGIN_NAME]
            .grant,
        held
    );
    HeldResourceParticipant {
        canwu,
        store,
        holder,
        acquisition,
        held,
    }
}

/// Production acknowledges the end of its resource participant
/// (`AcknowledgeParticipantReleased`, which also carries an expiry or a
/// rejection) from the participant as the resource plugin holds it now, and
/// the acknowledgement applies.
fn acknowledge_resource_participant_end(
    canwu: &mut Canwu,
    acquisition: &CompletionLeaseAcquisitionId,
    ended: &CompletionCapacityGrantV1,
) {
    let resource_source =
        current_record_version(canwu, canwu_resource::resource_runtime_reference());
    let expected_acquisition_revision =
        production_state(canwu).completion_acquisitions[acquisition].revision;
    let events = canwu.events().len();
    enqueue_production_completion_operation(
        canwu,
        SimTime::EPOCH,
        &ProductionCompletionIngressV1::AcknowledgeParticipantReleased {
            acquisition: acquisition.clone(),
            expected_acquisition_revision,
            participant: canwu_resource::PLUGIN_NAME.to_owned(),
            provider_source: resource_source,
            grant: ended.clone(),
        },
    )
    .expect("resource participant end acknowledgement ingress");
    settle_at_epoch(canwu, "resource participant end acknowledgement boundary");
    let state = production_state(canwu);
    assert_eq!(
        state.completion_participant_grants[acquisition][canwu_resource::PLUGIN_NAME].grant,
        *ended,
        "the owed acknowledgement applies: {:#?}",
        canwu.events()[events..]
            .iter()
            .map(|event| &event.summary)
            .collect::<Vec<_>>()
    );
}

/// A resource participant production holds, expired by the resource plugin
/// and then moved to the resource archive by the host, before production
/// acknowledges its end.
struct ArchivedExpiredResourceParticipant {
    canwu: Canwu,
    store: TestProductionArchiveStore,
    acquisition: CompletionLeaseAcquisitionId,
    expired: CompletionCapacityGrantV1,
    /// The resource archive directory the participant was committed under.
    directory_root: String,
}

fn archived_expired_resource_participant(
    seed: u64,
    suffix: &str,
) -> ArchivedExpiredResourceParticipant {
    let HeldResourceParticipant {
        mut canwu,
        store,
        acquisition,
        held,
        ..
    } = held_resource_participant(seed, suffix, None);

    // The held participant is never prepared, so the resource plugin expires
    // it once its preactivation window has passed, and it leaves the live
    // participants for the terminal ones in that same operation.
    let mut boundaries = 0;
    let expired = loop {
        let (_, resource_state) = canwu_resource::resource_state(&canwu)
            .expect("resource query")
            .expect("resource state");
        let book = &resource_state.external_completion_participants;
        if !book.grants.contains_key(&acquisition) {
            break book
                .ended_without_completion(&acquisition)
                .expect("the expired participant is terminal")
                .grant
                .clone();
        }
        boundaries += 1;
        assert!(
            boundaries <= 4 * canwu_resource::PREACTIVATION_LEASE_TTL_BOUNDARIES,
            "the held participant never expired"
        );
        settle_at_epoch(&mut canwu, "participant expiry boundary");
    };
    assert_eq!(expired.state, CompletionGrantStateV1::Expired);
    assert_eq!(expired.revision, held.revision.next().expect("revision"));

    // The host archives the ended participant before production
    // acknowledges it: the root no longer holds it, the archive does, and
    // the host reads it there.
    commit_resource_archive(&mut canwu, &store, SimTime::EPOCH);
    let (_, archived_state) = canwu_resource::resource_state(&canwu)
        .expect("resource query")
        .expect("archived resource state");
    assert!(
        archived_state
            .external_completion_participants
            .participant(&acquisition)
            .is_none(),
        "the expired participant was archived"
    );
    assert!(archived_state.archive_head.directory_root.is_some());
    assert_eq!(
        canwu_resource::resource_external_completion_participant(&canwu, &store, &acquisition)
            .expect("archived participant read")
            .map(|participant| participant.grant),
        Some(expired.clone()),
        "the archive holds the exact expired participant"
    );
    let directory_root = archived_state
        .archive_head
        .directory_root
        .expect("resource archive directory");
    ArchivedExpiredResourceParticipant {
        canwu,
        store,
        acquisition,
        expired,
        directory_root,
    }
}

/// E-50: a resource participant that ends without completing leaves the
/// resource plugin's live participants, and its coordinator still owes the
/// acknowledgement of that end. Production acknowledges an expired
/// participant even after the host has moved it to the resource archive.
#[test]
fn an_expired_resource_participant_is_acknowledged_after_it_is_archived() {
    let ArchivedExpiredResourceParticipant {
        mut canwu,
        acquisition,
        expired,
        ..
    } = archived_expired_resource_participant(219, "expired-participant");
    acknowledge_resource_participant_end(&mut canwu, &acquisition, &expired);
}

/// E-50: an archive object that cannot be read is no answer about the
/// participant. When the blob holding an archived ended participant is
/// damaged, production's acknowledgement of that end fails the boundary: no
/// refusal is recorded and no state changes, because the same run with a
/// readable store would apply it.
#[test]
fn a_damaged_resource_archive_fails_the_ended_participant_acknowledgement_boundary() {
    let ArchivedExpiredResourceParticipant {
        mut canwu,
        store,
        acquisition,
        expired,
        directory_root,
    } = archived_expired_resource_participant(227, "damaged-archive-participant");
    store.tamper_resource_blob_for_directory(&directory_root);

    let resource_source =
        current_record_version(&canwu, canwu_resource::resource_runtime_reference());
    let expected_acquisition_revision =
        production_state(&canwu).completion_acquisitions[&acquisition].revision;
    enqueue_production_completion_operation(
        &mut canwu,
        SimTime::EPOCH,
        &ProductionCompletionIngressV1::AcknowledgeParticipantReleased {
            acquisition: acquisition.clone(),
            expected_acquisition_revision,
            participant: canwu_resource::PLUGIN_NAME.to_owned(),
            provider_source: resource_source,
            grant: expired,
        },
    )
    .expect("resource participant end acknowledgement ingress");
    let events = canwu.events().len();
    let boundaries = canwu.boundaries().len();
    let production_before = production_state(&canwu);
    let (_, resource_before) = canwu_resource::resource_state(&canwu)
        .expect("resource query")
        .expect("resource state");

    assert!(
        canwu
            .settle_boundary(BoundaryRequest::at(SimTime::EPOCH))
            .is_err(),
        "a damaged archive must fail the boundary, not refuse the acknowledgement"
    );
    assert_eq!(canwu.events().len(), events, "no refusal event is recorded");
    assert_eq!(canwu.boundaries().len(), boundaries, "no boundary settled");
    assert_eq!(production_state(&canwu), production_before);
    let (_, resource_after) = canwu_resource::resource_state(&canwu)
        .expect("resource query")
        .expect("resource state");
    assert_eq!(resource_after, resource_before);
}

/// E-50, owner choice (c): a resource participant whose prepare the
/// resource plugin rejects (an exact resource target moved) leaves the live
/// participants like a released one, and production acknowledges the
/// rejection from `Held`, reading the participant's hot terminal record.
#[test]
fn a_rejected_resource_participant_is_acknowledged_from_held() {
    let account = ResourceAccountId::new("resource:account:rejected-participant").expect("account");
    let HeldResourceParticipant {
        mut canwu,
        holder,
        acquisition,
        held,
        ..
    } = held_resource_participant(223, "rejected-participant", Some(&account));

    // The account's custodian changes the account (its protected floor), so
    // the participant's exact account target is stale when it prepares.
    canwu
        .enqueue_command(
            SimTime::EPOCH,
            0,
            CommandRequest::new(
                CommandRequestId::new(2),
                canwu.revision(),
                CommandEnvelope::new(
                    Issuer::Actor(PersonId::new(1)),
                    canwu_resource::resource_command(&canwu_resource::ResourceCommandV1 {
                        subject: holder,
                        request: ResourceOperationRequestV1::SetProtectedFloor(
                            canwu_resource::ResourceProtectedFloorRequestV1 {
                                operation_key: ResourceOperationKey::new(
                                    "resource:floor:rejected-participant",
                                )
                                .expect("operation key"),
                                account: account.clone(),
                                expected_account_revision: ResourceRevision::INITIAL,
                                policy: None,
                                install: None,
                            },
                        ),
                    })
                    .expect("resource command"),
                )
                .at_time(SimTime::EPOCH),
            ),
        )
        .expect("account change ingress");
    settle_at_epoch(&mut canwu, "account change command boundary");
    settle_at_epoch(&mut canwu, "account change boundary");
    let (_, resource_state) = canwu_resource::resource_state(&canwu)
        .expect("resource query")
        .expect("resource state");
    assert_eq!(
        resource_state.accounts[&account].revision,
        ResourceRevision::new(2).expect("revision"),
        "the account moved past the participant's exact target"
    );
    let eligibility_envelope_digest = resource_state.external_completion_participants.grants
        [&acquisition]
        .eligibility_envelope_digest
        .clone();

    let coordinator_source = current_record_version(&canwu, production_runtime_reference());
    let boundary = next_boundary(&canwu);
    enqueue_resource_completion_operation(
        &mut canwu,
        SimTime::EPOCH,
        &ResourceCompletionOperationV1::PrepareExternalParticipant(
            PrepareExternalCompletionParticipantGrantV1 {
                coordinator_source,
                acquisition: acquisition.clone(),
                expected_grant_revision: held.revision,
                current_boundary: boundary,
                eligibility_envelope_digest,
            },
        ),
    )
    .expect("resource participant prepare ingress");
    settle_at_epoch(&mut canwu, "resource participant prepare boundary");
    let (_, resource_state) = canwu_resource::resource_state(&canwu)
        .expect("resource query")
        .expect("resource state");
    let book = &resource_state.external_completion_participants;
    assert!(
        !book.grants.contains_key(&acquisition),
        "the rejected participant left the live participants"
    );
    let rejected = book
        .ended_without_completion(&acquisition)
        .expect("the rejected participant is terminal")
        .grant
        .clone();
    assert_eq!(rejected.state, CompletionGrantStateV1::Rejected);
    assert_eq!(rejected.revision, held.revision.next().expect("revision"));
    assert!(rejected.rejection.is_some());

    acknowledge_resource_participant_end(&mut canwu, &acquisition, &rejected);
}

/// E-50, owner decision (b): a participant that ends while the resource
/// root's hot archive-candidate room is full still ends on time, and its
/// record waits in the resource plugin's archive queue
/// (`terminal_archive_waiting`) in the live root. Production acknowledges
/// the end from that waiting record.
#[test]
fn a_resource_participant_whose_record_waits_for_archive_room_is_acknowledged() {
    // The same run with the canonical room tells how many hot terminal
    // records the resource root holds once the participant is held; the run
    // below gives the root exactly that room, so none is free.
    let probe = held_resource_participant(227, "waiting-participant", None);
    let (_, probe_state) = canwu_resource::resource_state(&probe.canwu)
        .expect("resource query")
        .expect("resource state");
    let full = probe_state.hot_terminal_records();
    let mut limits = ResourceLimitsV1::canonical();
    limits.max_archive_candidates = full;
    let HeldResourceParticipant {
        mut canwu,
        store,
        acquisition,
        held,
        ..
    } = held_resource_participant_in(227, "waiting-participant", None, limits);
    let (_, resource_state) = canwu_resource::resource_state(&canwu)
        .expect("resource query")
        .expect("resource state");
    assert_eq!(
        resource_state.hot_terminal_records(),
        full,
        "no slot is free"
    );

    // The held participant expires on its own tick although no slot is free.
    let mut boundaries = 0;
    let expired = loop {
        let (_, resource_state) = canwu_resource::resource_state(&canwu)
            .expect("resource query")
            .expect("resource state");
        let book = &resource_state.external_completion_participants;
        if !book.grants.contains_key(&acquisition) {
            break book
                .ended_without_completion(&acquisition)
                .expect("the expired participant is terminal")
                .grant
                .clone();
        }
        boundaries += 1;
        assert!(
            boundaries <= 4 * canwu_resource::PREACTIVATION_LEASE_TTL_BOUNDARIES,
            "the held participant never expired"
        );
        settle_at_epoch(&mut canwu, "participant expiry boundary");
    };
    assert_eq!(expired.state, CompletionGrantStateV1::Expired);
    assert_eq!(expired.revision, held.revision.next().expect("revision"));
    let (_, resource_state) = canwu_resource::resource_state(&canwu)
        .expect("resource query")
        .expect("resource state");
    let key = canwu_resource::ResourceTerminalRecordKeyV1::ExternalCompletionParticipant(
        acquisition.clone(),
    );
    assert!(
        resource_state
            .terminal_archive_waiting
            .values()
            .any(|waiting| waiting == &key),
        "the expired participant's record waits for archive room"
    );
    assert!(
        !resource_state
            .terminal_archive_candidates
            .values()
            .any(|candidate| candidate == &key)
    );
    assert_eq!(resource_state.hot_terminal_records(), full);
    assert_eq!(
        canwu_resource::resource_external_completion_participant(&canwu, &store, &acquisition)
            .expect("waiting participant read")
            .map(|participant| participant.grant),
        Some(expired.clone()),
        "the host reads the exact expired participant while it waits"
    );

    acknowledge_resource_participant_end(&mut canwu, &acquisition, &expired);
}

fn command(
    state: &ProductionState,
    holder: &KnowledgeHolderRef,
    id: &str,
    operation: ProductionOperation,
) -> ProductionCommandEnvelope {
    ProductionCommandEnvelope {
        operation_id: ProductionOperationOutcomeId::new(id).expect("operation ID"),
        holder: holder.clone(),
        expected_runtime_revision: state.revision,
        operation,
        scope: None,
    }
}

fn unrelated_outcome(
    id: ProductionOperationOutcomeId,
    holder: &KnowledgeHolderRef,
) -> ProductionOperationOutcome {
    let command = ProductionCommandEnvelope {
        operation_id: id.clone(),
        holder: holder.clone(),
        expected_runtime_revision: 0,
        operation: ProductionOperation::RetireFacility {
            facility: FacilityAssetId::new(format!("production:filler:{}", id.as_str()))
                .expect("filler facility ID"),
            expected_generation: 1,
        },
        scope: None,
    };
    ProductionOperationOutcome {
        id,
        canonical_input_hash: canwu_api::canonical_hash(
            "canwu.production.operation-input.v1",
            &command,
        )
        .expect("filler operation hash"),
        command,
        disposition: ProductionOperationDisposition::Applied,
        work_order: None,
        execution: None,
        project: None,
        rejection_code: None,
        rejection_message: None,
        settled_at: SimTime::EPOCH,
    }
}

fn work_order(
    id: &str,
    holder: &KnowledgeHolderRef,
    process: &ProcessRevisionId,
    site: &ProductionSiteId,
) -> WorkOrder {
    WorkOrder {
        id: WorkOrderId::new(id).expect("work order ID"),
        holder: holder.clone(),
        process: process.clone(),
        site: site.clone(),
        quantity: 1,
        lifecycle: WorkOrderLifecycle::Proposed,
        execution: None,
        expected_revision: 1,
        created_at: SimTime::EPOCH,
    }
}

fn technology_binding(adoption_required: bool) -> TechnologyEvidenceBinding {
    TechnologyEvidenceBinding {
        technique_revision: version::<canwu_technology::TechniqueRevision>(
            "technology:test-technique:v1",
        ),
        capability_qualification: Some(version::<canwu_technology::CapabilityQualification>(
            "technology:test-qualification:v1",
        )),
        implementation: Some(version::<canwu_technology::ImplementationRecord>(
            "technology:test-implementation:v1",
        )),
        adoption: adoption_required
            .then(|| version::<canwu_technology::AdoptionRecord>("technology:test-adoption:v1")),
        semantic_digest: "technology-binding-digest".to_owned(),
    }
}

fn resource_input(process: &ProcessRevision, suffix: &str) -> ResourceInputBinding {
    let account =
        ResourceAccountId::new(format!("resource:input-account:{suffix}")).expect("resource ID");
    let leg_id =
        ResourceAllocationLegId::new(format!("resource:input-leg:{suffix}")).expect("resource ID");
    let mut binding = ResourceInputBinding {
        allocation_leg: ResourceAllocationLegVersionV1 {
            id: leg_id.clone(),
            revision: resource_revision(),
            account: account.clone(),
            account_revision: resource_revision(),
            resource_revision: process.inputs[0].resource.clone(),
            unit_revision: process.inputs[0].unit.clone(),
            quantity: process.inputs[0].quantity,
            semantic_digest: "input-leg-digest".to_owned(),
        },
        consumption: ResourceConsumptionVersionV1 {
            id: ResourceConsumptionId::new(format!("resource:consumption:{suffix}"))
                .expect("resource ID"),
            revision: resource_revision(),
            account: account.clone(),
            allocation_leg: leg_id.clone(),
            quantity: process.inputs[0].quantity,
            consumer_evidence: version::<ProductionRuntimeRecord>(PRODUCTION_RUNTIME_ID),
            semantic_digest: "consumption-record-digest".to_owned(),
        },
        consumption_outcome: ResourceOperationOutcomeVersionV1 {
            id: ResourceOperationOutcomeId::new(format!("resource:consume-outcome:{suffix}"))
                .expect("resource ID"),
            revision: resource_revision(),
            operation_key: ResourceOperationKey::new(format!("resource:consume-key:{suffix}"))
                .expect("resource ID"),
            status: ResourceOperationStatus::Applied,
            quantity: process.inputs[0].quantity,
            remainder: 0,
            result_ref: None,
            semantic_digest: "consume-outcome-digest".to_owned(),
        },
        quantity: process.inputs[0].quantity,
    };
    canonicalize_archived_resource_input(&mut binding);
    binding
}

#[allow(clippy::too_many_arguments)]
fn start_execution(
    state: &mut ProductionState,
    holder: &KnowledgeHolderRef,
    facility_id: &FacilityAssetId,
    order_id: &WorkOrderId,
    execution_suffix: &str,
    local_target_id: &str,
    evidence: Vec<ProductionEvidenceBinding>,
    allocation_state: CapacityAllocationState,
) -> Result<ProductionExecutionId, canwu_api::CanwuError> {
    let process = state.processes[&state.work_orders[order_id].process].clone();
    start_execution_bound(
        state,
        holder,
        facility_id,
        order_id,
        execution_suffix,
        local_target_id,
        evidence,
        technology_binding(process.adoption_required),
        resource_input(&process, execution_suffix),
        allocation_state,
    )
}

/// The time [`start_execution`] starts the next execution in `state` at.
fn next_execution_start(state: &ProductionState) -> SimTime {
    SimTime::from_minutes(
        i64::try_from(state.completion_acquisitions.len()).expect("test completion time"),
    )
}

/// [`start_execution`] bound to the given `technology` and resource `input`
/// in place of the stand-ins.
#[allow(clippy::too_many_arguments)]
fn start_execution_bound(
    state: &mut ProductionState,
    holder: &KnowledgeHolderRef,
    facility_id: &FacilityAssetId,
    order_id: &WorkOrderId,
    execution_suffix: &str,
    local_target_id: &str,
    evidence: Vec<ProductionEvidenceBinding>,
    technology: TechnologyEvidenceBinding,
    input: ResourceInputBinding,
    allocation_state: CapacityAllocationState,
) -> Result<ProductionExecutionId, canwu_api::CanwuError> {
    let at = next_execution_start(state);
    let order = state.work_orders[order_id].clone();
    let process = state.processes[&order.process].clone();
    let execution_id =
        ProductionExecutionId::new(format!("production:execution:{execution_suffix}"))
            .expect("execution ID");
    let allocation_id =
        ProductionCapacityAllocationId::new(format!("production:allocation:{execution_suffix}"))
            .expect("allocation ID");
    let output_key = ResourceOperationKey::new(format!("resource:output-key:{execution_suffix}"))
        .expect("resource ID");
    let output_requests = process
        .outputs
        .iter()
        .enumerate()
        .map(|(index, output)| {
            let operation_key = if index == 0 {
                output_key.clone()
            } else {
                ResourceOperationKey::new(format!("resource:output-key:{execution_suffix}:{index}"))
                    .expect("resource output operation key")
            };
            let account = if index == 0 {
                ResourceAccountId::new(format!("resource:output-account:{execution_suffix}"))
                    .expect("resource ID")
            } else {
                ResourceAccountId::new(format!(
                    "resource:output-account:{execution_suffix}:{index}"
                ))
                .expect("resource output account")
            };
            ProductionOutputSettlementRequest {
                operation_key,
                account,
                expected_account_revision: resource_revision(),
                resource: output.resource.clone(),
                unit: output.unit.clone(),
                quantity: output.quantity,
            }
        })
        .collect::<Vec<_>>();
    let acquisition = CompletionLeaseAcquisitionId::new(format!(
        "production:completion-acquisition:{execution_suffix}"
    ))
    .expect("acquisition ID");
    let production_grant =
        CompletionCapacityGrantId::new(format!("production:completion-grant:{execution_suffix}"))
            .expect("grant ID");
    let resource_grant =
        CompletionCapacityGrantId::new(format!("resource:completion-grant:{execution_suffix}"))
            .expect("grant ID");
    let mut resource_targets = output_requests
        .iter()
        .map(|output| CompletionLockedTargetV1::Account {
            id: output.account.clone(),
            revision: output.expected_account_revision,
        })
        .collect::<Vec<_>>();
    resource_targets.extend([CompletionLockedTargetV1::AllocationLeg {
        id: input.allocation_leg.id.clone(),
        revision: input.allocation_leg.revision,
    }]);
    let recipe = CompletionCapacityRecipeV1 {
        receipts: MAX_COMPLETION_RECEIPTS_PER_LIFECYCLE,
        mutations: 4,
        reports_per_holder: 1,
        holders: 1,
        bytes: 4_096,
    };
    let recipe_units = recipe.canonical_units().expect("recipe units");
    let eligibility = EligibilityEnvelopeV1::new(
        Vec::new(),
        BTreeMap::new(),
        BTreeSet::new(),
        Vec::new(),
        Vec::new(),
    )
    .expect("eligibility envelope");
    state.production_run_budget = Some(
        RunBudgetRevisionV1 {
            revision: resource_revision(),
            total_completion_units: recipe_units.saturating_mul(4),
            shared_pending_slots: 0,
            partitions: vec![CompletionCapacityPartitionV1 {
                authority: holder.clone(),
                operation_namespace: PRODUCTION_COMPLETION_OPERATION_NAMESPACE.to_owned(),
                guaranteed_units: recipe_units.saturating_mul(2),
                reserved_pending_slots: 2,
                maximum_burst_units: recipe_units,
                request_token_capacity: 2,
                request_token_refill_minutes: 1,
                reacquire_cooldown_minutes: 1,
                root_acquisition_cap_per_sim_time: 2,
                guaranteed_max_wait_boundaries: 4,
            }],
            semantic_digest: String::new(),
        }
        .seal()
        .expect("production run budget"),
    );
    state
        .request_completion_acquisition(RequestCompletionLeaseV1 {
            id: acquisition.clone(),
            operation_key: output_key.clone(),
            holder: holder.clone(),
            operation_namespace: PRODUCTION_COMPLETION_OPERATION_NAMESPACE.to_owned(),
            eligibility_time: at,
            eligibility_envelope: eligibility.clone(),
            recipe: recipe.clone(),
            expected_participants: BTreeSet::from([
                canwu_production::PLUGIN_NAME.to_owned(),
                canwu_resource::PLUGIN_NAME.to_owned(),
            ]),
            policy_class: CompletionPolicyClassV1::Guaranteed,
        })
        .expect("completion acquisition");
    state
        .apply_completion_ingress(&ProductionCompletionIngressV1::GrantLocal(
            GrantCompletionCapacityV1 {
                grant_id: production_grant.clone(),
                acquisition: acquisition.clone(),
                expected_acquisition_revision: resource_revision(),
                owner_plugin: canwu_production::PLUGIN_NAME.to_owned(),
                target_versions: vec![CompletionLockedTargetV1::ExternalRecord {
                    version: version::<ProductionRuntimeRecord>(local_target_id),
                }],
                current_boundary: 1,
            },
        ))
        .expect("local completion grant");
    let mut participant_grant = CompletionCapacityGrantV1 {
        id: resource_grant.clone(),
        revision: resource_revision(),
        acquisition: acquisition.clone(),
        operation_key: output_key.clone(),
        owner_plugin: canwu_resource::PLUGIN_NAME.to_owned(),
        run_budget_revision: resource_revision(),
        target_versions: resource_targets,
        recipe_digest: recipe.digest().expect("recipe digest"),
        reserved_units: recipe_units,
        expires_after_boundary: 9,
        activation_deadline_boundary: None,
        state: CompletionGrantStateV1::Held,
        rejection: None,
    };
    state
        .apply_completion_ingress(
            &ProductionCompletionIngressV1::AcknowledgeParticipantGrant {
                acquisition: acquisition.clone(),
                expected_acquisition_revision: ResourceRevision::new(2).expect("revision"),
                participant: canwu_resource::PLUGIN_NAME.to_owned(),
                provider_source: version::<ResourceRuntimeRecord>("resource:runtime:v1"),
                grant: participant_grant.clone(),
            },
        )
        .expect("resource participant grant acknowledgement");
    state
        .apply_completion_ingress(&ProductionCompletionIngressV1::PrepareLocal(
            PrepareCompletionCapacityV1 {
                acquisition: acquisition.clone(),
                expected_acquisition_revision: ResourceRevision::new(3).expect("revision"),
                grant: production_grant.clone(),
                expected_grant_revision: resource_revision(),
                current_boundary: 1,
                eligibility_envelope_digest: eligibility.digest.clone(),
            },
        ))
        .expect("local completion prepare");
    participant_grant.state = CompletionGrantStateV1::Prepared;
    participant_grant.revision = ResourceRevision::new(2).expect("revision");
    participant_grant.activation_deadline_boundary = Some(8);
    state
        .apply_completion_ingress(
            &ProductionCompletionIngressV1::AcknowledgeParticipantPrepared {
                acquisition: acquisition.clone(),
                expected_acquisition_revision: ResourceRevision::new(4).expect("revision"),
                participant: canwu_resource::PLUGIN_NAME.to_owned(),
                provider_source: version::<ResourceRuntimeRecord>("resource:runtime:v1"),
                grant: participant_grant,
            },
        )
        .expect("resource participant prepare acknowledgement");
    let certificate = state
        .apply_completion_ingress(&ProductionCompletionIngressV1::Activate {
            acquisition: acquisition.clone(),
            expected_acquisition_revision: ResourceRevision::new(5).expect("revision"),
            current_boundary: 1,
        })
        .expect("completion activation")
        .expect("activation certificate");
    let execution = ProductionExecution {
        id: execution_id.clone(),
        work_order: order.id.clone(),
        process: process.id.clone(),
        site: order.site.clone(),
        facility: facility_id.clone(),
        allocations: vec![allocation_id.clone()],
        lifecycle: WorkOrderLifecycle::Running,
        started_at: at,
        completed_at: None,
        evidence,
        technology,
        inputs: vec![input],
        output_requests,
        output_outcomes: Vec::new(),
        output_source: None,
        output_ack_digest: None,
        completion_certificate: certificate,
        production_completion_grant: production_grant,
        resource_completion_grant: resource_grant,
        realized_output_per_mille: None,
        realization_evidence: None,
        output_settled_at: None,
    };
    let allocation = ProductionCapacityAllocation {
        id: allocation_id,
        facility: facility_id.clone(),
        facility_generation: state.facilities[facility_id].generation,
        capability: process.capacity[0].capability.clone(),
        start: at,
        end: at
            .checked_add(canwu_api::SimDuration::minutes(60))
            .expect("allocation end"),
        quantity: 1,
        work_order: order.id,
        execution: execution_id.clone(),
        operation_key: format!("production:capacity:{execution_suffix}"),
        state: allocation_state,
    };
    state.apply_operation(
        &command(
            state,
            holder,
            &format!("production:start:{execution_suffix}"),
            ProductionOperation::StartExecution {
                execution,
                allocations: vec![allocation],
            },
        ),
        at,
    )?;
    Ok(execution_id)
}

#[allow(clippy::too_many_arguments)]
fn facility_project(
    state: &mut ProductionState,
    holder: &KnowledgeHolderRef,
    site: &ProductionSiteId,
    facility: &FacilityAssetId,
    process_id: &ProcessRevisionId,
    suffix: &str,
    kind: FacilityProjectKind,
    at: SimTime,
) -> FacilityProject {
    facility_project_under(
        state,
        holder,
        site,
        facility,
        process_id,
        suffix,
        kind,
        at,
        resource_revision(),
    )
}

/// [`facility_project`] whose resource participant grant was admitted under
/// the resource root's run budget revision `resource_budget_revision`.
#[allow(clippy::too_many_arguments)]
fn facility_project_under(
    state: &mut ProductionState,
    holder: &KnowledgeHolderRef,
    site: &ProductionSiteId,
    facility: &FacilityAssetId,
    process_id: &ProcessRevisionId,
    suffix: &str,
    kind: FacilityProjectKind,
    at: SimTime,
    resource_budget_revision: ResourceRevision,
) -> FacilityProject {
    let process = state.processes[process_id].clone();
    let operation_key = ResourceOperationKey::new(format!("resource:project:{suffix}"))
        .expect("project operation key");
    let input = resource_input(&process, suffix);
    let acquisition =
        CompletionLeaseAcquisitionId::new(format!("production:project-acquisition:{suffix}"))
            .expect("project acquisition");
    let production_grant =
        CompletionCapacityGrantId::new(format!("production:project-grant:{suffix}"))
            .expect("project grant");
    let resource_grant = CompletionCapacityGrantId::new(format!("resource:project-grant:{suffix}"))
        .expect("resource project grant");
    let recipe = CompletionCapacityRecipeV1 {
        receipts: MAX_COMPLETION_RECEIPTS_PER_LIFECYCLE,
        mutations: 4,
        reports_per_holder: 1,
        holders: 1,
        bytes: 4_096,
    };
    let recipe_units = recipe.canonical_units().expect("project recipe units");
    let eligibility = EligibilityEnvelopeV1::new(
        Vec::new(),
        BTreeMap::new(),
        BTreeSet::new(),
        Vec::new(),
        Vec::new(),
    )
    .expect("project eligibility");
    state.production_run_budget = Some(
        RunBudgetRevisionV1 {
            revision: resource_revision(),
            total_completion_units: recipe_units.saturating_mul(2),
            shared_pending_slots: 0,
            partitions: vec![CompletionCapacityPartitionV1 {
                authority: holder.clone(),
                operation_namespace: PRODUCTION_COMPLETION_OPERATION_NAMESPACE.to_owned(),
                guaranteed_units: recipe_units.saturating_mul(2),
                reserved_pending_slots: 2,
                maximum_burst_units: recipe_units,
                request_token_capacity: 2,
                request_token_refill_minutes: 1,
                reacquire_cooldown_minutes: 1,
                root_acquisition_cap_per_sim_time: 2,
                guaranteed_max_wait_boundaries: 4,
            }],
            semantic_digest: String::new(),
        }
        .seal()
        .expect("project run budget"),
    );
    state
        .request_completion_acquisition(RequestCompletionLeaseV1 {
            id: acquisition.clone(),
            operation_key: operation_key.clone(),
            holder: holder.clone(),
            operation_namespace: PRODUCTION_COMPLETION_OPERATION_NAMESPACE.to_owned(),
            eligibility_time: at,
            eligibility_envelope: eligibility.clone(),
            recipe: recipe.clone(),
            expected_participants: BTreeSet::from([
                canwu_production::PLUGIN_NAME.to_owned(),
                canwu_resource::PLUGIN_NAME.to_owned(),
            ]),
            policy_class: CompletionPolicyClassV1::Guaranteed,
        })
        .expect("project completion acquisition");
    let acquisition_revision = state.completion_acquisitions[&acquisition].revision;
    state
        .apply_completion_ingress(&ProductionCompletionIngressV1::GrantLocal(
            GrantCompletionCapacityV1 {
                grant_id: production_grant.clone(),
                acquisition: acquisition.clone(),
                expected_acquisition_revision: acquisition_revision,
                owner_plugin: canwu_production::PLUGIN_NAME.to_owned(),
                target_versions: vec![CompletionLockedTargetV1::ExternalRecord {
                    version: version::<ProductionRuntimeRecord>(PRODUCTION_RUNTIME_ID),
                }],
                current_boundary: 1,
            },
        ))
        .expect("project local grant");
    let mut participant_grant = CompletionCapacityGrantV1 {
        id: resource_grant.clone(),
        revision: resource_revision(),
        acquisition: acquisition.clone(),
        operation_key: operation_key.clone(),
        owner_plugin: canwu_resource::PLUGIN_NAME.to_owned(),
        run_budget_revision: resource_budget_revision,
        target_versions: vec![
            CompletionLockedTargetV1::AllocationLeg {
                id: input.allocation_leg.id.clone(),
                revision: input.allocation_leg.revision,
            },
            CompletionLockedTargetV1::ExternalRecord {
                version: version::<ProductionRuntimeRecord>(PRODUCTION_RUNTIME_ID),
            },
        ],
        recipe_digest: recipe.digest().expect("project recipe digest"),
        reserved_units: recipe_units,
        expires_after_boundary: 9,
        activation_deadline_boundary: None,
        state: CompletionGrantStateV1::Held,
        rejection: None,
    };
    let acquisition_revision = state.completion_acquisitions[&acquisition].revision;
    state
        .apply_completion_ingress(
            &ProductionCompletionIngressV1::AcknowledgeParticipantGrant {
                acquisition: acquisition.clone(),
                expected_acquisition_revision: acquisition_revision,
                participant: canwu_resource::PLUGIN_NAME.to_owned(),
                provider_source: version::<ResourceRuntimeRecord>("resource:runtime:v1"),
                grant: participant_grant.clone(),
            },
        )
        .expect("project resource grant acknowledgement");
    let acquisition_revision = state.completion_acquisitions[&acquisition].revision;
    let grant_revision = state.production_completion_grants[&production_grant].revision;
    state
        .apply_completion_ingress(&ProductionCompletionIngressV1::PrepareLocal(
            PrepareCompletionCapacityV1 {
                acquisition: acquisition.clone(),
                expected_acquisition_revision: acquisition_revision,
                grant: production_grant.clone(),
                expected_grant_revision: grant_revision,
                current_boundary: 1,
                eligibility_envelope_digest: eligibility.digest,
            },
        ))
        .expect("project local prepare");
    participant_grant.state = CompletionGrantStateV1::Prepared;
    participant_grant.revision = ResourceRevision::new(2).expect("revision");
    participant_grant.activation_deadline_boundary = Some(8);
    let acquisition_revision = state.completion_acquisitions[&acquisition].revision;
    state
        .apply_completion_ingress(
            &ProductionCompletionIngressV1::AcknowledgeParticipantPrepared {
                acquisition: acquisition.clone(),
                expected_acquisition_revision: acquisition_revision,
                participant: canwu_resource::PLUGIN_NAME.to_owned(),
                provider_source: version::<ResourceRuntimeRecord>("resource:runtime:v1"),
                grant: participant_grant.clone(),
            },
        )
        .expect("project resource prepare acknowledgement");
    let acquisition_revision = state.completion_acquisitions[&acquisition].revision;
    let certificate = state
        .apply_completion_ingress(&ProductionCompletionIngressV1::Activate {
            acquisition,
            expected_acquisition_revision: acquisition_revision,
            current_boundary: 1,
        })
        .expect("project activation")
        .expect("project certificate");
    participant_grant.state = CompletionGrantStateV1::Consumed;
    participant_grant.revision = ResourceRevision::new(3).expect("revision");
    let acquisition_revision = state.completion_acquisitions[&certificate.acquisition].revision;
    state
        .apply_completion_ingress(
            &ProductionCompletionIngressV1::AcknowledgeParticipantConsumed {
                acquisition: certificate.acquisition.clone(),
                expected_acquisition_revision: acquisition_revision,
                participant: canwu_resource::PLUGIN_NAME.to_owned(),
                provider_source: version::<ResourceRuntimeRecord>("resource:runtime:v1"),
                grant: participant_grant,
            },
        )
        .expect("project resource consumption acknowledgement");
    let base_generation = state.facilities[facility].generation;
    FacilityProject {
        id: FacilityProjectId::new(format!("production:project:{suffix}")).expect("project ID"),
        holder: holder.clone(),
        site: site.clone(),
        facility: facility.clone(),
        kind,
        process: process.id.clone(),
        lifecycle: FacilityProjectLifecycle::Planned,
        completed_units: 0,
        total_units: process.work_units,
        base_generation,
        resulting_generation: base_generation + 1,
        evidence: process
            .requirements
            .iter()
            .map(|group| {
                let alternative = &group.any_of[0];
                evidence(
                    group.kind,
                    &alternative.capability,
                    alternative.minimum_quantity,
                )
            })
            .collect(),
        technology: technology_binding(process.adoption_required),
        inputs: vec![input],
        operation_key,
        completion_certificate: certificate,
        production_completion_grant: production_grant,
        resource_completion_grant: resource_grant,
        resulting_asset: None,
        created_at: at,
        started_at: None,
        completed_at: None,
        result_evidence_digest: None,
    }
}

fn resource_state_for_project(
    production: &ProductionState,
    project: &FacilityProject,
) -> ResourceState {
    resource_state_for_project_under(production, project, false)
}

/// [`resource_state_for_project`] whose run budget, when `revised`, the host
/// revised once before the project's resource participant grant: it adds a
/// partition for another authority, so the grant is admitted under the
/// budget's second revision while production's own grant stays under its
/// first.
fn resource_state_for_project_under(
    production: &ProductionState,
    project: &FacilityProject,
    revised: bool,
) -> ResourceState {
    let acquisition =
        &production.completion_acquisitions[&project.completion_certificate.acquisition];
    let input = &project.inputs[0];
    let mut resource = ResourceState::empty(ResourceLimitsV1::canonical()).expect("resource");
    resource
        .install_run_budget(
            production
                .production_run_budget
                .clone()
                .expect("project run budget"),
        )
        .expect("resource project run budget");
    if revised {
        let budget = resource.run_budget.clone();
        let mut newcomer = budget.partitions[0].clone();
        newcomer.authority = KnowledgeHolderRef::Person(canwu_api::PersonId::new(9_999));
        newcomer.guaranteed_units = 0;
        newcomer.reserved_pending_slots = 1;
        let revised = resource
            .apply_operation(&ResourceOperationRequestV1::ReviseRunBudget(
                canwu_resource::ResourceReviseRunBudgetRequestV1 {
                    operation_key: ResourceOperationKey::new("resource:project-budget-revision")
                        .expect("revision operation key"),
                    expected_budget_revision: budget.revision,
                    total_completion_units: budget.total_completion_units,
                    shared_pending_slots: budget.shared_pending_slots,
                    retire: BTreeSet::new(),
                    add: vec![newcomer],
                    evidence: version::<ProductionRuntimeRecord>(PRODUCTION_RUNTIME_ID),
                },
            ))
            .expect("resource project budget revision");
        assert_eq!(
            revised.status,
            ResourceOperationStatus::Applied,
            "resource project budget revision rejected: {:?}",
            revised.rejection_reason
        );
        assert_eq!(
            resource.run_budget.revision,
            ResourceRevision::new(2).expect("second budget revision")
        );
    }
    let report_grant_id =
        ResourceReportGrantId::new("resource:project-report-grant").expect("report grant ID");
    resource
        .install_report_grant(ResourceReportGrantV1 {
            id: report_grant_id.clone(),
            holder: project.holder.clone(),
            scope: ResourceScopeId::new("resource:project-report-scope").expect("report scope ID"),
            accounts: BTreeSet::new(),
            demands: BTreeSet::new(),
            include_transfer_details: false,
            confidence_per_mille: 1_000,
            cadence_minutes: 60,
            delay_minutes: 0,
        })
        .expect("resource project report grant");
    let report_source = version::<ProductionRuntimeRecord>(PRODUCTION_RUNTIME_ID);
    resource
        .record_observation_head(
            canwu_resource::ResourceObservationHeadV1 {
                id: canwu_resource::ResourceObservationHeadId::new("resource:project-observation")
                    .expect("observation head ID"),
                revision: resource_revision(),
                provider_plugin: canwu_production::PLUGIN_NAME.to_owned(),
                provider_version: "test".to_owned(),
                provider_semantic_hash: "f".repeat(64),
                provider_source: report_source.clone(),
                holder: project.holder.clone(),
                grant: report_grant_id,
                provider_state_revision: ResourceRevision::new(1_000_000)
                    .expect("future provider revision"),
                observed_at: project.created_at,
                confidence_per_mille: 1_000,
                stock: Vec::new(),
                demands: Vec::new(),
                allocations: Vec::new(),
                fulfillments: Vec::new(),
                transfers: Vec::new(),
                consumptions: Vec::new(),
                losses: Vec::new(),
                source_versions: vec![report_source],
                semantic_digest: String::new(),
            }
            .seal()
            .expect("seal resource project observation"),
        )
        .expect("record resource project observation");
    resource.allocation_legs.insert(
        input.allocation_leg.id.clone(),
        ResourceAllocationLeg {
            id: input.allocation_leg.id.clone(),
            revision: input.allocation_leg.revision,
            demand: ResourceDemandId::new("resource:project-demand").expect("demand ID"),
            demand_revision: resource_revision(),
            reservation: ResourceReservationId::new("resource:project-reservation")
                .expect("reservation ID"),
            account: input.allocation_leg.account.clone(),
            account_revision: input.allocation_leg.account_revision,
            resource_revision: input.allocation_leg.resource_revision.clone(),
            unit_revision: input.allocation_leg.unit_revision.clone(),
            quantity: input.allocation_leg.quantity,
            status: AllocationLegStatus::Consumed,
            priority: 0,
            due_at: project.created_at,
            tie_break: ResourceTieBreakKey::new("resource:project-tie").expect("tie break"),
            admitted_sequence: 1,
            operation_key: ResourceOperationKey::new("resource:project-allocation")
                .expect("allocation operation"),
            semantic_digest: input.allocation_leg.semantic_digest.clone(),
        },
    );
    let coordinator_source = version::<ProductionRuntimeRecord>(PRODUCTION_RUNTIME_ID);
    let granted = resource
        .apply_operation(&ResourceOperationRequestV1::Completion(
            ResourceCompletionOperationV1::GrantExternalParticipant(
                RequestExternalCompletionParticipantGrantV1 {
                    coordinator_plugin: canwu_production::PLUGIN_NAME.to_owned(),
                    coordinator_source: coordinator_source.clone(),
                    coordinator_acquisition_revision: acquisition.revision,
                    acquisition: acquisition.id.clone(),
                    operation_key: project.operation_key.clone(),
                    holder: project.holder.clone(),
                    operation_namespace: acquisition.operation_namespace.clone(),
                    eligibility_time: acquisition.eligibility_time,
                    eligibility_envelope_digest: acquisition.eligibility_envelope.digest.clone(),
                    recipe: acquisition.recipe.clone(),
                    policy_class: acquisition.policy_class,
                    grant_id: project.resource_completion_grant.clone(),
                    target_versions: vec![
                        CompletionLockedTargetV1::AllocationLeg {
                            id: input.allocation_leg.id.clone(),
                            revision: input.allocation_leg.revision,
                        },
                        CompletionLockedTargetV1::ExternalRecord {
                            version: coordinator_source.clone(),
                        },
                    ],
                    current_boundary: 1,
                },
            ),
        ))
        .expect("resource project grant");
    assert_eq!(
        granted.status,
        ResourceOperationStatus::Applied,
        "resource project grant rejected: {:?}",
        granted.rejection_reason
    );
    let prepared = resource
        .apply_operation(&ResourceOperationRequestV1::Completion(
            ResourceCompletionOperationV1::PrepareExternalParticipant(
                PrepareExternalCompletionParticipantGrantV1 {
                    coordinator_source: coordinator_source.clone(),
                    acquisition: acquisition.id.clone(),
                    expected_grant_revision: resource_revision(),
                    current_boundary: 1,
                    eligibility_envelope_digest: acquisition.eligibility_envelope.digest.clone(),
                },
            ),
        ))
        .expect("resource project prepare");
    assert_eq!(
        prepared.status,
        ResourceOperationStatus::Applied,
        "resource project prepare rejected: {:?}",
        prepared.rejection_reason
    );
    let consumed = resource
        .apply_operation(&ResourceOperationRequestV1::Completion(
            ResourceCompletionOperationV1::ConsumeExternalParticipant(
                ConsumeExternalCompletionParticipantGrantV1 {
                    coordinator_source,
                    certificate: project.completion_certificate.clone(),
                    at: project.created_at,
                },
            ),
        ))
        .expect("resource project consume");
    assert_eq!(
        consumed.status,
        ResourceOperationStatus::Applied,
        "resource project consume rejected: {:?}",
        consumed.rejection_reason
    );
    resource.report_dirty_grants.clear();
    resource
}

fn resource_state_for_execution(
    production: &ProductionState,
    execution: &ProductionExecution,
) -> ResourceState {
    let acquisition =
        &production.completion_acquisitions[&execution.completion_certificate.acquisition];
    let mut resource = ResourceState::empty(ResourceLimitsV1::canonical()).expect("resource");
    resource
        .install_run_budget(
            production
                .production_run_budget
                .clone()
                .expect("execution run budget"),
        )
        .expect("resource execution run budget");
    resource
        .install_report_grant(ResourceReportGrantV1 {
            id: ResourceReportGrantId::new("resource:production-output-report-grant")
                .expect("output report grant ID"),
            holder: production.work_orders[&execution.work_order].holder.clone(),
            scope: ResourceScopeId::new("resource:production-output-report-scope")
                .expect("output report scope ID"),
            accounts: BTreeSet::new(),
            demands: BTreeSet::new(),
            include_transfer_details: false,
            confidence_per_mille: 1_000,
            cadence_minutes: 60,
            delay_minutes: 0,
        })
        .expect("resource output report grant");
    let mut installed_units = BTreeSet::new();
    let mut installed_resources = BTreeSet::new();
    for (index, output) in execution.output_requests.iter().enumerate() {
        if installed_units.insert(output.unit.clone()) {
            resource
                .install_unit(ResourceUnitRevision {
                    id: output.unit.clone(),
                    revision: ResourceRevision::INITIAL,
                    symbol: format!("u{index}"),
                    scale_numerator: 1,
                    scale_denominator: 1,
                    semantic_digest: format!("{:064x}", index + 1),
                })
                .expect("output unit");
        }
        if installed_resources.insert(output.resource.clone()) {
            resource
                .install_definition(ResourceDefinitionRevision {
                    id: output.resource.clone(),
                    resource: ResourceDefinitionId::new(format!(
                        "resource:production-output-definition:{index}"
                    ))
                    .expect("output definition ID"),
                    revision: ResourceRevision::INITIAL,
                    canonical_unit: output.unit.clone(),
                    quality: ResourceQualityId::new(format!(
                        "resource:production-output-quality:{index}"
                    ))
                    .expect("output quality ID"),
                    scope: ResourceScopeId::new(format!(
                        "resource:production-output-scope:{index}"
                    ))
                    .expect("output scope ID"),
                    effective_from: SimTime::EPOCH,
                    effective_until: None,
                    process_suitability: BTreeSet::new(),
                    semantic_digest: format!("{:064x}", index + 100),
                })
                .expect("output definition");
        }
        resource.accounts.insert(
            output.account.clone(),
            ResourceAccount {
                id: output.account.clone(),
                revision: output.expected_account_revision,
                custodian: production.work_orders[&execution.work_order].holder.clone(),
                resource_revision: output.resource.clone(),
                unit_revision: output.unit.clone(),
                balance: 0,
                capacity: None,
                protected_floor_policy: None,
                closed: false,
                place_scope: None,
            },
        );
    }
    resource.refresh_custodian_index();
    let input = &execution.inputs[0];
    resource.allocation_legs.insert(
        input.allocation_leg.id.clone(),
        execution_input_leg(input, execution.started_at),
    );
    let coordinator_source = version::<ProductionRuntimeRecord>(PRODUCTION_RUNTIME_ID);
    let mirrored = &production.completion_participant_grants[&acquisition.id]
        [canwu_resource::PLUGIN_NAME]
        .grant;
    let mut resource_targets = mirrored.target_versions.clone();
    let production_target = CompletionLockedTargetV1::ExternalRecord {
        version: coordinator_source.clone(),
    };
    if !resource_targets.contains(&production_target) {
        resource_targets.push(production_target);
        resource_targets.sort();
    }
    let granted = resource
        .apply_operation(&ResourceOperationRequestV1::Completion(
            ResourceCompletionOperationV1::GrantExternalParticipant(
                RequestExternalCompletionParticipantGrantV1 {
                    coordinator_plugin: canwu_production::PLUGIN_NAME.to_owned(),
                    coordinator_source: coordinator_source.clone(),
                    coordinator_acquisition_revision: acquisition.revision,
                    acquisition: acquisition.id.clone(),
                    operation_key: acquisition.operation_key.clone(),
                    holder: acquisition.holder.clone(),
                    operation_namespace: acquisition.operation_namespace.clone(),
                    eligibility_time: acquisition.eligibility_time,
                    eligibility_envelope_digest: acquisition.eligibility_envelope.digest.clone(),
                    recipe: acquisition.recipe.clone(),
                    policy_class: acquisition.policy_class,
                    grant_id: execution.resource_completion_grant.clone(),
                    target_versions: resource_targets,
                    current_boundary: 1,
                },
            ),
        ))
        .expect("resource output participant grant");
    assert_eq!(
        granted.status,
        ResourceOperationStatus::Applied,
        "resource output participant grant rejected: {:?}",
        granted.rejection_reason
    );
    let prepared = resource
        .apply_operation(&ResourceOperationRequestV1::Completion(
            ResourceCompletionOperationV1::PrepareExternalParticipant(
                PrepareExternalCompletionParticipantGrantV1 {
                    coordinator_source: coordinator_source.clone(),
                    acquisition: acquisition.id.clone(),
                    expected_grant_revision: ResourceRevision::INITIAL,
                    current_boundary: 1,
                    eligibility_envelope_digest: acquisition.eligibility_envelope.digest.clone(),
                },
            ),
        ))
        .expect("resource output participant prepare");
    assert_eq!(
        prepared.status,
        ResourceOperationStatus::Applied,
        "resource output participant prepare rejected: {:?}",
        prepared.rejection_reason
    );
    let consumed = resource
        .apply_operation(&ResourceOperationRequestV1::Completion(
            ResourceCompletionOperationV1::ConsumeExternalParticipant(
                ConsumeExternalCompletionParticipantGrantV1 {
                    coordinator_source,
                    certificate: execution.completion_certificate.clone(),
                    at: execution.started_at,
                },
            ),
        ))
        .expect("resource output participant consume");
    assert_eq!(
        consumed.status,
        ResourceOperationStatus::Applied,
        "resource output participant consume rejected: {:?}",
        consumed.rejection_reason
    );
    resource.report_dirty_grants.clear();
    resource
}

/// The consumed allocation leg [`resource_state_for_execution`] holds for
/// `input` of an execution started at `started_at`.
fn execution_input_leg(input: &ResourceInputBinding, started_at: SimTime) -> ResourceAllocationLeg {
    ResourceAllocationLeg {
        id: input.allocation_leg.id.clone(),
        revision: input.allocation_leg.revision,
        demand: ResourceDemandId::new("resource:production-output-demand")
            .expect("output demand ID"),
        demand_revision: ResourceRevision::INITIAL,
        reservation: ResourceReservationId::new("resource:production-output-reservation")
            .expect("output reservation ID"),
        account: input.allocation_leg.account.clone(),
        account_revision: input.allocation_leg.account_revision,
        resource_revision: input.allocation_leg.resource_revision.clone(),
        unit_revision: input.allocation_leg.unit_revision.clone(),
        quantity: input.allocation_leg.quantity,
        status: AllocationLegStatus::Consumed,
        priority: 0,
        due_at: started_at,
        tie_break: ResourceTieBreakKey::new("resource:production-output-tie")
            .expect("output tie break"),
        admitted_sequence: 1,
        operation_key: ResourceOperationKey::new("resource:production-output-allocation")
            .expect("output allocation operation"),
        semantic_digest: input.allocation_leg.semantic_digest.clone(),
    }
}

fn enqueue_tracked_production_operation(
    canwu: &mut Canwu,
    holder: &KnowledgeHolderRef,
    request_id: u64,
    operation_id: &str,
    operation: ProductionOperation,
) {
    let expected_runtime_revision = production_state(canwu).revision;
    canwu
        .enqueue_command(
            canwu.time(),
            0,
            CommandRequest::new(
                CommandRequestId::new(request_id),
                canwu.revision(),
                CommandEnvelope::new(
                    Issuer::Actor(PersonId::new(1)),
                    Command::Plugin {
                        plugin: canwu_production::PLUGIN_NAME.to_owned(),
                        command: PRODUCTION_COMMAND.to_owned(),
                        payload: serde_json::to_value(ProductionCommandEnvelope {
                            operation_id: ProductionOperationOutcomeId::new(operation_id)
                                .expect("operation ID"),
                            holder: holder.clone(),
                            expected_runtime_revision,
                            operation,
                            scope: None,
                        })
                        .expect("production command payload"),
                    },
                )
                .at_time(canwu.time()),
            ),
        )
        .expect("tracked production command");
}

fn archive_resource_input(
    resource: &mut ResourceState,
    store: &TestProductionArchiveStore,
    input: &ResourceInputBinding,
) {
    archive_resource_input_with(resource, store, input, Vec::new());
}

/// [`archive_resource_input`] whose first archive commit also holds `extra`.
fn archive_resource_input_with(
    resource: &mut ResourceState,
    store: &TestProductionArchiveStore,
    input: &ResourceInputBinding,
    extra: Vec<canwu_resource::ResourceTerminalArchiveRecordV1>,
) {
    let (consumption, outcome) = archived_resource_input_payloads(input);
    let mut records = vec![
        canwu_resource::ResourceTerminalArchiveRecordV1 {
            key: canwu_resource::ResourceTerminalRecordKeyV1::Consumption(
                input.consumption.id.clone(),
            ),
            operation_key: input.consumption_outcome.operation_key.clone(),
            quantity: input.quantity,
            remainder: 0,
            exact_evidence: vec![input.consumption.consumer_evidence.clone()],
            semantic_digest: input.consumption.semantic_digest.clone(),
            terminal_sequence: 1,
            payload: canwu_resource::ResourceTerminalArchivePayloadV1::Consumption(consumption),
        },
        canwu_resource::ResourceTerminalArchiveRecordV1 {
            key: canwu_resource::ResourceTerminalRecordKeyV1::Outcome(
                input.consumption_outcome.operation_key.clone(),
            ),
            operation_key: input.consumption_outcome.operation_key.clone(),
            quantity: input.quantity,
            remainder: 0,
            exact_evidence: outcome.exact_evidence.clone(),
            semantic_digest: input.consumption_outcome.semantic_digest.clone(),
            terminal_sequence: 2,
            payload: canwu_resource::ResourceTerminalArchivePayloadV1::Outcome(outcome),
        },
    ];
    records.extend(extra);
    let record_count = u64::try_from(records.len()).expect("record count");
    let mut blob = canwu_resource::ResourceArchiveBlobV1 {
        format_version: 1,
        expected_source_root: "c".repeat(64),
        records: records.clone(),
        content_id: String::new(),
    };
    blob.content_id = canwu_resource::canonical_digest("canwu.resource.archive-blob.v1", &blob)
        .expect("resource blob digest");
    let mut membership = canwu_resource::ResourceArchiveMembershipPageV1 {
        id: String::new(),
        memberships: records
            .iter()
            .enumerate()
            .map(
                |(ordinal, record)| canwu_resource::ResourceArchiveMembershipV1 {
                    key: record.key.clone(),
                    blob_id: blob.content_id.clone(),
                    ordinal: u16::try_from(ordinal).expect("ordinal"),
                    terminal_sequence: record.terminal_sequence,
                    semantic_digest: record.semantic_digest.clone(),
                },
            )
            .collect(),
        semantic_digest: String::new(),
    };
    membership.semantic_digest =
        canwu_resource::canonical_digest("canwu.resource.archive-membership-page.v1", &membership)
            .expect("membership digest");
    membership.id = membership.semantic_digest.clone();
    let mut temporal = canwu_resource::ResourceArchiveTemporalPageV1 {
        id: String::new(),
        entries: records
            .iter()
            .map(|record| canwu_resource::ResourceArchiveTemporalEntryV1 {
                terminal_sequence: record.terminal_sequence,
                key: record.key.clone(),
            })
            .collect(),
        semantic_digest: String::new(),
    };
    temporal.semantic_digest =
        canwu_resource::canonical_digest("canwu.resource.archive-temporal-page.v1", &temporal)
            .expect("temporal digest");
    temporal.id = temporal.semantic_digest.clone();
    let lookup =
        canwu_resource::prepare_resource_archive_lookup(&(), None, &membership.memberships)
            .expect("resource archive lookup index");
    let mut directory = canwu_resource::ResourceArchiveIndexDirectoryV1 {
        id: String::new(),
        previous_root: None,
        membership_pages: vec![membership.id.clone()],
        temporal_pages: vec![temporal.id.clone()],
        blob_ids: vec![blob.content_id.clone()],
        archived_record_count: record_count,
        lookup_root: lookup.root.clone(),
        semantic_digest: String::new(),
        horizon: None,
        carried: None,
    };
    directory.semantic_digest =
        canwu_resource::canonical_digest("canwu.resource.archive-directory.v1", &directory)
            .expect("directory digest");
    directory.id.clone_from(&directory.semantic_digest);
    for (namespace, object_id, bytes) in [
        (
            canwu_resource::RESOURCE_ARCHIVE_BLOB_NAMESPACE,
            blob.content_id.as_str(),
            serde_json::to_vec(&blob).expect("blob bytes"),
        ),
        (
            canwu_resource::RESOURCE_ARCHIVE_MEMBERSHIP_PAGE_NAMESPACE,
            membership.id.as_str(),
            serde_json::to_vec(&membership).expect("membership bytes"),
        ),
        (
            canwu_resource::RESOURCE_ARCHIVE_TEMPORAL_PAGE_NAMESPACE,
            temporal.id.as_str(),
            serde_json::to_vec(&temporal).expect("temporal bytes"),
        ),
        (
            canwu_resource::RESOURCE_ARCHIVE_INDEX_DIRECTORY_NAMESPACE,
            directory.id.as_str(),
            serde_json::to_vec(&directory).expect("directory bytes"),
        ),
    ] {
        store
            .store_resource_archive_object(namespace, object_id, &bytes)
            .expect("store resource archive object");
    }
    for (id, page) in &lookup.pages {
        store
            .store_resource_archive_object(
                canwu_resource::RESOURCE_ARCHIVE_LOOKUP_PAGE_NAMESPACE,
                id,
                &serde_json::to_vec(page).expect("lookup page bytes"),
            )
            .expect("store resource archive lookup page");
    }
    resource.archive_head.revision = 1;
    resource.archive_head.directory_root = Some(directory.id);
    resource.archive_head.archived_record_count = record_count;
    resource.archive_head.semantic_digest.clear();
    resource.archive_head.semantic_digest =
        canwu_resource::canonical_digest("canwu.resource.archive-head.v1", &resource.archive_head)
            .expect("resource archive head digest");
}

/// Gives `leg` the canonical digest an archived allocation leg must carry.
fn seal_allocation_leg(leg: &mut ResourceAllocationLeg) {
    leg.semantic_digest.clear();
    leg.semantic_digest =
        canwu_resource::canonical_digest("canwu.resource.allocation-leg.v1", &*leg)
            .expect("allocation leg digest");
}

/// The archive record of the sealed allocation leg `leg`.
fn archived_allocation_leg_record(
    leg: &ResourceAllocationLeg,
    terminal_sequence: u64,
) -> canwu_resource::ResourceTerminalArchiveRecordV1 {
    canwu_resource::ResourceTerminalArchiveRecordV1 {
        key: canwu_resource::ResourceTerminalRecordKeyV1::AllocationLeg(leg.id.clone()),
        operation_key: leg.operation_key.clone(),
        quantity: leg.quantity,
        remainder: 0,
        exact_evidence: Vec::new(),
        semantic_digest: leg.semantic_digest.clone(),
        terminal_sequence,
        payload: canwu_resource::ResourceTerminalArchivePayloadV1::AllocationLeg(leg.clone()),
    }
}

fn canonicalize_archived_resource_input(input: &mut ResourceInputBinding) {
    let (consumption, outcome) = archived_resource_input_payloads(input);
    input.consumption_outcome.id.clone_from(&outcome.id);
    input
        .consumption_outcome
        .operation_key
        .clone_from(&outcome.operation_key);
    input
        .consumption_outcome
        .result_ref
        .clone_from(&outcome.result_ref);
    input
        .consumption
        .semantic_digest
        .clone_from(&consumption.semantic_digest);
    input
        .consumption_outcome
        .semantic_digest
        .clone_from(&outcome.semantic_digest);
}

fn archived_resource_input_payloads(
    input: &ResourceInputBinding,
) -> (ResourceConsumption, ResourceOperationOutcome) {
    let mut consumption = ResourceConsumption {
        id: input.consumption.id.clone(),
        revision: input.consumption.revision,
        account: input.consumption.account.clone(),
        allocation_leg: input.consumption.allocation_leg.clone(),
        demand: ResourceDemandId::new("resource:archived-production-input-demand")
            .expect("archived demand ID"),
        resource_revision: input.allocation_leg.resource_revision.clone(),
        unit_revision: input.allocation_leg.unit_revision.clone(),
        quantity: input.quantity,
        consumer_evidence: input.consumption.consumer_evidence.clone(),
        completion_acquisition: CompletionLeaseAcquisitionId::new(
            "resource:archived-production-input-completion",
        )
        .expect("archived completion acquisition ID"),
        status: ConsumptionStatus::Settled,
        operation_key: input.consumption_outcome.operation_key.clone(),
        fulfillment: canwu_resource::ResourceFulfillmentId::new("resource:fulfillment:2")
            .expect("fulfillment"),
        semantic_digest: String::new(),
        terminal_sequence: 1,
    };
    consumption.semantic_digest =
        canwu_resource::canonical_digest("canwu.resource.consumption.v1", &consumption)
            .expect("archived consumption digest");

    let request = canwu_resource::ResourceOperationRequestV1::Consume(
        canwu_resource::ResourceConsumptionRequestV1 {
            operation_key: input.consumption_outcome.operation_key.clone(),
            consumption_id: input.consumption.id.clone(),
            allocation: input.allocation_leg.clone(),
            expected_account_revision: input.allocation_leg.account_revision,
            consumer_evidence: input.consumption.consumer_evidence.clone(),
            at: SimTime::EPOCH,
            completion_certificate: canwu_resource::CompletionLeaseActivationCertificateV1 {
                acquisition: consumption.completion_acquisition.clone(),
                acquisition_revision: ResourceRevision::INITIAL,
                operation_key: input.consumption_outcome.operation_key.clone(),
                prepared_grants: Vec::new(),
                locked_target_versions: Vec::new(),
                recipe_digest: "0".repeat(64),
                eligibility_time: SimTime::EPOCH,
                eligibility_envelope_digest: "0".repeat(64),
                activation_boundary: 0,
                semantic_digest: "0".repeat(64),
            },
        },
    );
    let request_digest =
        canwu_resource::canonical_digest("canwu.resource.operation-request.v1", &request)
            .expect("archived request digest");
    let outcome_id = ResourceOperationOutcomeId::new(format!(
        "resource:outcome:{}:{}",
        input
            .consumption_outcome
            .operation_key
            .as_str()
            .replace(':', "-"),
        &request_digest[..16]
    ))
    .expect("archived outcome ID");
    let mut outcome = ResourceOperationOutcome {
        id: outcome_id,
        revision: input.consumption_outcome.revision,
        operation_key: input.consumption_outcome.operation_key.clone(),
        request_digest,
        kind: ResourceOperationKind::Consume,
        status: input.consumption_outcome.status,
        quantity: input.quantity,
        remainder: input.consumption_outcome.remainder,
        result_ref: Some(canwu_resource::ResourceRecordRefV1::Consumption(
            consumption.id.clone(),
        )),
        cited_transfers: Vec::new(),
        rejection_code: None,
        rejection_reason: None,
        exact_evidence: vec![consumption.consumer_evidence.clone()],
        semantic_digest: String::new(),
        sequence: 2,
    };
    outcome.semantic_digest =
        canwu_resource::canonical_digest("canwu.resource.operation-outcome.v1", &outcome)
            .expect("archived outcome digest");
    (consumption, outcome)
}

fn store_rehashed_forged_project_archive(
    prepared: &PreparedProductionArchiveBatchV1,
    store: &TestProductionArchiveStore,
    mutate: impl FnOnce(&mut ProductionFacilityProjectArchiveRecordV1),
) -> ProductionArchiveIndexDirectoryV1 {
    let mut blob = prepared.blob.clone();
    let record = blob
        .project_records
        .first_mut()
        .expect("project archive record");
    mutate(record);
    record.canonical_digest.clear();
    record.canonical_digest = canwu_api::canonical_hash(
        "canwu.production.facility-project-archive-record.v1",
        record,
    )
    .expect("forged project record digest");
    let record_key = record.key.clone();
    let record_digest = record.canonical_digest.clone();
    blob.content_id.clear();
    blob.content_id = canwu_api::canonical_hash("canwu.production.archive-blob.v1", &blob)
        .expect("forged project blob digest");

    let mut membership = prepared.membership_page.clone();
    for entry in &mut membership.memberships {
        entry.blob_id.clone_from(&blob.content_id);
        if entry.key == record_key {
            entry.semantic_digest.clone_from(&record_digest);
        }
    }
    membership.id.clear();
    membership.semantic_digest.clear();
    membership.semantic_digest =
        canwu_api::canonical_hash("canwu.production.archive-membership-page.v1", &membership)
            .expect("forged membership digest");
    membership.id = membership.semantic_digest.clone();

    let temporal = prepared.temporal_page.clone();
    let mut directory = prepared.directory.clone();
    directory.id.clear();
    directory.semantic_digest.clear();
    directory.blob_ids = vec![blob.content_id.clone()];
    directory.membership_pages = vec![membership.id.clone()];
    directory.semantic_digest =
        canwu_api::canonical_hash("canwu.production.archive-directory.v1", &directory)
            .expect("forged directory digest");
    directory.id = directory.semantic_digest.clone();
    for (namespace, object_id, bytes) in [
        (
            PRODUCTION_ARCHIVE_BLOB_NAMESPACE,
            blob.content_id.as_str(),
            serde_json::to_vec(&blob).expect("forged blob bytes"),
        ),
        (
            PRODUCTION_ARCHIVE_MEMBERSHIP_PAGE_NAMESPACE,
            membership.id.as_str(),
            serde_json::to_vec(&membership).expect("forged membership bytes"),
        ),
        (
            PRODUCTION_ARCHIVE_TEMPORAL_PAGE_NAMESPACE,
            temporal.id.as_str(),
            serde_json::to_vec(&temporal).expect("forged temporal bytes"),
        ),
        (
            PRODUCTION_ARCHIVE_INDEX_DIRECTORY_NAMESPACE,
            directory.id.as_str(),
            serde_json::to_vec(&directory).expect("forged directory bytes"),
        ),
    ] {
        store
            .store_production_archive_object(namespace, object_id, &bytes)
            .expect("store rehashed forged production archive object");
    }
    directory
}

fn store_rehashed_forged_execution_archive(
    prepared: &PreparedProductionArchiveBatchV1,
    store: &TestProductionArchiveStore,
    mutate: impl FnOnce(&mut ProductionTerminalArchiveRecordV1),
) -> ProductionArchiveIndexDirectoryV1 {
    let mut blob = prepared.blob.clone();
    let record = blob.records.first_mut().expect("execution archive record");
    mutate(record);
    record.canonical_digest.clear();
    record.canonical_digest =
        canwu_api::canonical_hash("canwu.production.terminal-archive-record.v1", record)
            .expect("forged execution record digest");
    let record_key = record.key.clone();
    let record_digest = record.canonical_digest.clone();
    blob.content_id.clear();
    blob.content_id = canwu_api::canonical_hash("canwu.production.archive-blob.v1", &blob)
        .expect("forged execution blob digest");

    let mut membership = prepared.membership_page.clone();
    for entry in &mut membership.memberships {
        entry.blob_id.clone_from(&blob.content_id);
        if entry.key == record_key {
            entry.semantic_digest.clone_from(&record_digest);
        }
    }
    membership.id.clear();
    membership.semantic_digest.clear();
    membership.semantic_digest =
        canwu_api::canonical_hash("canwu.production.archive-membership-page.v1", &membership)
            .expect("forged execution membership digest");
    membership.id = membership.semantic_digest.clone();

    let temporal = prepared.temporal_page.clone();
    let mut directory = prepared.directory.clone();
    directory.id.clear();
    directory.semantic_digest.clear();
    directory.blob_ids = vec![blob.content_id.clone()];
    directory.membership_pages = vec![membership.id.clone()];
    directory.semantic_digest =
        canwu_api::canonical_hash("canwu.production.archive-directory.v1", &directory)
            .expect("forged execution directory digest");
    directory.id = directory.semantic_digest.clone();
    for (namespace, object_id, bytes) in [
        (
            PRODUCTION_ARCHIVE_BLOB_NAMESPACE,
            blob.content_id.as_str(),
            serde_json::to_vec(&blob).expect("forged execution blob bytes"),
        ),
        (
            PRODUCTION_ARCHIVE_MEMBERSHIP_PAGE_NAMESPACE,
            membership.id.as_str(),
            serde_json::to_vec(&membership).expect("forged execution membership bytes"),
        ),
        (
            PRODUCTION_ARCHIVE_TEMPORAL_PAGE_NAMESPACE,
            temporal.id.as_str(),
            serde_json::to_vec(&temporal).expect("forged execution temporal bytes"),
        ),
        (
            PRODUCTION_ARCHIVE_INDEX_DIRECTORY_NAMESPACE,
            directory.id.as_str(),
            serde_json::to_vec(&directory).expect("forged execution directory bytes"),
        ),
    ] {
        store
            .store_production_archive_object(namespace, object_id, &bytes)
            .expect("store rehashed forged execution archive object");
    }
    directory
}

fn settled_state_for_archive() -> (ProductionState, ProductionExecutionId) {
    let (mut state, holder, site_id, facility_id) = base_state();
    let process_id = ProcessRevisionId::new("production:household-process:v1").expect("ID");
    let order = work_order("production:order:archive", &holder, &process_id, &site_id);
    let order_id = order.id.clone();
    state
        .apply_operation(
            &command(
                &state,
                &holder,
                "production:create:archive",
                ProductionOperation::CreateWorkOrder { work_order: order },
            ),
            SimTime::EPOCH,
        )
        .expect("archive work order");
    state
        .apply_operation(
            &command(
                &state,
                &holder,
                "production:authorize:archive",
                ProductionOperation::AuthorizeWorkOrder {
                    work_order: order_id,
                },
            ),
            SimTime::EPOCH,
        )
        .expect("authorize archive work");
    let execution = start_execution(
        &mut state,
        &holder,
        &facility_id,
        &WorkOrderId::new("production:order:archive").expect("ID"),
        "archive",
        PRODUCTION_RUNTIME_ID,
        vec![
            evidence(
                ProductionRequirementKind::LaborCapability,
                "customary-hand-milling",
                1,
            ),
            evidence(
                ProductionRequirementKind::Authorization,
                "household-authority",
                1,
            ),
        ],
        CapacityAllocationState::Reserved,
    )
    .expect("archive execution");
    state
        .apply_operation(
            &command(
                &state,
                &holder,
                "production:advance:archive",
                ProductionOperation::AdvanceExecution {
                    execution: execution.clone(),
                    completed_units: 10,
                },
            ),
            SimTime::from_minutes(10),
        )
        .expect("archive work advance");
    state
        .apply_operation(
            &command(
                &state,
                &holder,
                "production:complete:archive",
                ProductionOperation::CompleteExecution {
                    execution: execution.clone(),
                    realized_output_per_mille: None,
                    realization_evidence: None,
                },
            ),
            SimTime::from_minutes(20),
        )
        .expect("archive work completion");
    let output = state.executions[&execution].output_requests[0].clone();
    let source = version::<ProductionRuntimeRecord>(PRODUCTION_RUNTIME_ID);
    let certificate = state.executions[&execution].completion_certificate.clone();
    let resource_request = ResourceOperationRequestV1::Credit(output.resource_credit_request(
        source.clone(),
        certificate.clone(),
        SimTime::from_minutes(20),
    ));
    let request_digest =
        canwu_resource::canonical_digest("canwu.resource.operation-request.v1", &resource_request)
            .expect("archive output request digest");
    let mut outcome = ResourceOperationOutcome {
        id: ResourceOperationOutcomeId::new(format!(
            "resource:outcome:{}:{}",
            output.operation_key.as_str().replace(':', "-"),
            &request_digest[..16]
        ))
        .expect("resource outcome ID"),
        revision: resource_revision(),
        operation_key: output.operation_key.clone(),
        request_digest,
        kind: ResourceOperationKind::Credit,
        status: ResourceOperationStatus::Applied,
        quantity: output.quantity,
        remainder: 0,
        result_ref: None,
        cited_transfers: Vec::new(),
        rejection_code: None,
        rejection_reason: None,
        exact_evidence: vec![source.clone()],
        semantic_digest: String::new(),
        sequence: 1,
    };
    outcome.semantic_digest =
        canwu_resource::canonical_digest("canwu.resource.operation-outcome.v1", &outcome)
            .expect("archive output outcome digest");
    state
        .executions
        .get_mut(&execution)
        .expect("archive execution")
        .output_source = Some(source.clone());
    state
        .acknowledge_output(
            &ProductionOutputAcknowledgement {
                execution: execution.clone(),
                production_source: source.clone(),
                outcomes: vec![outcome],
                settled_at: SimTime::from_minutes(20),
            },
            SimTime::from_minutes(30),
        )
        .expect("archive output settlement");
    let participant = state.completion_participant_grants[&certificate.acquisition]
        [canwu_resource::PLUGIN_NAME]
        .clone();
    let mut consumed_grant = participant.grant;
    consumed_grant.state = CompletionGrantStateV1::Consumed;
    consumed_grant.revision = consumed_grant.revision.next().expect("consumed revision");
    let consumed_acquisition_revision =
        state.completion_acquisitions[&certificate.acquisition].revision;
    state
        .apply_completion_ingress(
            &ProductionCompletionIngressV1::AcknowledgeParticipantConsumed {
                acquisition: certificate.acquisition.clone(),
                expected_acquisition_revision: consumed_acquisition_revision,
                participant: canwu_resource::PLUGIN_NAME.to_owned(),
                provider_source: DomainRecordVersionRef {
                    record: canwu_resource::resource_runtime_reference().into_untyped(),
                    version: 1,
                    established_by: DomainRecordVersionSource::InitialScenario,
                },
                grant: consumed_grant.clone(),
            },
        )
        .expect("archive resource participant consumption");
    let mut completed_grant = consumed_grant;
    completed_grant.state = CompletionGrantStateV1::Completed;
    completed_grant.revision = completed_grant.revision.next().expect("completed revision");
    state
        .finalize_execution_resource_completion(
            &certificate.acquisition,
            &DomainRecordVersionRef {
                record: canwu_resource::resource_runtime_reference().into_untyped(),
                version: 1,
                established_by: DomainRecordVersionSource::InitialScenario,
            },
            &completed_grant,
        )
        .expect("archive resource participant completion");
    let wip_id =
        WorkInProgressId::new(format!("canwu.production:wip:{execution}")).expect("WIP ID");
    let wip = state
        .work_in_progress
        .get_mut(&wip_id)
        .expect("archive WIP");
    wip.recoverable_input_quantity = 7;
    wip.non_recoverable_waste_quantity = 3;
    state
        .facilities
        .get_mut(&facility_id)
        .expect("archive facility")
        .condition_per_mille = 725;
    state
        .rebuild_runtime_indexes()
        .expect("archive indexes rebuild");
    state.validate().expect("archive fixture validates");
    (state, execution)
}

#[test]
fn household_process_runs_while_machine_process_reports_exact_missing_constraints() {
    let (state, _, _, _) = base_state();
    let household =
        &state.processes[&ProcessRevisionId::new("production:household-process:v1").expect("ID")];
    let industrial =
        &state.processes[&ProcessRevisionId::new("production:industrial-process:v1").expect("ID")];
    let household_evidence = vec![
        evidence(
            ProductionRequirementKind::LaborCapability,
            "customary-hand-milling",
            1,
        ),
        evidence(
            ProductionRequirementKind::Authorization,
            "household-authority",
            1,
        ),
    ];
    assert!(
        state
            .blockers_for(household, &household_evidence)
            .is_empty()
    );

    let industrial_evidence = vec![
        evidence(ProductionRequirementKind::ToolsMachines, "steam-mill", 1),
        evidence(
            ProductionRequirementKind::TechnologyImplementation,
            "steam-mill-installed",
            1,
        ),
    ];
    let blockers = state.blockers_for(industrial, &industrial_evidence);
    let missing = blockers
        .iter()
        .map(|blocker| blocker.kind)
        .collect::<BTreeSet<_>>();
    assert_eq!(
        missing,
        BTreeSet::from([
            ProductionRequirementKind::Energy,
            ProductionRequirementKind::Maintenance,
            ProductionRequirementKind::Access,
            ProductionRequirementKind::FinanceOrganization,
        ])
    );
}

#[test]
#[allow(clippy::too_many_lines)]
fn capacity_cannot_overlap_and_a_consumed_slot_releases_only_after_output_ack() {
    let (mut state, holder, site_id, facility_id) = base_state();
    let process_id = ProcessRevisionId::new("production:household-process:v1").expect("ID");
    for suffix in ["one", "two"] {
        let order = work_order(
            &format!("production:order:{suffix}"),
            &holder,
            &process_id,
            &site_id,
        );
        let order_id = order.id.clone();
        state
            .apply_operation(
                &command(
                    &state,
                    &holder,
                    &format!("production:create:{suffix}"),
                    ProductionOperation::CreateWorkOrder { work_order: order },
                ),
                SimTime::EPOCH,
            )
            .expect("work order should be created");
        state
            .apply_operation(
                &command(
                    &state,
                    &holder,
                    &format!("production:authorize:{suffix}"),
                    ProductionOperation::AuthorizeWorkOrder {
                        work_order: order_id,
                    },
                ),
                SimTime::EPOCH,
            )
            .expect("work order should be authorized");
    }
    let evidence = vec![
        evidence(
            ProductionRequirementKind::LaborCapability,
            "customary-hand-milling",
            1,
        ),
        evidence(
            ProductionRequirementKind::Authorization,
            "household-authority",
            1,
        ),
    ];
    let caller_consumed = start_execution(
        &mut state.clone(),
        &holder,
        &facility_id,
        &WorkOrderId::new("production:order:one").expect("ID"),
        "caller-consumed",
        "canwu.production:runtime:caller-consumed",
        evidence.clone(),
        CapacityAllocationState::Consumed,
    )
    .expect_err("callers may not skip the authoritative reservation transition");
    assert!(
        caller_consumed
            .message
            .contains("capacity allocation do not bind exactly")
    );

    let first = start_execution(
        &mut state,
        &holder,
        &facility_id,
        &WorkOrderId::new("production:order:one").expect("ID"),
        "one",
        "canwu.production:runtime:one",
        evidence.clone(),
        CapacityAllocationState::Reserved,
    )
    .expect("first slot should start");
    let started_allocation = state.executions[&first].allocations[0].clone();
    assert_eq!(
        state.capacity_allocations[&started_allocation].state,
        CapacityAllocationState::Consumed,
        "Phase 7 must consume the caller's reserved allocation when work starts"
    );
    let mut overlapping = state.clone();
    let error = start_execution(
        &mut overlapping,
        &holder,
        &facility_id,
        &WorkOrderId::new("production:order:two").expect("ID"),
        "two",
        "canwu.production:runtime:two",
        evidence,
        CapacityAllocationState::Reserved,
    )
    .expect_err("overlapping slot should be rejected");
    assert!(error.message.contains("overlap"));

    state
        .apply_operation(
            &command(
                &state,
                &holder,
                "production:advance:one",
                ProductionOperation::AdvanceExecution {
                    execution: first.clone(),
                    completed_units: 10,
                },
            ),
            SimTime::from_minutes(10),
        )
        .expect("work should advance");
    state
        .apply_operation(
            &command(
                &state,
                &holder,
                "production:complete:one",
                ProductionOperation::CompleteExecution {
                    execution: first.clone(),
                    realized_output_per_mille: None,
                    realization_evidence: None,
                },
            ),
            SimTime::from_minutes(20),
        )
        .expect("work should complete before resource settlement");
    let allocation_id = state.executions[&first].allocations[0].clone();
    assert_eq!(
        state.capacity_allocations[&allocation_id].state,
        CapacityAllocationState::Consumed,
        "capacity remains consumed while output settlement is pending"
    );
    let output_request = state.executions[&first].output_requests[0].clone();
    let production_source = version::<ProductionRuntimeRecord>(PRODUCTION_RUNTIME_ID);
    let resource_request =
        ResourceOperationRequestV1::Credit(output_request.resource_credit_request(
            production_source.clone(),
            state.executions[&first].completion_certificate.clone(),
            SimTime::from_minutes(30),
        ));
    let request_digest =
        canwu_resource::canonical_digest("canwu.resource.operation-request.v1", &resource_request)
            .expect("resource output request digest");
    let mut outcome = ResourceOperationOutcome {
        id: ResourceOperationOutcomeId::new(format!(
            "resource:outcome:{}:{}",
            resource_request.operation_key().as_str().replace(':', "-"),
            &request_digest[..16]
        ))
        .expect("resource outcome ID"),
        revision: resource_revision(),
        operation_key: resource_request.operation_key(),
        request_digest,
        kind: ResourceOperationKind::Credit,
        status: ResourceOperationStatus::Applied,
        quantity: output_request.quantity,
        remainder: 0,
        result_ref: None,
        cited_transfers: Vec::new(),
        rejection_code: None,
        rejection_reason: None,
        exact_evidence: vec![production_source.clone()],
        semantic_digest: String::new(),
        sequence: 1,
    };
    outcome.semantic_digest =
        canwu_resource::canonical_digest("canwu.resource.operation-outcome.v1", &outcome)
            .expect("resource output outcome digest");
    state
        .executions
        .get_mut(&first)
        .expect("completed execution")
        .output_source = Some(production_source.clone());
    // The credits' requests commit to the instant they settled. An
    // acknowledgement naming another instant does not settle the execution:
    // it is refused and changes nothing.
    let pending = state.clone();
    let error = state
        .acknowledge_output(
            &ProductionOutputAcknowledgement {
                execution: first.clone(),
                production_source: production_source.clone(),
                outcomes: vec![outcome.clone()],
                settled_at: SimTime::from_minutes(20),
            },
            SimTime::from_minutes(30),
        )
        .expect_err("an acknowledgement naming another settlement instant is refused");
    assert_eq!(error.code, canwu_api::ErrorCode::InvalidDomainRecord);
    assert_eq!(state, pending);
    state
        .acknowledge_output(
            &ProductionOutputAcknowledgement {
                execution: first.clone(),
                production_source,
                outcomes: vec![outcome],
                settled_at: SimTime::from_minutes(30),
            },
            SimTime::from_minutes(30),
        )
        .expect("exact resource outcome should settle production");
    assert_eq!(
        state.executions[&first].output_settled_at,
        Some(SimTime::from_minutes(30))
    );
    assert_eq!(
        state.executions[&first].lifecycle,
        WorkOrderLifecycle::Settled
    );
    assert_eq!(
        state.capacity_allocations[&allocation_id].state,
        CapacityAllocationState::Released
    );
}

#[test]
fn multiple_outputs_settle_atomically_and_replay_exactly() {
    let (mut production, holder, _site, facility) = base_state();
    let process_id = ProcessRevisionId::new("production:household-process:v1").expect("process ID");
    let unit = production.processes[&process_id].outputs[0].unit.clone();
    production
        .processes
        .get_mut(&process_id)
        .expect("process")
        .outputs
        .push(ProductionOutputSpec {
            resource: ResourceDefinitionRevisionId::new("resource:bran:v1")
                .expect("byproduct resource"),
            unit,
            quantity: 2,
            quality_class: "feed-grade".to_owned(),
        });
    let order = work_order(
        "production:order:multiple-outputs",
        &holder,
        &process_id,
        &production.facilities[&facility].site,
    );
    let order_id = order.id.clone();
    production
        .apply_operation(
            &command(
                &production,
                &holder,
                "production:multiple-outputs:create",
                ProductionOperation::CreateWorkOrder { work_order: order },
            ),
            SimTime::EPOCH,
        )
        .expect("create multi-output order");
    production
        .apply_operation(
            &command(
                &production,
                &holder,
                "production:multiple-outputs:authorize",
                ProductionOperation::AuthorizeWorkOrder {
                    work_order: order_id.clone(),
                },
            ),
            SimTime::EPOCH,
        )
        .expect("authorize multi-output order");
    let execution = start_execution(
        &mut production,
        &holder,
        &facility,
        &order_id,
        "multiple-outputs",
        PRODUCTION_RUNTIME_ID,
        vec![
            evidence(
                ProductionRequirementKind::LaborCapability,
                "customary-hand-milling",
                1,
            ),
            evidence(
                ProductionRequirementKind::Authorization,
                "household-authority",
                1,
            ),
        ],
        CapacityAllocationState::Reserved,
    )
    .expect("start multi-output execution");
    production
        .apply_operation(
            &command(
                &production,
                &holder,
                "production:multiple-outputs:advance",
                ProductionOperation::AdvanceExecution {
                    execution: execution.clone(),
                    completed_units: 10,
                },
            ),
            SimTime::EPOCH,
        )
        .expect("advance multi-output execution");
    production
        .apply_operation(
            &command(
                &production,
                &holder,
                "production:multiple-outputs:complete",
                ProductionOperation::CompleteExecution {
                    execution: execution.clone(),
                    realized_output_per_mille: None,
                    realization_evidence: None,
                },
            ),
            SimTime::EPOCH,
        )
        .expect("complete multi-output work");
    let pending = production.executions[&execution].clone();
    assert_eq!(pending.output_requests.len(), 2);
    let mut resource = resource_state_for_execution(&production, &pending);
    let production_source = version::<ProductionRuntimeRecord>(PRODUCTION_RUNTIME_ID);
    let requests = pending
        .output_requests
        .iter()
        .map(|output| {
            output.resource_credit_request(
                production_source.clone(),
                pending.completion_certificate.clone(),
                SimTime::EPOCH,
            )
        })
        .collect::<Vec<_>>();
    let mut invalid_requests = requests.clone();
    invalid_requests[1].expected_account_revision = ResourceRevision::new(2).expect("revision");
    let before_failed_batch = resource.clone();
    assert!(
        resource
            .apply_production_output_batch(&invalid_requests)
            .is_err()
    );
    assert_eq!(
        resource, before_failed_batch,
        "a failed later output leg must roll back earlier credits and outcomes"
    );

    production.observation_dirty_index.clear();
    production.observation_due_index.clear();
    let mut scenario = scenario_with_production(production);
    scenario
        .domain_records
        .extend(resource.into_records().expect("resource output root"));
    let production_plugin = ProductionPlugin;
    let resource_plugin = ResourcePlugin::default();
    let mut canwu = Canwu::new_with_plugins(216, scenario, &[&production_plugin, &resource_plugin])
        .expect("multi-output runtime");
    canwu
        .enqueue_plugin_ingress(PluginIngressRequest::new(
            PLUGIN_NAME,
            PRODUCTION_OBSERVATION_WAKE_INGRESS,
            SimTime::EPOCH,
            serde_json::json!({ "reason": "resume-pending-output" }),
        ))
        .expect("resume pending output settlement");
    for boundary in 0..10 {
        settle_at_epoch(&mut canwu, &format!("multi-output boundary {boundary}"));
        if production_state(&canwu)
            .executions
            .get(&execution)
            .is_some_and(|execution| execution.lifecycle == WorkOrderLifecycle::Settled)
            && canwu_resource::resource_state(&canwu)
                .expect("resource state query")
                .expect("resource state")
                .1
                .external_completion_participants
                .participant(&pending.completion_certificate.acquisition)
                .is_some_and(|participant| {
                    participant.grant.state == CompletionGrantStateV1::Completed
                })
        {
            break;
        }
    }
    let settled = production_state(&canwu);
    assert_eq!(settled.executions[&execution].output_outcomes.len(), 2);
    assert_eq!(
        settled.executions[&execution].lifecycle,
        WorkOrderLifecycle::Settled
    );
    let (_, resources) = canwu_resource::resource_state(&canwu)
        .expect("resource state query")
        .expect("resource state");
    for output in &pending.output_requests {
        assert_eq!(resources.accounts[&output.account].balance, output.quantity);
        assert!(resources.outcomes.contains_key(&output.operation_key));
    }
    let replayed = Canwu::replay_from_journal(
        &[&production_plugin, &resource_plugin],
        &canwu.replay_journal(),
    )
    .expect("multi-output replay");
    assert_eq!(production_state(&replayed), settled);
    assert_eq!(
        canwu_resource::resource_state(&replayed)
            .expect("replayed resource state query")
            .expect("replayed resource state")
            .1,
        resources
    );
}

#[test]
fn admitted_facility_project_pins_its_process_revision_past_effective_until() {
    let (mut state, holder, site, facility) = base_state();
    let process_id = ProcessRevisionId::new("production:household-process:v1").expect("process ID");
    state
        .facilities
        .get_mut(&facility)
        .expect("facility")
        .lifecycle = FacilityLifecycle::Planned;
    state
        .processes
        .get_mut(&process_id)
        .expect("process")
        .effective_until = Some(SimTime::from_minutes(1));
    let project = facility_project(
        &mut state,
        &holder,
        &site,
        &facility,
        &process_id,
        "pinned-expiry",
        FacilityProjectKind::Construction,
        SimTime::EPOCH,
    );
    let project_id = project.id.clone();
    state
        .apply_operation(
            &command(
                &state,
                &holder,
                "production:pinned-expiry:create",
                ProductionOperation::CreateFacilityProject { project },
            ),
            SimTime::EPOCH,
        )
        .expect("admit project while its exact process revision is effective");
    state
        .apply_operation(
            &command(
                &state,
                &holder,
                "production:pinned-expiry:authorize",
                ProductionOperation::AuthorizeFacilityProject {
                    project: project_id.clone(),
                },
            ),
            SimTime::EPOCH,
        )
        .expect("authorize admitted project");
    state
        .apply_operation(
            &command(
                &state,
                &holder,
                "production:pinned-expiry:activate",
                ProductionOperation::AdvanceFacilityProject {
                    project: project_id.clone(),
                    completed_units: 1,
                },
            ),
            SimTime::EPOCH,
        )
        .expect("activate admitted project while its certificate is eligible");
    state
        .apply_operation(
            &command(
                &state,
                &holder,
                "production:pinned-expiry:advance",
                ProductionOperation::AdvanceFacilityProject {
                    project: project_id.clone(),
                    completed_units: 9,
                },
            ),
            SimTime::from_minutes(2),
        )
        .expect("admitted project remains progressable after process expiry");
    assert_eq!(
        state.facility_projects[&project_id].lifecycle,
        FacilityProjectLifecycle::Commissioning
    );
    state
        .apply_operation(
            &command(
                &state,
                &holder,
                "production:pinned-expiry:commission",
                ProductionOperation::AcceptFacilityCommissioning {
                    project: project_id.clone(),
                },
            ),
            SimTime::from_minutes(2),
        )
        .expect("commissioning remains progressable after process expiry");
    assert_eq!(
        state.facility_projects[&project_id].lifecycle,
        FacilityProjectLifecycle::CompletionPending
    );
    assert!(
        !state
            .project_operation_outcome_reservations
            .contains_key(&project_id)
    );
    state.validate().expect("pinned project closure validates");
}

#[test]
fn construction_project_derives_the_commissioned_asset_at_its_certified_time() {
    let (mut state, holder, site_id, facility_id) = base_state();
    let facility = state.facilities.get_mut(&facility_id).expect("facility");
    facility.lifecycle = FacilityLifecycle::Planned;
    facility.condition_per_mille = 400;
    let process_id = ProcessRevisionId::new("production:household-process:v1").expect("ID");
    let project = facility_project(
        &mut state,
        &holder,
        &site_id,
        &facility_id,
        &process_id,
        "construction",
        FacilityProjectKind::Construction,
        SimTime::from_minutes(40),
    );
    let project_id = project.id.clone();
    let completion_grant = project.production_completion_grant.clone();

    let mut forged_project = project.clone();
    let mut caller_result = state.facilities[&facility_id].clone();
    caller_result.generation = 2;
    caller_result.lifecycle = FacilityLifecycle::Operational;
    caller_result.condition_per_mille = 999;
    forged_project.resulting_asset = Some(caller_result);
    let mut forged_state = state.clone();
    assert!(
        forged_state
            .apply_operation(
                &command(
                    &forged_state,
                    &holder,
                    "production:construction:forged-result",
                    ProductionOperation::CreateFacilityProject {
                        project: forged_project,
                    },
                ),
                SimTime::from_minutes(40),
            )
            .is_err(),
        "construction must reject a caller-authored commissioned asset or condition"
    );

    state
        .apply_operation(
            &command(
                &state,
                &holder,
                "production:construction:create",
                ProductionOperation::CreateFacilityProject { project },
            ),
            SimTime::from_minutes(40),
        )
        .expect("construction project creation");
    state
        .apply_operation(
            &command(
                &state,
                &holder,
                "production:construction:authorize",
                ProductionOperation::AuthorizeFacilityProject {
                    project: project_id.clone(),
                },
            ),
            SimTime::from_minutes(40),
        )
        .expect("construction project authorization");

    let mut late_state = state.clone();
    assert!(
        late_state
            .apply_operation(
                &command(
                    &late_state,
                    &holder,
                    "production:construction:late-advance",
                    ProductionOperation::AdvanceFacilityProject {
                        project: project_id.clone(),
                        completed_units: 10,
                    },
                ),
                SimTime::from_minutes(41),
            )
            .is_err(),
        "project reserve consumption must occur at the certified eligibility time"
    );

    state
        .apply_operation(
            &command(
                &state,
                &holder,
                "production:construction:advance",
                ProductionOperation::AdvanceFacilityProject {
                    project: project_id.clone(),
                    completed_units: 10,
                },
            ),
            SimTime::from_minutes(40),
        )
        .expect("construction should consume its reserve and finish work");
    assert_eq!(
        state.production_completion_grants[&completion_grant].state,
        CompletionGrantStateV1::Consumed
    );
    state
        .apply_operation(
            &command(
                &state,
                &holder,
                "production:construction:commission",
                ProductionOperation::AcceptFacilityCommissioning {
                    project: project_id.clone(),
                },
            ),
            SimTime::from_minutes(41),
        )
        .expect("construction commissioning");
    state
        .validate()
        .expect("pending construction must remain valid through the plugin candidate check");
    let pending = &state.facility_projects[&project_id];
    assert_eq!(
        pending.lifecycle,
        FacilityProjectLifecycle::CompletionPending
    );
    assert_eq!(state.facilities[&facility_id].generation, 1);
    assert_eq!(
        state.facilities[&facility_id].lifecycle,
        FacilityLifecycle::Planned
    );
    assert_eq!(state.facilities[&facility_id].condition_per_mille, 400);
    assert_eq!(
        state.production_completion_grants[&completion_grant].state,
        CompletionGrantStateV1::Consumed
    );
    assert!(!state.project_archive_due_index.contains(&project_id));
}

#[test]
fn canonical_commissioning_closes_resource_and_local_grants_before_project_archive() {
    let (mut state, holder, site_id, facility_id) = base_state();
    let facility = state.facilities.get_mut(&facility_id).expect("facility");
    facility.lifecycle = FacilityLifecycle::Planned;
    facility.condition_per_mille = 400;
    let process_id = ProcessRevisionId::new("production:household-process:v1").expect("process");
    let project = facility_project(
        &mut state,
        &holder,
        &site_id,
        &facility_id,
        &process_id,
        "canonical-commissioning",
        FacilityProjectKind::Construction,
        SimTime::EPOCH,
    );
    let project_id = project.id.clone();
    let acquisition = project.completion_certificate.acquisition.clone();
    let local_grant = project.production_completion_grant.clone();
    let resource_grant = project.resource_completion_grant.clone();
    state
        .apply_operation(
            &command(
                &state,
                &holder,
                "production:canonical-project:create",
                ProductionOperation::CreateFacilityProject {
                    project: project.clone(),
                },
            ),
            SimTime::EPOCH,
        )
        .expect("create canonical project fixture");
    state
        .apply_operation(
            &command(
                &state,
                &holder,
                "production:canonical-project:authorize",
                ProductionOperation::AuthorizeFacilityProject {
                    project: project_id.clone(),
                },
            ),
            SimTime::EPOCH,
        )
        .expect("authorize canonical project fixture");
    state
        .apply_operation(
            &command(
                &state,
                &holder,
                "production:canonical-project:advance",
                ProductionOperation::AdvanceFacilityProject {
                    project: project_id.clone(),
                    completed_units: 10,
                },
            ),
            SimTime::EPOCH,
        )
        .expect("advance canonical project fixture");
    let resource = resource_state_for_project(&state, &state.facility_projects[&project_id]);
    let mut scenario = scenario_with_production(state);
    scenario
        .domain_records
        .extend(resource.into_records().expect("resource project root"));
    let production_plugin = ProductionPlugin;
    let resource_plugin = ResourcePlugin::default();
    let mut canwu = Canwu::new_with_plugins(212, scenario, &[&production_plugin, &resource_plugin])
        .expect("canonical project runtime");
    enqueue_tracked_production_operation(
        &mut canwu,
        &holder,
        1,
        "production:canonical-project:commission",
        ProductionOperation::AcceptFacilityCommissioning {
            project: project_id.clone(),
        },
    );
    for boundary in 0..8 {
        settle_at_epoch(
            &mut canwu,
            &format!("canonical project boundary {boundary}"),
        );
        if production_state(&canwu)
            .facility_projects
            .get(&project_id)
            .is_some_and(|project| project.lifecycle == FacilityProjectLifecycle::Completed)
        {
            break;
        }
    }

    let completed = production_state(&canwu);
    let completed_project = &completed.facility_projects[&project_id];
    assert_eq!(
        completed_project.lifecycle,
        FacilityProjectLifecycle::Completed
    );
    assert_eq!(completed.facilities[&facility_id].generation, 2);
    assert_eq!(
        completed.production_completion_grants[&local_grant].state,
        CompletionGrantStateV1::Completed
    );
    assert_eq!(
        completed.completion_participant_grants[&acquisition][canwu_resource::PLUGIN_NAME]
            .grant
            .state,
        CompletionGrantStateV1::Completed
    );
    assert_eq!(
        completed.completion_acquisitions[&acquisition].state,
        canwu_resource::CompletionLeaseAcquisitionStateV1::Released
    );
    assert!(completed.project_archive_due_index.contains(&project_id));
    // A released lease that binds no hot work leaves as a residue only once
    // every participant grant the root recorded for it ended: with the
    // project gone, the lease is a candidate while the resource grant is
    // completed, and not while that grant is still held.
    let lease_key = ProductionTerminalArchiveKeyV1::CompletionLease(acquisition.clone());
    let mut unbound = completed.clone();
    unbound.facility_projects.remove(&project_id);
    assert!(unbound.residue_archive_candidates().contains(&lease_key));
    unbound
        .completion_participant_grants
        .get_mut(&acquisition)
        .and_then(|participants| participants.get_mut(canwu_resource::PLUGIN_NAME))
        .expect("resource participant grant")
        .grant
        .state = CompletionGrantStateV1::Held;
    assert!(!unbound.residue_archive_candidates().contains(&lease_key));
    let (_, authoritative_resource) = canwu_resource::resource_state(&canwu)
        .expect("resource query")
        .expect("resource state");
    assert_eq!(
        authoritative_resource
            .external_completion_participants
            .participant(&acquisition)
            .expect("completed resource participant")
            .grant
            .state,
        CompletionGrantStateV1::Completed
    );
    assert!(
        !authoritative_resource
            .external_completion_participants
            .target_locks
            .values()
            .any(|grant| grant == &resource_grant)
    );
    let commission_outcome = completed
        .operation_outcomes
        .values()
        .find(|outcome| outcome.project.as_ref() == Some(&project_id))
        .expect("canonical project outcome");
    assert_eq!(
        commission_outcome.disposition,
        ProductionOperationDisposition::Applied
    );
    let commission_outcome_id = commission_outcome.id.clone();
    let authentic_project_archive = completed
        .prepare_production_archive(1, &())
        .expect("authentic project archive fixture");
    let forged_result_store = TestProductionArchiveStore::default();
    let forged_result_directory = store_rehashed_forged_project_archive(
        &authentic_project_archive,
        &forged_result_store,
        |record| record.resulting_asset.condition_per_mille = 999,
    );
    assert!(
        authenticate_production_archive_directory(&forged_result_store, &forged_result_directory,)
            .is_err(),
        "rehashing every container must not authenticate a forged project result"
    );
    let forged_grant_store = TestProductionArchiveStore::default();
    let forged_grant_directory = store_rehashed_forged_project_archive(
        &authentic_project_archive,
        &forged_grant_store,
        |record| {
            record.production_completion_grant.state = CompletionGrantStateV1::Consumed;
        },
    );
    assert!(
        authenticate_production_archive_directory(&forged_grant_store, &forged_grant_directory)
            .is_err(),
        "rehashing every container must not authenticate incomplete completion closure"
    );
    // The archive runtime below is seeded with this state, so it cites only
    // the versions that runtime holds.
    let mut under_cap_pressure = cite_seeded_versions(&completed);
    let maximum_outcomes = ProductionLimitsV1::canonical().max_operation_outcomes;
    for index in 0..maximum_outcomes.saturating_sub(under_cap_pressure.operation_outcomes.len()) {
        let id = ProductionOperationOutcomeId::new(format!(
            "production:unrelated-cap-outcome:{index:05}"
        ))
        .expect("cap outcome ID");
        under_cap_pressure
            .operation_outcomes
            .insert(id.clone(), unrelated_outcome(id, &holder));
    }
    under_cap_pressure
        .validate()
        .expect("the exact operation-outcome cap remains valid");
    let prepared = under_cap_pressure
        .prepare_production_archive(1, &())
        .expect("project archive remains progressable under outcome cap pressure");
    assert_eq!(prepared.selected_projects, vec![project_id.clone()]);
    assert_eq!(prepared.blob.project_records[0].operation_outcomes.len(), 1);
    assert_eq!(
        prepared.blob.project_records[0].operation_outcomes[0].id,
        commission_outcome_id
    );
    let store = TestProductionArchiveStore::default();
    let archive_plugin = ProductionPlugin;
    let mut archive_runtime = Canwu::new_with_plugins(
        213,
        scenario_with_production(under_cap_pressure),
        &[&archive_plugin],
    )
    .expect("project archive runtime");
    enqueue_production_archive(&mut archive_runtime, &prepared, &store)
        .expect("verified canonical project archive");
    archive_runtime
        .step_canonical()
        .expect("project archive commit")
        .expect("project archive boundary");
    let archived = production_state(&archive_runtime);
    assert!(!archived.facility_projects.contains_key(&project_id));
    assert!(
        !archived
            .operation_outcomes
            .contains_key(&commission_outcome_id)
    );
    validate_production_archive(&store, &archived).expect("project archive provider authenticates");
}

/// Downstream gap G-120: the host revised the resource root's run budget
/// before the project's resource participant grant, so that grant names the
/// resource budget's second revision while production's own grant names its
/// first. The project still completes, and its archive record authenticates:
/// the archive no longer requires the two revisions to be equal.
#[test]
fn gap_g120_project_completed_after_a_resource_budget_revision_archives() {
    let (mut state, holder, site_id, facility_id) = base_state();
    let facility = state.facilities.get_mut(&facility_id).expect("facility");
    facility.lifecycle = FacilityLifecycle::Planned;
    facility.condition_per_mille = 400;
    let process_id = ProcessRevisionId::new("production:household-process:v1").expect("process");
    let project = facility_project_under(
        &mut state,
        &holder,
        &site_id,
        &facility_id,
        &process_id,
        "revised-budget",
        FacilityProjectKind::Construction,
        SimTime::EPOCH,
        ResourceRevision::new(2).expect("second budget revision"),
    );
    let project_id = project.id.clone();
    let acquisition = project.completion_certificate.acquisition.clone();
    let local_grant = project.production_completion_grant.clone();
    for (label, operation) in [
        (
            "create",
            ProductionOperation::CreateFacilityProject {
                project: project.clone(),
            },
        ),
        (
            "authorize",
            ProductionOperation::AuthorizeFacilityProject {
                project: project_id.clone(),
            },
        ),
        (
            "advance",
            ProductionOperation::AdvanceFacilityProject {
                project: project_id.clone(),
                completed_units: 10,
            },
        ),
    ] {
        state
            .apply_operation(
                &command(
                    &state,
                    &holder,
                    &format!("production:revised-budget-project:{label}"),
                    operation,
                ),
                SimTime::EPOCH,
            )
            .expect("revised-budget project fixture");
    }
    let resource =
        resource_state_for_project_under(&state, &state.facility_projects[&project_id], true);
    let mut scenario = scenario_with_production(state);
    scenario
        .domain_records
        .extend(resource.into_records().expect("resource project root"));
    let production_plugin = ProductionPlugin;
    let resource_plugin = ResourcePlugin::default();
    let mut canwu = Canwu::new_with_plugins(214, scenario, &[&production_plugin, &resource_plugin])
        .expect("revised-budget project runtime");
    enqueue_tracked_production_operation(
        &mut canwu,
        &holder,
        1,
        "production:revised-budget-project:commission",
        ProductionOperation::AcceptFacilityCommissioning {
            project: project_id.clone(),
        },
    );
    for boundary in 0..8 {
        settle_at_epoch(
            &mut canwu,
            &format!("revised-budget project boundary {boundary}"),
        );
        if production_state(&canwu)
            .facility_projects
            .get(&project_id)
            .is_some_and(|project| project.lifecycle == FacilityProjectLifecycle::Completed)
        {
            break;
        }
    }
    let completed = production_state(&canwu);
    assert_eq!(
        completed.facility_projects[&project_id].lifecycle,
        FacilityProjectLifecycle::Completed
    );
    let participant =
        &completed.completion_participant_grants[&acquisition][canwu_resource::PLUGIN_NAME].grant;
    assert_eq!(participant.state, CompletionGrantStateV1::Completed);
    assert_eq!(
        participant.run_budget_revision,
        ResourceRevision::new(2).expect("second budget revision")
    );
    assert_eq!(
        completed.production_completion_grants[&local_grant].run_budget_revision,
        resource_revision(),
        "production's own grant stays under production's own budget"
    );
    let seeded = cite_seeded_versions(&completed);
    let prepared = seeded
        .prepare_production_archive(1, &())
        .expect("the project archives after a resource budget revision");
    assert_eq!(prepared.selected_projects, vec![project_id.clone()]);
    let store = TestProductionArchiveStore::default();
    let archive_plugin = ProductionPlugin;
    let mut archive_runtime =
        Canwu::new_with_plugins(215, scenario_with_production(seeded), &[&archive_plugin])
            .expect("project archive runtime");
    enqueue_production_archive(&mut archive_runtime, &prepared, &store)
        .expect("verified project archive");
    archive_runtime
        .step_canonical()
        .expect("project archive commit")
        .expect("project archive boundary");
    let archived = production_state(&archive_runtime);
    assert!(!archived.facility_projects.contains_key(&project_id));
    validate_production_archive(&store, &archived).expect("project archive provider authenticates");
}

#[test]
fn facility_generation_has_one_active_project_and_cannot_retire_while_owned() {
    let (mut state, holder, site_id, facility_id) = base_state();
    state
        .facilities
        .get_mut(&facility_id)
        .expect("facility")
        .lifecycle = FacilityLifecycle::Planned;
    let process_id = ProcessRevisionId::new("production:household-process:v1").expect("process");
    let project = facility_project(
        &mut state,
        &holder,
        &site_id,
        &facility_id,
        &process_id,
        "exclusive-project",
        FacilityProjectKind::Construction,
        SimTime::EPOCH,
    );
    let mut conflicting = project.clone();
    conflicting.id =
        FacilityProjectId::new("production:project:conflicting").expect("conflicting project ID");
    state
        .apply_operation(
            &command(
                &state,
                &holder,
                "production:exclusive-project:create",
                ProductionOperation::CreateFacilityProject { project },
            ),
            SimTime::EPOCH,
        )
        .expect("first project owns the generation");
    assert!(
        state
            .clone()
            .apply_operation(
                &command(
                    &state,
                    &holder,
                    "production:conflicting-project:create",
                    ProductionOperation::CreateFacilityProject {
                        project: conflicting,
                    },
                ),
                SimTime::EPOCH,
            )
            .is_err(),
        "a second nonterminal project cannot own the same facility generation"
    );
    assert!(
        state
            .clone()
            .apply_operation(
                &command(
                    &state,
                    &holder,
                    "production:exclusive-project:retire",
                    ProductionOperation::RetireFacility {
                        facility: facility_id,
                        expected_generation: 1,
                    },
                ),
                SimTime::EPOCH,
            )
            .is_err(),
        "retirement cannot strand a nonterminal project on its base generation"
    );
}

#[test]
fn degraded_facility_ticket_forks_into_continue_repair_or_defer_outcomes() {
    let (mut state, holder, site_id, facility_id) = base_state();
    state
        .facilities
        .get_mut(&facility_id)
        .expect("facility")
        .lifecycle = FacilityLifecycle::Degraded;
    state
        .facilities
        .get_mut(&facility_id)
        .expect("facility")
        .condition_per_mille = 600;
    let process_id = ProcessRevisionId::new("production:household-process:v1").expect("ID");
    let mut order = work_order("production:order:degraded", &holder, &process_id, &site_id);
    order.lifecycle = WorkOrderLifecycle::Authorized;
    let order_id = order.id.clone();
    state.work_orders.insert(order.id.clone(), order);
    let ticket_id = canwu_api::DecisionTicketId::new(1);

    let resolve = |mut branch: ProductionState, choice| {
        branch
            .apply_operation(
                &command(
                    &branch,
                    &holder,
                    &format!("production:choice:{choice:?}"),
                    ProductionOperation::ResolveDegradedFacility {
                        work_order: order_id.clone(),
                        facility: facility_id.clone(),
                        choice,
                        decision_ticket: ticket_id,
                    },
                ),
                SimTime::EPOCH,
            )
            .expect("choice should apply");
        branch
    };
    let continued = resolve(state.clone(), DegradedFacilityChoice::ContinueDegraded);
    let mut repaired = resolve(state.clone(), DegradedFacilityChoice::StopForRepair);
    let deferred = resolve(state, DegradedFacilityChoice::DeferOrder);
    assert_eq!(continued.facilities[&facility_id].condition_per_mille, 550);
    assert_eq!(
        continued.work_orders[&order_id].lifecycle,
        WorkOrderLifecycle::Ready
    );
    assert_eq!(
        repaired.facilities[&facility_id].lifecycle,
        FacilityLifecycle::Repairing
    );
    let project = facility_project(
        &mut repaired,
        &holder,
        &site_id,
        &facility_id,
        &process_id,
        "repair",
        FacilityProjectKind::Repair,
        SimTime::from_minutes(60),
    );
    let project_id = project.id.clone();
    repaired
        .apply_operation(
            &command(
                &repaired,
                &holder,
                "production:repair:create",
                ProductionOperation::CreateFacilityProject { project },
            ),
            SimTime::from_minutes(60),
        )
        .expect("repair project should bind its certified authority");
    repaired
        .apply_operation(
            &command(
                &repaired,
                &holder,
                "production:repair:authorize",
                ProductionOperation::AuthorizeFacilityProject {
                    project: project_id.clone(),
                },
            ),
            SimTime::from_minutes(60),
        )
        .expect("repair project authorization");
    repaired
        .apply_operation(
            &command(
                &repaired,
                &holder,
                "production:repair:advance",
                ProductionOperation::AdvanceFacilityProject {
                    project: project_id.clone(),
                    completed_units: 10,
                },
            ),
            SimTime::from_minutes(60),
        )
        .expect("repair should consume its completion reserve and finish work");
    repaired
        .apply_operation(
            &command(
                &repaired,
                &holder,
                "production:repair:commission",
                ProductionOperation::AcceptFacilityCommissioning {
                    project: project_id.clone(),
                },
            ),
            SimTime::from_minutes(61),
        )
        .expect("repair should commission its authoritative derived result");
    assert_eq!(repaired.facilities[&facility_id].generation, 1);
    assert_eq!(
        repaired.facility_projects[&project_id].lifecycle,
        FacilityProjectLifecycle::CompletionPending
    );
    assert!(!repaired.project_archive_due_index.contains(&project_id));
    assert_eq!(
        deferred.work_orders[&order_id].lifecycle,
        WorkOrderLifecycle::Authorized
    );
}

#[test]
fn persisted_decision_tickets_fork_trace_and_replay_all_degraded_choices() {
    let (mut state, holder, site_id, facility_id) = base_state();
    let facility = state.facilities.get_mut(&facility_id).expect("facility");
    facility.lifecycle = FacilityLifecycle::Degraded;
    facility.condition_per_mille = 600;
    let process_id = ProcessRevisionId::new("production:household-process:v1").expect("ID");
    let mut order = work_order(
        "production:order:persisted-decision",
        &holder,
        &process_id,
        &site_id,
    );
    order.lifecycle = WorkOrderLifecycle::Authorized;
    let order_id = order.id.clone();
    state.work_orders.insert(order.id.clone(), order);
    state
        .materialize_observation_head(
            &ProductionObservationHeadKeyV1 {
                holder: holder.clone(),
                scope: site_id,
            },
            SimTime::EPOCH,
            EvidenceRef::DomainRecordVersion(version::<ProductionRuntimeRecord>(
                PRODUCTION_RUNTIME_ID,
            )),
        )
        .expect("decision observation cut");

    let plugin = ProductionPlugin;
    let mut canwu = Canwu::new_with_plugins(91, scenario_with_production(state), &[&plugin])
        .expect("production decision runtime");
    let ticket_id = canwu_api::DecisionTicketId::new(1);
    let controller = DecisionControllerBinding::new(
        "workshop-controller",
        DecisionPolicyIdentity::new(DecisionPolicyKind::Utility, "workshop-choice", "1"),
        DecisionAuthority::Actor {
            actor: PersonId::new(1),
        },
    );
    let mut ticket = degraded_facility_decision_ticket(
        &canwu,
        ticket_id,
        "workshop-controller",
        &holder,
        &order_id,
        &facility_id,
        None,
    )
    .expect("degraded facility decision ticket");
    for option in &mut ticket.options {
        for dimension in ["continue", "repair", "defer"] {
            option.utility_inputs.insert(
                dimension.to_owned(),
                i64::from(
                    (option.id == "continue_degraded" && dimension == "continue")
                        || (option.id == "stop_for_repair" && dimension == "repair")
                        || (option.id == "defer_order" && dimension == "defer"),
                ) * 100,
            );
        }
    }
    for (request_id, mutation) in [
        (
            DecisionRequestId::new(1),
            DecisionMutation::RegisterController { controller },
        ),
        (DecisionRequestId::new(2), DecisionMutation::Open { ticket }),
    ] {
        canwu
            .enqueue_decision(
                canwu.time(),
                0,
                DecisionIngressRequest::new(request_id, canwu.revision(), mutation),
            )
            .expect("decision ingress");
    }
    canwu
        .step_canonical()
        .expect("decision intake")
        .expect("decision intake boundary");

    for (dimension, expected_choice) in [
        ("continue", DegradedFacilityChoice::ContinueDegraded),
        ("repair", DegradedFacilityChoice::StopForRepair),
        ("defer", DegradedFacilityChoice::DeferOrder),
    ] {
        let mut branch = canwu.fork();
        let policy = WeightedUtilityPolicy::new(
            "workshop-choice",
            "1",
            UtilityProfile {
                weights: BTreeMap::from([(dimension.to_owned(), 1)]),
            },
        );
        assert!(matches!(
            branch
                .drive_decision(
                    branch.time(),
                    0,
                    DecisionRequestId::new(3),
                    Some(CommandRequestId::new(1)),
                    ticket_id,
                    &policy,
                )
                .expect("decision preparation"),
            DecisionEvaluation::Prepared(_)
        ));
        branch
            .step_canonical()
            .expect("decision resolution")
            .expect("decision resolution boundary");
        branch
            .step_canonical()
            .expect("production command ingress")
            .expect("production command boundary");
        let branch_state = production_state(&branch);
        let receipt = branch_state
            .decision_receipts
            .get(&ticket_id)
            .unwrap_or_else(|| {
                panic!(
                    "production decision receipt; attempts={:#?}; outcomes={:#?}",
                    branch.command_attempts(),
                    branch_state.operation_outcomes
                )
            });
        assert!(receipt.command_attempt_id.is_some());
        let trace = branch
            .decision_trace(receipt.trace_id)
            .expect("persisted decision trace");
        assert_eq!(trace.ticket_id, ticket_id);
        match expected_choice {
            DegradedFacilityChoice::ContinueDegraded => {
                assert_eq!(
                    branch_state.work_orders[&order_id].lifecycle,
                    WorkOrderLifecycle::Ready
                );
                assert_eq!(
                    branch_state.facilities[&facility_id].condition_per_mille,
                    550
                );
            }
            DegradedFacilityChoice::StopForRepair => assert_eq!(
                branch_state.facilities[&facility_id].lifecycle,
                FacilityLifecycle::Repairing
            ),
            DegradedFacilityChoice::DeferOrder => assert_eq!(
                branch_state.work_orders[&order_id].lifecycle,
                WorkOrderLifecycle::Authorized
            ),
        }
        let snapshot = branch.snapshot_json().expect("decision snapshot");
        assert_eq!(
            production_state(
                &from_production_snapshot_json(&snapshot, &[&plugin]).expect("decision restore"),
            ),
            branch_state
        );
        assert_eq!(
            production_state(
                &replay_production_from_journal(&[&plugin], &branch.replay_journal())
                    .expect("decision replay"),
            ),
            branch_state
        );
    }
}

#[test]
fn holder_relative_reports_use_persisted_cuts_instead_of_backdating_current_truth() {
    let (mut state, operator, site_id, facility_id) = base_state();
    let remote = KnowledgeHolderRef::Person(PersonId::new(2));
    let remote_grant_id =
        ProductionObserverGrantId::new("production:observer-grant:remote").expect("grant ID");
    state.observer_grants.insert(
        remote_grant_id.clone(),
        ProductionObserverGrant {
            id: remote_grant_id,
            holder: remote.clone(),
            sites: BTreeSet::from([site_id.clone()]),
            role: ProductionObservationRole::RemoteOwner,
            delay_minutes: 60,
        },
    );
    state
        .facilities
        .get_mut(&facility_id)
        .expect("facility")
        .condition_per_mille = 900;
    state
        .materialize_observation_head(
            &ProductionObservationHeadKeyV1 {
                holder: remote.clone(),
                scope: site_id.clone(),
            },
            SimTime::from_minutes(60),
            EvidenceRef::DomainRecordVersion(version::<ProductionRuntimeRecord>(
                PRODUCTION_RUNTIME_ID,
            )),
        )
        .expect("remote historical cut");
    let process_id = ProcessRevisionId::new("production:household-process:v1").expect("ID");
    let mut order = work_order(
        "production:order:reported",
        &operator,
        &process_id,
        &site_id,
    );
    order.lifecycle = WorkOrderLifecycle::Running;
    order.quantity = 7;
    state.work_orders.insert(order.id.clone(), order);
    state
        .facilities
        .get_mut(&facility_id)
        .expect("facility")
        .condition_per_mille = 300;
    state
        .materialize_observation_head(
            &ProductionObservationHeadKeyV1 {
                holder: operator.clone(),
                scope: site_id.clone(),
            },
            SimTime::from_minutes(120),
            EvidenceRef::DomainRecordVersion(version::<ProductionRuntimeRecord>(
                PRODUCTION_RUNTIME_ID,
            )),
        )
        .expect("operator current cut");
    let now = SimTime::from_minutes(120);
    let operator_report =
        production_report_from_state(&state, &operator, &site_id, now).expect("operator report");
    let remote_report =
        production_report_from_state(&state, &remote, &site_id, now).expect("remote report");
    let operator_order = operator_report
        .facts
        .iter()
        .find(|fact| fact.subject == "production:order:reported")
        .expect("operator order fact");
    assert_eq!(operator_order.quantity_low, 7);
    assert!(
        remote_report
            .facts
            .iter()
            .all(|fact| fact.subject != "production:order:reported"),
        "the delayed remote cut must not acquire an order created after it was observed"
    );
    assert_eq!(remote_report.observed_at, SimTime::from_minutes(60));
    let operator_facility = operator_report
        .facts
        .iter()
        .find(|fact| fact.subject == facility_id.as_str())
        .expect("operator facility fact");
    let remote_facility = remote_report
        .facts
        .iter()
        .find(|fact| fact.subject == facility_id.as_str())
        .expect("remote facility fact");
    assert_eq!(operator_facility.quantity_low, 300);
    assert_eq!(remote_facility.quantity_low, 800);
    assert_eq!(remote_facility.quantity_high, 1_000);
    assert_ne!(
        operator_report.canonical_digest,
        remote_report.canonical_digest
    );
}

#[test]
fn snapshot_restore_and_exact_replay_reproduce_reports_and_reject_a_forged_root() {
    let (mut state, holder, site_id, _) = base_state();
    state
        .materialize_observation_head(
            &ProductionObservationHeadKeyV1 {
                holder: holder.clone(),
                scope: site_id.clone(),
            },
            SimTime::EPOCH,
            EvidenceRef::DomainRecordVersion(version::<ProductionRuntimeRecord>(
                PRODUCTION_RUNTIME_ID,
            )),
        )
        .expect("initial observation cut");
    state.validate().expect("fixture should validate");
    let actor = PersonId::new(1);
    let government = GovernmentId::new(1);
    let territory = TerritoryId::new(1);
    let world = WorldSnapshot {
        people: vec![Person {
            id: actor,
            name: "Workshop operator".to_owned(),
            government,
            current_location: territory,
            roles: Vec::new(),
            transit: None,
        }],
        governments: vec![Government {
            id: government,
            name: "Workshop authority".to_owned(),
            capital: territory,
        }],
        territories: vec![Territory {
            id: territory,
            name: "Workshop district".to_owned(),
            controller: government,
            position: MapPoint::default(),
        }],
        routes: Vec::new(),
        armies: Vec::new(),
        letters: Vec::new(),
    };
    let scenario = Scenario {
        start_time: SimTime::EPOCH,
        entities: world.entities(),
        world,
        knowledge: KnowledgeSnapshot::default(),
        domain_records: vec![state.into_initial_record().expect("production root")],
    };
    let plugin = ProductionPlugin;
    let canwu = Canwu::new_with_plugins(41, scenario, &[&plugin])
        .expect("production runtime should initialize");
    let expected = production_report(&canwu, &holder, &site_id).expect("production report");
    let snapshot = canwu.snapshot_json().expect("snapshot should encode");
    let restored = from_production_snapshot_json(&snapshot, &[&plugin])
        .expect("production snapshot should restore exactly");
    let replayed = replay_production_from_journal(&[&plugin], &canwu.replay_journal())
        .expect("production journal should replay exactly");
    assert_eq!(
        production_report(&restored, &holder, &site_id).expect("restored report"),
        expected
    );
    assert_eq!(
        production_report(&replayed, &holder, &site_id).expect("replayed report"),
        expected
    );
    assert_eq!(
        restored.snapshot_json().expect("restored snapshot"),
        snapshot
    );
    assert_eq!(
        replayed.snapshot_json().expect("replayed snapshot"),
        snapshot
    );

    let mut forged: serde_json::Value =
        serde_json::from_str(&snapshot).expect("snapshot JSON should decode");
    assert!(tamper_observer_grant_key(&mut forged));
    let forged = serde_json::to_string(&forged).expect("forged snapshot should encode");
    assert!(
        from_production_snapshot_json(&forged, &[&plugin]).is_err(),
        "restore must reject a forged but syntactically valid production root"
    );
}

#[test]
fn phase_ten_only_stages_and_phase_eleven_atomically_commits_incidents() {
    let (mut state, holder, site_id, facility_id) = base_state();
    let facility = state.facilities.get_mut(&facility_id).expect("facility");
    facility.incident_risk_per_mille = 1_000;
    facility.incident_max_severity_per_mille = 200;
    let plugin = ProductionPlugin;
    let mut canwu = Canwu::new_with_plugins(73, scenario_with_production(state), &[&plugin])
        .expect("production runtime");

    let descriptor = canwu
        .plugin_descriptors()
        .find(|descriptor| descriptor.name == PLUGIN_NAME)
        .expect("production descriptor");
    let phase_ten = descriptor
        .boundary_systems
        .iter()
        .find(|system| system.phase == BoundaryPhase::HistoricalCandidateEvaluation)
        .expect("incident evaluation system");
    let phase_eleven = descriptor
        .boundary_systems
        .iter()
        .find(|system| system.phase == BoundaryPhase::ConditionalTransitionCommit)
        .expect("incident conditional commit system");
    assert_eq!(
        phase_ten.random_streams,
        vec![production_incident_random_stream()]
    );
    assert_eq!(
        phase_ten.writes.len(),
        1,
        "phase 10 stages one owned mutation"
    );
    assert!(
        phase_eleven.writes.is_empty(),
        "the kernel, not an ordinary package writer, owns the Phase 11 atomic commit"
    );

    // Only a packet that changes the root drives incident evaluation: an
    // applied operation. The command's admission boundary queues its packet,
    // and the next boundary settles it and evaluates the incident.
    enqueue_tracked_production_operation(
        &mut canwu,
        &holder,
        9_001,
        "production:incident-driver:create",
        ProductionOperation::CreateWorkOrder {
            work_order: work_order(
                "production:order:incident-driver",
                &holder,
                &ProcessRevisionId::new("production:household-process:v1").expect("process ID"),
                &site_id,
            ),
        },
    );
    settle_at_epoch(&mut canwu, "incident command admission");
    settle_at_epoch(&mut canwu, "incident boundary");
    let changed = production_state(&canwu);
    let receipt = changed
        .incident_receipts
        .values()
        .next()
        .expect("incident receipt");
    assert_eq!(receipt.random.stream, production_incident_random_stream());
    let RandomDrawAddress::OperationV1(trigger_address) = &receipt.random.trigger.address else {
        panic!("trigger draw must be operation addressed");
    };
    let RandomDrawAddress::OperationV1(severity_address) =
        &receipt.random.severity.as_ref().expect("severity").address
    else {
        panic!("severity draw must be operation addressed");
    };
    assert_eq!(trigger_address.draw_slot, 0);
    assert_eq!(severity_address.draw_slot, 1);
    assert_eq!(
        trigger_address.application_operation_id,
        receipt.operation_key
    );
    assert_eq!(
        severity_address.application_operation_id,
        receipt.operation_key
    );
    assert_eq!(canwu.random_draws().len(), 2);
    assert!(changed.facilities[&facility_id].condition_per_mille < 1_000);

    let snapshot = canwu.snapshot_json().expect("incident snapshot");
    let restored =
        from_production_snapshot_json(&snapshot, &[&plugin]).expect("incident snapshot restores");
    let replayed = replay_production_from_journal(&[&plugin], &canwu.replay_journal())
        .expect("incident journal replays");
    assert_eq!(production_state(&restored), changed);
    assert_eq!(production_state(&replayed), changed);

    let mut forged: serde_json::Value =
        serde_json::from_str(&snapshot).expect("snapshot JSON should decode");
    assert!(tamper_incident_random_value(&mut forged));
    assert!(
        from_production_snapshot_json(
            &serde_json::to_string(&forged).expect("forged snapshot"),
            &[&plugin],
        )
        .is_err(),
        "restore must reject a tampered incident draw"
    );
}

#[test]
fn active_production_continuation_resolves_compacted_resource_evidence_from_archive() {
    let (production, _, _, _) = base_state();
    let process = &production.processes
        [&ProcessRevisionId::new("production:household-process:v1").expect("process ID")];
    let mut input = resource_input(process, "compacted-continuation");
    canonicalize_archived_resource_input(&mut input);
    let mut resource = ResourceState::empty(ResourceLimitsV1::canonical()).expect("resource state");
    resource.allocation_legs.insert(
        input.allocation_leg.id.clone(),
        ResourceAllocationLeg {
            id: input.allocation_leg.id.clone(),
            revision: input.allocation_leg.revision,
            demand: ResourceDemandId::new("resource:compacted-demand").expect("demand ID"),
            demand_revision: resource_revision(),
            reservation: ResourceReservationId::new("resource:compacted-reservation")
                .expect("reservation ID"),
            account: input.allocation_leg.account.clone(),
            account_revision: input.allocation_leg.account_revision,
            resource_revision: input.allocation_leg.resource_revision.clone(),
            unit_revision: input.allocation_leg.unit_revision.clone(),
            quantity: input.allocation_leg.quantity,
            status: AllocationLegStatus::Consumed,
            priority: 0,
            due_at: SimTime::EPOCH,
            tie_break: ResourceTieBreakKey::new("resource:compacted-tie").expect("tie break"),
            admitted_sequence: 1,
            operation_key: ResourceOperationKey::new("resource:compacted-allocation")
                .expect("allocation operation"),
            semantic_digest: input.allocation_leg.semantic_digest.clone(),
        },
    );
    let (consumption, outcome) = archived_resource_input_payloads(&input);
    let records = vec![
        canwu_resource::ResourceTerminalArchiveRecordV1 {
            key: canwu_resource::ResourceTerminalRecordKeyV1::Consumption(
                input.consumption.id.clone(),
            ),
            operation_key: input.consumption_outcome.operation_key.clone(),
            quantity: input.quantity,
            remainder: 0,
            exact_evidence: vec![input.consumption.consumer_evidence.clone()],
            semantic_digest: input.consumption.semantic_digest.clone(),
            terminal_sequence: 1,
            payload: canwu_resource::ResourceTerminalArchivePayloadV1::Consumption(consumption),
        },
        canwu_resource::ResourceTerminalArchiveRecordV1 {
            key: canwu_resource::ResourceTerminalRecordKeyV1::Outcome(
                input.consumption_outcome.operation_key.clone(),
            ),
            operation_key: input.consumption_outcome.operation_key.clone(),
            quantity: input.quantity,
            remainder: 0,
            exact_evidence: outcome.exact_evidence.clone(),
            semantic_digest: input.consumption_outcome.semantic_digest.clone(),
            terminal_sequence: 2,
            payload: canwu_resource::ResourceTerminalArchivePayloadV1::Outcome(outcome),
        },
    ];
    let mut blob = canwu_resource::ResourceArchiveBlobV1 {
        format_version: 1,
        expected_source_root: "c".repeat(64),
        records: records.clone(),
        content_id: String::new(),
    };
    blob.content_id = canwu_resource::canonical_digest("canwu.resource.archive-blob.v1", &blob)
        .expect("resource blob digest");
    let mut membership = canwu_resource::ResourceArchiveMembershipPageV1 {
        id: String::new(),
        memberships: records
            .iter()
            .enumerate()
            .map(
                |(ordinal, record)| canwu_resource::ResourceArchiveMembershipV1 {
                    key: record.key.clone(),
                    blob_id: blob.content_id.clone(),
                    ordinal: u16::try_from(ordinal).expect("ordinal"),
                    terminal_sequence: record.terminal_sequence,
                    semantic_digest: record.semantic_digest.clone(),
                },
            )
            .collect(),
        semantic_digest: String::new(),
    };
    membership.semantic_digest =
        canwu_resource::canonical_digest("canwu.resource.archive-membership-page.v1", &membership)
            .expect("membership digest");
    membership.id = membership.semantic_digest.clone();
    let mut temporal = canwu_resource::ResourceArchiveTemporalPageV1 {
        id: String::new(),
        entries: records
            .iter()
            .map(|record| canwu_resource::ResourceArchiveTemporalEntryV1 {
                terminal_sequence: record.terminal_sequence,
                key: record.key.clone(),
            })
            .collect(),
        semantic_digest: String::new(),
    };
    temporal.semantic_digest =
        canwu_resource::canonical_digest("canwu.resource.archive-temporal-page.v1", &temporal)
            .expect("temporal digest");
    temporal.id = temporal.semantic_digest.clone();
    let lookup =
        canwu_resource::prepare_resource_archive_lookup(&(), None, &membership.memberships)
            .expect("resource archive lookup index");
    let mut directory = canwu_resource::ResourceArchiveIndexDirectoryV1 {
        id: String::new(),
        previous_root: None,
        membership_pages: vec![membership.id.clone()],
        temporal_pages: vec![temporal.id.clone()],
        blob_ids: vec![blob.content_id.clone()],
        archived_record_count: 2,
        lookup_root: lookup.root.clone(),
        semantic_digest: String::new(),
        horizon: None,
        carried: None,
    };
    directory.semantic_digest =
        canwu_resource::canonical_digest("canwu.resource.archive-directory.v1", &directory)
            .expect("directory digest");
    directory.id = directory.semantic_digest.clone();
    let store = TestProductionArchiveStore::default();
    for (namespace, object_id, bytes) in [
        (
            canwu_resource::RESOURCE_ARCHIVE_BLOB_NAMESPACE,
            blob.content_id.as_str(),
            serde_json::to_vec(&blob).expect("blob bytes"),
        ),
        (
            canwu_resource::RESOURCE_ARCHIVE_MEMBERSHIP_PAGE_NAMESPACE,
            membership.id.as_str(),
            serde_json::to_vec(&membership).expect("membership bytes"),
        ),
        (
            canwu_resource::RESOURCE_ARCHIVE_TEMPORAL_PAGE_NAMESPACE,
            temporal.id.as_str(),
            serde_json::to_vec(&temporal).expect("temporal bytes"),
        ),
        (
            canwu_resource::RESOURCE_ARCHIVE_INDEX_DIRECTORY_NAMESPACE,
            directory.id.as_str(),
            serde_json::to_vec(&directory).expect("directory bytes"),
        ),
    ] {
        store
            .store_resource_archive_object(namespace, object_id, &bytes)
            .expect("store resource archive object");
    }
    for (id, page) in &lookup.pages {
        store
            .store_resource_archive_object(
                canwu_resource::RESOURCE_ARCHIVE_LOOKUP_PAGE_NAMESPACE,
                id,
                &serde_json::to_vec(page).expect("lookup page bytes"),
            )
            .expect("store resource archive lookup page");
    }
    resource.archive_head.directory_root = Some(directory.id);
    resource.archive_head.archived_record_count = 2;
    validate_production_resource_continuation(&resource, &store, &input)
        .expect("archive-backed continuation should resolve exact resource evidence");
    store.tamper_first_resource_blob();
    assert!(
        validate_production_resource_continuation(&resource, &store, &input).is_err(),
        "continuation restore must reject tampered archived resource evidence"
    );
}

/// A technology binding a restored facility project validates against: the
/// technique spec, its revision, and a qualification of `holder`, with the
/// three records the scenario must hold.
fn restorable_project_technology(
    holder: &KnowledgeHolderRef,
) -> (TechnologyEvidenceBinding, [canwu_api::DomainRecord; 3]) {
    let technique_spec_id = "technology:canonical-project-spec";
    let technique_revision_id = "technology:canonical-project-revision";
    let qualification_id = "technology:canonical-project-qualification";
    let technique_spec = canwu_technology::TechnologyCatalogRecord::Technique(
        canwu_technology::TechniqueSpecPayload {
            label: "Canonical archived continuation".to_owned(),
            function: "facility construction".to_owned(),
            requirements: Vec::new(),
            qualification_rules: Vec::new(),
        },
    )
    .into_initial_record(technique_spec_id)
    .expect("technique spec record");
    let technique_revision = canwu_technology::TechnologyCatalogRecord::Revision(
        canwu_technology::TechniqueRevisionPayload {
            label: "Canonical archived continuation revision".to_owned(),
            spec: version::<canwu_technology::TechniqueSpec>(technique_spec_id),
            parents: Vec::new(),
            parameters: Vec::new(),
            evaluator: "canwu.test.evaluator.v1".to_owned(),
            produced_by: None,
            execution_intent: None,
            discovery_evidence: Vec::new(),
        },
    )
    .into_initial_record(technique_revision_id)
    .expect("technique revision record");
    let mut qualification_payload =
        serde_json::to_value(canwu_technology::CapabilityQualificationPayload {
            holder: holder.clone(),
            operator: Some(EntityRef::Person(PersonId::new(1))),
            site: EntityRef::Territory(TerritoryId::new(1)),
            revision: version::<canwu_technology::TechniqueRevision>(technique_revision_id),
            operation: "facility-construction".to_owned(),
            reliability_per_mille: 1_000,
            attempts: Vec::new(),
            last_practiced_at: SimTime::EPOCH,
            valid_from: SimTime::EPOCH,
            valid_until: None,
            active: true,
        })
        .expect("qualification payload");
    qualification_payload
        .as_object_mut()
        .expect("qualification object")
        .insert(
            canwu_api::PAYLOAD_REQUIRED_EVIDENCE_CONTINUATION_FIELD.to_owned(),
            serde_json::to_value(canwu_api::PayloadRequiredEvidenceContinuationV1::completed())
                .expect("qualification continuation"),
        );
    let qualification = canwu_api::DomainRecord {
        reference: TypedDomainRecordRef::<canwu_technology::CapabilityQualification>::new(
            qualification_id,
        )
        .into_untyped(),
        owner: canwu_technology::PLUGIN_NAME.to_owned(),
        class: canwu_api::DomainRecordClass::Record,
        version: 1,
        lifecycle: canwu_api::DomainRecordLifecycle::Active,
        payload: qualification_payload,
        references: vec![canwu_api::DomainReference {
            role: "domain".to_owned(),
            target: canwu_api::DomainReferenceTarget::Domain(
                version::<canwu_technology::TechniqueRevision>(technique_revision_id).record,
            ),
        }],
    };
    let binding = TechnologyEvidenceBinding {
        technique_revision: version::<canwu_technology::TechniqueRevision>(technique_revision_id),
        capability_qualification: Some(version::<canwu_technology::CapabilityQualification>(
            qualification_id,
        )),
        implementation: None,
        adoption: None,
        semantic_digest: canwu_api::canonical_hash(
            "canwu.production.technology-binding.v1",
            &vec![technique_revision.clone(), qualification.clone()],
        )
        .expect("technology binding digest"),
    };
    (binding, [technique_spec, technique_revision, qualification])
}

#[test]
fn restored_active_project_advances_through_canonical_ingress_with_resource_archive() {
    let (mut production, holder, site_id, facility_id) = base_state();
    production
        .facilities
        .get_mut(&facility_id)
        .expect("facility")
        .lifecycle = FacilityLifecycle::Planned;
    let process_id = ProcessRevisionId::new("production:household-process:v1").expect("process");
    production
        .processes
        .get_mut(&process_id)
        .expect("process")
        .requirements
        .clear();
    let mut project = facility_project(
        &mut production,
        &holder,
        &site_id,
        &facility_id,
        &process_id,
        "canonical-archived-continuation",
        FacilityProjectKind::Construction,
        SimTime::EPOCH,
    );
    project.evidence.clear();
    canonicalize_archived_resource_input(&mut project.inputs[0]);

    let (technology, technology_records) = restorable_project_technology(&holder);
    project.technology = technology;
    let project_id = project.id.clone();
    let acquisition = project.completion_certificate.acquisition.clone();
    production
        .apply_operation(
            &command(
                &production,
                &holder,
                "production:archived-continuation:create",
                ProductionOperation::CreateFacilityProject {
                    project: project.clone(),
                },
            ),
            SimTime::EPOCH,
        )
        .expect("create archived continuation project");
    production
        .apply_operation(
            &command(
                &production,
                &holder,
                "production:archived-continuation:authorize",
                ProductionOperation::AuthorizeFacilityProject {
                    project: project_id.clone(),
                },
            ),
            SimTime::EPOCH,
        )
        .expect("authorize archived continuation project");
    let reserved_outcomes =
        usize::try_from(production.project_operation_outcome_reservations[&project_id])
            .expect("project outcome reservation fits usize");
    let maximum_outcomes = ProductionLimitsV1::canonical().max_operation_outcomes;
    for index in
        0..maximum_outcomes.saturating_sub(production.operation_outcomes.len() + reserved_outcomes)
    {
        let id = ProductionOperationOutcomeId::new(format!(
            "production:active-project-cap-outcome:{index:05}"
        ))
        .expect("cap outcome ID");
        production
            .operation_outcomes
            .insert(id.clone(), unrelated_outcome(id, &holder));
    }
    assert_eq!(
        production.operation_outcomes.len() + reserved_outcomes,
        maximum_outcomes
    );
    production
        .validate()
        .expect("accepted project owns its remaining command outcome capacity");

    let mut resource = resource_state_for_project(&production, &project);
    let store = TestProductionArchiveStore::default();
    archive_resource_input(&mut resource, &store, &project.inputs[0]);
    resource
        .validate()
        .expect("archive-backed resource fixture");
    let mut scenario = scenario_with_production(production);
    scenario
        .domain_records
        .extend(resource.into_records().expect("resource archive root"));
    scenario.domain_records.extend(technology_records);
    let production_plugin = ProductionPlugin;
    let resource_plugin = ResourcePlugin::default();
    let technology_plugin = canwu_technology::TechnologyPlugin;
    let canwu = Canwu::new_with_plugins(
        214,
        scenario,
        &[&production_plugin, &resource_plugin, &technology_plugin],
    )
    .expect("archive-backed canonical runtime");
    let snapshot = canwu.snapshot_json().expect("archive-backed snapshot");
    let mut restored = from_production_snapshot_json_with_archives(
        &snapshot,
        &[&production_plugin, &resource_plugin, &technology_plugin],
        Arc::new(store.clone()),
        Arc::new(store.clone()),
    )
    .expect("archive-backed project restore");
    enqueue_tracked_production_operation(
        &mut restored,
        &holder,
        99,
        "production:active-project-cap-unrelated",
        ProductionOperation::RetireFacility {
            facility: facility_id.clone(),
            expected_generation: 1,
        },
    );
    settle_at_epoch(&mut restored, "unrelated cap-pressure rejection boundary");
    let canwu_api::CommandAttemptOutcome::Rejected { error } = &restored
        .command_attempts()
        .last()
        .expect("command attempt")
        .outcome
    else {
        panic!("unrelated operation must not consume accepted-project capacity");
    };
    assert_eq!(error.code, canwu_api::ErrorCode::ValueOutOfRange);
    assert!(error.message.contains("archive_backpressure"));
    enqueue_production_resource_continuation(&mut restored, &project_id, &store)
        .expect("authenticated continuation witness ingress");
    settle_at_epoch(&mut restored, "continuation witness boundary");
    assert!(
        production_state(&restored)
            .resource_continuation_witnesses
            .contains_key(&project_id)
    );
    let historical_witness =
        production_state(&restored).resource_continuation_witnesses[&project_id].clone();
    let (_, resource_before_later_archive) = canwu_resource::resource_state(&restored)
        .expect("resource state query before later archive")
        .expect("resource state before later archive");
    let later_resource_archive = resource_before_later_archive
        .prepare_resource_archive(1, &store)
        .expect("unrelated later resource archive batch");
    canwu_resource::enqueue_resource_archive(&mut restored, &later_resource_archive, &store)
        .expect("enqueue unrelated later resource archive");
    settle_at_epoch(&mut restored, "unrelated later resource archive boundary");
    let (_, resource_after_later_archive) = canwu_resource::resource_state(&restored)
        .expect("resource state query after later archive")
        .expect("resource state after later archive");
    assert_ne!(
        resource_after_later_archive
            .archive_head
            .directory_root
            .as_deref(),
        Some(historical_witness.resource_archive_directory_root.as_str())
    );
    canwu_resource::authenticate_reachable_resource_archive_directory(
        &resource_after_later_archive,
        &store,
        &historical_witness.resource_archive_directory_root,
        historical_witness.resource_archive_record_count,
    )
    .expect("historical continuation root remains reachable");
    let later_archive_snapshot = restored
        .snapshot_json()
        .expect("snapshot with later unrelated resource archive");
    restored = from_production_snapshot_json_with_archives(
        &later_archive_snapshot,
        &[&production_plugin, &resource_plugin, &technology_plugin],
        Arc::new(store.clone()),
        Arc::new(store.clone()),
    )
    .expect("historical continuation witness restores under a later resource archive head");

    enqueue_tracked_production_operation(
        &mut restored,
        &holder,
        1,
        "production:archived-continuation:advance",
        ProductionOperation::AdvanceFacilityProject {
            project: project_id.clone(),
            completed_units: 10,
        },
    );
    settle_at_epoch(&mut restored, "archived continuation command boundary");
    settle_at_epoch(&mut restored, "archived continuation apply boundary");
    let advanced = production_state(&restored);
    assert_eq!(
        advanced.facility_projects[&project_id].lifecycle,
        FacilityProjectLifecycle::Commissioning
    );
    assert_eq!(
        advanced.project_operation_outcome_reservations[&project_id],
        1
    );
    let outcome = advanced
        .operation_outcomes
        .values()
        .find(|outcome| outcome.project.as_ref() == Some(&project_id))
        .expect("canonical continuation outcome");
    assert_eq!(outcome.disposition, ProductionOperationDisposition::Applied);

    enqueue_tracked_production_operation(
        &mut restored,
        &holder,
        2,
        "production:archived-continuation:commission",
        ProductionOperation::AcceptFacilityCommissioning {
            project: project_id.clone(),
        },
    );
    for boundary in 0..8 {
        settle_at_epoch(
            &mut restored,
            &format!("archived continuation completion boundary {boundary}"),
        );
        if production_state(&restored)
            .facility_projects
            .get(&project_id)
            .is_some_and(|project| project.lifecycle == FacilityProjectLifecycle::Completed)
        {
            break;
        }
    }
    let completed = production_state(&restored);
    assert_eq!(
        completed.facility_projects[&project_id].lifecycle,
        FacilityProjectLifecycle::Completed
    );
    assert!(
        !completed
            .project_operation_outcome_reservations
            .contains_key(&project_id)
    );
    assert!(
        !completed
            .resource_continuation_witnesses
            .contains_key(&project_id)
    );
    let completed_snapshot = restored
        .snapshot_json()
        .expect("completed hot project snapshot");
    let restored_completed = from_production_snapshot_json_with_archives(
        &completed_snapshot,
        &[&production_plugin, &resource_plugin, &technology_plugin],
        Arc::new(store.clone()),
        Arc::new(store.clone()),
    )
    .expect("completed hot project restores before archive");
    assert_eq!(
        production_state(&restored_completed).facility_projects[&project_id].lifecycle,
        FacilityProjectLifecycle::Completed
    );

    let participant_archive_key =
        canwu_resource::ResourceTerminalRecordKeyV1::ExternalCompletionParticipant(
            acquisition.clone(),
        );
    for boundary in 0..4 {
        let (_, resource) = canwu_resource::resource_state(&restored)
            .expect("resource query while publishing completion report")
            .expect("resource state while publishing completion report");
        if resource
            .terminal_archive_candidates
            .values()
            .any(|candidate| candidate == &participant_archive_key)
        {
            break;
        }
        settle_at_epoch(
            &mut restored,
            &format!("completion report publication boundary {boundary}"),
        );
    }
    let (_, resource_before_participant_archive) = canwu_resource::resource_state(&restored)
        .expect("resource query before participant archive")
        .expect("resource state before participant archive");
    assert!(
        resource_before_participant_archive
            .terminal_archive_candidates
            .values()
            .any(|candidate| candidate == &participant_archive_key),
        "completed participant becomes archiveable only after its mandatory report is published"
    );
    let participant_archive = resource_before_participant_archive
        .prepare_resource_archive(
            resource_before_participant_archive
                .terminal_archive_candidates
                .len(),
            &store,
        )
        .expect("prepare completed resource participant archive");
    assert!(
        participant_archive
            .selected
            .contains(&participant_archive_key)
    );
    canwu_resource::enqueue_resource_archive(&mut restored, &participant_archive, &store)
        .expect("enqueue completed resource participant archive");
    settle_at_epoch(
        &mut restored,
        "completed resource participant archive boundary",
    );
    let (_, resource_after_participant_archive) = canwu_resource::resource_state(&restored)
        .expect("resource query after participant archive")
        .expect("resource state after participant archive");
    assert!(
        resource_after_participant_archive
            .external_completion_participants
            .participant(&acquisition)
            .is_none(),
        "completed participant must leave hot authoritative capacity after archive commit"
    );
    let archived_participant_snapshot = restored
        .snapshot_json()
        .expect("snapshot with archived resource participant");
    let restored_archived_participant = from_production_snapshot_json_with_archives(
        &archived_participant_snapshot,
        &[&production_plugin, &resource_plugin, &technology_plugin],
        Arc::new(store.clone()),
        Arc::new(store.clone()),
    )
    .expect("completed project restores from the authenticated resource participant archive");
    assert_eq!(
        production_state(&restored_archived_participant).facility_projects[&project_id].lifecycle,
        FacilityProjectLifecycle::Completed
    );

    store.tamper_resource_blob_for_directory(&historical_witness.resource_archive_directory_root);
    assert!(
        from_production_snapshot_json_with_archives(
            &snapshot,
            &[&production_plugin, &resource_plugin, &technology_plugin],
            Arc::new(store.clone()),
            Arc::new(store.clone()),
        )
        .is_err(),
        "restored continuation must reject a tampered resource archive provider"
    );
}

/// Engine finding e-prd-leg (0.31.0): a facility project holds a consumed
/// resource input whose demand closed, so the input's allocation leg is an
/// archive candidate (as `mark_terminal_demand_closure` makes every leg of a
/// closed demand one), and an ordinary resource archive commit takes it while
/// the project still holds the input. Snapshot, checkpoint journal, replay,
/// and continuation restores read the leg from the resource archive, as they
/// read the input's consumption and outcome; an archived leg of another
/// version, or one released rather than consumed, is still refused.
#[test]
fn a_held_input_whose_consumed_leg_was_archived_restores_from_the_resource_archive() {
    let (mut production, holder, site_id, facility_id) = base_state();
    production
        .facilities
        .get_mut(&facility_id)
        .expect("facility")
        .lifecycle = FacilityLifecycle::Planned;
    let process_id = ProcessRevisionId::new("production:household-process:v1").expect("process");
    production
        .processes
        .get_mut(&process_id)
        .expect("process")
        .requirements
        .clear();
    let mut project = facility_project(
        &mut production,
        &holder,
        &site_id,
        &facility_id,
        &process_id,
        "archived-input-leg",
        FacilityProjectKind::Construction,
        SimTime::EPOCH,
    );
    project.evidence.clear();
    let (technology, technology_records) = restorable_project_technology(&holder);
    project.technology = technology;

    // The resource root: the input's consumption and outcome are in the
    // resource archive already, and its consumed leg is hot, with the
    // canonical digest an archived leg carries, and an archive candidate.
    let mut resource = resource_state_for_project(&production, &project);
    let leg_id = project.inputs[0].allocation_leg.id.clone();
    let leg_key = canwu_resource::ResourceTerminalRecordKeyV1::AllocationLeg(leg_id.clone());
    let mut leg = resource
        .allocation_legs
        .get(&leg_id)
        .cloned()
        .expect("consumed input leg");
    seal_allocation_leg(&mut leg);
    resource.allocation_legs.insert(leg_id.clone(), leg.clone());
    project.inputs[0].allocation_leg = ResourceAllocationLegVersionV1::from(&leg);
    // The archived outcome's request embeds the exact leg, digest included.
    canonicalize_archived_resource_input(&mut project.inputs[0]);
    let sequence = resource.next_admitted_sequence;
    resource.next_admitted_sequence = sequence + 1;
    resource
        .terminal_archive_candidates
        .insert(sequence, leg_key.clone());
    resource
        .refresh_hot_terminal_ledger()
        .expect("hot terminal ledger with the consumed leg");
    let store = TestProductionArchiveStore::default();
    archive_resource_input(&mut resource, &store, &project.inputs[0]);
    resource
        .validate()
        .expect("resource root whose consumed input leg is an archive candidate");

    let project_id = project.id.clone();
    for (label, operation) in [
        (
            "create",
            ProductionOperation::CreateFacilityProject {
                project: project.clone(),
            },
        ),
        (
            "authorize",
            ProductionOperation::AuthorizeFacilityProject {
                project: project_id.clone(),
            },
        ),
    ] {
        production
            .apply_operation(
                &command(
                    &production,
                    &holder,
                    &format!("production:archived-input-leg:{label}"),
                    operation,
                ),
                SimTime::EPOCH,
            )
            .expect("archived input leg project fixture");
    }
    let mut scenario = scenario_with_production(production);
    scenario
        .domain_records
        .extend(resource.into_records().expect("resource root"));
    scenario.domain_records.extend(technology_records);
    let production_plugin = ProductionPlugin;
    let resource_plugin = ResourcePlugin::default();
    let technology_plugin = canwu_technology::TechnologyPlugin;
    let plugins: [&dyn canwu_api::SimulationPlugin; 3] =
        [&production_plugin, &resource_plugin, &technology_plugin];
    let mut canwu =
        Canwu::new_with_plugins(218, scenario, &plugins).expect("archived input leg runtime");
    from_production_snapshot_json_with_archives(
        &canwu.snapshot_json().expect("snapshot with the hot leg"),
        &plugins,
        Arc::new(store.clone()),
        Arc::new(store.clone()),
    )
    .expect("the project restores while its consumed leg is hot");

    // An ordinary resource archive commit takes the leg.
    let (_, before) = canwu_resource::resource_state(&canwu)
        .expect("resource query before the archive commit")
        .expect("resource state before the archive commit");
    let commit = before
        .prepare_resource_archive(before.terminal_archive_candidates.len(), &store)
        .expect("prepare the resource archive commit");
    assert!(commit.selected.contains(&leg_key));
    canwu_resource::enqueue_resource_archive(&mut canwu, &commit, &store)
        .expect("enqueue the resource archive commit");
    settle_at_epoch(&mut canwu, "resource archive commit boundary");
    let (_, after) = canwu_resource::resource_state(&canwu)
        .expect("resource query after the archive commit")
        .expect("resource state after the archive commit");
    assert!(
        !after.allocation_legs.contains_key(&leg_id),
        "the archive commit took the consumed leg out of the hot root"
    );
    let input = production_state(&canwu).facility_projects[&project_id].inputs[0].clone();
    assert_eq!(
        input.allocation_leg.id, leg_id,
        "the project still holds the input"
    );

    // Every restore reads the leg from the archive.
    let snapshot = canwu
        .snapshot_json()
        .expect("snapshot with the archived leg");
    let mut restored = from_production_snapshot_json_with_archives(
        &snapshot,
        &plugins,
        Arc::new(store.clone()),
        Arc::new(store.clone()),
    )
    .expect("snapshot restore reads the archived consumed leg");
    from_production_checkpoint_journal_with_archives(
        canwu.checkpoint_journal().expect("checkpoint journal"),
        &plugins,
        Arc::new(store.clone()),
        Arc::new(store.clone()),
    )
    .expect("checkpoint journal restore reads the archived consumed leg");
    replay_production_from_journal_with_archives(
        &plugins,
        &canwu.replay_journal(),
        Arc::new(store.clone()),
        Arc::new(store.clone()),
    )
    .expect("replay reads the archived consumed leg");
    let (checkpoint, continuation_hash) = canwu
        .continuation_checkpoint()
        .expect("continuation checkpoint");
    let continued = canwu_api::CompactedCanwu::from_continuation_checkpoint_verified(
        checkpoint,
        &continuation_hash,
        &plugins,
    )
    .expect("continuation restore");
    let (_, continued_resource) = canwu_resource::resource_state(&continued)
        .expect("continued resource query")
        .expect("continued resource state");
    validate_production_resource_continuation(&continued_resource, &store, &input)
        .expect("the continued run's input check reads the archived consumed leg");
    enqueue_production_resource_continuation(&mut restored, &project_id, &store)
        .expect("the continuation witness reads the archived consumed leg");
    settle_at_epoch(&mut restored, "continuation witness boundary");
    assert!(
        production_state(&restored)
            .resource_continuation_witnesses
            .contains_key(&project_id)
    );
    from_production_snapshot_json_with_archives(
        &restored.snapshot_json().expect("witnessed snapshot"),
        &plugins,
        Arc::new(store.clone()),
        Arc::new(store.clone()),
    )
    .expect("the witnessed project restores with its leg archived");

    // An archived leg of another version is refused.
    let mut other_version = input.clone();
    other_version.allocation_leg.revision = ResourceRevision::new(2).expect("revision");
    let error = validate_production_resource_continuation(&after, &store, &other_version)
        .expect_err("an archived leg of another version is refused");
    assert!(
        error
            .message
            .contains("differs from its exact resource binding"),
        "{error}"
    );
    // An archived leg that was released, not consumed, is refused; the same
    // archive with the consumed leg is accepted.
    let archived = canwu_resource::archived_resource_terminal_record(&after, &store, &leg_key)
        .expect("archived leg lookup")
        .found()
        .expect("archived leg");
    let canwu_resource::ResourceTerminalArchivePayloadV1::AllocationLeg(archived_leg) =
        archived.payload
    else {
        panic!("the archived leg has the allocation leg payload");
    };
    assert_eq!(archived_leg, leg);
    for (status, accepted) in [
        (AllocationLegStatus::Consumed, true),
        (AllocationLegStatus::Released, false),
    ] {
        let mut archived_leg = archived_leg.clone();
        archived_leg.status = status;
        seal_allocation_leg(&mut archived_leg);
        let mut bound = input.clone();
        bound.allocation_leg = ResourceAllocationLegVersionV1::from(&archived_leg);
        canonicalize_archived_resource_input(&mut bound);
        let mut root = ResourceState::empty(ResourceLimitsV1::canonical()).expect("resource state");
        let archive = TestProductionArchiveStore::default();
        archive_resource_input_with(
            &mut root,
            &archive,
            &bound,
            vec![archived_allocation_leg_record(&archived_leg, 3)],
        );
        let checked = validate_production_resource_continuation(&root, &archive, &bound);
        if accepted {
            checked.expect("an archived consumed leg is accepted");
        } else {
            let error = checked.expect_err("an archived released leg is refused");
            assert!(
                error
                    .message
                    .contains("differs from its exact resource binding"),
                "{error}"
            );
        }
    }

    // G-141: the live run and the compacted run restored from its
    // continuation checkpoint validate alike against both archives, the held
    // input's leg read from the resource archive on each.
    validate_production_runtime_with_archives(&canwu, &store, &store)
        .expect("the live run validates with its leg archived");
    validate_production_runtime_with_archives(&continued, &store, &store)
        .expect("the compacted restore validates with its leg archived");
    // Once the store lost the blob that holds the archived leg, both are
    // refused with the same error.
    assert!(
        commit.additional_pages.is_empty(),
        "the commit that took the leg wrote one blob"
    );
    let leg_blob = commit.directory.blob_ids[0].clone();
    store
        .objects
        .write()
        .unwrap()
        .remove(&(
            canwu_resource::RESOURCE_ARCHIVE_BLOB_NAMESPACE.to_owned(),
            leg_blob,
        ))
        .expect("the archived leg's blob was stored");
    let live_error = validate_production_runtime_with_archives(&canwu, &store, &store)
        .expect_err("the live run is refused without the leg's blob");
    let compacted_error = validate_production_runtime_with_archives(&continued, &store, &store)
        .expect_err("the compacted restore is refused without the leg's blob");
    assert_eq!(
        live_error.code,
        canwu_api::ErrorCode::InvalidDomainRecord,
        "{live_error:?}"
    );
    assert!(
        live_error.message.contains("resource archive"),
        "{live_error:?}"
    );
    assert_eq!(live_error.code, compacted_error.code);
    assert_eq!(live_error.message, compacted_error.message);
}

#[test]
fn reserved_project_capacity_rejects_repeated_invalid_commands_without_using_outcomes() {
    let (mut production, holder, site_id, facility_id) = base_state();
    production
        .facilities
        .get_mut(&facility_id)
        .expect("facility")
        .lifecycle = FacilityLifecycle::Planned;
    let process_id = ProcessRevisionId::new("production:household-process:v1").expect("process");
    let project = facility_project(
        &mut production,
        &holder,
        &site_id,
        &facility_id,
        &process_id,
        "repeated-cap-rejection",
        FacilityProjectKind::Construction,
        SimTime::EPOCH,
    );
    let project_id = project.id.clone();
    production
        .apply_operation(
            &command(
                &production,
                &holder,
                "production:repeated-cap-rejection:create",
                ProductionOperation::CreateFacilityProject { project },
            ),
            SimTime::EPOCH,
        )
        .expect("create project");
    production
        .apply_operation(
            &command(
                &production,
                &holder,
                "production:repeated-cap-rejection:authorize",
                ProductionOperation::AuthorizeFacilityProject {
                    project: project_id.clone(),
                },
            ),
            SimTime::EPOCH,
        )
        .expect("authorize project");
    let reserved = usize::try_from(production.project_operation_outcome_reservations[&project_id])
        .expect("reserved outcome count");
    let limit = ProductionLimitsV1::canonical().max_operation_outcomes;
    for index in 0..limit.saturating_sub(reserved) {
        let id = ProductionOperationOutcomeId::new(format!(
            "production:repeated-cap-rejection:unrelated:{index:05}"
        ))
        .expect("outcome ID");
        production
            .operation_outcomes
            .insert(id.clone(), unrelated_outcome(id, &holder));
    }
    production
        .validate()
        .expect("project owns the remaining outcome capacity");
    let initial_outcomes = production.operation_outcomes.clone();
    let initial_reservation = production.project_operation_outcome_reservations.clone();
    let plugin = ProductionPlugin;
    let mut canwu = Canwu::new_with_plugins(215, scenario_with_production(production), &[&plugin])
        .expect("cap-pressure runtime");

    for request_id in 1..=2 {
        let state = production_state(&canwu);
        let outcome = canwu
            .process_command(CommandRequest::new(
                CommandRequestId::new(request_id),
                canwu.revision(),
                CommandEnvelope::new(
                    Issuer::Actor(PersonId::new(1)),
                    Command::Plugin {
                        plugin: canwu_production::PLUGIN_NAME.to_owned(),
                        command: PRODUCTION_COMMAND.to_owned(),
                        payload: serde_json::to_value(ProductionCommandEnvelope {
                            operation_id: ProductionOperationOutcomeId::new(format!(
                                "production:repeated-cap-rejection:attempt:{request_id}"
                            ))
                            .expect("attempt outcome ID"),
                            holder: holder.clone(),
                            expected_runtime_revision: state.revision,
                            operation: ProductionOperation::AuthorizeFacilityProject {
                                project: project_id.clone(),
                            },
                            scope: None,
                        })
                        .expect("command payload"),
                    },
                )
                .at_time(SimTime::EPOCH),
            ))
            .expect("invalid project command returns a structured command outcome");
        let canwu_api::CommandOutcome::Rejected { rejection } = outcome else {
            panic!("already-authorized project command must be rejected");
        };
        assert_eq!(rejection.error.code, canwu_api::ErrorCode::InvalidPayload);
        let after = production_state(&canwu);
        assert_eq!(after.operation_outcomes, initial_outcomes);
        assert_eq!(
            after.project_operation_outcome_reservations,
            initial_reservation
        );
    }
}

#[test]
fn archive_commit_survives_restart_and_authenticates_damage_waste_and_output_evidence() {
    let (mut state, execution) = settled_state_for_archive();
    let holder = state.work_orders[&state.executions[&execution].work_order]
        .holder
        .clone();
    let command = ProductionCommandEnvelope {
        operation_id: ProductionOperationOutcomeId::new(
            "production:archive:authoritative-complete",
        )
        .expect("archive command outcome ID"),
        holder,
        expected_runtime_revision: state.revision.saturating_sub(1),
        operation: ProductionOperation::CompleteExecution {
            execution: execution.clone(),
            realized_output_per_mille: None,
            realization_evidence: None,
        },
        scope: None,
    };
    let command_hash = canwu_api::canonical_hash("canwu.production.operation-input.v1", &command)
        .expect("archive command input hash");
    state.operation_outcomes.insert(
        command.operation_id.clone(),
        ProductionOperationOutcome {
            id: command.operation_id.clone(),
            canonical_input_hash: command_hash,
            command,
            disposition: ProductionOperationDisposition::Applied,
            work_order: None,
            execution: Some(execution.clone()),
            project: None,
            rejection_code: None,
            rejection_message: None,
            settled_at: SimTime::from_minutes(20),
        },
    );
    state.validate().expect("archive command origin validates");
    let prepared = state
        .prepare_production_archive(1, &())
        .expect("bounded archive preparation");
    assert_eq!(prepared.selected, vec![execution.clone()]);
    assert_eq!(prepared.blob.records[0].non_recoverable_waste_quantity, 3);
    assert_eq!(prepared.blob.records[0].recoverable_input_quantity, 7);
    assert_eq!(prepared.blob.records[0].output_outcome_digests.len(), 1);

    let forged_store = TestProductionArchiveStore::default();
    let forged_directory =
        store_rehashed_forged_execution_archive(&prepared, &forged_store, |record| {
            record.work_in_progress_record.completed_units -= 1;
        });
    assert!(
        authenticate_production_archive_directory(&forged_store, &forged_directory).is_err(),
        "rehashing every archive container must not authenticate a semantically forged execution"
    );

    let forged_command_store = TestProductionArchiveStore::default();
    let forged_command_directory =
        store_rehashed_forged_execution_archive(&prepared, &forged_command_store, |record| {
            record.operation_outcomes[0].canonical_input_hash = "f".repeat(64);
        });
    assert!(
        authenticate_production_archive_directory(
            &forged_command_store,
            &forged_command_directory,
        )
        .is_err(),
        "rehashing the record, blob, pages, and directory must not detach an archived outcome from its canonical command"
    );

    let store = TestProductionArchiveStore::default();
    let plugin = ProductionPlugin;
    let mut canwu = Canwu::new_with_plugins(121, scenario_with_production(state), &[&plugin])
        .expect("archive runtime");
    let receipt = enqueue_production_archive(&mut canwu, &prepared, &store)
        .expect("verified archive ingress");
    canwu
        .step_canonical()
        .expect("archive commit")
        .expect("archive boundary");
    let committed = production_state(&canwu);
    assert!(!committed.executions.contains_key(&execution));
    assert!(committed.work_in_progress.is_empty());
    assert!(committed.capacity_allocations.is_empty());
    assert!(committed.operation_outcomes.is_empty());
    assert!(committed.production_completion_grants.is_empty());
    assert!(committed.production_completion_certificates.is_empty());
    assert_eq!(committed.archive.archived_execution_count, 1);
    assert_eq!(committed.archive.pending_handles.len(), 1);
    validate_production_archive(&store, &committed).expect("archive head validates");

    let restart_snapshot = canwu.snapshot_json().expect("archive restart snapshot");
    assert!(
        from_production_snapshot_json(&restart_snapshot, &[&plugin]).is_err(),
        "archive-bearing restore must not skip provider authentication"
    );
    let mut restarted = from_production_snapshot_json_with_archives(
        &restart_snapshot,
        &[&plugin],
        Arc::new(store.clone()),
        Arc::new(store.clone()),
    )
    .expect("archive phase restart");
    assert_eq!(production_state(&restarted), committed);
    finalize_production_archive_retention(&mut restarted, &store, &receipt)
        .expect("archive retention acknowledgement");
    restarted
        .step_canonical()
        .expect("archive acknowledgement")
        .expect("archive acknowledgement boundary");
    let acknowledged = production_state(&restarted);
    assert!(acknowledged.archive.pending_handles.is_empty());
    assert_eq!(acknowledged.archive.maintenance_receipts.len(), 1);
    validate_production_archive(&store, &acknowledged).expect("acknowledged archive validates");

    let (mut chained, _) = settled_state_for_archive();
    chained.archive = acknowledged.archive.clone();
    // The second commit archives the first commit's receipt, then the
    // execution.
    let prepared_second = chained
        .prepare_production_archive(2, &store)
        .expect("second archive batch");
    assert_eq!(prepared_second.selected_receipts.len(), 1);
    let second_commit = prepared_second
        .store_and_verify(&store)
        .expect("second archive verification");
    let second_root = second_commit.directory_root.clone();
    let mut pending = second_commit.retention;
    pending.phase = ProductionArchiveRetentionPhaseV1::Committed;
    pending.semantic_digest.clear();
    pending.semantic_digest =
        canwu_api::canonical_hash("canwu.production.archive-retention.v1", &pending)
            .expect("pending retention digest");
    chained.archive.directory_root = Some(second_root.clone());
    chained.archive.archived_execution_count += 1;
    chained.archive.archived_receipt_count += 1;
    chained.archive.committed_batch_count += 1;
    chained
        .archive
        .pending_handles
        .insert(pending.handle_id.clone(), pending);
    validate_production_archive(&store, &chained)
        .expect("archive provider should authenticate head, prior chain, and pending objects");
    store.sever_production_archive_prior_chain(&second_root);
    assert!(
        validate_production_archive(&store, &chained).is_err(),
        "restore must reject an archive head whose prior chain was severed"
    );

    let checkpoint = restarted
        .checkpoint_journal()
        .expect("archive checkpoint journal");
    let checkpoint_restored = from_production_checkpoint_journal_with_archives(
        checkpoint,
        &[&plugin],
        Arc::new(store.clone()),
        Arc::new(store.clone()),
    )
    .expect("archive checkpoint restore");
    let replayed = replay_production_from_journal_with_archives(
        &[&plugin],
        &restarted.replay_journal(),
        Arc::new(store.clone()),
        Arc::new(store.clone()),
    )
    .expect("archive journal replay");
    assert_eq!(production_state(&checkpoint_restored), acknowledged);
    assert_eq!(production_state(&replayed), acknowledged);

    store.tamper_production_blob_for_directory(
        acknowledged
            .archive
            .directory_root
            .as_deref()
            .expect("acknowledged archive root"),
    );
    assert!(
        validate_production_archive(&store, &acknowledged).is_err(),
        "archive validation must reject a tampered damage/waste terminal record"
    );
}

#[test]
fn holder_knowledge_cap_rejects_one_more_report_with_bounded_work() {
    let (mut state, holder, first_site, first_facility) = base_state();
    let site_limit = ProductionLimitsV1::canonical().max_reports_per_boundary;
    let mut sites = BTreeSet::from([first_site.clone()]);
    {
        let facility = state
            .facilities
            .get_mut(&first_facility)
            .expect("first cap facility");
        facility.incident_risk_per_mille = 1_000;
        facility.incident_max_severity_per_mille = 1;
    }
    for index in 1..site_limit {
        let site_id =
            ProductionSiteId::new(format!("production:cap-site:{index}")).expect("cap site ID");
        let facility_id = FacilityAssetId::new(format!("production:cap-facility:{index}"))
            .expect("cap facility ID");
        sites.insert(site_id.clone());
        state.sites.insert(
            site_id.clone(),
            ProductionSite {
                id: site_id.clone(),
                holder: holder.clone(),
                place: EntityRef::Territory(TerritoryId::new(1)),
                form: ProductionSiteForm::DistributedWorkshop,
                active: true,
            },
        );
        state.facilities.insert(
            facility_id.clone(),
            FacilityAsset {
                id: facility_id,
                site: site_id,
                generation: 1,
                lifecycle: FacilityLifecycle::Operational,
                condition_per_mille: 1_000,
                capacity: BTreeMap::new(),
                maintenance_evidence: Vec::new(),
                operational_stage_capacity_per_mille: 0,
                incident_risk_per_mille: 1_000,
                incident_max_severity_per_mille: 1,
            },
        );
    }
    state
        .observer_grants
        .values_mut()
        .next()
        .expect("cap observer grant")
        .sites = sites;
    let limit = ProductionLimitsV1::canonical().max_observation_records_per_holder;
    let plugin = ProductionPlugin;
    let mut canwu = Canwu::new_with_plugins(151, scenario_with_production(state), &[&plugin])
        .expect("knowledge cap runtime");
    // Each round applies one operation, which evaluates every facility's
    // certain incident, which marks every site's report dirty.
    for round in 0..17_u64 {
        enqueue_tracked_production_operation(
            &mut canwu,
            &holder,
            9_100 + round,
            &format!("production:cap-driver:create:{round}"),
            ProductionOperation::CreateWorkOrder {
                work_order: work_order(
                    &format!("production:order:cap-driver:{round}"),
                    &holder,
                    &ProcessRevisionId::new("production:household-process:v1").expect("process ID"),
                    &first_site,
                ),
            },
        );
        settle_at_epoch(&mut canwu, "knowledge cap command admission");
        settle_at_epoch(&mut canwu, "knowledge cap boundary");
    }
    assert_eq!(
        canwu
            .knowledge()
            .records
            .get(&holder)
            .expect("holder knowledge")
            .len(),
        limit,
        "the cap must reject rather than append a report"
    );
    assert!(canwu.events().iter().any(|event| {
        event.kind.plugin_identity()
            == Some((PLUGIN_NAME, "canwu.production.report_capacity_rejected.v1"))
    }));
    validate_production_runtime(&canwu).expect("knowledge cap remains restorable");
    let checkpoint = canwu
        .checkpoint_journal()
        .expect("knowledge cap checkpoint");
    let restored = from_production_checkpoint_journal(checkpoint, &[&plugin])
        .expect("knowledge cap checkpoint restore");
    assert_eq!(restored.snapshot(), canwu.snapshot());
}

fn tamper_observer_grant_key(value: &mut serde_json::Value) -> bool {
    match value {
        serde_json::Value::Object(object) => {
            if let Some(serde_json::Value::Object(grants)) = object.get_mut("observer_grants")
                && let Some(first) = grants.keys().next().cloned()
                && let Some(grant) = grants.remove(&first)
            {
                grants.insert("production:observer-grant:forged".to_owned(), grant);
                return true;
            }
            object.values_mut().any(tamper_observer_grant_key)
        }
        serde_json::Value::Array(values) => values.iter_mut().any(tamper_observer_grant_key),
        _ => false,
    }
}

fn tamper_incident_random_value(value: &mut serde_json::Value) -> bool {
    match value {
        serde_json::Value::Object(object) => {
            if object.contains_key("incident_receipts")
                && let Some(serde_json::Value::Object(receipts)) =
                    object.get_mut("incident_receipts")
                && let Some(serde_json::Value::Object(receipt)) = receipts.values_mut().next()
                && let Some(serde_json::Value::Object(random)) = receipt.get_mut("random")
                && let Some(serde_json::Value::Object(trigger)) = random.get_mut("trigger")
                && let Some(value) = trigger.get_mut("value")
            {
                *value = serde_json::json!(999);
                return true;
            }
            object.values_mut().any(tamper_incident_random_value)
        }
        serde_json::Value::Array(values) => values.iter_mut().any(tamper_incident_random_value),
        _ => false,
    }
}

/// Application-owned evidence record that justifies a non-nominal yield.
#[derive(serde::Deserialize, serde::Serialize)]
struct HarvestReportPayload {
    realized_per_mille: u16,
}

struct HarvestReport;

impl DomainRecordType for HarvestReport {
    type Payload = HarvestReportPayload;
    type Class = canwu_api::DomainValueKindClass;

    const NAMESPACE: &'static str = "fixture.harvest";
    const NAME: &'static str = "report";
}

struct HarvestEvidencePlugin;

impl canwu_api::SimulationPlugin for HarvestEvidencePlugin {
    fn name(&self) -> &'static str {
        "fixture-harvest"
    }

    fn version(&self) -> &'static str {
        "1"
    }

    fn semantic_hash(&self) -> &'static str {
        "00000000000000000000000000000000000000000000000000000000000000d1"
    }

    fn register(
        &self,
        registrar: &mut canwu_api::PluginRegistrar<'_>,
    ) -> Result<(), canwu_api::CanwuError> {
        registrar
            .register_record_schema(canwu_api::DomainRecordSchema::for_record::<HarvestReport>())
    }
}

#[test]
fn gap_g14_production_realized_output() {
    let (mut production, holder, _site, facility) = base_state();
    let process_id = ProcessRevisionId::new("production:household-process:v1").expect("process ID");
    {
        let process = production.processes.get_mut(&process_id).expect("process");
        process.max_realized_per_mille = 1_200;
        process.realization_evidence_kinds =
            BTreeSet::from([canwu_api::DomainRecordKind::for_type::<HarvestReport>()]);
        let unit = process.outputs[0].unit.clone();
        process.outputs.push(ProductionOutputSpec {
            resource: ResourceDefinitionRevisionId::new("resource:bran:v1")
                .expect("byproduct resource"),
            unit,
            quantity: 3,
            quality_class: "feed-grade".to_owned(),
        });
    }
    let order = work_order(
        "production:order:realized-output",
        &holder,
        &process_id,
        &production.facilities[&facility].site,
    );
    let order_id = order.id.clone();
    for (id, operation) in [
        (
            "production:realized-output:create",
            ProductionOperation::CreateWorkOrder { work_order: order },
        ),
        (
            "production:realized-output:authorize",
            ProductionOperation::AuthorizeWorkOrder {
                work_order: order_id.clone(),
            },
        ),
    ] {
        production
            .apply_operation(
                &command(&production, &holder, id, operation),
                SimTime::EPOCH,
            )
            .expect("prepare realized-output order");
    }
    let execution = start_execution(
        &mut production,
        &holder,
        &facility,
        &order_id,
        "realized-output",
        PRODUCTION_RUNTIME_ID,
        vec![
            evidence(
                ProductionRequirementKind::LaborCapability,
                "customary-hand-milling",
                1,
            ),
            evidence(
                ProductionRequirementKind::Authorization,
                "household-authority",
                1,
            ),
        ],
        CapacityAllocationState::Reserved,
    )
    .expect("start realized-output execution");
    production
        .apply_operation(
            &command(
                &production,
                &holder,
                "production:realized-output:advance",
                ProductionOperation::AdvanceExecution {
                    execution: execution.clone(),
                    completed_units: 10,
                },
            ),
            SimTime::EPOCH,
        )
        .expect("finish all realized-output work units");
    let running = production.executions[&execution].clone();
    let nominal = running
        .output_requests
        .iter()
        .map(|request| request.quantity)
        .collect::<Vec<_>>();
    assert_eq!(nominal, vec![8, 3]);
    let resource = resource_state_for_execution(&production, &running);
    production.observation_dirty_index.clear();
    production.observation_due_index.clear();

    let harvest = TypedDomainRecordRef::<HarvestReport>::new("harvest:realized-output");
    let realization = DomainRecordVersionRef {
        record: harvest.clone().into_untyped(),
        version: 1,
        established_by: DomainRecordVersionSource::InitialScenario,
    };
    let production_plugin = ProductionPlugin;
    let resource_plugin = ResourcePlugin::default();
    let harvest_plugin = HarvestEvidencePlugin;
    let plugins: [&dyn canwu_api::SimulationPlugin; 3] =
        [&production_plugin, &resource_plugin, &harvest_plugin];
    let start = |production: ProductionState, seed: u64| {
        let harvest_draft = canwu_api::DomainRecordDraft::from_typed(
            harvest.clone(),
            &HarvestReportPayload {
                realized_per_mille: 875,
            },
        )
        .expect("harvest evidence draft");
        let mut scenario = scenario_with_production(production);
        scenario.domain_records.extend(
            resource
                .clone()
                .into_records()
                .expect("resource output root"),
        );
        scenario.domain_records.extend([canwu_api::DomainRecord {
            reference: harvest_draft.reference,
            owner: "fixture-harvest".to_owned(),
            class: canwu_api::DomainRecordClass::Record,
            version: 1,
            lifecycle: canwu_api::DomainRecordLifecycle::Active,
            payload: harvest_draft.payload,
            references: harvest_draft.references,
        }]);
        Canwu::new_with_plugins(seed, scenario, &plugins).expect("realized-output runtime")
    };
    let complete = |per_mille: Option<u16>, evidence: Option<DomainRecordVersionRef>| {
        ProductionOperation::CompleteExecution {
            execution: execution.clone(),
            realized_output_per_mille: per_mille,
            realization_evidence: evidence,
        }
    };
    let quantities = |state: &ProductionState| {
        state.executions[&execution]
            .output_requests
            .iter()
            .map(|request| request.quantity)
            .collect::<Vec<_>>()
    };

    // Canonical command path: each invalid completion is a stable rejected
    // outcome that leaves the nominal output requests untouched.
    let mut canwu = start(production, 214);
    let unavailable = DomainRecordVersionRef {
        version: 2,
        ..realization.clone()
    };
    for (request_id, operation_id, per_mille, evidence, code) in [
        (
            1,
            "production:realized-output:above-bound",
            Some(1_300),
            Some(realization.clone()),
            "value_out_of_range",
        ),
        (
            2,
            "production:realized-output:unevidenced",
            Some(875),
            None,
            "invalid_payload",
        ),
        (
            3,
            "production:realized-output:zero",
            Some(0),
            Some(realization.clone()),
            "value_out_of_range",
        ),
        (
            4,
            "production:realized-output:undeclared-evidence-kind",
            Some(875),
            Some(DomainRecordVersionRef {
                record: production_runtime_reference().into_untyped(),
                version: 1,
                established_by: DomainRecordVersionSource::InitialScenario,
            }),
            "invalid_authority",
        ),
        (
            5,
            "production:realized-output:unavailable-evidence",
            Some(875),
            Some(unavailable),
            "domain_record_not_found",
        ),
    ] {
        enqueue_tracked_production_operation(
            &mut canwu,
            &holder,
            request_id,
            operation_id,
            complete(per_mille, evidence),
        );
        settle_at_epoch(&mut canwu, &format!("{operation_id} command boundary"));
        settle_at_epoch(&mut canwu, &format!("{operation_id} apply boundary"));
        let state = production_state(&canwu);
        let outcome = state
            .operation_outcomes
            .get(&ProductionOperationOutcomeId::new(operation_id).expect("operation ID"))
            .expect("invalid completion outcome");
        assert_eq!(
            outcome.disposition,
            ProductionOperationDisposition::Rejected,
            "{operation_id}"
        );
        assert_eq!(
            outcome.rejection_code.as_deref(),
            Some(code),
            "{operation_id}"
        );
        assert_eq!(
            state.executions[&execution].lifecycle,
            WorkOrderLifecycle::Running
        );
        assert_eq!(quantities(&state), nominal);
    }

    // An evidenced 875 per mille completion floor-scales every output leg in
    // Phase 7 (8 -> 7, 3 -> 2) and persists the ratio and its evidence.
    enqueue_tracked_production_operation(
        &mut canwu,
        &holder,
        6,
        "production:realized-output:complete",
        complete(Some(875), Some(realization.clone())),
    );
    settle_at_epoch(&mut canwu, "realized completion command boundary");
    settle_at_epoch(&mut canwu, "realized completion apply boundary");
    let completed = production_state(&canwu);
    let completed_execution = &completed.executions[&execution];
    assert_eq!(
        completed_execution.lifecycle,
        WorkOrderLifecycle::CompletedPendingOutputSettlement
    );
    assert_eq!(completed_execution.realized_output_per_mille, Some(875));
    assert_eq!(
        completed_execution.realization_evidence.as_ref(),
        Some(&realization)
    );
    assert_eq!(quantities(&completed), vec![7, 2]);

    // Save/load and exact replay reproduce the realized completion.
    let snapshot = canwu.snapshot_json().expect("realized-output snapshot");
    let restored =
        Canwu::from_snapshot_json_with_plugins(&snapshot, &plugins).expect("restored run");
    assert_eq!(production_state(&restored), completed);
    assert_eq!(
        restored.snapshot_json().expect("restored snapshot"),
        snapshot
    );
    let replayed = Canwu::replay_from_journal(&plugins, &canwu.replay_journal())
        .expect("realized-output replay");
    assert_eq!(production_state(&replayed), completed);
    assert_eq!(
        replayed.snapshot_json().expect("replayed snapshot"),
        snapshot
    );

    // Resource conservation: the live completion's output settles through the
    // resource plugin, crediting exactly the realized quantities.
    for boundary in 0..10 {
        settle_at_epoch(&mut canwu, &format!("realized-output boundary {boundary}"));
        if production_state(&canwu)
            .executions
            .get(&execution)
            .is_some_and(|execution| execution.lifecycle == WorkOrderLifecycle::Settled)
        {
            break;
        }
    }
    let settled = production_state(&canwu);
    let settled_execution = &settled.executions[&execution];
    assert_eq!(settled_execution.lifecycle, WorkOrderLifecycle::Settled);
    let (_, resources) = canwu_resource::resource_state(&canwu)
        .expect("resource state query")
        .expect("resource state");
    for (request, outcome) in settled_execution
        .output_requests
        .iter()
        .zip(&settled_execution.output_outcomes)
    {
        assert_eq!(outcome.quantity, request.quantity);
        assert_eq!(
            resources.accounts[&request.account].balance,
            request.quantity
        );
    }
    assert_eq!(quantities(&settled), vec![7, 2]);
    let replayed = Canwu::replay_from_journal(&plugins, &canwu.replay_journal())
        .expect("realized settlement replay");
    assert_eq!(production_state(&replayed), settled);
    assert_eq!(
        canwu_resource::resource_state(&replayed)
            .expect("replayed resource state query")
            .expect("replayed resource state")
            .1,
        resources
    );
}

/// The production and resource roots of one running household execution
/// whose resource output participant is granted and prepared, for a live run
/// of both plugins.
struct LiveCompletionFixture {
    production: ProductionState,
    resource: ResourceState,
    holder: KnowledgeHolderRef,
    execution: ProductionExecutionId,
    acquisition: CompletionLeaseAcquisitionId,
    locked_production: DomainRecordVersionRef,
}

fn live_completion_fixture() -> LiveCompletionFixture {
    let (production, holder, facility, order_id) = live_completion_order();
    let process = production.processes[&production.work_orders[&order_id].process].clone();
    live_completion_fixture_bound(
        production,
        holder,
        &facility,
        &order_id,
        vec![
            evidence(
                ProductionRequirementKind::LaborCapability,
                "customary-hand-milling",
                1,
            ),
            evidence(
                ProductionRequirementKind::Authorization,
                "household-authority",
                1,
            ),
        ],
        technology_binding(process.adoption_required),
        resource_input(&process, "live-completion"),
    )
}

/// The base state with the household work order of
/// [`live_completion_fixture`] created and authorized: the state, its
/// holder, the facility and the order.
fn live_completion_order() -> (
    ProductionState,
    KnowledgeHolderRef,
    FacilityAssetId,
    WorkOrderId,
) {
    let (mut production, holder, _site, facility) = base_state();
    let process_id = ProcessRevisionId::new("production:household-process:v1").expect("process ID");
    let order = work_order(
        "production:order:live-completion",
        &holder,
        &process_id,
        &production.facilities[&facility].site,
    );
    let order_id = order.id.clone();
    for (id, operation) in [
        (
            "production:live-completion:create",
            ProductionOperation::CreateWorkOrder { work_order: order },
        ),
        (
            "production:live-completion:authorize",
            ProductionOperation::AuthorizeWorkOrder {
                work_order: order_id.clone(),
            },
        ),
    ] {
        production
            .apply_operation(
                &command(&production, &holder, id, operation),
                SimTime::EPOCH,
            )
            .expect("prepare live-completion order");
    }
    (production, holder, facility, order_id)
}

/// [`live_completion_fixture`] whose execution of `order_id` binds
/// `evidence`, `technology` and `input`.
fn live_completion_fixture_bound(
    mut production: ProductionState,
    holder: KnowledgeHolderRef,
    facility: &FacilityAssetId,
    order_id: &WorkOrderId,
    evidence: Vec<ProductionEvidenceBinding>,
    technology: TechnologyEvidenceBinding,
    input: ResourceInputBinding,
) -> LiveCompletionFixture {
    let execution = start_execution_bound(
        &mut production,
        &holder,
        facility,
        order_id,
        "live-completion",
        PRODUCTION_RUNTIME_ID,
        evidence,
        technology,
        input,
        CapacityAllocationState::Reserved,
    )
    .expect("start live-completion execution");
    let running = production.executions[&execution].clone();
    let locked_production = running
        .completion_certificate
        .locked_target_versions
        .iter()
        .find_map(|target| match target {
            CompletionLockedTargetV1::ExternalRecord { version }
                if version
                    .record
                    .kind
                    .matches_type::<ProductionRuntimeRecord>() =>
            {
                Some(version.clone())
            }
            _ => None,
        })
        .expect("the certificate locks the production runtime");
    let resource = resource_state_for_execution(&production, &running);
    // The harness builds the resource participant directly; mirror its exact
    // prepared grant in the coordinator and acknowledge its consumption, as
    // the live coordinator does, so the completion lease can close after
    // output with every receipt an archived execution carries.
    let acquisition = running.completion_certificate.acquisition.clone();
    let provider_source = version::<ResourceRuntimeRecord>("resource:runtime:v1");
    let consumed = resource.external_completion_participants.grants[&acquisition]
        .grant
        .clone();
    let mut prepared = consumed.clone();
    prepared.state = CompletionGrantStateV1::Prepared;
    prepared.revision =
        ResourceRevision::new(consumed.revision.get() - 1).expect("prepared grant revision");
    production
        .completion_participant_grants
        .get_mut(&acquisition)
        .expect("coordinator participant mirror")
        .insert(
            canwu_resource::PLUGIN_NAME.to_owned(),
            ProductionCompletionParticipantGrantV1 {
                participant: canwu_resource::PLUGIN_NAME.to_owned(),
                provider_source: provider_source.clone(),
                grant: prepared,
            },
        );
    production
        .apply_completion_ingress(
            &ProductionCompletionIngressV1::AcknowledgeParticipantConsumed {
                acquisition: acquisition.clone(),
                expected_acquisition_revision: production.completion_acquisitions[&acquisition]
                    .revision,
                participant: canwu_resource::PLUGIN_NAME.to_owned(),
                provider_source,
                grant: consumed,
            },
        )
        .expect("coordinator acknowledges the consumed participant");
    production.observation_dirty_index.clear();
    production.observation_due_index.clear();
    LiveCompletionFixture {
        production,
        resource,
        holder,
        execution,
        acquisition,
        locked_production,
    }
}

/// [`live_completion_fixture`] whose execution a restore check accepts
/// whole: what the archive store `store` holds and the technology records
/// `records` the scenario must hold.
struct RestorableCompletionFixture {
    live: LiveCompletionFixture,
    store: TestProductionArchiveStore,
    records: Vec<canwu_api::DomainRecord>,
}

/// [`live_completion_fixture`] with real bodies behind every binding, so
/// that a restore check reads all of them:
///
/// - the two provider evidence bindings name a capability qualification
///   (`customary-hand-milling`) and an asset binding
///   (`household-authority`) of the holder at the site, each with the
///   provider-evidence digest of its exact record;
/// - the technology binding is [`restorable_project_technology`]'s, whose
///   qualification authorizes this holder, site and revision;
/// - the input is bound as in `held_leg_project`: its consumed leg is
///   sealed, hot and an archive candidate, and its consumption and consume
///   outcome are in a hand-built archive commit (revision 1) in `store`.
fn restorable_live_completion_fixture() -> RestorableCompletionFixture {
    let (production, holder, facility, order_id) = live_completion_order();
    let order = &production.work_orders[&order_id];
    let process = production.processes[&order.process].clone();
    let place = production.sites[&order.site].place.clone();
    let (technology, technology_records) = restorable_project_technology(&holder);
    let (evidence, evidence_records) =
        restorable_execution_evidence(&holder, &place, &technology.technique_revision);

    // Seal the leg the resource root will hold for this input, then bind the
    // input to it.
    let mut input = resource_input(&process, "live-completion");
    let mut leg = execution_input_leg(&input, next_execution_start(&production));
    seal_allocation_leg(&mut leg);
    input.allocation_leg = ResourceAllocationLegVersionV1::from(&leg);
    canonicalize_archived_resource_input(&mut input);

    let mut live = live_completion_fixture_bound(
        production,
        holder,
        &facility,
        &order_id,
        evidence,
        technology,
        input.clone(),
    );
    assert_eq!(
        live.resource.allocation_legs.get(&leg.id),
        Some(&leg),
        "the resource root holds the sealed consumed leg"
    );
    let sequence = live.resource.next_admitted_sequence;
    live.resource.next_admitted_sequence = sequence + 1;
    live.resource.terminal_archive_candidates.insert(
        sequence,
        canwu_resource::ResourceTerminalRecordKeyV1::AllocationLeg(leg.id),
    );
    live.resource
        .refresh_hot_terminal_ledger()
        .expect("hot terminal ledger with the consumed leg");
    let store = TestProductionArchiveStore::default();
    archive_resource_input(&mut live.resource, &store, &input);
    live.resource
        .validate()
        .expect("resource root with the archived input");
    RestorableCompletionFixture {
        live,
        store,
        records: technology_records
            .into_iter()
            .chain(evidence_records)
            .collect(),
    }
}

/// Real provider evidence for the household process's two requirements, as
/// the authoritative start check admits it: a capability qualification of
/// `holder` at `place` for `customary-hand-milling` under
/// `technique_revision`, and an asset binding of `holder` at `place` with
/// the `household-authority` capability. Returns the bindings, each with
/// the provider-evidence digest of its exact record, and the two records
/// the scenario must hold.
fn restorable_execution_evidence(
    holder: &KnowledgeHolderRef,
    place: &EntityRef,
    technique_revision: &DomainRecordVersionRef,
) -> (Vec<ProductionEvidenceBinding>, [canwu_api::DomainRecord; 2]) {
    let qualification_id = "technology:canonical-execution-hand-milling";
    let asset_id = "technology:canonical-execution-household-authority";
    let qualification = restorable_technology_record::<canwu_technology::CapabilityQualification>(
        qualification_id,
        &canwu_technology::CapabilityQualificationPayload {
            holder: holder.clone(),
            operator: Some(EntityRef::Person(PersonId::new(1))),
            site: place.clone(),
            revision: technique_revision.clone(),
            operation: "customary-hand-milling".to_owned(),
            reliability_per_mille: 1_000,
            attempts: Vec::new(),
            last_practiced_at: SimTime::EPOCH,
            valid_from: SimTime::EPOCH,
            valid_until: None,
            active: true,
        },
        vec![canwu_api::DomainReference {
            role: "domain".to_owned(),
            target: canwu_api::DomainReferenceTarget::Domain(technique_revision.record.clone()),
        }],
    );
    let asset = restorable_technology_record::<canwu_technology::AssetBinding>(
        asset_id,
        &canwu_technology::AssetBindingPayload {
            owner: holder.clone(),
            site: place.clone(),
            provider_asset: EvidenceRef::DomainRecordVersion(technique_revision.clone()),
            capabilities: vec!["household-authority".to_owned()],
            condition_per_mille: 1_000,
            active: true,
        },
        Vec::new(),
    );
    let binding = |kind: ProductionRequirementKind,
                   capability: &str,
                   version: DomainRecordVersionRef,
                   record: &canwu_api::DomainRecord| {
        ProductionEvidenceBinding {
            kind,
            capability: capability.to_owned(),
            version,
            semantic_digest: canwu_api::canonical_hash(
                "canwu.production.provider-evidence.v1",
                record,
            )
            .expect("provider evidence digest"),
            available_quantity: 1,
        }
    };
    (
        vec![
            binding(
                ProductionRequirementKind::LaborCapability,
                "customary-hand-milling",
                version::<canwu_technology::CapabilityQualification>(qualification_id),
                &qualification,
            ),
            binding(
                ProductionRequirementKind::Authorization,
                "household-authority",
                version::<canwu_technology::AssetBinding>(asset_id),
                &asset,
            ),
        ],
        [qualification, asset],
    )
}

/// The initial scenario record `id` of technology kind `T` with `payload`
/// and `references`, its payload continuation completed.
fn restorable_technology_record<T: DomainRecordType>(
    id: &str,
    payload: &T::Payload,
    references: Vec<canwu_api::DomainReference>,
) -> canwu_api::DomainRecord
where
    T::Payload: serde::Serialize,
{
    let mut payload = serde_json::to_value(payload).expect("technology record payload");
    payload
        .as_object_mut()
        .expect("technology record payload object")
        .insert(
            canwu_api::PAYLOAD_REQUIRED_EVIDENCE_CONTINUATION_FIELD.to_owned(),
            serde_json::to_value(canwu_api::PayloadRequiredEvidenceContinuationV1::completed())
                .expect("technology record continuation"),
        );
    canwu_api::DomainRecord {
        reference: TypedDomainRecordRef::<T>::new(id).into_untyped(),
        owner: canwu_technology::PLUGIN_NAME.to_owned(),
        class: canwu_api::DomainRecordClass::Record,
        version: 1,
        lifecycle: canwu_api::DomainRecordLifecycle::Active,
        payload,
        references,
    }
}

/// Advances to `later`, then advances and completes the fixture's execution
/// there with live tracked commands, half an hour after it started.
fn complete_live_execution(
    canwu: &mut Canwu,
    holder: &KnowledgeHolderRef,
    execution: &ProductionExecutionId,
    later: SimTime,
) {
    canwu
        .settle_boundary(BoundaryRequest::at(later))
        .expect("advance to the completion time");
    enqueue_tracked_production_operation(
        canwu,
        holder,
        1,
        "production:live-completion:advance",
        ProductionOperation::AdvanceExecution {
            execution: execution.clone(),
            completed_units: 10,
        },
    );
    for label in [
        "live advance command boundary",
        "live advance apply boundary",
    ] {
        canwu
            .settle_boundary(BoundaryRequest::at(later))
            .unwrap_or_else(|error| panic!("{label}: {error}"));
    }
    enqueue_tracked_production_operation(
        canwu,
        holder,
        2,
        "production:live-completion:complete",
        ProductionOperation::CompleteExecution {
            execution: execution.clone(),
            realized_output_per_mille: None,
            realization_evidence: None,
        },
    );
}

/// A running execution completed by a live `CompleteExecution` command
/// settles its resource output. Every production record change after the
/// completion lease locked the production runtime (here a live advance and the
/// completion itself) advances that record's version; the output credit cites
/// the production version that proves the completion, never the older locked
/// version, and still settles, conserves, and replays exactly.
#[test]
fn live_completion_settles_output() {
    let LiveCompletionFixture {
        production,
        resource,
        holder,
        execution,
        acquisition,
        locked_production,
    } = live_completion_fixture();
    let mut scenario = scenario_with_production(production);
    scenario
        .domain_records
        .extend(resource.into_records().expect("resource output root"));
    let production_plugin = ProductionPlugin;
    let resource_plugin = ResourcePlugin::default();
    let plugins: [&dyn canwu_api::SimulationPlugin; 2] = [&production_plugin, &resource_plugin];
    let mut canwu =
        Canwu::new_with_plugins(216, scenario, &plugins).expect("live-completion runtime");
    let later = SimTime::from_minutes(30);
    complete_live_execution(&mut canwu, &holder, &execution, later);
    // Settle the output, then let the resource participant and the
    // production coordinator close the completion lease.
    for boundary in 0..12 {
        canwu
            .settle_boundary(BoundaryRequest::at(later))
            .unwrap_or_else(|error| panic!("live completion boundary {boundary}: {error}"));
        if production_state(&canwu).completion_acquisitions[&acquisition].state
            == canwu_resource::CompletionLeaseAcquisitionStateV1::Released
        {
            break;
        }
    }
    let settled = production_state(&canwu);
    let settled_execution = &settled.executions[&execution];
    assert_eq!(settled_execution.lifecycle, WorkOrderLifecycle::Settled);
    let output_source = settled_execution
        .output_source
        .clone()
        .expect("settled output pins its production source");
    assert_eq!(output_source.record, locked_production.record);
    assert!(
        output_source.version > locked_production.version,
        "the credit cites the completed production version, not the locked one"
    );
    assert!(settled.archive_due_index.contains(&execution));
    let (_, resources) = canwu_resource::resource_state(&canwu)
        .expect("resource state query")
        .expect("resource state");
    assert_eq!(
        resources
            .external_completion_participants
            .participant(&acquisition)
            .map(|participant| participant.grant.state),
        Some(CompletionGrantStateV1::Completed)
    );
    assert_eq!(
        settled_execution.output_outcomes.len(),
        settled_execution.output_requests.len()
    );
    let mut credited = 0_u128;
    for (request, outcome) in settled_execution
        .output_requests
        .iter()
        .zip(&settled_execution.output_outcomes)
    {
        assert_eq!(outcome.status, ResourceOperationStatus::Applied);
        assert_eq!(outcome.quantity, request.quantity);
        assert_eq!(outcome.exact_evidence, vec![output_source.clone()]);
        assert_eq!(
            resources.accounts[&request.account].balance,
            request.quantity
        );
        credited += u128::from(request.quantity);
    }
    assert_eq!(resources.conservation.admitted_production, credited);
    resources.validate().expect("conserved resource state");

    let snapshot = canwu.snapshot_json().expect("live-completion snapshot");
    let restored =
        Canwu::from_snapshot_json_with_plugins(&snapshot, &plugins).expect("restored run");
    assert_eq!(production_state(&restored), settled);
    assert_eq!(
        restored.snapshot_json().expect("restored snapshot"),
        snapshot
    );
    let replayed = Canwu::replay_from_journal(&plugins, &canwu.replay_journal())
        .expect("live-completion replay");
    assert_eq!(production_state(&replayed), settled);
    assert_eq!(
        canwu_resource::resource_state(&replayed)
            .expect("replayed resource state query")
            .expect("replayed resource state")
            .1,
        resources
    );
    assert_eq!(
        replayed.snapshot_json().expect("replayed snapshot"),
        snapshot
    );
}

/// Downstream gap G-77: the outcomes of a live completion cite production
/// versions the production root supersedes within the instant (the output
/// credit cites the version its dispatch pinned). A continuation checkpoint
/// taken at any boundary of the completion, while those outcomes are hot,
/// restores, validates, and continues exactly as the run it was taken from,
/// which seals after every boundary.
#[test]
fn continuation_checkpoints_through_a_live_completion_restore_and_continue_exactly() {
    let LiveCompletionFixture {
        production,
        resource,
        holder,
        execution,
        locked_production,
        ..
    } = live_completion_fixture();
    let mut scenario = scenario_with_production(production);
    scenario
        .domain_records
        .extend(resource.into_records().expect("resource output root"));
    let production_plugin = ProductionPlugin;
    let resource_plugin = ResourcePlugin::default();
    let plugins: [&dyn canwu_api::SimulationPlugin; 2] = [&production_plugin, &resource_plugin];
    let mut canwu =
        Canwu::new_with_plugins(216, scenario, &plugins).expect("live-completion runtime");
    let later = SimTime::from_minutes(30);
    complete_live_execution(&mut canwu, &holder, &execution, later);
    let mut run = canwu.into_compacted().expect("compact run");
    // The completion, its output, the participant's completion, and the
    // lease's release all settle at `later`.
    let steps = [later; 12];
    let mut cuts = Vec::new();
    for (index, at) in steps.iter().enumerate() {
        run.settle_boundary(BoundaryRequest::at(*at))
            .unwrap_or_else(|error| panic!("boundary {index}: {error}"));
        run.seal_evidence().expect("the settled history seals");
        cuts.push(
            run.continuation_checkpoint()
                .unwrap_or_else(|error| panic!("checkpoint {index}: {error}")),
        );
    }
    let settled = compact_production_state(&run);
    let output_source = settled.executions[&execution]
        .output_source
        .clone()
        .expect("settled output pins its production source");
    assert!(
        output_source.record == locked_production.record
            && run
                .current_domain_record_version(&output_source.record)
                .expect("production version query")
                .is_some_and(|current| current.version > output_source.version),
        "the credit cites a production version the root has superseded"
    );
    let end = (
        run.checkpoint_hash(),
        run.authoritative_state_hash().expect("state hash"),
    );
    for (index, (checkpoint, hash)) in cuts.into_iter().enumerate() {
        let mut restored = canwu_api::CompactedCanwu::from_continuation_checkpoint_verified(
            checkpoint, &hash, &plugins,
        )
        .unwrap_or_else(|error| panic!("checkpoint {index} restores: {error}"));
        canwu_resource::validate_resource_runtime(&restored)
            .unwrap_or_else(|error| panic!("checkpoint {index} validates: {error}"));
        for at in &steps[index + 1..] {
            restored
                .settle_boundary(BoundaryRequest::at(*at))
                .unwrap_or_else(|error| panic!("checkpoint {index} continues: {error}"));
            restored.seal_evidence().expect("the restored run seals");
        }
        assert_eq!(
            (
                restored.checkpoint_hash(),
                restored.authoritative_state_hash().expect("state hash"),
            ),
            end,
            "the run restored from checkpoint {index} continues exactly"
        );
    }
}

/// Downstream gap G-75: a completion lease reserves its holder's report, and
/// the holder's report grant here has no observation head, so there is
/// nothing to report from. The participant archives without the report once
/// it completes, and the report system neither keeps the grant dirty nor
/// wakes itself: later boundaries leave the resource root as it is.
#[test]
fn a_completion_whose_report_grant_has_no_head_archives_its_participant_and_stays_quiet() {
    let LiveCompletionFixture {
        production,
        resource,
        holder,
        execution,
        acquisition,
        ..
    } = live_completion_fixture();
    assert!(
        resource.observation_heads.is_empty()
            && resource
                .completion_report_reservations
                .contains_key(&acquisition),
        "the lease reserves a report on a grant with no observation head"
    );
    let mut scenario = scenario_with_production(production);
    scenario
        .domain_records
        .extend(resource.into_records().expect("resource output root"));
    let production_plugin = ProductionPlugin;
    let resource_plugin = ResourcePlugin::default();
    let plugins: [&dyn canwu_api::SimulationPlugin; 2] = [&production_plugin, &resource_plugin];
    let mut canwu =
        Canwu::new_with_plugins(216, scenario, &plugins).expect("live-completion runtime");
    let later = SimTime::from_minutes(30);
    complete_live_execution(&mut canwu, &holder, &execution, later);
    for boundary in 0..12 {
        canwu
            .settle_boundary(BoundaryRequest::at(later))
            .unwrap_or_else(|error| panic!("live completion boundary {boundary}: {error}"));
    }
    let (record, resources) = canwu_resource::resource_state(&canwu)
        .expect("resource state query")
        .expect("resource state");
    assert_eq!(
        resources
            .external_completion_participants
            .participant(&acquisition)
            .map(|participant| participant.grant.state),
        Some(CompletionGrantStateV1::Completed)
    );
    assert!(
        resources.completion_report_reservations.is_empty()
            && resources.completion_report_ready.is_empty()
            && resources.report_dirty_grants.is_empty(),
        "the reserved report is given up and the grant is not left dirty"
    );
    assert!(
        resources
            .terminal_archive_candidates
            .values()
            .any(|key| *key
                == canwu_resource::ResourceTerminalRecordKeyV1::ExternalCompletionParticipant(
                    acquisition.clone()
                )),
        "the completed participant is an archive candidate"
    );
    assert!(
        !canwu.pending_ingress().any(|ingress| matches!(
            &ingress.payload,
            canwu_api::IngressPayload::Plugin { packet_type, .. }
                if packet_type == canwu_resource::RESOURCE_REPORT_WAKE_INGRESS
        )),
        "no report wake is queued"
    );
    // A quiet hour and a day later rewrite nothing.
    for minutes in [90, 30 + 24 * 60] {
        canwu
            .settle_boundary(BoundaryRequest::at(SimTime::from_minutes(minutes)))
            .expect("a later boundary settles");
    }
    assert_eq!(
        canwu
            .domain_record(&record.reference)
            .expect("resource live root")
            .version,
        record.version,
        "later boundaries leave the resource root as it is"
    );
}

/// Settles one boundary at the run's current time.
fn settle_here(canwu: &mut Canwu, label: &str) {
    let at = canwu.time();
    canwu
        .settle_boundary(BoundaryRequest::at(at))
        .unwrap_or_else(|error| panic!("{label}: {error}"));
}

/// The whole resource root `canwu` holds.
fn whole_resource_state(canwu: &Canwu) -> ResourceState {
    canwu_resource::resource_state(canwu)
        .expect("resource state query")
        .expect("resource state")
        .1
}

/// Restores `canwu` from its snapshot and replays its journal, each with
/// every restore check, and compares both with the run.
fn assert_exact_restore_and_replay(
    canwu: &Canwu,
    plugins: &[&dyn canwu_api::SimulationPlugin],
    store: &TestProductionArchiveStore,
    label: &str,
) {
    let snapshot = canwu.snapshot_json().expect("snapshot");
    let restored = from_production_snapshot_json_with_archives(
        &snapshot,
        plugins,
        Arc::new(store.clone()),
        Arc::new(store.clone()),
    )
    .unwrap_or_else(|error| panic!("{label} restores: {error}"));
    assert_eq!(
        restored.snapshot_json().expect("restored snapshot"),
        snapshot,
        "{label}"
    );
    let replayed = replay_production_from_journal_with_archives(
        plugins,
        &canwu.replay_journal(),
        Arc::new(store.clone()),
        Arc::new(store.clone()),
    )
    .unwrap_or_else(|error| panic!("{label} replays: {error}"));
    assert_eq!(
        replayed.snapshot_json().expect("replayed snapshot"),
        snapshot,
        "{label}"
    );
}

/// Queues one batch command with each named operation under its operation ID.
/// The batch names no expected revision, so each item is judged by the root
/// as it stands when it settles, and a rejected item is recorded.
fn enqueue_production_batch(
    canwu: &mut Canwu,
    holder: &KnowledgeHolderRef,
    request_id: u64,
    items: Vec<(&str, ProductionOperation)>,
) {
    let batch = ProductionBatchEnvelopeV1 {
        holder: holder.clone(),
        scope: None,
        expected_runtime_revision: None,
        items: items
            .into_iter()
            .map(|(operation_id, operation)| ProductionBatchItemV1 {
                operation_id: ProductionOperationOutcomeId::new(operation_id)
                    .expect("operation ID"),
                operation,
            })
            .collect(),
    };
    // Each command already waiting for this boundary settles first and
    // advances the revision by one.
    let waiting = canwu
        .pending_ingress()
        .filter(|record| matches!(&record.payload, canwu_api::IngressPayload::Command { .. }))
        .count();
    let revision = canwu.revision() + u64::try_from(waiting).expect("waiting commands");
    canwu
        .enqueue_command(
            canwu.time(),
            0,
            CommandRequest::new(
                CommandRequestId::new(request_id),
                revision,
                CommandEnvelope::new(
                    Issuer::Actor(PersonId::new(1)),
                    Command::Plugin {
                        plugin: canwu_production::PLUGIN_NAME.to_owned(),
                        command: PRODUCTION_BATCH_COMMAND.to_owned(),
                        payload: serde_json::to_value(batch).expect("batch payload"),
                    },
                )
                .at_time(canwu.time()),
            ),
        )
        .expect("tracked batch command");
}

/// The completion step the host application may send itself for `execution`.
fn host_completion(execution: &ProductionExecution) -> ResourceCompletionOperationV1 {
    ResourceCompletionOperationV1::CompleteExternalParticipant(
        CompleteExternalCompletionParticipantGrantV1 {
            acquisition: execution.completion_certificate.acquisition.clone(),
            operation_key: execution.completion_certificate.operation_key.clone(),
        },
    )
}

/// Asserts that the completion lease of an ended `execution` closed on both
/// sides and closed once: the lease is released and the execution is on the
/// archive list, no unit, lock, open participant, or reserved report is
/// left, and each participant recorded one completion.
fn assert_lease_closed_once(canwu: &Canwu, execution: &ProductionExecutionId, label: &str) {
    let production = production_state(canwu);
    let ended = &production.executions[execution];
    let acquisition = &ended.completion_certificate.acquisition;
    assert_eq!(
        production.completion_acquisitions[acquisition].state,
        canwu_resource::CompletionLeaseAcquisitionStateV1::Released,
        "{label}"
    );
    assert!(production.archive_due_index.contains(execution), "{label}");
    assert_eq!(production.completion_reserved_units, 0, "{label}");
    assert!(production.completion_target_locks.is_empty(), "{label}");
    let completed = production
        .completion_receipts
        .values()
        .filter(|receipt| {
            receipt.acquisition == *acquisition
                && receipt.action == canwu_resource::CompletionLeaseReceiptActionV1::Completed
        })
        .count();
    assert_eq!(completed, 2, "{label}: one completion per participant");
    let resources = whole_resource_state(canwu);
    let participants = &resources.external_completion_participants;
    assert_eq!(
        participants
            .participant(acquisition)
            .map(|participant| participant.grant.state),
        Some(CompletionGrantStateV1::Completed),
        "{label}"
    );
    assert!(participants.grants.is_empty(), "{label}");
    assert!(participants.target_locks.is_empty(), "{label}");
    assert_eq!(participants.reserved_units, 0, "{label}");
    assert!(
        resources.completion_report_reservations.is_empty(),
        "{label}"
    );
}

/// Downstream gap G-164: cancelling a running execution completes its
/// resource participant, which frees the holder's open lease, its units, its
/// locks, and its reserved report. The lease then closes and the execution
/// archives. No output is credited. Every boundary on the way restores and
/// replays, and a run sealed after each of them stays the same run.
#[test]
fn a_cancelled_running_execution_closes_its_lease_and_archives() {
    let RestorableCompletionFixture {
        live:
            LiveCompletionFixture {
                production,
                resource,
                holder,
                execution,
                acquisition,
                ..
            },
        store,
        records,
    } = restorable_live_completion_fixture();
    let order = production.executions[&execution].work_order.clone();
    let mut scenario = scenario_with_production(production);
    scenario
        .domain_records
        .extend(resource.into_records().expect("resource output root"));
    scenario.domain_records.extend(records);
    let production_plugin = ProductionPlugin;
    let resource_plugin = ResourcePlugin::default();
    let technology_plugin = canwu_technology::TechnologyPlugin;
    let plugins: [&dyn canwu_api::SimulationPlugin; 3] =
        [&production_plugin, &resource_plugin, &technology_plugin];
    let mut canwu = Canwu::new_with_plugins(264, scenario, &plugins).expect("running execution");
    canwu.set_plugin_archive_object_provider(Arc::new(store.clone()));
    let running = whole_resource_state(&canwu);
    assert!(
        running
            .external_completion_participants
            .grants
            .contains_key(&acquisition)
            && running.external_completion_participants.reserved_units > 0
            && !running
                .external_completion_participants
                .target_locks
                .is_empty()
            && running
                .completion_report_reservations
                .contains_key(&acquisition),
        "the running execution holds a lease, units, locks, and a report"
    );

    let at = SimTime::from_minutes(30);
    canwu
        .settle_boundary(BoundaryRequest::at(at))
        .expect("advance to the cancel");
    enqueue_tracked_production_operation(
        &mut canwu,
        &holder,
        1,
        "production:live-completion:cancel",
        ProductionOperation::CancelWorkOrder { work_order: order },
    );
    let mut sealed = canwu.fork().into_compacted().expect("compact run");
    let mut waited_for_the_resource_participant = false;
    // The command, the cancel, the participant's completion, and its
    // acknowledgement each settle in their own boundary.
    for boundary in 0..4 {
        settle_here(&mut canwu, "cancel boundary");
        sealed
            .settle_boundary(BoundaryRequest::at(at))
            .unwrap_or_else(|error| panic!("sealed cancel boundary {boundary}: {error}"));
        assert_eq!(
            sealed.checkpoint_hash(),
            canwu.checkpoint_hash(),
            "boundary {boundary}"
        );
        sealed.seal_evidence().expect("the settled history seals");
        assert_exact_restore_and_replay(
            &canwu,
            &plugins,
            &store,
            &format!("cancel boundary {boundary}"),
        );
        let state = production_state(&canwu);
        if state.executions[&execution].lifecycle == WorkOrderLifecycle::Cancelled
            && state.completion_acquisitions[&acquisition].state
                == canwu_resource::CompletionLeaseAcquisitionStateV1::Activated
        {
            waited_for_the_resource_participant = true;
            assert!(
                state.archive_due_index.is_empty(),
                "a cancelled execution with an open lease cannot archive yet"
            );
        }
    }
    assert!(waited_for_the_resource_participant);
    assert_lease_closed_once(&canwu, &execution, "cancelled execution");
    let resources = whole_resource_state(&canwu);
    assert!(
        production_state(&canwu).executions[&execution]
            .output_requests
            .iter()
            .all(|output| resources.accounts[&output.account].balance == 0)
            && resources.conservation.admitted_production == 0,
        "a cancelled execution credits nothing"
    );

    let prepared = production_state(&canwu)
        .prepare_production_archive(1, &store)
        .expect("the cancelled execution prepares for the archive");
    enqueue_production_archive(&mut canwu, &prepared, &store)
        .expect("enqueue the production archive");
    settle_here(&mut canwu, "production archive boundary");
    let archived = production_state(&canwu);
    assert!(archived.executions.is_empty());
    assert_eq!(archived.archive.archived_execution_count, 1);
    validate_production_archive(&store, &archived).expect("archive head validates");
    assert_exact_restore_and_replay(&canwu, &plugins, &store, "archived cancel");
}

/// Downstream gap G-164: a host application on 0.33.0 completes the resource
/// participant of a cancelled execution itself. Whether that completion
/// settles before the cancel, in the boundary after it with production's
/// own, or later, the lease closes once and the execution archives.
#[test]
fn a_host_completion_around_a_cancel_closes_the_lease_once() {
    // The number of boundaries the cancel settles before the host sends its
    // completion; `None` sends it, and settles it, before the cancel.
    for sent_after in [None, Some(1), Some(2), Some(3), Some(4)] {
        let label = format!("host completion sent after {sent_after:?}");
        let LiveCompletionFixture {
            production,
            resource,
            holder,
            execution,
            ..
        } = live_completion_fixture();
        let running = production.executions[&execution].clone();
        let mut scenario = scenario_with_production(production);
        scenario
            .domain_records
            .extend(resource.into_records().expect("resource output root"));
        let production_plugin = ProductionPlugin;
        let resource_plugin = ResourcePlugin::default();
        let store = TestProductionArchiveStore::default();
        let mut canwu =
            Canwu::new_with_plugins(265, scenario, &[&production_plugin, &resource_plugin])
                .expect("running execution");
        canwu.set_plugin_archive_object_provider(Arc::new(store.clone()));
        let at = SimTime::from_minutes(30);
        canwu
            .settle_boundary(BoundaryRequest::at(at))
            .expect("advance to the cancel");
        if sent_after.is_none() {
            enqueue_resource_completion_operation(&mut canwu, at, &host_completion(&running))
                .expect("host completion before the cancel");
            // The completion settles, and production refuses its
            // acknowledgement: the execution still runs.
            for _ in 0..3 {
                settle_here(&mut canwu, &label);
            }
            let state = production_state(&canwu);
            assert_eq!(
                state.executions[&execution].lifecycle,
                WorkOrderLifecycle::Running
            );
            assert!(
                whole_resource_state(&canwu)
                    .external_completion_participants
                    .grants
                    .is_empty()
            );
        }
        enqueue_production_batch(
            &mut canwu,
            &holder,
            1,
            vec![(
                "production:live-completion:cancel",
                ProductionOperation::CancelWorkOrder {
                    work_order: running.work_order.clone(),
                },
            )],
        );
        for boundary in 1..=8 {
            settle_here(&mut canwu, &label);
            if sent_after == Some(boundary) {
                enqueue_resource_completion_operation(&mut canwu, at, &host_completion(&running))
                    .expect("host completion after the cancel");
            }
        }
        assert_eq!(
            production_state(&canwu).executions[&execution].lifecycle,
            WorkOrderLifecycle::Cancelled,
            "{label}"
        );
        assert_lease_closed_once(&canwu, &execution, &label);
        let prepared = production_state(&canwu)
            .prepare_production_archive(1, &store)
            .unwrap_or_else(|error| panic!("{label} prepares for the archive: {error}"));
        enqueue_production_archive(&mut canwu, &prepared, &store).expect("enqueue the archive");
        settle_here(&mut canwu, &label);
        assert_eq!(
            production_state(&canwu).archive.archived_execution_count,
            1,
            "{label}"
        );
    }
}

/// Downstream gap G-164: a cancel that settles in any boundary of a
/// completion, that of the completion, the output credit, its
/// acknowledgement, or a later one, is a recorded rejection. The output is
/// credited once and the lease closes once.
#[test]
fn a_cancel_in_any_boundary_of_a_completion_is_rejected() {
    for sent_after in 0..=7 {
        let label = format!("cancel sent {sent_after} boundaries after the completion");
        let LiveCompletionFixture {
            production,
            resource,
            holder,
            execution,
            ..
        } = live_completion_fixture();
        let order = production.executions[&execution].work_order.clone();
        let mut scenario = scenario_with_production(production);
        scenario
            .domain_records
            .extend(resource.into_records().expect("resource output root"));
        let production_plugin = ProductionPlugin;
        let resource_plugin = ResourcePlugin::default();
        let store = TestProductionArchiveStore::default();
        let mut canwu =
            Canwu::new_with_plugins(266, scenario, &[&production_plugin, &resource_plugin])
                .expect("running execution");
        canwu.set_plugin_archive_object_provider(Arc::new(store.clone()));
        complete_live_execution(&mut canwu, &holder, &execution, SimTime::from_minutes(30));
        for boundary in 0..12 {
            if boundary == sent_after {
                enqueue_production_batch(
                    &mut canwu,
                    &holder,
                    3,
                    vec![(
                        "production:live-completion:cancel",
                        ProductionOperation::CancelWorkOrder {
                            work_order: order.clone(),
                        },
                    )],
                );
            }
            settle_here(&mut canwu, &label);
        }
        let state = production_state(&canwu);
        let settled = &state.executions[&execution];
        assert_eq!(settled.lifecycle, WorkOrderLifecycle::Settled, "{label}");
        let cancel = &state.operation_outcomes[&ProductionOperationOutcomeId::new(
            "production:live-completion:cancel",
        )
        .expect("operation ID")];
        assert_eq!(
            cancel.disposition,
            ProductionOperationDisposition::Rejected,
            "{label}"
        );
        let resources = whole_resource_state(&canwu);
        for output in &settled.output_requests {
            assert_eq!(
                resources.accounts[&output.account].balance, output.quantity,
                "{label}"
            );
        }
        assert_lease_closed_once(&canwu, &execution, &label);
        state
            .prepare_production_archive(1, &store)
            .unwrap_or_else(|error| panic!("{label} prepares for the archive: {error}"));
    }
}

/// Downstream gap G-164: a root carried into a new run lists for the archive
/// only ended executions whose lease is released. The host finishes any
/// other: with one `CompleteExternalParticipant` while the resource
/// participant is consumed, or, when it completed before the root was
/// carried, with one `AcknowledgeParticipantCompleted`, because the same
/// completion sent again brings no acknowledgement.
#[test]
fn a_carried_cancelled_execution_archives_once_its_lease_closes() {
    for completed_before in [false, true] {
        let label = format!("participant completed before the carry: {completed_before}");
        let LiveCompletionFixture {
            mut production,
            mut resource,
            holder,
            execution,
            acquisition,
            ..
        } = live_completion_fixture();
        let running = production.executions[&execution].clone();
        production
            .apply_operation(
                &command(
                    &production,
                    &holder,
                    "production:live-completion:cancel",
                    ProductionOperation::CancelWorkOrder {
                        work_order: running.work_order.clone(),
                    },
                ),
                SimTime::EPOCH,
            )
            .expect("cancel the running execution");
        if completed_before {
            let completed = resource
                .apply_operation(&ResourceOperationRequestV1::Completion(host_completion(
                    &running,
                )))
                .expect("complete the participant");
            assert_eq!(completed.status, ResourceOperationStatus::Applied);
        }
        let mut scenario = scenario_with_production(production);
        scenario
            .domain_records
            .extend(resource.into_records().expect("resource output root"));
        let production_plugin = ProductionPlugin;
        let resource_plugin = ResourcePlugin::default();
        let store = TestProductionArchiveStore::default();
        let mut canwu =
            Canwu::new_with_plugins(267, scenario, &[&production_plugin, &resource_plugin])
                .expect("carried run");
        canwu.set_plugin_archive_object_provider(Arc::new(store.clone()));
        assert!(
            production_state(&canwu).archive_due_index.is_empty(),
            "{label}: the open lease keeps the execution off the archive list"
        );
        if completed_before {
            enqueue_production_completion_operation(
                &mut canwu,
                SimTime::EPOCH,
                &ProductionCompletionIngressV1::AcknowledgeParticipantCompleted {
                    acquisition,
                    participant: canwu_resource::PLUGIN_NAME.to_owned(),
                },
            )
            .expect("host acknowledgement");
        } else {
            enqueue_resource_completion_operation(
                &mut canwu,
                SimTime::EPOCH,
                &host_completion(&running),
            )
            .expect("host completion");
        }
        for _ in 0..3 {
            settle_here(&mut canwu, &label);
        }
        assert_lease_closed_once(&canwu, &execution, &label);
        production_state(&canwu)
            .prepare_production_archive(1, &store)
            .unwrap_or_else(|error| panic!("{label} prepares for the archive: {error}"));
    }
}

/// A live run in which one holder starts and cancels numbered jobs: an
/// input-free process, one authorized work order and one output account per
/// job, and a run budget that holds every job's completion units at once, so
/// that only the bound on a holder's open leases limits it.
struct NumberedJobs {
    canwu: Canwu,
    store: TestProductionArchiveStore,
    holder: KnowledgeHolderRef,
    facility: FacilityAssetId,
    process: ProcessRevision,
    technology: TechnologyEvidenceBinding,
    recipe: CompletionCapacityRecipeV1,
    /// The last command request ID used.
    request_id: u64,
}

impl NumberedJobs {
    fn new(seed: u64, count: usize) -> Self {
        let (mut production, holder, _, facility) = base_state();
        let process_id =
            ProcessRevisionId::new("production:household-process:v1").expect("process ID");
        {
            let process = production.processes.get_mut(&process_id).expect("process");
            process.requirements.clear();
            process.inputs.clear();
        }
        let process = production.processes[&process_id].clone();
        production.observer_grants.clear();
        let asset = production.facilities.get_mut(&facility).expect("facility");
        asset.capacity.insert("bench".to_owned(), 2);
        let site = asset.site.clone();
        for job in 0..count {
            let order = Self::order(job);
            for (id, operation) in [
                (
                    format!("production:numbered:create-{job:02}"),
                    ProductionOperation::CreateWorkOrder {
                        work_order: work_order(order.as_str(), &holder, &process_id, &site),
                    },
                ),
                (
                    format!("production:numbered:authorize-{job:02}"),
                    ProductionOperation::AuthorizeWorkOrder { work_order: order },
                ),
            ] {
                production
                    .apply_operation(
                        &command(&production, &holder, &id, operation),
                        SimTime::EPOCH,
                    )
                    .expect("prepare a numbered work order");
            }
        }
        let recipe = CompletionCapacityRecipeV1 {
            receipts: MAX_COMPLETION_RECEIPTS_PER_LIFECYCLE,
            mutations: 4,
            reports_per_holder: 1,
            holders: 1,
            bytes: 4_096,
        };
        let units = recipe.canonical_units().expect("recipe units");
        let budget = RunBudgetRevisionV1 {
            revision: ResourceRevision::INITIAL,
            total_completion_units: units
                .saturating_mul(u64::try_from(count).expect("job count") + 1),
            shared_pending_slots: 0,
            partitions: vec![CompletionCapacityPartitionV1 {
                authority: holder.clone(),
                operation_namespace: PRODUCTION_COMPLETION_OPERATION_NAMESPACE.to_owned(),
                guaranteed_units: units,
                reserved_pending_slots: 2,
                maximum_burst_units: units,
                request_token_capacity: 2,
                request_token_refill_minutes: 1,
                reacquire_cooldown_minutes: 1,
                root_acquisition_cap_per_sim_time: 2,
                guaranteed_max_wait_boundaries: 4,
            }],
            semantic_digest: String::new(),
        }
        .seal()
        .expect("run budget");
        production.production_run_budget = Some(budget.clone());
        let mut resource = ResourceState::empty(ResourceLimitsV1::canonical()).expect("resource");
        resource
            .install_run_budget(budget)
            .expect("resource run budget");
        resource
            .install_report_grant(ResourceReportGrantV1 {
                id: ResourceReportGrantId::new("resource:numbered-report")
                    .expect("report grant ID"),
                holder: holder.clone(),
                scope: ResourceScopeId::new("resource:numbered-report-scope")
                    .expect("report scope ID"),
                accounts: BTreeSet::new(),
                demands: BTreeSet::new(),
                include_transfer_details: false,
                confidence_per_mille: 1_000,
                cadence_minutes: 60,
                delay_minutes: 0,
            })
            .expect("completion report grant");
        resource.report_dirty_grants.clear();
        let output = &process.outputs[0];
        resource
            .install_unit(ResourceUnitRevision {
                id: output.unit.clone(),
                revision: ResourceRevision::INITIAL,
                symbol: "u".to_owned(),
                scale_numerator: 1,
                scale_denominator: 1,
                semantic_digest: format!("{:064x}", 1),
            })
            .expect("output unit");
        resource
            .install_definition(ResourceDefinitionRevision {
                id: output.resource.clone(),
                resource: ResourceDefinitionId::new("resource:numbered-definition")
                    .expect("definition ID"),
                revision: ResourceRevision::INITIAL,
                canonical_unit: output.unit.clone(),
                quality: ResourceQualityId::new("resource:numbered-quality").expect("quality"),
                scope: ResourceScopeId::new("resource:numbered-scope").expect("scope"),
                effective_from: SimTime::EPOCH,
                effective_until: None,
                process_suitability: BTreeSet::new(),
                semantic_digest: format!("{:064x}", 100),
            })
            .expect("output definition");
        for job in 0..count {
            let id = Self::account(job);
            resource.accounts.insert(
                id.clone(),
                ResourceAccount {
                    id,
                    revision: resource_revision(),
                    custodian: holder.clone(),
                    resource_revision: output.resource.clone(),
                    unit_revision: output.unit.clone(),
                    balance: 0,
                    capacity: None,
                    protected_floor_policy: None,
                    closed: false,
                    place_scope: None,
                },
            );
        }
        resource.refresh_custodian_index();
        let (technology, records) = restorable_project_technology(&holder);
        let mut scenario = scenario_with_production(production);
        scenario
            .domain_records
            .extend(resource.into_records().expect("resource root"));
        scenario.domain_records.extend(records);
        let store = TestProductionArchiveStore::default();
        let mut canwu = Canwu::new_with_plugins(
            seed,
            scenario,
            &[
                &ProductionPlugin,
                &ResourcePlugin::default(),
                &canwu_technology::TechnologyPlugin,
            ],
        )
        .expect("numbered-job run");
        canwu.set_plugin_archive_object_provider(Arc::new(store.clone()));
        Self {
            canwu,
            store,
            holder,
            facility,
            process,
            technology,
            recipe,
            request_id: 0,
        }
    }

    fn order(job: usize) -> WorkOrderId {
        WorkOrderId::new(format!("production:order:numbered-{job:02}")).expect("work order ID")
    }

    fn execution(job: usize) -> ProductionExecutionId {
        ProductionExecutionId::new(format!("production:execution:numbered-{job:02}"))
            .expect("execution ID")
    }

    fn account(job: usize) -> ResourceAccountId {
        ResourceAccountId::new(format!("resource:numbered-account:{job:02}")).expect("account ID")
    }

    /// Settles one boundary `minutes` after the epoch.
    fn advance_to(&mut self, minutes: usize) {
        let at = SimTime::from_minutes(i64::try_from(minutes).expect("minutes"));
        self.canwu
            .settle_boundary(BoundaryRequest::at(at))
            .expect("advance the numbered-job run");
    }

    /// Applies one tracked production command.
    fn apply(&mut self, operation_id: &str, operation: ProductionOperation) {
        self.request_id += 1;
        enqueue_tracked_production_operation(
            &mut self.canwu,
            &self.holder,
            self.request_id,
            operation_id,
            operation,
        );
        settle_here(&mut self.canwu, operation_id);
        settle_here(&mut self.canwu, operation_id);
        let state = production_state(&self.canwu);
        let outcome = &state.operation_outcomes
            [&ProductionOperationOutcomeId::new(operation_id).expect("operation ID")];
        assert_eq!(
            outcome.disposition,
            ProductionOperationDisposition::Applied,
            "{operation_id}: {:?}",
            outcome.rejection_message
        );
    }

    /// Takes a completion lease for `job` and starts it, at the run's
    /// current time.
    fn start(&mut self, job: usize) {
        let suffix = format!("numbered-{job:02}");
        let at = self.canwu.time();
        let operation_key =
            ResourceOperationKey::new(format!("resource:production-output:{suffix}"))
                .expect("output operation key");
        self.request_id += 1;
        let (certificate, production_grant, resource_grant) = coordinate_completion(
            &mut self.canwu,
            &self.holder,
            &Self::account(job),
            &operation_key,
            &self.recipe,
            &suffix,
            self.request_id,
        );
        let output = self.process.outputs[0].clone();
        let site = production_state(&self.canwu).facilities[&self.facility]
            .site
            .clone();
        let allocation =
            ProductionCapacityAllocationId::new(format!("production:allocation:{suffix}"))
                .expect("allocation ID");
        let start = ProductionOperation::StartExecution {
            execution: ProductionExecution {
                id: Self::execution(job),
                work_order: Self::order(job),
                process: self.process.id.clone(),
                site,
                facility: self.facility.clone(),
                allocations: vec![allocation.clone()],
                lifecycle: WorkOrderLifecycle::Running,
                started_at: at,
                completed_at: None,
                evidence: Vec::new(),
                technology: self.technology.clone(),
                inputs: Vec::new(),
                output_requests: vec![ProductionOutputSettlementRequest {
                    operation_key,
                    account: Self::account(job),
                    expected_account_revision: resource_revision(),
                    resource: output.resource,
                    unit: output.unit,
                    quantity: output.quantity,
                }],
                output_outcomes: Vec::new(),
                output_source: None,
                output_ack_digest: None,
                completion_certificate: certificate,
                production_completion_grant: production_grant,
                resource_completion_grant: resource_grant,
                realized_output_per_mille: None,
                realization_evidence: None,
                output_settled_at: None,
            },
            allocations: vec![ProductionCapacityAllocation {
                id: allocation,
                facility: self.facility.clone(),
                facility_generation: 1,
                capability: "bench".to_owned(),
                start: at,
                end: at
                    .checked_add(canwu_api::SimDuration::minutes(60))
                    .expect("allocation end"),
                quantity: 1,
                work_order: Self::order(job),
                execution: Self::execution(job),
                operation_key: format!("production:capacity:{suffix}"),
                state: CapacityAllocationState::Reserved,
            }],
        };
        self.apply(&format!("production:numbered:start-{job:02}"), start);
    }

    /// Archives every ended job, checks that `running` is the only one left,
    /// and that the run restores and replays.
    fn archive_ended(&mut self, ended: usize, running: &[ProductionExecutionId]) {
        let prepared = production_state(&self.canwu)
            .prepare_production_archive(ended, &self.store)
            .expect("the cancelled jobs prepare for the archive");
        enqueue_production_archive(&mut self.canwu, &prepared, &self.store)
            .expect("enqueue the production archive");
        settle_here(&mut self.canwu, "production archive boundary");
        let archived = production_state(&self.canwu);
        assert!(archived.executions.keys().eq(running));
        assert_eq!(
            archived.archive.archived_execution_count,
            u64::try_from(ended).expect("ended jobs")
        );
        assert_exact_restore_and_replay(
            &self.canwu,
            &[
                &ProductionPlugin,
                &ResourcePlugin::default(),
                &canwu_technology::TechnologyPlugin,
            ],
            &self.store,
            "archived cancels",
        );
    }
}

/// Downstream gap G-164: a holder may have
/// [`canwu_resource::MAX_PENDING_LEASE_ACQUISITIONS_PER_AUTHORITY`] open
/// resource participants. A holder that starts and cancels one job after
/// another, one more than that, holds none of their leases and starts the
/// next. Before, each cancel kept its lease and the seventeenth job got
/// none.
#[test]
fn a_holder_that_cancels_seventeen_running_jobs_starts_an_eighteenth() {
    let cancelled = canwu_resource::MAX_PENDING_LEASE_ACQUISITIONS_PER_AUTHORITY + 1;
    let mut jobs = NumberedJobs::new(268, cancelled + 1);
    for job in 0..cancelled {
        jobs.advance_to(job);
        jobs.start(job);
        jobs.apply(
            &format!("production:numbered:cancel-{job:02}"),
            ProductionOperation::CancelWorkOrder {
                work_order: NumberedJobs::order(job),
            },
        );
        for _ in 0..2 {
            settle_here(&mut jobs.canwu, "participant completion");
        }
        assert_lease_closed_once(
            &jobs.canwu,
            &NumberedJobs::execution(job),
            &format!("cancelled job {job}"),
        );
    }
    jobs.advance_to(cancelled);
    jobs.start(cancelled);
    let last = NumberedJobs::execution(cancelled);
    assert_eq!(
        production_state(&jobs.canwu).executions[&last].lifecycle,
        WorkOrderLifecycle::Running
    );
    assert_eq!(
        whole_resource_state(&jobs.canwu)
            .external_completion_participants
            .grants
            .len(),
        1,
        "only the running job holds a lease"
    );
    jobs.archive_ended(cancelled, &[last]);
}

/// Downstream gap G-164: a batch that cancels two running jobs completes
/// both resource participants, and both leases close.
#[test]
fn one_batch_cancels_two_running_jobs_and_closes_both_leases() {
    let mut jobs = NumberedJobs::new(269, 2);
    for job in 0..2 {
        jobs.advance_to(job);
        jobs.start(job);
    }
    assert_eq!(
        whole_resource_state(&jobs.canwu)
            .external_completion_participants
            .grants
            .len(),
        2
    );
    jobs.request_id += 1;
    enqueue_production_batch(
        &mut jobs.canwu,
        &jobs.holder,
        jobs.request_id,
        vec![
            (
                "production:numbered:cancel-00",
                ProductionOperation::CancelWorkOrder {
                    work_order: NumberedJobs::order(0),
                },
            ),
            (
                "production:numbered:cancel-01",
                ProductionOperation::CancelWorkOrder {
                    work_order: NumberedJobs::order(1),
                },
            ),
        ],
    );
    for _ in 0..4 {
        settle_here(&mut jobs.canwu, "batch cancel");
    }
    for job in 0..2 {
        assert_lease_closed_once(
            &jobs.canwu,
            &NumberedJobs::execution(job),
            &format!("batch-cancelled job {job}"),
        );
    }
    jobs.archive_ended(2, &[]);
}

/// Records two operations that name work after it ended: one minute later
/// `late`, which the root rejects, and a minute after that an abort of the
/// work's released lease `acquisition`, which applies and changes nothing.
/// Then archives the work with both outcomes.
fn archive_with_late_operations(
    canwu: &mut Canwu,
    store: &TestProductionArchiveStore,
    holder: &KnowledgeHolderRef,
    acquisition: &CompletionLeaseAcquisitionId,
    late: ProductionOperation,
) -> ProductionArchiveBlobV1 {
    let ended_at = canwu.time();
    let abort = ProductionOperation::AbortCompletionLease {
        request: canwu_resource::AbortCompletionLeaseV1 {
            acquisition: acquisition.clone(),
            expected_revision: production_state(canwu).completion_acquisitions[acquisition]
                .revision,
            holder: holder.clone(),
        },
    };
    for (minutes, request_id, operation_id, operation, disposition) in [
        (
            1,
            11,
            "production:late:rejected",
            late,
            ProductionOperationDisposition::Rejected,
        ),
        (
            2,
            12,
            "production:late:abort",
            abort,
            ProductionOperationDisposition::Applied,
        ),
    ] {
        let at = ended_at
            .checked_add(canwu_api::SimDuration::minutes(minutes))
            .expect("a later minute");
        canwu
            .settle_boundary(BoundaryRequest::at(at))
            .expect("advance past the end");
        enqueue_production_batch(canwu, holder, request_id, vec![(operation_id, operation)]);
        settle_here(canwu, operation_id);
        settle_here(canwu, operation_id);
        let state = production_state(canwu);
        let outcome = &state.operation_outcomes
            [&ProductionOperationOutcomeId::new(operation_id).expect("operation ID")];
        assert_eq!(outcome.disposition, disposition, "{operation_id}");
        assert_eq!(outcome.settled_at, at, "{operation_id}");
    }
    let prepared = production_state(canwu)
        .prepare_production_archive(1, store)
        .expect("the ended work prepares for the archive");
    enqueue_production_archive(canwu, &prepared, store).expect("enqueue the production archive");
    settle_here(canwu, "production archive boundary");
    let archived = production_state(canwu);
    assert!(
        !archived
            .operation_outcomes
            .keys()
            .any(|id| id.as_str().starts_with("production:late:")),
        "the late outcomes leave the root with the work they name"
    );
    validate_production_archive(store, &archived).expect("archive head validates");
    prepared.blob
}

/// Whether `outcomes` hold both operations of
/// [`archive_with_late_operations`], each settled after `ended_at`.
fn holds_late_operations(outcomes: &[ProductionOperationOutcome], ended_at: SimTime) -> bool {
    ["production:late:rejected", "production:late:abort"]
        .iter()
        .all(|id| {
            outcomes
                .iter()
                .any(|outcome| outcome.id.as_str() == *id && outcome.settled_at > ended_at)
        })
}

/// Downstream gap G-164: an execution archives although operations that name
/// it, a rejected cancel and an abort of its lease, settled after it ended.
/// Before, one such outcome kept the execution, and every commit that
/// selected it, from the archive.
#[test]
fn an_execution_archives_with_operations_settled_after_its_end() {
    let LiveCompletionFixture {
        production,
        resource,
        holder,
        execution,
        acquisition,
        ..
    } = live_completion_fixture();
    let order = production.executions[&execution].work_order.clone();
    let mut scenario = scenario_with_production(production);
    scenario
        .domain_records
        .extend(resource.into_records().expect("resource output root"));
    let production_plugin = ProductionPlugin;
    let resource_plugin = ResourcePlugin::default();
    let plugins: [&dyn canwu_api::SimulationPlugin; 2] = [&production_plugin, &resource_plugin];
    let store = TestProductionArchiveStore::default();
    let mut canwu = Canwu::new_with_plugins(270, scenario, &plugins).expect("running execution");
    canwu.set_plugin_archive_object_provider(Arc::new(store.clone()));
    complete_live_execution(&mut canwu, &holder, &execution, SimTime::from_minutes(30));
    for _ in 0..12 {
        settle_here(&mut canwu, "live completion boundary");
    }
    assert_lease_closed_once(&canwu, &execution, "settled execution");

    let blob = archive_with_late_operations(
        &mut canwu,
        &store,
        &holder,
        &acquisition,
        ProductionOperation::CancelWorkOrder { work_order: order },
    );
    let record = &blob.records[0];
    assert_eq!(record.execution_record.id, execution);
    assert!(holds_late_operations(
        &record.operation_outcomes,
        record.terminal_at
    ));
    assert!(production_state(&canwu).executions.is_empty());
    assert_exact_restore_and_replay(&canwu, &plugins, &store, "archived late operations");
}

/// Downstream gap G-164: as
/// [`an_execution_archives_with_operations_settled_after_its_end`], for a
/// completed facility project whose commissioning is accepted twice.
#[test]
fn a_facility_project_archives_with_operations_settled_after_its_end() {
    let (mut state, holder, site_id, facility_id) = base_state();
    state
        .facilities
        .get_mut(&facility_id)
        .expect("facility")
        .lifecycle = FacilityLifecycle::Planned;
    let process_id = ProcessRevisionId::new("production:household-process:v1").expect("process");
    let project = facility_project(
        &mut state,
        &holder,
        &site_id,
        &facility_id,
        &process_id,
        "late-operations",
        FacilityProjectKind::Construction,
        SimTime::EPOCH,
    );
    let project_id = project.id.clone();
    let acquisition = project.completion_certificate.acquisition.clone();
    advance_project_to_commissioning(&mut state, &holder, project);
    let resource = resource_state_for_project(&state, &state.facility_projects[&project_id]);
    let mut scenario = scenario_with_production(state);
    scenario
        .domain_records
        .extend(resource.into_records().expect("resource project root"));
    let production_plugin = ProductionPlugin;
    let resource_plugin = ResourcePlugin::default();
    let store = TestProductionArchiveStore::default();
    let mut canwu = Canwu::new_with_plugins(271, scenario, &[&production_plugin, &resource_plugin])
        .expect("commissioning project");
    canwu.set_plugin_archive_object_provider(Arc::new(store.clone()));
    let accept = ProductionOperation::AcceptFacilityCommissioning {
        project: project_id.clone(),
    };
    enqueue_tracked_production_operation(
        &mut canwu,
        &holder,
        1,
        "production:late-operations:commission",
        accept.clone(),
    );
    for _ in 0..8 {
        settle_here(&mut canwu, "project completion boundary");
    }
    assert!(
        production_state(&canwu)
            .project_archive_due_index
            .contains(&project_id)
    );

    let blob = archive_with_late_operations(&mut canwu, &store, &holder, &acquisition, accept);
    let record = &blob.project_records[0];
    assert_eq!(record.project.id, project_id);
    assert!(holds_late_operations(
        &record.operation_outcomes,
        record.terminal_at
    ));
    assert!(production_state(&canwu).facility_projects.is_empty());
}

/// The canonical cross-plugin completion coordinator, driven one step per
/// boundary by live ingress on a compact run, with a provider-recorded
/// observation head among the steps (downstream gap G-77).
struct ParticipantSteps {
    holder: KnowledgeHolderRef,
    recipe: CompletionCapacityRecipeV1,
    eligibility: EligibilityEnvelopeV1,
    acquisition: CompletionLeaseAcquisitionId,
    operation_key: ResourceOperationKey,
    production_grant: CompletionCapacityGrantId,
    resource_grant: CompletionCapacityGrantId,
    report_grant: ResourceReportGrantId,
}

impl ParticipantSteps {
    /// Steps the run settles: the request command and its admission, the
    /// observation, the coordinator's nine steps, and three quiet ones.
    const COUNT: usize = 15;

    fn production_source(run: &canwu_api::CompactedCanwu) -> DomainRecordVersionRef {
        run.current_domain_record_version(production_runtime_reference().as_untyped())
            .expect("production version query")
            .expect("production runtime")
    }

    fn resource_source(run: &canwu_api::CompactedCanwu) -> DomainRecordVersionRef {
        run.current_domain_record_version(canwu_resource::resource_runtime_reference().as_untyped())
            .expect("resource version query")
            .expect("resource runtime")
    }

    fn resource(run: &canwu_api::CompactedCanwu) -> ResourceState {
        canwu_resource::resource_state(run)
            .expect("resource query")
            .expect("resource state")
            .1
    }

    fn participant(&self, run: &canwu_api::CompactedCanwu) -> CompletionCapacityGrantV1 {
        Self::resource(run).external_completion_participants.grants[&self.acquisition]
            .grant
            .clone()
    }

    fn production(run: &mut canwu_api::CompactedCanwu, operation: &ProductionCompletionIngressV1) {
        enqueue_production_completion_operation(run, SimTime::EPOCH, operation)
            .expect("production completion ingress");
    }

    fn resource_step(
        run: &mut canwu_api::CompactedCanwu,
        operation: &ResourceCompletionOperationV1,
    ) {
        enqueue_resource_completion_operation(run, SimTime::EPOCH, operation)
            .expect("resource completion ingress");
    }

    /// Queues what step `step` sends into a run whose next boundary is
    /// `boundary`. Every input is read from the run, so a run restored from a
    /// continuation checkpoint queues exactly what the run it was taken from
    /// queued.
    #[allow(clippy::too_many_lines)]
    fn queue(&self, run: &mut canwu_api::CompactedCanwu, step: usize, boundary: u64) {
        let revision = |value| ResourceRevision::new(value).expect("revision");
        match step {
            0 => {
                let expected_runtime_revision = compact_production_state(run).revision;
                let request = RequestCompletionLeaseV1 {
                    id: self.acquisition.clone(),
                    operation_key: self.operation_key.clone(),
                    holder: self.holder.clone(),
                    operation_namespace: PRODUCTION_COMPLETION_OPERATION_NAMESPACE.to_owned(),
                    eligibility_time: SimTime::EPOCH,
                    eligibility_envelope: self.eligibility.clone(),
                    recipe: self.recipe.clone(),
                    expected_participants: BTreeSet::from([
                        canwu_production::PLUGIN_NAME.to_owned(),
                        canwu_resource::PLUGIN_NAME.to_owned(),
                    ]),
                    policy_class: CompletionPolicyClassV1::Guaranteed,
                };
                let revision = run.revision();
                run.enqueue_command(
                    SimTime::EPOCH,
                    0,
                    CommandRequest::new(
                        CommandRequestId::new(1),
                        revision,
                        CommandEnvelope::new(
                            Issuer::Actor(PersonId::new(1)),
                            Command::Plugin {
                                plugin: canwu_production::PLUGIN_NAME.to_owned(),
                                command: PRODUCTION_COMMAND.to_owned(),
                                payload: serde_json::to_value(ProductionCommandEnvelope {
                                    operation_id: ProductionOperationOutcomeId::new(
                                        "production:operation:request-participant-steps",
                                    )
                                    .expect("outcome ID"),
                                    holder: self.holder.clone(),
                                    expected_runtime_revision,
                                    operation: ProductionOperation::RequestCompletionLease {
                                        request,
                                    },
                                    scope: None,
                                })
                                .expect("production command payload"),
                            },
                        )
                        .at_time(SimTime::EPOCH),
                    ),
                )
                .expect("tracked completion request");
            }
            // The production root as the provider of the holder's
            // observation; its next write, the local grant, supersedes the
            // source the head cites.
            2 => {
                let provider_source = Self::production_source(run);
                let head = canwu_resource::ResourceObservationHeadV1 {
                    id: canwu_resource::ResourceObservationHeadId::new(
                        "fixture:observation-head:participant-steps",
                    )
                    .expect("head ID"),
                    revision: ResourceRevision::INITIAL,
                    provider_plugin: canwu_production::PLUGIN_NAME.to_owned(),
                    provider_version: "fixture".to_owned(),
                    provider_semantic_hash: PRODUCTION_SEMANTIC_HASH.to_owned(),
                    provider_source: provider_source.clone(),
                    holder: self.holder.clone(),
                    grant: self.report_grant.clone(),
                    provider_state_revision: Self::resource(run).state_revision,
                    observed_at: SimTime::EPOCH,
                    confidence_per_mille: 1_000,
                    stock: Vec::new(),
                    demands: Vec::new(),
                    allocations: Vec::new(),
                    fulfillments: Vec::new(),
                    transfers: Vec::new(),
                    consumptions: Vec::new(),
                    losses: Vec::new(),
                    source_versions: vec![provider_source.clone()],
                    semantic_digest: String::new(),
                }
                .seal()
                .expect("observation head");
                canwu_resource::enqueue_resource_adapter_operation(
                    run,
                    SimTime::EPOCH,
                    &canwu_resource::ResourceAdapterOperationV1 {
                        provider_plugin: canwu_production::PLUGIN_NAME.to_owned(),
                        provider_source,
                        request: ResourceOperationRequestV1::RecordObservation(
                            canwu_resource::ResourceObservationRequestV1 {
                                operation_key: ResourceOperationKey::new(
                                    "fixture:observe:participant-steps",
                                )
                                .expect("observation key"),
                                head,
                            },
                        ),
                    },
                )
                .expect("observation ingress");
            }
            3 => Self::production(
                run,
                &ProductionCompletionIngressV1::GrantLocal(GrantCompletionCapacityV1 {
                    grant_id: self.production_grant.clone(),
                    acquisition: self.acquisition.clone(),
                    expected_acquisition_revision: ResourceRevision::INITIAL,
                    owner_plugin: canwu_production::PLUGIN_NAME.to_owned(),
                    target_versions: vec![CompletionLockedTargetV1::ExternalRecord {
                        version: Self::production_source(run),
                    }],
                    current_boundary: boundary,
                }),
            ),
            4 => {
                let coordinator_source = Self::production_source(run);
                Self::resource_step(
                    run,
                    &ResourceCompletionOperationV1::GrantExternalParticipant(
                        RequestExternalCompletionParticipantGrantV1 {
                            coordinator_plugin: canwu_production::PLUGIN_NAME.to_owned(),
                            coordinator_source: coordinator_source.clone(),
                            coordinator_acquisition_revision: revision(2),
                            acquisition: self.acquisition.clone(),
                            operation_key: self.operation_key.clone(),
                            holder: self.holder.clone(),
                            operation_namespace: PRODUCTION_COMPLETION_OPERATION_NAMESPACE
                                .to_owned(),
                            eligibility_time: SimTime::EPOCH,
                            eligibility_envelope_digest: self.eligibility.digest.clone(),
                            recipe: self.recipe.clone(),
                            policy_class: CompletionPolicyClassV1::Guaranteed,
                            grant_id: self.resource_grant.clone(),
                            target_versions: vec![CompletionLockedTargetV1::ExternalRecord {
                                version: coordinator_source,
                            }],
                            current_boundary: boundary,
                        },
                    ),
                );
            }
            5 => {
                let operation = ProductionCompletionIngressV1::AcknowledgeParticipantGrant {
                    acquisition: self.acquisition.clone(),
                    expected_acquisition_revision: revision(2),
                    participant: canwu_resource::PLUGIN_NAME.to_owned(),
                    provider_source: Self::resource_source(run),
                    grant: self.participant(run),
                };
                Self::production(run, &operation);
            }
            6 => Self::production(
                run,
                &ProductionCompletionIngressV1::PrepareLocal(PrepareCompletionCapacityV1 {
                    acquisition: self.acquisition.clone(),
                    expected_acquisition_revision: revision(3),
                    grant: self.production_grant.clone(),
                    expected_grant_revision: ResourceRevision::INITIAL,
                    current_boundary: boundary,
                    eligibility_envelope_digest: self.eligibility.digest.clone(),
                }),
            ),
            7 => {
                let operation = ResourceCompletionOperationV1::PrepareExternalParticipant(
                    PrepareExternalCompletionParticipantGrantV1 {
                        coordinator_source: Self::production_source(run),
                        acquisition: self.acquisition.clone(),
                        expected_grant_revision: ResourceRevision::INITIAL,
                        current_boundary: boundary,
                        eligibility_envelope_digest: self.eligibility.digest.clone(),
                    },
                );
                Self::resource_step(run, &operation);
            }
            8 => {
                let operation = ProductionCompletionIngressV1::AcknowledgeParticipantPrepared {
                    acquisition: self.acquisition.clone(),
                    expected_acquisition_revision: revision(4),
                    participant: canwu_resource::PLUGIN_NAME.to_owned(),
                    provider_source: Self::resource_source(run),
                    grant: self.participant(run),
                };
                Self::production(run, &operation);
            }
            9 => Self::production(
                run,
                &ProductionCompletionIngressV1::Activate {
                    acquisition: self.acquisition.clone(),
                    expected_acquisition_revision: revision(5),
                    current_boundary: boundary,
                },
            ),
            10 => {
                let operation = ResourceCompletionOperationV1::ConsumeExternalParticipant(
                    ConsumeExternalCompletionParticipantGrantV1 {
                        coordinator_source: Self::production_source(run),
                        certificate: compact_production_state(run)
                            .production_completion_certificates[&self.acquisition]
                            .clone(),
                        at: SimTime::EPOCH,
                    },
                );
                Self::resource_step(run, &operation);
            }
            11 => {
                let operation = ProductionCompletionIngressV1::AcknowledgeParticipantConsumed {
                    acquisition: self.acquisition.clone(),
                    expected_acquisition_revision: revision(6),
                    participant: canwu_resource::PLUGIN_NAME.to_owned(),
                    provider_source: Self::resource_source(run),
                    grant: self.participant(run),
                };
                Self::production(run, &operation);
            }
            // Step 1 admits the command's ingress; the last steps are quiet.
            _ => {}
        }
    }
}

/// Downstream gap G-77, the participant steps: the resource participant's
/// grant, prepare, and consume each cite the production root's version at the
/// step, and an observation head cites it as its source; the production root
/// moves on at the next step each time. A continuation checkpoint taken after
/// every boundary of a run that seals after every boundary restores,
/// validates, and continues exactly as the run it was taken from.
#[test]
fn continuation_checkpoints_through_live_participant_steps_restore_and_continue_exactly() {
    let (mut production, holder, _, _) = base_state();
    let recipe = CompletionCapacityRecipeV1 {
        receipts: MAX_COMPLETION_RECEIPTS_PER_LIFECYCLE,
        mutations: 4,
        reports_per_holder: 1,
        holders: 1,
        bytes: 4_096,
    };
    let units = recipe.canonical_units().expect("recipe units");
    let budget = RunBudgetRevisionV1 {
        revision: ResourceRevision::INITIAL,
        total_completion_units: units.saturating_mul(4),
        shared_pending_slots: 0,
        partitions: vec![CompletionCapacityPartitionV1 {
            authority: holder.clone(),
            operation_namespace: PRODUCTION_COMPLETION_OPERATION_NAMESPACE.to_owned(),
            guaranteed_units: units.saturating_mul(2),
            reserved_pending_slots: 2,
            maximum_burst_units: units,
            request_token_capacity: 2,
            request_token_refill_minutes: 1,
            reacquire_cooldown_minutes: 1,
            root_acquisition_cap_per_sim_time: 2,
            guaranteed_max_wait_boundaries: 4,
        }],
        semantic_digest: String::new(),
    }
    .seal()
    .expect("run budget");
    production.production_run_budget = Some(budget.clone());
    let report_grant =
        ResourceReportGrantId::new("resource:participant-steps-report").expect("report grant ID");
    let mut resource = ResourceState::empty(ResourceLimitsV1::canonical()).expect("resource");
    resource
        .install_run_budget(budget)
        .expect("resource run budget");
    resource
        .install_report_grant(ResourceReportGrantV1 {
            id: report_grant.clone(),
            holder: holder.clone(),
            scope: ResourceScopeId::new("resource:participant-steps-scope")
                .expect("report scope ID"),
            accounts: BTreeSet::new(),
            demands: BTreeSet::new(),
            include_transfer_details: false,
            confidence_per_mille: 1_000,
            cadence_minutes: 60,
            delay_minutes: 0,
        })
        .expect("completion report grant");
    resource.report_dirty_grants.clear();
    let mut scenario = scenario_with_production(production);
    scenario
        .domain_records
        .extend(resource.into_records().expect("resource root"));
    let production_plugin = ProductionPlugin;
    let resource_plugin = ResourcePlugin::default();
    let plugins: [&dyn canwu_api::SimulationPlugin; 2] = [&production_plugin, &resource_plugin];
    let steps = ParticipantSteps {
        holder,
        recipe,
        eligibility: EligibilityEnvelopeV1::new(
            Vec::new(),
            BTreeMap::new(),
            BTreeSet::new(),
            Vec::new(),
            Vec::new(),
        )
        .expect("eligibility"),
        acquisition: CompletionLeaseAcquisitionId::new(
            "production:completion-acquisition:participant-steps",
        )
        .expect("acquisition"),
        operation_key: ResourceOperationKey::new("resource:production-output:participant-steps")
            .expect("operation key"),
        production_grant: CompletionCapacityGrantId::new(
            "production:completion-grant:participant-steps",
        )
        .expect("production grant"),
        resource_grant: CompletionCapacityGrantId::new(
            "resource:completion-grant:participant-steps",
        )
        .expect("resource grant"),
        report_grant,
    };
    let mut run = Canwu::new_with_plugins(217, scenario, &plugins)
        .expect("participant-step runtime")
        .into_compacted()
        .expect("compact run");
    // Settles each step's boundary, seals, and returns the next boundary.
    let settle = |run: &mut canwu_api::CompactedCanwu, step: usize, boundary: u64| {
        steps.queue(run, step, boundary);
        let receipt = run
            .settle_boundary(BoundaryRequest::at(SimTime::EPOCH))
            .unwrap_or_else(|error| panic!("step {step}: {error}"));
        assert_eq!(receipt.boundary_id.get(), boundary, "step {step}");
        run.seal_evidence().expect("the settled history seals");
        boundary + 1
    };
    let mut boundary = 1;
    let mut cuts = Vec::new();
    for step in 0..ParticipantSteps::COUNT {
        boundary = settle(&mut run, step, boundary);
        let (checkpoint, hash) = run
            .continuation_checkpoint()
            .unwrap_or_else(|error| panic!("checkpoint after step {step}: {error}"));
        cuts.push((checkpoint, hash, boundary));
    }
    // The participant is consumed and the lease active, and every step
    // outcome and the head cite a production version the root has
    // superseded.
    let state = ParticipantSteps::resource(&run);
    assert_eq!(
        steps.participant(&run).state,
        CompletionGrantStateV1::Consumed
    );
    let production_now = ParticipantSteps::production_source(&run);
    let cited = state
        .outcomes
        .values()
        .filter(|outcome| {
            outcome
                .operation_key
                .as_str()
                .starts_with("resource:completion:participant-")
                || outcome.operation_key.as_str() == "fixture:observe:participant-steps"
        })
        .inspect(|outcome| {
            assert_eq!(
                outcome.status,
                ResourceOperationStatus::Applied,
                "{:?}",
                outcome.rejection_reason
            );
        })
        .flat_map(|outcome| outcome.exact_evidence.clone())
        .collect::<Vec<_>>();
    assert_eq!(cited.len(), 4, "grant, observation, prepare, and consume");
    assert!(cited.iter().all(|version| {
        version.record == production_now.record
            && version.version < production_now.version
            && !matches!(
                version.established_by,
                DomainRecordVersionSource::InitialScenario
            )
    }));
    assert!(state.observation_heads.values().all(|head| {
        head.source_versions
            .iter()
            .all(|source| source.version < production_now.version)
    }));
    let end = (
        run.checkpoint_hash(),
        run.authoritative_state_hash().expect("state hash"),
    );
    for (step, (checkpoint, hash, next_boundary)) in cuts.into_iter().enumerate() {
        let mut restored = canwu_api::CompactedCanwu::from_continuation_checkpoint_verified(
            checkpoint, &hash, &plugins,
        )
        .unwrap_or_else(|error| panic!("checkpoint after step {step} restores: {error}"));
        canwu_resource::validate_resource_runtime(&restored)
            .unwrap_or_else(|error| panic!("checkpoint after step {step} validates: {error}"));
        let mut boundary = next_boundary;
        for later in step + 1..ParticipantSteps::COUNT {
            boundary = settle(&mut restored, later, boundary);
        }
        assert_eq!(
            (
                restored.checkpoint_hash(),
                restored.authoritative_state_hash().expect("state hash"),
            ),
            end,
            "the run restored after step {step} continues exactly"
        );
    }
}

/// Picks the scenario record a tamper case changes.
type Selects<'a> = &'a dyn Fn(&canwu_api::DomainRecord) -> bool;

/// Downstream gap G-77: each evidence declaration the resource and production
/// roots persist is a function of the record that carries it, so a root
/// whose declaration was changed is refused when it is installed: a hot
/// terminal bucket that declares other evidence than its entries cite, a live
/// bucket that declares any, a live root whose declaration is not the one its
/// state computes, and a production root whose declaration is not its
/// canonical encoding.
#[test]
fn a_tampered_evidence_declaration_is_refused_when_the_roots_are_installed() {
    let LiveCompletionFixture {
        production,
        resource,
        ..
    } = live_completion_fixture();
    let mut scenario = scenario_with_production(production);
    scenario
        .domain_records
        .extend(resource.into_records().expect("resource output root"));
    let production_plugin = ProductionPlugin;
    let resource_plugin = ResourcePlugin::default();
    let plugins: [&dyn canwu_api::SimulationPlugin; 2] = [&production_plugin, &resource_plugin];
    let install = |scenario: canwu_api::Scenario| {
        Canwu::new_with_plugins(218, scenario, &plugins).map(|_| ())
    };
    install(scenario.clone()).expect("the untouched roots install");
    let forged = serde_json::to_value(vec![EvidenceRef::DomainRecordVersion(
        DomainRecordVersionRef {
            record: production_runtime_reference().into_untyped(),
            version: 2,
            established_by: DomainRecordVersionSource::BoundaryChange {
                boundary: canwu_api::BoundaryId::new(1),
                change_index: 0,
            },
        },
    )])
    .expect("forged dependency");
    let tamper = |selects: Selects<'_>| {
        let mut tampered = scenario.clone();
        let record = tampered
            .domain_records
            .iter_mut()
            .find(|record| selects(record))
            .expect("a record to tamper with");
        record.payload[canwu_api::IDENTITY_EVIDENCE_DEPENDENCIES_FIELD]["dependencies"] =
            forged.clone();
        tampered
    };
    let cases: [(&str, Selects<'_>, &str); 4] = [
        (
            "hot terminal bucket",
            &|record| record.reference.id.starts_with("resource:hot-terminal:"),
            "declares other evidence than its entries cite",
        ),
        (
            "live bucket",
            &|record| record.reference.id.starts_with("resource:live:"),
            "resource bucket is malformed",
        ),
        (
            "live root",
            &|record| {
                record.reference == canwu_resource::resource_runtime_reference().into_untyped()
            },
            "identity-only evidence dependencies differ",
        ),
        (
            "production root",
            &|record| {
                record
                    .reference
                    .kind
                    .matches_type::<ProductionRuntimeRecord>()
            },
            "not canonically encoded",
        ),
    ];
    for (label, selects, refusal) in cases {
        let error = install(tamper(selects)).expect_err(label);
        assert!(error.message.contains(refusal), "{label}: {error}");
    }
}

/// An output batch the resource plugin defers settles at the instant it came
/// due, not at the completion instant, so its credits' requests commit to
/// that later instant. The output acknowledgement records it, and the
/// archive rebuilds the request digests with it: the execution archives.
/// Before, the archive rebuilt them with the completion instant and refused
/// every execution whose output had waited. An acknowledgement that names
/// another instant is refused with a trace and never fails its boundary.
#[test]
fn deferred_output_batch_settles_and_its_execution_archives() {
    let LiveCompletionFixture {
        production,
        mut resource,
        holder,
        execution,
        acquisition,
        ..
    } = live_completion_fixture();
    // The resource root holds its hot records and nothing more, so the
    // output batch finds no room until an archive commit clears the backlog.
    let credits = production.executions[&execution].output_requests.len();
    let hot_records = resource.terminal_archive_candidates.len();
    assert!(
        hot_records > credits,
        "after an archive commit the batch must fit beside its receipt"
    );
    resource.limits.max_archive_candidates = hot_records;
    let mut scenario = scenario_with_production(production);
    scenario
        .domain_records
        .extend(resource.into_records().expect("resource output root"));
    let production_plugin = ProductionPlugin;
    let resource_plugin = ResourcePlugin::default();
    let plugins: [&dyn canwu_api::SimulationPlugin; 2] = [&production_plugin, &resource_plugin];
    let store = TestProductionArchiveStore::default();
    let mut canwu =
        Canwu::new_with_plugins(217, scenario, &plugins).expect("deferred-output runtime");
    canwu.set_plugin_archive_object_provider(Arc::new(store.clone()));
    let completed_at = SimTime::from_minutes(30);
    complete_live_execution(&mut canwu, &holder, &execution, completed_at);

    // The completion dispatches the output batch, which is deferred a minute.
    let mut deferred = Vec::new();
    for boundary in 0..4 {
        let events = canwu.events().len();
        canwu
            .settle_boundary(BoundaryRequest::at(completed_at))
            .unwrap_or_else(|error| panic!("output dispatch boundary {boundary}: {error}"));
        deferred.extend(
            canwu.events()[events..]
                .iter()
                .filter_map(ResourceIngressSkipV1::from_event),
        );
        if !deferred.is_empty() {
            break;
        }
    }
    let due = SimTime::from_minutes(31);
    assert_eq!(deferred.len(), 1, "{deferred:?}");
    assert_eq!(
        deferred[0].reason,
        ResourceIngressSkipReasonV1::ArchiveBacklog
    );
    assert_eq!(deferred[0].deferred_until, Some(due));
    assert_eq!(
        production_state(&canwu).executions[&execution].lifecycle,
        WorkOrderLifecycle::CompletedPendingOutputSettlement
    );

    // A resource archive commit makes room, and the batch settles when it
    // comes due.
    commit_resource_archive(&mut canwu, &store, completed_at);
    // The participant's completion step follows the acknowledgement. A step
    // of a granted participant never waits for room, so it settles without
    // a skip. (Whether the room is full then is not fixed here; the
    // resource suite tests a completion that reserves a report at a full
    // room.)
    let closed_at = SimTime::from_minutes(32);
    let mut skipped = Vec::new();
    for boundary in 0..8 {
        let events = canwu.events().len();
        canwu
            .settle_boundary(BoundaryRequest::at(due))
            .unwrap_or_else(|error| panic!("deferred output boundary {boundary}: {error}"));
        skipped.extend(
            canwu.events()[events..]
                .iter()
                .filter_map(ResourceIngressSkipV1::from_event),
        );
    }
    assert_eq!(
        production_state(&canwu).executions[&execution].lifecycle,
        WorkOrderLifecycle::Settled
    );
    assert!(skipped.is_empty(), "{skipped:?}");
    // After another commit the coordinator closes the completion lease.
    commit_resource_archive(&mut canwu, &store, due);
    for boundary in 0..8 {
        canwu
            .settle_boundary(BoundaryRequest::at(closed_at))
            .unwrap_or_else(|error| panic!("lease closing boundary {boundary}: {error}"));
        if production_state(&canwu).completion_acquisitions[&acquisition].state
            == canwu_resource::CompletionLeaseAcquisitionStateV1::Released
        {
            break;
        }
    }
    let settled = production_state(&canwu);
    let settled_execution = settled.executions[&execution].clone();
    assert_eq!(settled_execution.lifecycle, WorkOrderLifecycle::Settled);
    assert_eq!(settled_execution.completed_at, Some(completed_at));
    assert_eq!(settled_execution.output_settled_at, Some(due));
    assert!(settled.archive_due_index.contains(&execution));
    assert_eq!(
        settled.completion_acquisitions[&acquisition].state,
        canwu_resource::CompletionLeaseAcquisitionStateV1::Released
    );

    // Restore rebuilds a settled execution's outcomes and acknowledgement at
    // the instant its output settled, before it reads anything else, so a
    // root that names another instant is refused although the root alone
    // validates.
    let (_, resource_now) = canwu_resource::resource_state(&canwu)
        .expect("resource state query")
        .expect("resource state");
    let restore_with_settlement_at = |settled_at: SimTime| {
        let mut production = settled.clone();
        production
            .executions
            .get_mut(&execution)
            .expect("settled execution")
            .output_settled_at = Some(settled_at);
        let mut scenario = scenario_with_production(production);
        scenario
            .domain_records
            .extend(resource_now.clone().into_records().expect("resource root"));
        let rebuilt =
            Canwu::new_with_plugins(219, scenario, &plugins).expect("rebuilt settled runtime");
        validate_production_runtime_with_archives(&rebuilt, &store, &store)
    };
    let error = restore_with_settlement_at(completed_at)
        .expect_err("a settled output named at another instant is refused at restore");
    assert!(
        error
            .message
            .starts_with("settled production output does not rebuild at restore"),
        "{}",
        error.message
    );
    // The recorded instant passes that check. This fixture's evidence
    // bindings name stand-in bodies, so that restore stops later, at the
    // first of them.
    let error = restore_with_settlement_at(due)
        .expect_err("the fixture's stand-in evidence bodies are absent");
    assert!(
        error.message.contains("evidence") && !error.message.contains("settled production output"),
        "{}",
        error.message
    );
    // An acknowledgement naming another instant does not match the credits'
    // requests: it is refused with a trace, changes nothing, and the
    // boundary settles.
    let events = canwu.events().len();
    canwu
        .enqueue_plugin_ingress(PluginIngressRequest::new(
            PLUGIN_NAME,
            PRODUCTION_OUTPUT_ACK_INGRESS,
            closed_at,
            serde_json::to_value(ProductionOutputAcknowledgement {
                execution: execution.clone(),
                production_source: settled_execution
                    .output_source
                    .clone()
                    .expect("settled output source"),
                outcomes: settled_execution.output_outcomes.clone(),
                settled_at: completed_at,
            })
            .expect("acknowledgement payload"),
        ))
        .expect("enqueue a mismatched acknowledgement");
    for boundary in 0..2 {
        canwu
            .settle_boundary(BoundaryRequest::at(closed_at))
            .unwrap_or_else(|error| panic!("refused acknowledgement boundary {boundary}: {error}"));
    }
    assert!(
        canwu.events()[events..]
            .iter()
            .any(|event| event.kind.plugin_identity()
                == Some((PLUGIN_NAME, "canwu.production.output_ack_refused.v1"))),
        "the mismatched acknowledgement is refused with a trace"
    );
    assert_eq!(production_state(&canwu), settled);

    // The execution archives: the archive rebuilds each request digest with
    // the recorded settlement instant.
    let prepared = settled
        .prepare_production_archive(1, &store)
        .expect("the settled execution prepares for the archive");
    enqueue_production_archive(&mut canwu, &prepared, &store)
        .expect("enqueue the production archive");
    canwu
        .settle_boundary(BoundaryRequest::at(closed_at))
        .expect("production archive boundary");
    let archived = production_state(&canwu);
    assert!(!archived.executions.contains_key(&execution));
    assert_eq!(archived.archive.archived_execution_count, 1);
    validate_production_archive(&store, &archived).expect("archive head validates");

    // Restore and exact replay agree with the run.
    let snapshot = canwu.snapshot_json().expect("archived snapshot");
    let restored = from_production_snapshot_json_with_archives(
        &snapshot,
        &plugins,
        Arc::new(store.clone()),
        Arc::new(store.clone()),
    )
    .expect("restored run");
    assert_eq!(production_state(&restored), archived);
    assert_eq!(
        restored.snapshot_json().expect("restored snapshot"),
        snapshot
    );
    let replayed = replay_production_from_journal_with_archives(
        &plugins,
        &canwu.replay_journal(),
        Arc::new(store.clone()),
        Arc::new(store),
    )
    .expect("exact replay");
    assert_eq!(production_state(&replayed), archived);
    assert_eq!(
        replayed.snapshot_json().expect("replayed snapshot"),
        snapshot
    );
}

/// Commits every hot record of the resource root to the archive at `at`.
fn commit_resource_archive(canwu: &mut Canwu, store: &TestProductionArchiveStore, at: SimTime) {
    let (_, backlog) = canwu_resource::resource_state(canwu)
        .expect("resource state query")
        .expect("resource state");
    let batch = backlog
        .prepare_resource_archive(backlog.terminal_archive_candidates.len(), store)
        .expect("resource archive batch");
    canwu_resource::enqueue_resource_archive(canwu, &batch, store)
        .expect("enqueue resource archive");
    canwu
        .settle_boundary(BoundaryRequest::at(at))
        .expect("resource archive boundary");
}

/// A process with more outputs than one resource output batch carries could
/// never settle its output, so the scenario that defines it is refused.
#[test]
fn process_with_more_outputs_than_one_batch_carries_is_refused_at_scenario_time() {
    let (mut production, ..) = base_state();
    let process_id = production
        .processes
        .keys()
        .next()
        .expect("fixture process")
        .clone();
    let template = production.processes[&process_id].outputs[0].clone();
    let outputs = (0..=canwu_resource::MAX_PRODUCTION_OUTPUT_BATCH_CREDITS)
        .map(|index| {
            let mut output = template.clone();
            output.resource = ResourceDefinitionRevisionId::new(format!(
                "resource:bounded-output-definition:{index}"
            ))
            .expect("output definition ID");
            output
        })
        .collect::<Vec<_>>();
    assert_eq!(
        outputs.len(),
        canwu_resource::MAX_PRODUCTION_OUTPUT_BATCH_CREDITS + 1
    );
    let mut bounded = production.clone();
    bounded
        .processes
        .get_mut(&process_id)
        .expect("fixture process")
        .outputs = outputs[..canwu_resource::MAX_PRODUCTION_OUTPUT_BATCH_CREDITS].to_vec();
    let production_plugin = ProductionPlugin;
    Canwu::new_with_plugins(
        218,
        scenario_with_production(bounded),
        &[&production_plugin],
    )
    .expect("a process with as many outputs as one batch carries is admitted");
    production
        .processes
        .get_mut(&process_id)
        .expect("fixture process")
        .outputs = outputs;
    let refused = production
        .into_initial_record()
        .expect_err("a process with more outputs than one batch carries is refused");
    assert_eq!(refused.code, canwu_api::ErrorCode::InvalidDomainRecord);
    assert_eq!(
        refused.message,
        format!("process revision {process_id} is invalid")
    );
}

const SEALED_EVIDENCE_PLUGIN: &str = "fixture-sealed-evidence";

fn sealed_evidence_technique() -> TypedDomainRecordRef<canwu_technology::TechniqueRevision> {
    TypedDomainRecordRef::new("technology:sealed-evidence-technique")
}

fn sealed_evidence_qualification() -> TypedDomainRecordRef<canwu_technology::CapabilityQualification>
{
    TypedDomainRecordRef::new("technology:sealed-evidence-qualification")
}

fn sealed_evidence_harvest() -> TypedDomainRecordRef<HarvestReport> {
    TypedDomainRecordRef::new("harvest:sealed-evidence")
}

/// Owns the technology records a real execution cites and the harvest report
/// that justifies its realized output. Like a real technique revision, the
/// technique is created once, at the first daily boundary, and never changes.
/// Each daily boundary writes a new qualification, bound to the technique once
/// it exists, and a new harvest report.
struct SealedEvidenceFixturePlugin;

impl canwu_api::SimulationPlugin for SealedEvidenceFixturePlugin {
    fn name(&self) -> &'static str {
        SEALED_EVIDENCE_PLUGIN
    }

    fn version(&self) -> &'static str {
        "1"
    }

    fn semantic_hash(&self) -> &'static str {
        "00000000000000000000000000000000000000000000000000000000000000d2"
    }

    fn register(
        &self,
        registrar: &mut canwu_api::PluginRegistrar<'_>,
    ) -> Result<(), canwu_api::CanwuError> {
        let schemas = [
            canwu_api::DomainRecordSchema::for_record::<canwu_technology::TechniqueRevision>(),
            canwu_api::DomainRecordSchema::for_record::<canwu_technology::CapabilityQualification>(
            ),
            canwu_api::DomainRecordSchema::for_record::<HarvestReport>(),
        ];
        let keys = schemas
            .iter()
            .map(canwu_api::DomainRecordSchema::state_key)
            .collect::<Vec<_>>();
        for schema in schemas {
            registrar.register_record_schema(schema)?;
        }
        let mut touch = canwu_api::BoundarySystemContract::new(
            "touch-sealed-evidence-fixture",
            BoundaryPhase::DomainDeltaProposal,
            canwu_api::SystemCadence::Daily,
        );
        touch.reads.clone_from(&keys);
        touch.writes = keys;
        touch.visibility = canwu_api::StateVisibility::SameBoundary;
        registrar.register_boundary_system(touch, touch_sealed_evidence_fixture)
    }
}

fn touch_sealed_evidence_fixture(
    view: &canwu_api::SimulationView<'_>,
    _context: &canwu_api::BoundaryContext,
) -> Result<canwu_api::BoundaryProposal, canwu_api::CanwuError> {
    let update = |expected_version: u64, record: canwu_api::DomainRecordDraft| {
        canwu_api::BoundaryDirective::MutateRecord {
            mutation: canwu_api::DomainRecordMutation::Update {
                record,
                expected_version,
            },
            summary: "Advance a sealed-evidence fixture record".to_owned(),
        }
    };
    let mut directives = Vec::new();
    let technique = view.current_domain_record_version(sealed_evidence_technique().as_untyped())?;
    if technique.is_none() {
        directives.push(canwu_api::BoundaryDirective::MutateRecord {
            mutation: canwu_api::DomainRecordMutation::Create {
                record: canwu_api::DomainRecordDraft::from_typed(
                    sealed_evidence_technique(),
                    &canwu_technology::TechniqueRevisionPayload {
                        label: "sealed evidence technique".to_owned(),
                        spec: version::<canwu_technology::TechniqueSpec>(
                            "technology:sealed-evidence-spec",
                        ),
                        parents: Vec::new(),
                        parameters: Vec::new(),
                        evaluator: "fixture".to_owned(),
                        produced_by: None,
                        execution_intent: None,
                        discovery_evidence: Vec::new(),
                    },
                )?,
            },
            summary: "Create the sealed-evidence fixture technique".to_owned(),
        });
    }
    let qualification = view
        .typed_domain_record(&sealed_evidence_qualification())?
        .expect("fixture qualification");
    let mut payload =
        qualification.decode_payload::<canwu_technology::CapabilityQualification>()?;
    if let Some(technique) = technique {
        payload.revision = technique;
    }
    payload.reliability_per_mille -= 1;
    directives.push(update(
        qualification.version,
        canwu_api::DomainRecordDraft::from_typed(sealed_evidence_qualification(), &payload)?,
    ));
    let harvest = view
        .typed_domain_record(&sealed_evidence_harvest())?
        .expect("fixture harvest");
    let mut payload = harvest.decode_payload::<HarvestReport>()?;
    payload.realized_per_mille += 1;
    directives.push(update(
        harvest.version,
        canwu_api::DomainRecordDraft::from_typed(sealed_evidence_harvest(), &payload)?,
    ));
    Ok(canwu_api::BoundaryProposal {
        directives,
        ..canwu_api::BoundaryProposal::default()
    })
}

fn sealed_evidence_record<T: DomainRecordType>(
    reference: TypedDomainRecordRef<T>,
    payload: &T::Payload,
) -> canwu_api::DomainRecord
where
    T::Payload: serde::Serialize,
{
    let draft = canwu_api::DomainRecordDraft::from_typed(reference, payload)
        .expect("sealed-evidence fixture draft");
    canwu_api::DomainRecord {
        reference: draft.reference,
        owner: SEALED_EVIDENCE_PLUGIN.to_owned(),
        class: canwu_api::DomainRecordClass::Record,
        version: 1,
        lifecycle: canwu_api::DomainRecordLifecycle::Active,
        payload: draft.payload,
        references: draft.references,
    }
}

/// Finds the boundary-established version of a record that the given current
/// version superseded.
fn superseded_record_version(
    canwu: &Canwu,
    current: &DomainRecordVersionRef,
) -> DomainRecordVersionRef {
    let version = current.version - 1;
    for boundary in canwu.boundaries().iter().rev() {
        for (change_index, change) in boundary.record_changes.iter().enumerate() {
            if change.current.reference == current.record && change.current.version == version {
                return DomainRecordVersionRef {
                    record: current.record.clone(),
                    version,
                    established_by: DomainRecordVersionSource::BoundaryChange {
                        boundary: boundary.id,
                        change_index: u64::try_from(change_index).expect("change index"),
                    },
                };
            }
        }
    }
    panic!("superseded record version provenance is unavailable")
}

#[derive(Default)]
struct SealedEvidenceArchive {
    segments: RwLock<BTreeMap<String, canwu_api::EvidenceJournalSegment>>,
}

impl canwu_api::ArchiveProvider for SealedEvidenceArchive {
    fn load_evidence_segment(
        &self,
        segment_id: &str,
    ) -> Result<Option<canwu_api::EvidenceJournalSegment>, canwu_api::CanwuError> {
        Ok(self.segments.read().unwrap().get(segment_id).cloned())
    }
}

impl canwu_api::ArchiveStore for SealedEvidenceArchive {
    fn store_evidence_segment(
        &self,
        segment: &canwu_api::EvidenceJournalSegment,
    ) -> Result<canwu_api::ArchiveStoreOutcome, canwu_api::CanwuError> {
        let segment_id = segment
            .archive
            .as_ref()
            .expect("sealed segment archive index")
            .header
            .segment_id
            .clone();
        self.segments
            .write()
            .unwrap()
            .insert(segment_id, segment.clone());
        Ok(canwu_api::ArchiveStoreOutcome::Stored)
    }
}

/// Seals the retained tail through the provider-backed protocol that active
/// payload-required continuations require.
fn seal_through_archive(
    compact: &mut canwu_api::CompactedCanwu,
    archive: &SealedEvidenceArchive,
) -> canwu_api::EvidenceJournalSegment {
    let prepared = compact
        .prepare_evidence_seal()
        .expect("prepare seal")
        .expect("retained tail");
    canwu_api::ArchiveStore::store_evidence_segment(archive, &prepared.segment)
        .expect("store segment");
    compact
        .commit_evidence_seal(&prepared.token, archive)
        .expect("commit seal");
    prepared.segment
}

fn compact_production_state(canwu: &canwu_api::CompactedCanwu) -> ProductionState {
    canwu
        .typed_domain_record(&production_runtime_reference())
        .expect("production runtime")
        .decode_payload::<ProductionRuntimeRecord>()
        .expect("production state")
}

fn settle_compact(canwu: &mut canwu_api::CompactedCanwu, label: &str) {
    canwu
        .settle_boundary(BoundaryRequest::at(SimTime::EPOCH))
        .unwrap_or_else(|error| panic!("{label}: {error}"));
}

fn apply_compact_operation(
    compact: &mut canwu_api::CompactedCanwu,
    holder: &KnowledgeHolderRef,
    request_id: u64,
    operation_id: &str,
    operation: ProductionOperation,
) -> ProductionOperationOutcome {
    let time = compact.time();
    let revision = compact.revision();
    let expected_runtime_revision = compact_production_state(compact).revision;
    let operation_id = ProductionOperationOutcomeId::new(operation_id).expect("operation ID");
    compact
        .enqueue_command(
            time,
            0,
            CommandRequest::new(
                CommandRequestId::new(request_id),
                revision,
                CommandEnvelope::new(
                    Issuer::Actor(PersonId::new(1)),
                    Command::Plugin {
                        plugin: canwu_production::PLUGIN_NAME.to_owned(),
                        command: PRODUCTION_COMMAND.to_owned(),
                        payload: serde_json::to_value(ProductionCommandEnvelope {
                            operation_id: operation_id.clone(),
                            holder: holder.clone(),
                            expected_runtime_revision,
                            operation,
                            scope: None,
                        })
                        .expect("production command payload"),
                    },
                )
                .at_time(time),
            ),
        )
        .expect("compact production command");
    settle_compact(compact, &format!("{operation_id} command boundary"));
    settle_compact(compact, &format!("{operation_id} apply boundary"));
    compact_production_state(compact).operation_outcomes[&operation_id].clone()
}

/// Drives the canonical completion coordinator, as in the real-ingress
/// contract, until the resource participant is consumed and acknowledged, at
/// the run's current time. `suffix` names the acquisition, its grants and its
/// request. Returns the activation certificate and the two grant IDs.
fn coordinate_completion(
    canwu: &mut Canwu,
    holder: &KnowledgeHolderRef,
    account: &ResourceAccountId,
    operation_key: &ResourceOperationKey,
    recipe: &CompletionCapacityRecipeV1,
    suffix: &str,
    request_id: u64,
) -> (
    canwu_resource::CompletionLeaseActivationCertificateV1,
    CompletionCapacityGrantId,
    CompletionCapacityGrantId,
) {
    let at = canwu.time();
    let acquisition =
        CompletionLeaseAcquisitionId::new(format!("production:completion-acquisition:{suffix}"))
            .expect("acquisition");
    let eligibility = EligibilityEnvelopeV1::new(
        Vec::new(),
        BTreeMap::new(),
        BTreeSet::new(),
        Vec::new(),
        Vec::new(),
    )
    .expect("eligibility");
    enqueue_tracked_production_operation(
        canwu,
        holder,
        request_id,
        &format!("production:{suffix}:request-completion"),
        ProductionOperation::RequestCompletionLease {
            request: RequestCompletionLeaseV1 {
                id: acquisition.clone(),
                operation_key: operation_key.clone(),
                holder: holder.clone(),
                operation_namespace: PRODUCTION_COMPLETION_OPERATION_NAMESPACE.to_owned(),
                eligibility_time: at,
                eligibility_envelope: eligibility.clone(),
                recipe: recipe.clone(),
                expected_participants: BTreeSet::from([
                    canwu_production::PLUGIN_NAME.to_owned(),
                    canwu_resource::PLUGIN_NAME.to_owned(),
                ]),
                policy_class: CompletionPolicyClassV1::Guaranteed,
            },
        },
    );
    settle_here(canwu, "completion command boundary");
    settle_here(canwu, "completion request boundary");
    let production_grant =
        CompletionCapacityGrantId::new(format!("production:completion-grant:{suffix}"))
            .expect("production grant");
    let resource_grant =
        CompletionCapacityGrantId::new(format!("resource:completion-grant:{suffix}"))
            .expect("resource grant");
    let participant_grant = |canwu: &Canwu| {
        canwu_resource::resource_state(canwu)
            .expect("resource query")
            .expect("resource state")
            .1
            .external_completion_participants
            .grants[&acquisition]
            .grant
            .clone()
    };
    let production_source = current_record_version(canwu, production_runtime_reference());
    let boundary = next_boundary(canwu);
    enqueue_production_completion_operation(
        canwu,
        at,
        &ProductionCompletionIngressV1::GrantLocal(GrantCompletionCapacityV1 {
            grant_id: production_grant.clone(),
            acquisition: acquisition.clone(),
            expected_acquisition_revision: ResourceRevision::INITIAL,
            owner_plugin: canwu_production::PLUGIN_NAME.to_owned(),
            target_versions: vec![CompletionLockedTargetV1::ExternalRecord {
                version: production_source,
            }],
            current_boundary: boundary,
        }),
    )
    .expect("production grant ingress");
    settle_here(canwu, "production grant boundary");
    let coordinator_source = current_record_version(canwu, production_runtime_reference());
    let mut target_versions = vec![
        CompletionLockedTargetV1::ExternalRecord {
            version: coordinator_source.clone(),
        },
        CompletionLockedTargetV1::Account {
            id: account.clone(),
            revision: resource_revision(),
        },
    ];
    target_versions.sort();
    let boundary = next_boundary(canwu);
    enqueue_resource_completion_operation(
        canwu,
        at,
        &ResourceCompletionOperationV1::GrantExternalParticipant(
            RequestExternalCompletionParticipantGrantV1 {
                coordinator_plugin: canwu_production::PLUGIN_NAME.to_owned(),
                coordinator_source,
                coordinator_acquisition_revision: ResourceRevision::new(2).expect("revision"),
                acquisition: acquisition.clone(),
                operation_key: operation_key.clone(),
                holder: holder.clone(),
                operation_namespace: PRODUCTION_COMPLETION_OPERATION_NAMESPACE.to_owned(),
                eligibility_time: at,
                eligibility_envelope_digest: eligibility.digest.clone(),
                recipe: recipe.clone(),
                policy_class: CompletionPolicyClassV1::Guaranteed,
                grant_id: resource_grant.clone(),
                target_versions,
                current_boundary: boundary,
            },
        ),
    )
    .expect("resource participant grant ingress");
    settle_here(canwu, "resource participant grant boundary");
    let resource_source =
        current_record_version(canwu, canwu_resource::resource_runtime_reference());
    enqueue_production_completion_operation(
        canwu,
        at,
        &ProductionCompletionIngressV1::AcknowledgeParticipantGrant {
            acquisition: acquisition.clone(),
            expected_acquisition_revision: ResourceRevision::new(2).expect("revision"),
            participant: canwu_resource::PLUGIN_NAME.to_owned(),
            provider_source: resource_source,
            grant: participant_grant(canwu),
        },
    )
    .expect("resource grant acknowledgement ingress");
    settle_here(canwu, "resource grant acknowledgement boundary");
    let boundary = next_boundary(canwu);
    enqueue_production_completion_operation(
        canwu,
        at,
        &ProductionCompletionIngressV1::PrepareLocal(PrepareCompletionCapacityV1 {
            acquisition: acquisition.clone(),
            expected_acquisition_revision: ResourceRevision::new(3).expect("revision"),
            grant: production_grant.clone(),
            expected_grant_revision: ResourceRevision::INITIAL,
            current_boundary: boundary,
            eligibility_envelope_digest: eligibility.digest.clone(),
        }),
    )
    .expect("production prepare ingress");
    settle_here(canwu, "production prepare boundary");
    let coordinator_source = current_record_version(canwu, production_runtime_reference());
    let boundary = next_boundary(canwu);
    enqueue_resource_completion_operation(
        canwu,
        at,
        &ResourceCompletionOperationV1::PrepareExternalParticipant(
            PrepareExternalCompletionParticipantGrantV1 {
                coordinator_source,
                acquisition: acquisition.clone(),
                expected_grant_revision: ResourceRevision::INITIAL,
                current_boundary: boundary,
                eligibility_envelope_digest: eligibility.digest,
            },
        ),
    )
    .expect("resource prepare ingress");
    settle_here(canwu, "resource prepare boundary");
    let resource_source =
        current_record_version(canwu, canwu_resource::resource_runtime_reference());
    enqueue_production_completion_operation(
        canwu,
        at,
        &ProductionCompletionIngressV1::AcknowledgeParticipantPrepared {
            acquisition: acquisition.clone(),
            expected_acquisition_revision: ResourceRevision::new(4).expect("revision"),
            participant: canwu_resource::PLUGIN_NAME.to_owned(),
            provider_source: resource_source,
            grant: participant_grant(canwu),
        },
    )
    .expect("resource prepare acknowledgement ingress");
    settle_here(canwu, "resource prepare acknowledgement boundary");
    let boundary = next_boundary(canwu);
    enqueue_production_completion_operation(
        canwu,
        at,
        &ProductionCompletionIngressV1::Activate {
            acquisition: acquisition.clone(),
            expected_acquisition_revision: ResourceRevision::new(5).expect("revision"),
            current_boundary: boundary,
        },
    )
    .expect("activation ingress");
    settle_here(canwu, "activation boundary");
    let certificate =
        production_state(canwu).production_completion_certificates[&acquisition].clone();
    let coordinator_source = current_record_version(canwu, production_runtime_reference());
    enqueue_resource_completion_operation(
        canwu,
        at,
        &ResourceCompletionOperationV1::ConsumeExternalParticipant(
            ConsumeExternalCompletionParticipantGrantV1 {
                coordinator_source,
                certificate: certificate.clone(),
                at,
            },
        ),
    )
    .expect("resource consume ingress");
    settle_here(canwu, "resource consume boundary");
    let resource_source =
        current_record_version(canwu, canwu_resource::resource_runtime_reference());
    enqueue_production_completion_operation(
        canwu,
        at,
        &ProductionCompletionIngressV1::AcknowledgeParticipantConsumed {
            acquisition: acquisition.clone(),
            expected_acquisition_revision: ResourceRevision::new(6).expect("revision"),
            participant: canwu_resource::PLUGIN_NAME.to_owned(),
            provider_source: resource_source,
            grant: participant_grant(canwu),
        },
    )
    .expect("resource consumption acknowledgement ingress");
    settle_here(canwu, "resource consumption acknowledgement boundary");
    (certificate, production_grant, resource_grant)
}

/// A seal keeps each record's current version but drops an earlier version
/// that nothing live declares, while exact replay keeps every version. A new
/// execution's technology citations and a completion's realization evidence
/// must therefore be current versions, so a sealed run admits exactly the
/// commands its replay admits, and its save restores and validates.
#[test]
fn sealed_run_admits_only_current_production_evidence_and_replays_exactly() {
    let (mut production, holder, site_id, facility_id) = base_state();
    let process_id = ProcessRevisionId::new("production:household-process:v1").expect("process ID");
    {
        let process = production.processes.get_mut(&process_id).expect("process");
        process.requirements.clear();
        process.inputs.clear();
        process.max_realized_per_mille = 1_200;
        process.realization_evidence_kinds =
            BTreeSet::from([canwu_api::DomainRecordKind::for_type::<HarvestReport>()]);
    }
    production.observer_grants.clear();
    let process = production.processes[&process_id].clone();
    let order = work_order(
        "production:order:sealed-evidence",
        &holder,
        &process_id,
        &site_id,
    );
    let order_id = order.id.clone();
    for (id, operation) in [
        (
            "production:sealed-evidence:create",
            ProductionOperation::CreateWorkOrder { work_order: order },
        ),
        (
            "production:sealed-evidence:authorize",
            ProductionOperation::AuthorizeWorkOrder {
                work_order: order_id.clone(),
            },
        ),
    ] {
        production
            .apply_operation(
                &command(&production, &holder, id, operation),
                SimTime::EPOCH,
            )
            .expect("prepare sealed-evidence order");
    }
    let recipe = CompletionCapacityRecipeV1 {
        receipts: MAX_COMPLETION_RECEIPTS_PER_LIFECYCLE,
        mutations: 4,
        reports_per_holder: 1,
        holders: 1,
        bytes: 4_096,
    };
    let units = recipe.canonical_units().expect("recipe units");
    let budget = RunBudgetRevisionV1 {
        revision: ResourceRevision::INITIAL,
        total_completion_units: units.saturating_mul(4),
        shared_pending_slots: 0,
        partitions: vec![CompletionCapacityPartitionV1 {
            authority: holder.clone(),
            operation_namespace: PRODUCTION_COMPLETION_OPERATION_NAMESPACE.to_owned(),
            guaranteed_units: units.saturating_mul(2),
            reserved_pending_slots: 2,
            maximum_burst_units: units,
            request_token_capacity: 2,
            request_token_refill_minutes: 1,
            reacquire_cooldown_minutes: 1,
            root_acquisition_cap_per_sim_time: 2,
            guaranteed_max_wait_boundaries: 4,
        }],
        semantic_digest: String::new(),
    }
    .seal()
    .expect("run budget");
    production.production_run_budget = Some(budget.clone());
    let mut resource = ResourceState::empty(ResourceLimitsV1::canonical()).expect("resource");
    resource
        .install_run_budget(budget)
        .expect("resource run budget");
    resource
        .install_report_grant(ResourceReportGrantV1 {
            id: ResourceReportGrantId::new("resource:sealed-evidence-report")
                .expect("report grant ID"),
            holder: holder.clone(),
            scope: ResourceScopeId::new("resource:sealed-evidence-scope").expect("report scope ID"),
            accounts: BTreeSet::new(),
            demands: BTreeSet::new(),
            include_transfer_details: false,
            confidence_per_mille: 1_000,
            cadence_minutes: 60,
            delay_minutes: 0,
        })
        .expect("completion report grant");
    resource.report_dirty_grants.clear();
    let output = process.outputs[0].clone();
    resource
        .install_unit(ResourceUnitRevision {
            id: output.unit.clone(),
            revision: ResourceRevision::INITIAL,
            symbol: "u0".to_owned(),
            scale_numerator: 1,
            scale_denominator: 1,
            semantic_digest: format!("{:064x}", 1),
        })
        .expect("output unit");
    resource
        .install_definition(ResourceDefinitionRevision {
            id: output.resource.clone(),
            resource: ResourceDefinitionId::new("resource:sealed-output-definition")
                .expect("definition ID"),
            revision: ResourceRevision::INITIAL,
            canonical_unit: output.unit.clone(),
            quality: ResourceQualityId::new("resource:sealed-output-quality").expect("quality"),
            scope: ResourceScopeId::new("resource:sealed-output-scope").expect("scope"),
            effective_from: SimTime::EPOCH,
            effective_until: None,
            process_suitability: BTreeSet::new(),
            semantic_digest: format!("{:064x}", 100),
        })
        .expect("output definition");
    let account = ResourceAccountId::new("resource:sealed-output-account").expect("account ID");
    resource.accounts.insert(
        account.clone(),
        ResourceAccount {
            id: account.clone(),
            revision: resource_revision(),
            custodian: holder.clone(),
            resource_revision: output.resource.clone(),
            unit_revision: output.unit.clone(),
            balance: 0,
            capacity: None,
            protected_floor_policy: None,
            closed: false,
            place_scope: None,
        },
    );
    let mut scenario = scenario_with_production(production);
    scenario
        .domain_records
        .extend(resource.into_records().expect("resource root"));
    scenario.domain_records.extend([
        sealed_evidence_record(
            sealed_evidence_qualification(),
            &canwu_technology::CapabilityQualificationPayload {
                holder: holder.clone(),
                operator: None,
                site: EntityRef::Territory(TerritoryId::new(1)),
                // Bound to the technique once the first daily boundary
                // creates it.
                revision: version::<canwu_technology::TechniqueRevision>(
                    "technology:sealed-evidence-technique",
                ),
                operation: "customary-hand-milling".to_owned(),
                reliability_per_mille: 1_000,
                attempts: Vec::new(),
                last_practiced_at: SimTime::EPOCH,
                valid_from: SimTime::EPOCH,
                valid_until: None,
                active: true,
            },
        ),
        sealed_evidence_record(
            sealed_evidence_harvest(),
            &HarvestReportPayload {
                realized_per_mille: 875,
            },
        ),
    ]);
    let production_plugin = ProductionPlugin;
    let resource_plugin = ResourcePlugin::default();
    let fixture_plugin = SealedEvidenceFixturePlugin;
    let plugins: [&dyn canwu_api::SimulationPlugin; 3] =
        [&production_plugin, &resource_plugin, &fixture_plugin];
    let mut canwu = Canwu::new_with_plugins(215, scenario, &plugins).expect("sealed-evidence run");
    let settle_daily = |canwu: &mut Canwu| {
        canwu
            .settle_boundary(
                BoundaryRequest::at(SimTime::EPOCH).with_cadence(canwu_api::SystemCadence::Daily),
            )
            .expect("daily fixture boundary");
    };

    // The first daily boundary creates the technique, and the qualification
    // binds it from the second on. After three, qualification three and
    // harvest report three are superseded but still retained, and version
    // four of each is current. A payload-required dependency cannot be an
    // initial-scenario version, so the technique is boundary-established.
    for _ in 0..3 {
        settle_daily(&mut canwu);
    }
    let technique = canwu
        .current_domain_record_version(sealed_evidence_technique().as_untyped())
        .expect("technique version query")
        .expect("created technique");
    let qualification = current_record_version(&canwu, sealed_evidence_qualification());
    let harvest = current_record_version(&canwu, sealed_evidence_harvest());
    assert_eq!((qualification.version, harvest.version), (4, 4));
    let stale_qualification = superseded_record_version(&canwu, &qualification);
    let stale_harvest = superseded_record_version(&canwu, &harvest);
    let binding = |technique: &DomainRecordVersionRef, qualification: &DomainRecordVersionRef| {
        let bodies = [technique, qualification].map(|version| {
            canwu
                .domain_record_version(version)
                .expect("retained technology body")
        });
        TechnologyEvidenceBinding {
            technique_revision: technique.clone(),
            capability_qualification: Some(qualification.clone()),
            implementation: None,
            adoption: None,
            semantic_digest: canwu_api::canonical_hash(
                "canwu.production.technology-binding.v1",
                &bodies,
            )
            .expect("technology digest"),
        }
    };
    // Both bindings are internally consistent; only currency separates them.
    let stale_technology = binding(&technique, &stale_qualification);
    let current_technology = binding(&technique, &qualification);

    let operation_key =
        ResourceOperationKey::new("resource:production-output:sealed-evidence").expect("key");
    let (certificate, production_grant, resource_grant) = coordinate_completion(
        &mut canwu,
        &holder,
        &account,
        &operation_key,
        &recipe,
        "sealed-evidence",
        1,
    );
    settle_at_epoch(&mut canwu, "drain before the first seal");
    let execution_id =
        ProductionExecutionId::new("production:execution:sealed-evidence").expect("execution");
    let allocation_id =
        ProductionCapacityAllocationId::new("production:allocation:sealed-evidence")
            .expect("allocation ID");
    let start = |technology: TechnologyEvidenceBinding| ProductionOperation::StartExecution {
        execution: ProductionExecution {
            id: execution_id.clone(),
            work_order: order_id.clone(),
            process: process_id.clone(),
            site: site_id.clone(),
            facility: facility_id.clone(),
            allocations: vec![allocation_id.clone()],
            lifecycle: WorkOrderLifecycle::Running,
            started_at: SimTime::EPOCH,
            completed_at: None,
            evidence: Vec::new(),
            technology,
            inputs: Vec::new(),
            output_requests: vec![ProductionOutputSettlementRequest {
                operation_key: operation_key.clone(),
                account: account.clone(),
                expected_account_revision: resource_revision(),
                resource: output.resource.clone(),
                unit: output.unit.clone(),
                quantity: output.quantity,
            }],
            output_outcomes: Vec::new(),
            output_source: None,
            output_ack_digest: None,
            completion_certificate: certificate.clone(),
            production_completion_grant: production_grant.clone(),
            resource_completion_grant: resource_grant.clone(),
            realized_output_per_mille: None,
            realization_evidence: None,
            output_settled_at: None,
        },
        allocations: vec![ProductionCapacityAllocation {
            id: allocation_id.clone(),
            facility: facility_id.clone(),
            facility_generation: 1,
            capability: "bench".to_owned(),
            start: SimTime::EPOCH,
            end: SimTime::EPOCH
                .checked_add(canwu_api::SimDuration::minutes(60))
                .expect("allocation end"),
            quantity: 1,
            work_order: order_id.clone(),
            execution: execution_id.clone(),
            operation_key: "production:capacity:sealed-evidence".to_owned(),
            state: CapacityAllocationState::Reserved,
        }],
    };
    let complete = |evidence: &DomainRecordVersionRef| ProductionOperation::CompleteExecution {
        execution: execution_id.clone(),
        realized_output_per_mille: Some(875),
        realization_evidence: Some(evidence.clone()),
    };

    // The seal drops the superseded versions: nothing live declares them.
    let archive = SealedEvidenceArchive::default();
    let mut compact = canwu.into_compacted().expect("compact mode");
    let first = seal_through_archive(&mut compact, &archive);
    for superseded in [&stale_qualification, &stale_harvest] {
        assert!(
            compact
                .archived_evidence_receipt(&EvidenceRef::DomainRecordVersion(superseded.clone()))
                .is_none()
        );
    }
    let mut request_id = 1;
    let mut apply = |compact: &mut canwu_api::CompactedCanwu,
                     operation_id: &str,
                     operation: ProductionOperation| {
        request_id += 1;
        apply_compact_operation(compact, &holder, request_id, operation_id, operation)
    };
    for (operation_id, operation, code) in [
        (
            "production:sealed-evidence:start-stale",
            start(stale_technology),
            Some("invalid_domain_record"),
        ),
        (
            "production:sealed-evidence:start",
            start(current_technology),
            None,
        ),
        (
            "production:sealed-evidence:advance",
            ProductionOperation::AdvanceExecution {
                execution: execution_id.clone(),
                completed_units: process.work_units,
            },
            None,
        ),
        (
            "production:sealed-evidence:complete-stale",
            complete(&stale_harvest),
            Some("domain_record_not_found"),
        ),
        (
            "production:sealed-evidence:complete",
            complete(&harvest),
            None,
        ),
    ] {
        let outcome = apply(&mut compact, operation_id, operation);
        assert_eq!(
            outcome.rejection_code.as_deref(),
            code,
            "{operation_id}: {:?}",
            outcome.rejection_message
        );
    }
    let completed = &compact_production_state(&compact).executions[&execution_id];
    assert_eq!(completed.realization_evidence.as_ref(), Some(&harvest));
    assert_eq!(completed.output_requests[0].quantity, 7);

    // Exact replay of the sealed archive admits and rejects the same
    // commands, and the reconstructed save restores and validates.
    let segments = vec![first];
    let snapshot = compact
        .snapshot_with_segments(segments.clone())
        .expect("sealed archive reconstructs a full snapshot");
    let replayed = Canwu::replay_from_journal(
        &plugins,
        &compact
            .replay_journal_with_segments(segments)
            .expect("sealed archive produces an exact replay journal"),
    )
    .expect("the sealed run replays exactly");
    assert_eq!(replayed.snapshot(), snapshot);
    let restored = Canwu::from_snapshot_json_with_plugins(
        &serde_json::to_string(&snapshot).expect("snapshot JSON"),
        &plugins,
    )
    .expect("the sealed save restores");
    validate_production_runtime(&restored).expect("the restored production runtime validates");
}

/// Application-owned record that reports a facility's wear, hazard, or
/// hostile damage.
#[derive(serde::Deserialize, serde::Serialize)]
struct ConditionReportPayload {
    condition_per_mille: u16,
}

struct ConditionReport;

impl DomainRecordType for ConditionReport {
    type Payload = ConditionReportPayload;
    type Class = canwu_api::DomainValueKindClass;

    const NAMESPACE: &'static str = "fixture.works";
    const NAME: &'static str = "condition-report";
}

fn condition_report() -> TypedDomainRecordRef<ConditionReport> {
    TypedDomainRecordRef::new("works:flood-report")
}

/// Owns the condition report and rewrites it at every daily boundary, so a
/// run holds superseded versions of it.
struct ConditionEvidencePlugin;

impl canwu_api::SimulationPlugin for ConditionEvidencePlugin {
    fn name(&self) -> &'static str {
        "fixture-works"
    }

    fn version(&self) -> &'static str {
        "1"
    }

    fn semantic_hash(&self) -> &'static str {
        "00000000000000000000000000000000000000000000000000000000000000d3"
    }

    fn register(
        &self,
        registrar: &mut canwu_api::PluginRegistrar<'_>,
    ) -> Result<(), canwu_api::CanwuError> {
        let schema = canwu_api::DomainRecordSchema::for_record::<ConditionReport>();
        let key = schema.state_key();
        registrar.register_record_schema(schema)?;
        let mut touch = canwu_api::BoundarySystemContract::new(
            "touch-condition-report-fixture",
            BoundaryPhase::DomainDeltaProposal,
            canwu_api::SystemCadence::Daily,
        );
        touch.reads = vec![key.clone()];
        touch.writes = vec![key];
        touch.visibility = canwu_api::StateVisibility::SameBoundary;
        registrar.register_boundary_system(touch, touch_condition_report_fixture)
    }
}

fn touch_condition_report_fixture(
    view: &canwu_api::SimulationView<'_>,
    _context: &canwu_api::BoundaryContext,
) -> Result<canwu_api::BoundaryProposal, canwu_api::CanwuError> {
    let report = view
        .typed_domain_record(&condition_report())?
        .expect("fixture condition report");
    let mut payload = report.decode_payload::<ConditionReport>()?;
    payload.condition_per_mille -= 1;
    Ok(canwu_api::BoundaryProposal {
        directives: vec![canwu_api::BoundaryDirective::MutateRecord {
            mutation: canwu_api::DomainRecordMutation::Update {
                record: canwu_api::DomainRecordDraft::from_typed(condition_report(), &payload)?,
                expected_version: report.version,
            },
            summary: "Advance the condition report fixture".to_owned(),
        }],
        ..canwu_api::BoundaryProposal::default()
    })
}

/// Settles an accepted commissioning of `project`, advanced to
/// `Commissioning` in `state`, through the canonical production and resource
/// ingress until the project is completed. The run starts and settles at the
/// project's creation time.
fn complete_project_through_ingress(
    state: ProductionState,
    project_id: &FacilityProjectId,
    holder: &KnowledgeHolderRef,
    seed: u64,
) -> ProductionState {
    let at = state.facility_projects[project_id].created_at;
    let resource = resource_state_for_project(&state, &state.facility_projects[project_id]);
    let mut scenario = scenario_with_production(state);
    scenario.start_time = at;
    scenario
        .domain_records
        .extend(resource.into_records().expect("resource project root"));
    let production_plugin = ProductionPlugin;
    let resource_plugin = ResourcePlugin::default();
    let mut canwu =
        Canwu::new_with_plugins(seed, scenario, &[&production_plugin, &resource_plugin])
            .expect("project completion runtime");
    enqueue_tracked_production_operation(
        &mut canwu,
        holder,
        1,
        &format!("{project_id}:commission"),
        ProductionOperation::AcceptFacilityCommissioning {
            project: project_id.clone(),
        },
    );
    for boundary in 0..8 {
        canwu
            .settle_boundary(BoundaryRequest::at(at))
            .unwrap_or_else(|error| panic!("project boundary {boundary}: {error}"));
        if production_state(&canwu)
            .facility_projects
            .get(project_id)
            .is_some_and(|project| project.lifecycle == FacilityProjectLifecycle::Completed)
        {
            break;
        }
    }
    let completed = production_state(&canwu);
    assert_eq!(
        completed.facility_projects[project_id].lifecycle,
        FacilityProjectLifecycle::Completed
    );
    completed
}

/// Applies each `(step, operation)` to `state` at the epoch, under the
/// operation ID `{prefix}:{step}`.
fn apply_steps(
    state: &mut ProductionState,
    holder: &KnowledgeHolderRef,
    prefix: &str,
    steps: Vec<(&str, ProductionOperation)>,
) {
    apply_steps_at(state, holder, prefix, SimTime::EPOCH, steps);
}

/// Applies each `(step, operation)` to `state` at `at`, under the operation
/// ID `{prefix}:{step}`.
fn apply_steps_at(
    state: &mut ProductionState,
    holder: &KnowledgeHolderRef,
    prefix: &str,
    at: SimTime,
    steps: Vec<(&str, ProductionOperation)>,
) {
    for (step, operation) in steps {
        state
            .apply_operation(
                &command(state, holder, &format!("{prefix}:{step}"), operation),
                at,
            )
            .unwrap_or_else(|error| panic!("{prefix} {step}: {error}"));
    }
}

/// Creates, authorizes, and fully advances `project` in `state` at its
/// creation time, which leaves it `Commissioning` with its derived result.
fn advance_project_to_commissioning(
    state: &mut ProductionState,
    holder: &KnowledgeHolderRef,
    project: FacilityProject,
) {
    let project_id = project.id.clone();
    let at = project.created_at;
    apply_steps_at(
        state,
        holder,
        project_id.as_str(),
        at,
        vec![
            (
                "create",
                ProductionOperation::CreateFacilityProject { project },
            ),
            (
                "authorize",
                ProductionOperation::AuthorizeFacilityProject {
                    project: project_id.clone(),
                },
            ),
            (
                "advance",
                ProductionOperation::AdvanceFacilityProject {
                    project: project_id.clone(),
                    completed_units: 10,
                },
            ),
        ],
    );
    assert_eq!(
        state.facility_projects[&project_id].lifecycle,
        FacilityProjectLifecycle::Commissioning
    );
}

fn record_condition(
    facility: &FacilityAssetId,
    generation: u64,
    condition: u16,
    lifecycle: FacilityLifecycle,
    cause: FacilityConditionCause,
    evidence: ProductionEvidenceBinding,
) -> ProductionOperation {
    ProductionOperation::RecordFacilityCondition {
        facility: facility.clone(),
        expected_generation: generation,
        condition_after_per_mille: condition,
        lifecycle_after: lifecycle,
        cause,
        evidence,
    }
}

#[test]
fn gap_g99_facility_condition_falls_on_provider_evidence_and_repair_restores_degraded() {
    // (a) A provider-evidenced fall is admitted and moves the lifecycle
    // across the 250 per mille line; (b) a rise is a recorded rejection, as
    // are a reading on the wrong side of the line, a record that changes
    // nothing, a superseded evidence version, and a digest that is not the
    // record body's. The fall rules run before the evidence is resolved. The
    // run replays exactly.
    let (mut production, holder, _site, facility) = base_state();
    production
        .facilities
        .get_mut(&facility)
        .expect("facility")
        .capacity
        .insert("bench".to_owned(), 10);
    let report_draft = canwu_api::DomainRecordDraft::from_typed(
        condition_report(),
        &ConditionReportPayload {
            condition_per_mille: 202,
        },
    )
    .expect("condition report draft");
    // A facility on a site another holder holds.
    let foreign_site = ProductionSiteId::new("production:foreign-site").expect("site ID");
    let foreign = FacilityAssetId::new("production:foreign-facility").expect("facility ID");
    production.sites.insert(
        foreign_site.clone(),
        ProductionSite {
            id: foreign_site.clone(),
            holder: KnowledgeHolderRef::Person(PersonId::new(2)),
            place: EntityRef::Territory(TerritoryId::new(1)),
            form: ProductionSiteForm::DistributedWorkshop,
            active: true,
        },
    );
    let mut foreign_asset = production.facilities[&facility].clone();
    foreign_asset.id = foreign.clone();
    foreign_asset.site = foreign_site;
    production.facilities.insert(foreign.clone(), foreign_asset);
    let mut scenario = scenario_with_production(production);
    scenario.domain_records.push(canwu_api::DomainRecord {
        reference: report_draft.reference,
        owner: "fixture-works".to_owned(),
        class: canwu_api::DomainRecordClass::Record,
        version: 1,
        lifecycle: canwu_api::DomainRecordLifecycle::Active,
        payload: report_draft.payload,
        references: report_draft.references,
    });
    let production_plugin = ProductionPlugin;
    let evidence_plugin = ConditionEvidencePlugin;
    let plugins: [&dyn canwu_api::SimulationPlugin; 2] = [&production_plugin, &evidence_plugin];
    let mut canwu =
        Canwu::new_with_plugins(215, scenario, &plugins).expect("facility condition runtime");
    // Two daily boundaries rewrite the report: version 3 is current and
    // version 2 is superseded but retained. Epoch boundaries below leave it.
    for _ in 0..2 {
        canwu
            .settle_boundary(
                BoundaryRequest::at(SimTime::EPOCH).with_cadence(canwu_api::SystemCadence::Daily),
            )
            .expect("daily condition report boundary");
    }
    let current_report = current_record_version(&canwu, condition_report());
    assert_eq!(current_report.version, 3);
    let superseded = superseded_record_version(&canwu, &current_report);
    let digest = canwu_api::canonical_hash(
        "canwu.production.provider-evidence.v1",
        canwu
            .typed_domain_record(&condition_report())
            .expect("current condition report"),
    )
    .expect("condition report digest");
    let binding = |version: &DomainRecordVersionRef, digest: &str| ProductionEvidenceBinding {
        kind: ProductionRequirementKind::Maintenance,
        capability: "flood-damage".to_owned(),
        version: version.clone(),
        semantic_digest: digest.to_owned(),
        available_quantity: 200,
    };
    let hazard = |condition, lifecycle, evidence| {
        record_condition(
            &facility,
            1,
            condition,
            lifecycle,
            FacilityConditionCause::Hazard,
            evidence,
        )
    };
    let mut request_id = 0;
    let mut settle = |canwu: &mut Canwu, operation_id: &str, operation| {
        request_id += 1;
        enqueue_tracked_production_operation(canwu, &holder, request_id, operation_id, operation);
        settle_at_epoch(canwu, &format!("{operation_id} command boundary"));
        settle_at_epoch(canwu, &format!("{operation_id} apply boundary"));
        production_state(canwu).operation_outcomes
            [&ProductionOperationOutcomeId::new(operation_id).expect("operation ID")]
            .clone()
    };
    let assert_rejected = |outcome: &ProductionOperationOutcome, code: &str| {
        assert_eq!(
            outcome.disposition,
            ProductionOperationDisposition::Rejected,
            "{}",
            outcome.id
        );
        assert_eq!(
            outcome.rejection_code.as_deref(),
            Some(code),
            "{}: {:?}",
            outcome.id,
            outcome.rejection_message
        );
    };

    for (operation_id, operation, code) in [
        (
            "production:condition:superseded-evidence",
            hazard(
                200,
                FacilityLifecycle::Damaged,
                binding(&superseded, &digest),
            ),
            "domain_record_not_found",
        ),
        (
            // A reading on the wrong side of the line that cites a
            // superseded version is refused for the reading: the evidence is
            // never resolved.
            "production:condition:wrong-line-on-superseded-evidence",
            hazard(
                200,
                FacilityLifecycle::Degraded,
                binding(&superseded, &digest),
            ),
            "invalid_domain_record",
        ),
        (
            // A record on another holder's facility that cites a superseded
            // version is refused for authority, so it does not learn whether
            // that version is current.
            "production:condition:non-holder-on-superseded-evidence",
            record_condition(
                &foreign,
                1,
                200,
                FacilityLifecycle::Damaged,
                FacilityConditionCause::Hostile,
                binding(&superseded, &digest),
            ),
            "invalid_authority",
        ),
        (
            "production:condition:foreign-digest",
            hazard(
                200,
                FacilityLifecycle::Damaged,
                binding(&current_report, &"0".repeat(64)),
            ),
            "invalid_domain_record",
        ),
    ] {
        let outcome = settle(&mut canwu, operation_id, operation);
        assert_rejected(&outcome, code);
        let asset = &production_state(&canwu).facilities[&facility];
        assert_eq!(asset.condition_per_mille, 1_000, "{operation_id}");
        assert_eq!(asset.lifecycle, FacilityLifecycle::Operational);
    }

    let fall = settle(
        &mut canwu,
        "production:condition:flood",
        hazard(
            200,
            FacilityLifecycle::Damaged,
            binding(&current_report, &digest),
        ),
    );
    assert_eq!(fall.disposition, ProductionOperationDisposition::Applied);
    let fallen = production_state(&canwu);
    let asset = &fallen.facilities[&facility];
    assert_eq!(asset.condition_per_mille, 200);
    assert_eq!(asset.lifecycle, FacilityLifecycle::Damaged);
    assert_eq!(asset.generation, 1, "a recorded fall keeps the generation");
    assert_eq!(asset.usable_capacity("bench"), 2);

    for (operation_id, condition, lifecycle) in [
        (
            "production:condition:rise",
            600,
            FacilityLifecycle::Degraded,
        ),
        (
            "production:condition:wrong-side-of-line",
            150,
            FacilityLifecycle::Degraded,
        ),
        (
            "production:condition:no-change",
            200,
            FacilityLifecycle::Damaged,
        ),
    ] {
        let outcome = settle(
            &mut canwu,
            operation_id,
            hazard(condition, lifecycle, binding(&current_report, &digest)),
        );
        assert_rejected(&outcome, "invalid_domain_record");
        assert_eq!(
            production_state(&canwu).facilities[&facility],
            fallen.facilities[&facility],
            "{operation_id} leaves the facility as it was"
        );
    }
    let settled = production_state(&canwu);
    let replayed = Canwu::replay_from_journal(&plugins, &canwu.replay_journal())
        .expect("facility condition replay");
    assert_eq!(production_state(&replayed), settled);

    // A fall to 0 takes a facility out of the incident due index, so the
    // root still validates.
    let evidence = binding(&current_report, &digest);
    let (mut risky, holder, _, facility) = base_state();
    {
        let asset = risky.facilities.get_mut(&facility).expect("facility");
        asset.incident_risk_per_mille = 500;
        asset.incident_max_severity_per_mille = 100;
    }
    risky.rebuild_runtime_indexes().expect("incident due index");
    assert!(risky.incident_due_index.contains(&facility));
    apply_steps(
        &mut risky,
        &holder,
        "production:condition",
        vec![(
            "destroyed",
            record_condition(
                &facility,
                1,
                0,
                FacilityLifecycle::Damaged,
                FacilityConditionCause::Hostile,
                evidence.clone(),
            ),
        )],
    );
    assert!(!risky.incident_due_index.contains(&facility));
    risky
        .validate()
        .expect("a facility at 0 per mille leaves the incident due index");

    // (c) A repair admitted on a degraded asset completes through canonical
    // ingress and returns it Operational at 1,000 per mille in the next
    // generation. A fall recorded after the completion, while the project is
    // still hot, validates, and the project's archive record verifies.
    let (mut state, holder, site, facility) = base_state();
    apply_steps(
        &mut state,
        &holder,
        "production:condition",
        vec![(
            "wear",
            record_condition(
                &facility,
                1,
                600,
                FacilityLifecycle::Degraded,
                FacilityConditionCause::Wear,
                evidence.clone(),
            ),
        )],
    );
    let process_id = ProcessRevisionId::new("production:household-process:v1").expect("process");
    let project = facility_project(
        &mut state,
        &holder,
        &site,
        &facility,
        &process_id,
        "degraded-repair",
        FacilityProjectKind::Repair,
        SimTime::EPOCH,
    );
    let project_id = project.id.clone();
    advance_project_to_commissioning(&mut state, &holder, project);
    let mut completed = complete_project_through_ingress(state, &project_id, &holder, 216);
    let repaired = &completed.facilities[&facility];
    assert_eq!(repaired.generation, 2);
    assert_eq!(repaired.lifecycle, FacilityLifecycle::Operational);
    assert_eq!(repaired.condition_per_mille, 1_000);
    apply_steps(
        &mut completed,
        &holder,
        "production:condition",
        vec![(
            "wear-after-repair",
            record_condition(
                &facility,
                2,
                900,
                FacilityLifecycle::Degraded,
                FacilityConditionCause::Wear,
                evidence,
            ),
        )],
    );
    completed
        .validate()
        .expect("a hot completed project does not pin its asset's condition");
    assert_eq!(
        completed.facility_projects[&project_id].lifecycle,
        FacilityProjectLifecycle::Completed
    );
    let prepared = completed
        .prepare_production_archive(1, &())
        .expect("repair project archive");
    assert_eq!(prepared.selected_projects, vec![project_id]);
    prepared
        .store_and_verify(&TestProductionArchiveStore::default())
        .expect("the repair archive record verifies");
}

#[test]
fn gap_g110_expansion_raises_an_operational_assets_capacity() {
    let (mut state, holder, site, facility) = base_state();
    let process_id = ProcessRevisionId::new("production:household-process:v1").expect("process");
    let capacity_after = BTreeMap::from([("bench".to_owned(), 3), ("machine".to_owned(), 1)]);
    let project = facility_project(
        &mut state,
        &holder,
        &site,
        &facility,
        &process_id,
        "expansion",
        FacilityProjectKind::Expand {
            capacity_after: capacity_after.clone(),
        },
        SimTime::EPOCH,
    );

    // (b) An expansion that does not raise the capacity, or that drops a
    // capability, (c) a construction on an operational asset, and an
    // expansion of an asset that is not operational, are refused.
    let current = state.facilities[&facility].capacity.clone();
    let dropped = BTreeMap::from([("bench".to_owned(), 3)]);
    let mut degraded = state.clone();
    {
        let asset = degraded.facilities.get_mut(&facility).expect("facility");
        asset.lifecycle = FacilityLifecycle::Degraded;
        asset.condition_per_mille = 600;
    }
    for (label, base, kind) in [
        (
            "unchanged capacity",
            &state,
            FacilityProjectKind::Expand {
                capacity_after: current,
            },
        ),
        (
            "dropped capability",
            &state,
            FacilityProjectKind::Expand {
                capacity_after: dropped,
            },
        ),
        ("construction", &state, FacilityProjectKind::Construction),
        (
            "degraded asset",
            &degraded,
            FacilityProjectKind::Expand {
                capacity_after: capacity_after.clone(),
            },
        ),
    ] {
        let mut refused = base.clone();
        let mut candidate = project.clone();
        candidate.kind = kind;
        let error = refused
            .apply_operation(
                &command(
                    &refused,
                    &holder,
                    "production:expansion:refused",
                    ProductionOperation::CreateFacilityProject { project: candidate },
                ),
                SimTime::EPOCH,
            )
            .expect_err(label);
        assert_eq!(
            error.code,
            canwu_api::ErrorCode::InvalidDomainRecord,
            "{label}"
        );
    }

    // (a) The expansion completes at exactly its capacity, even after the
    // asset fell to Degraded and stopped for repair while the work ran, and
    // the archive record of the completed project verifies.
    let project_id = project.id.clone();
    let mut order = work_order("production:order:expansion", &holder, &process_id, &site);
    order.lifecycle = WorkOrderLifecycle::Authorized;
    let order_id = order.id.clone();
    state.work_orders.insert(order_id.clone(), order);
    apply_steps(
        &mut state,
        &holder,
        project_id.as_str(),
        vec![
            (
                "create",
                ProductionOperation::CreateFacilityProject { project },
            ),
            (
                "authorize",
                ProductionOperation::AuthorizeFacilityProject {
                    project: project_id.clone(),
                },
            ),
            (
                "advance-half",
                ProductionOperation::AdvanceFacilityProject {
                    project: project_id.clone(),
                    completed_units: 5,
                },
            ),
            (
                "wear",
                record_condition(
                    &facility,
                    1,
                    600,
                    FacilityLifecycle::Degraded,
                    FacilityConditionCause::Wear,
                    ProductionEvidenceBinding {
                        kind: ProductionRequirementKind::Maintenance,
                        capability: "workshop-wear".to_owned(),
                        version: version::<ConditionReport>("works:flood-report"),
                        semantic_digest: "digest-workshop-wear".to_owned(),
                        available_quantity: 600,
                    },
                ),
            ),
            (
                "stop-for-repair",
                ProductionOperation::ResolveDegradedFacility {
                    work_order: order_id,
                    facility: facility.clone(),
                    choice: DegradedFacilityChoice::StopForRepair,
                    decision_ticket: canwu_api::DecisionTicketId::new(1),
                },
            ),
        ],
    );
    assert_eq!(
        state.facilities[&facility].lifecycle,
        FacilityLifecycle::Repairing
    );
    apply_steps(
        &mut state,
        &holder,
        project_id.as_str(),
        vec![(
            "advance-rest",
            ProductionOperation::AdvanceFacilityProject {
                project: project_id.clone(),
                completed_units: 5,
            },
        )],
    );
    assert_eq!(
        state.facility_projects[&project_id].lifecycle,
        FacilityProjectLifecycle::Commissioning
    );
    assert_eq!(
        state.facility_projects[&project_id]
            .resulting_asset
            .as_ref()
            .expect("derived expansion result")
            .capacity,
        capacity_after
    );
    let completed = complete_project_through_ingress(state, &project_id, &holder, 217);
    let expanded = &completed.facilities[&facility];
    assert_eq!(expanded.generation, 2);
    assert_eq!(expanded.lifecycle, FacilityLifecycle::Operational);
    assert_eq!(expanded.condition_per_mille, 1_000);
    assert_eq!(expanded.capacity, capacity_after);
    assert_eq!(expanded.usable_capacity("bench"), 3);
    let prepared = completed
        .prepare_production_archive(1, &())
        .expect("expansion project archive");
    assert_eq!(
        prepared.blob.project_records[0].resulting_asset.capacity,
        capacity_after
    );
    prepared
        .store_and_verify(&TestProductionArchiveStore::default())
        .expect("the expansion archive record verifies");

    // A second level runs to completion while the first project is still hot
    // (Completed, not archived). The completion cooldown admits its lease a
    // minute later.
    let level_two = BTreeMap::from([("bench".to_owned(), 5), ("machine".to_owned(), 1)]);
    let mut next = cite_seeded_versions(&completed);
    let second = facility_project(
        &mut next,
        &holder,
        &site,
        &facility,
        &process_id,
        "expansion-level-two",
        FacilityProjectKind::Expand {
            capacity_after: level_two.clone(),
        },
        SimTime::from_minutes(1),
    );
    assert_eq!(second.base_generation, 2);
    let second_id = second.id.clone();
    advance_project_to_commissioning(&mut next, &holder, second);
    let leveled = complete_project_through_ingress(next, &second_id, &holder, 218);
    assert_eq!(
        leveled.facility_projects[&project_id].lifecycle,
        FacilityProjectLifecycle::Completed,
        "the first level is still hot"
    );
    let expanded = &leveled.facilities[&facility];
    assert_eq!(expanded.generation, 3);
    assert_eq!(expanded.capacity, level_two);
    leveled
        .validate()
        .expect("a hot completed project accepts a later generation of its asset");
}

/// G-140 (resource archive horizon), design §11 tests 14, 18 and 19 (P):
/// the production pin participant keeps every archived resource record a
/// live project or execution reads reachable across horizon advances, sweeps
/// and restores.
///
/// The design names `tests/gap_g140_production_pins.rs`; these tests sit
/// here instead because they build on this file's private fixtures (the
/// `e-prd-leg` project of
/// `a_held_input_whose_consumed_leg_was_archived_restores_from_the_resource_archive`,
/// and the live completion fixture). They drive a `Canwu`, as those
/// fixtures do, not a `CompactedCanwu`. None of them has been run by its
/// author (the package rules allow compiling only).
///
/// Each run sets a ten-minute horizon limit (`H`) and opens one advance
/// every 20 minutes, so every commit is older than `H` and the line is the
/// head each time. A record leaves when its revision is below the cut, and
/// the cut of an advance is the previous advance's line, so a held record
/// is carried every few advances.
///
/// Why each fails on a wrong build:
/// - without the production pin participant, or with one that leaves out a
///   key, the advance that moves the cut past that key's record either
///   refuses its closing commit with `PinNotCarried` (the step assertion
///   fails) or, with no pin at all, does not carry it, so the carried count
///   never reaches two and the sweep deletes the only copy, and the restore
///   that reads it fails;
/// - a production restore that walks the resource archive chain past the
///   cut, or does not accept a witness behind the cut by its record count,
///   fails on the swept store;
/// - a horizon step that ignored the pins would carry nothing, and the
///   forged pin set of test 18 would not be refused.
mod gap_g140_production_pins {
    use super::*;
    use canwu_resource::{
        RESOURCE_ARCHIVE_PIN_ARCHIVE, ResourceArchiveHorizonLimitsV1,
        ResourceArchiveHorizonRefusalV1, ResourceArchiveHorizonStateV1,
        ResourceArchiveMaintenanceDispositionV1, ResourceArchiveMaintenanceReceiptV1,
        ResourceArchiveStepBudgetV1, ResourceTerminalRecordKeyV1 as Key,
    };

    /// The horizon limit `H` of every run here.
    const MIN_AGE_MINUTES: i64 = 10;
    /// The minutes between two advances; more than `H`.
    const ADVANCE_EVERY_MINUTES: i64 = 20;
    /// The most advances a run opens before it gives up.
    const MAX_ADVANCES: usize = 12;
    /// The most steps one advance takes before it gives up.
    const MAX_STEPS: usize = 64;
    /// The resource archive namespaces a sweep deletes from, the horizon's
    /// filter pages included.
    const RESOURCE_NAMESPACES: [&str; 6] = [
        canwu_resource::RESOURCE_ARCHIVE_BLOB_NAMESPACE,
        canwu_resource::RESOURCE_ARCHIVE_MEMBERSHIP_PAGE_NAMESPACE,
        canwu_resource::RESOURCE_ARCHIVE_TEMPORAL_PAGE_NAMESPACE,
        canwu_resource::RESOURCE_ARCHIVE_LOOKUP_PAGE_NAMESPACE,
        canwu_resource::RESOURCE_ARCHIVE_INDEX_DIRECTORY_NAMESPACE,
        canwu_resource::RESOURCE_ARCHIVE_FILTER_PAGE_NAMESPACE,
    ];

    fn horizon_limits() -> ResourceArchiveHorizonLimitsV1 {
        ResourceArchiveHorizonLimitsV1 {
            min_age: canwu_api::SimDuration::minutes(MIN_AGE_MINUTES),
        }
    }

    fn resource_root(canwu: &Canwu) -> ResourceState {
        canwu_resource::resource_state(canwu)
            .expect("resource state query")
            .expect("resource state")
            .1
    }

    fn horizon(canwu: &Canwu) -> ResourceArchiveHorizonStateV1 {
        canwu_resource::resource_archive_horizon(canwu)
            .expect("resource archive horizon query")
            .expect("the first commit under the limit starts the horizon")
    }

    fn pin_key(key: &Key) -> String {
        canwu_resource::resource_archive_pin_key(key).expect("resource archive pin key")
    }

    /// Asserts that the production participant pins `key` for the live
    /// object labelled `<kind>:<id>`.
    fn assert_pinned_by(canwu: &Canwu, key: &Key, kind: &str, id: &str) {
        let pins = canwu
            .archive_pins(RESOURCE_ARCHIVE_PIN_ARCHIVE)
            .expect("resource archive pins");
        let label = format!("{kind}:{id}");
        assert!(
            pins.pins.get(&pin_key(key)).is_some_and(|holders| holders
                .iter()
                .any(|holder| holder.plugin == canwu_production::PLUGIN_NAME
                    && holder.holder.ends_with(&label))),
            "production pins {key:?} for {label}"
        );
    }

    /// Asserts that `key` is hot in `root` or found in its archive.
    fn assert_readable(root: &ResourceState, store: &TestProductionArchiveStore, key: &Key) {
        let hot = root
            .terminal_archive_candidates
            .values()
            .any(|candidate| candidate == key)
            || matches!(key, Key::ExternalCompletionParticipant(acquisition)
                if root.external_completion_participants.participant(acquisition).is_some());
        let found = canwu_resource::archived_resource_terminal_record(root, store, key)
            .expect("resource archive lookup")
            .as_found()
            .is_some();
        assert!(hot || found, "{key:?} is hot or found in the archive");
    }

    /// Settles a boundary at each pending ingress due before `at`, oldest
    /// first, then one at `at`: G-122's contract for a host that steps with
    /// raw boundaries (no boundary may step past earlier canonical ingress,
    /// such as a demand's expiry wake).
    fn settle_at(canwu: &mut Canwu, at: SimTime, what: &str) {
        let mut settled: Option<SimTime> = None;
        while let Some(due) = canwu
            .pending_ingress()
            .map(|record| record.due_at)
            .filter(|due| *due < at)
            .min()
        {
            // Still due at a time already settled: the boundary at `at`
            // reports it.
            if settled.is_some_and(|last| due <= last) {
                break;
            }
            canwu
                .settle_boundary(BoundaryRequest::at(due))
                .unwrap_or_else(|error| panic!("{what}: the boundary at an earlier wake: {error}"));
            settled = Some(due);
        }
        canwu
            .settle_boundary(BoundaryRequest::at(at))
            .unwrap_or_else(|error| panic!("{what}: {error:?}"));
    }

    /// Enqueues `prepared`, settles it at `at`, acknowledges its retention
    /// and returns its receipt.
    fn settle_commit(
        canwu: &mut Canwu,
        store: &TestProductionArchiveStore,
        prepared: &canwu_resource::PreparedResourceArchiveBatchV1,
        at: SimTime,
    ) -> ResourceArchiveMaintenanceReceiptV1 {
        let ingress = canwu_resource::enqueue_resource_archive(canwu, prepared, store)
            .expect("enqueue the resource archive commit");
        canwu
            .settle_boundary(BoundaryRequest::at(at))
            .expect("resource archive commit boundary");
        let receipt = resource_root(canwu)
            .archive_maintenance_receipts
            .values()
            .find(|receipt| receipt.retention_handle_id == ingress.retention_handle_id)
            .cloned()
            .expect("the commit's receipt");
        canwu_resource::finalize_resource_archive_retention(canwu, store, &ingress)
            .expect("acknowledge the commit's retention");
        canwu
            .settle_boundary(BoundaryRequest::at(at))
            .expect("retention acknowledgement boundary");
        receipt
    }

    /// One ordinary resource archive commit of every hot candidate at `at`;
    /// it must apply.
    fn ordinary_commit(
        canwu: &mut Canwu,
        store: &TestProductionArchiveStore,
        at: SimTime,
    ) -> ResourceArchiveMaintenanceReceiptV1 {
        settle_at(canwu, at, "advance to the commit time");
        let root = resource_root(canwu);
        let limit = root
            .terminal_archive_candidates
            .len()
            .min(root.limits.max_archive_candidates);
        let prepared = root
            .prepare_resource_archive(limit, store)
            .expect("prepare an ordinary resource archive commit");
        let receipt = settle_commit(canwu, store, &prepared, at);
        assert_eq!(
            receipt.disposition,
            ResourceArchiveMaintenanceDispositionV1::Applied,
            "the ordinary commit applies"
        );
        receipt
    }

    /// Prepares the next horizon step at `at` against `pins`.
    fn prepare_step(
        canwu: &Canwu,
        store: &TestProductionArchiveStore,
        at: SimTime,
        open: bool,
        pins: &canwu_api::ArchivePinSet,
    ) -> Option<canwu_resource::PreparedResourceArchiveBatchV1> {
        let root = resource_root(canwu);
        root.prepare_resource_archive_horizon(
            root.limits.max_archive_candidates,
            ResourceArchiveStepBudgetV1::default(),
            open,
            store,
            at,
            None,
            pins,
        )
        .expect("prepare a horizon step")
    }

    /// Opens one advance at `at` and steps it, with the run's own pins,
    /// until nothing is due. Every step applies with no refusal. Returns
    /// every key the advance carried.
    fn advance(canwu: &mut Canwu, store: &TestProductionArchiveStore, at: SimTime) -> Vec<Key> {
        settle_at(canwu, at, "advance to the horizon time");
        let mut carried = Vec::new();
        let mut open = true;
        for step in 0..MAX_STEPS {
            let pins = canwu
                .archive_pins(RESOURCE_ARCHIVE_PIN_ARCHIVE)
                .expect("resource archive pins");
            let Some(prepared) = prepare_step(canwu, store, at, open, &pins) else {
                return carried;
            };
            open = false;
            carried.extend(prepared.carried.iter().cloned());
            let receipt = settle_commit(canwu, store, &prepared, at);
            assert_eq!(
                (receipt.disposition, receipt.horizon_refusal),
                (ResourceArchiveMaintenanceDispositionV1::Applied, None),
                "horizon step {step} applies with no refusal"
            );
        }
        panic!("a horizon advance did not finish in {MAX_STEPS} steps");
    }

    /// Deletes every resource archive object the run's reachability
    /// manifest does not keep, as a host's sweep does; returns how many.
    fn sweep(canwu: &Canwu, store: &TestProductionArchiveStore) -> usize {
        let manifest = canwu
            .archive_reachability_manifest(
                &[],
                &canwu_api::StatePageRetentionLedger::default(),
                &(),
                store,
            )
            .expect("archive reachability manifest");
        let keep = canwu_api::archive_sweep_keep_set(&manifest, &[]).expect("sweep keep set");
        let mut objects = store.objects.write().unwrap();
        let before = objects.len();
        objects.retain(|(namespace, id), _| {
            !RESOURCE_NAMESPACES.contains(&namespace.as_str())
                || keep.get(namespace).is_some_and(|ids| ids.contains(id))
        });
        before - objects.len()
    }

    /// Restores the run's snapshot from the swept store through the
    /// production archive checks, runs the resource restore check against
    /// the run's floor, and asserts the production root came back exactly.
    fn assert_restores(
        canwu: &Canwu,
        store: &TestProductionArchiveStore,
        plugins: &[&dyn canwu_api::SimulationPlugin],
    ) -> Canwu {
        let floor = canwu_resource::resource_archive_sweep_floor(canwu).expect("sweep floor");
        let restored = from_production_snapshot_json_with_archives(
            &canwu.snapshot_json().expect("snapshot"),
            plugins,
            Arc::new(store.clone()),
            Arc::new(store.clone()),
        )
        .expect("the run restores from the swept store");
        canwu_resource::check_resource_archive_restore(&restored, store, &floor)
            .expect("the restore check passes");
        assert_eq!(production_state(&restored), production_state(canwu));
        restored
    }

    /// Opens advances every [`ADVANCE_EVERY_MINUTES`] after `from_minutes`,
    /// sweeping and restoring after each, until the cut has moved at least
    /// three times (three horizons) and every key of `carried` was carried
    /// at least twice. Every key of `held` stays hot or found throughout.
    /// Returns the minute of the last advance.
    fn advance_until_carried_twice(
        canwu: &mut Canwu,
        store: &TestProductionArchiveStore,
        plugins: &[&dyn canwu_api::SimulationPlugin],
        held: &BTreeSet<Key>,
        carried: &BTreeSet<Key>,
        from_minutes: i64,
    ) -> i64 {
        let mut counts: BTreeMap<Key, usize> = BTreeMap::new();
        let mut cut_moves = 0_usize;
        let mut minutes = from_minutes;
        for _ in 0..MAX_ADVANCES {
            minutes += ADVANCE_EVERY_MINUTES;
            let cut_before = horizon(canwu).cut_revision();
            for key in advance(canwu, store, SimTime::from_minutes(minutes)) {
                *counts.entry(key).or_default() += 1;
            }
            if horizon(canwu).cut_revision() > cut_before {
                cut_moves += 1;
            }
            sweep(canwu, store);
            let root = resource_root(canwu);
            for key in held {
                assert_readable(&root, store, key);
            }
            assert_restores(canwu, store, plugins);
            if cut_moves >= 3
                && carried
                    .iter()
                    .all(|key| counts.get(key).copied().unwrap_or(0) >= 2)
            {
                return minutes;
            }
        }
        panic!(
            "after {MAX_ADVANCES} advances the cut moved {cut_moves} times and the carried counts \
             are {counts:?}"
        );
    }

    /// The `e-prd-leg` project under the horizon limit: its input's
    /// consumption and outcome are in a hand-built archive commit (revision
    /// 1, written before the limit, so its entries read as `F − 1`), and its
    /// consumed leg is hot and an archive candidate. The run reads the store
    /// through its archive provider.
    fn held_leg_project(
        label: &str,
    ) -> (
        Canwu,
        TestProductionArchiveStore,
        FacilityProjectId,
        ResourceInputBinding,
    ) {
        held_leg_project_in(label, false)
    }

    /// [`held_leg_project`] with the plugins registered production first, or,
    /// when `reversed`, production last.
    fn held_leg_project_in(
        label: &str,
        reversed: bool,
    ) -> (
        Canwu,
        TestProductionArchiveStore,
        FacilityProjectId,
        ResourceInputBinding,
    ) {
        let (mut production, holder, site_id, facility_id) = base_state();
        production
            .facilities
            .get_mut(&facility_id)
            .expect("facility")
            .lifecycle = FacilityLifecycle::Planned;
        let process_id =
            ProcessRevisionId::new("production:household-process:v1").expect("process");
        production
            .processes
            .get_mut(&process_id)
            .expect("process")
            .requirements
            .clear();
        let mut project = facility_project(
            &mut production,
            &holder,
            &site_id,
            &facility_id,
            &process_id,
            label,
            FacilityProjectKind::Construction,
            SimTime::EPOCH,
        );
        project.evidence.clear();
        let (technology, technology_records) = restorable_project_technology(&holder);
        project.technology = technology;

        let mut resource = resource_state_for_project(&production, &project);
        resource.limits.archive_horizon = Some(horizon_limits());
        let leg_id = project.inputs[0].allocation_leg.id.clone();
        let mut leg = resource
            .allocation_legs
            .get(&leg_id)
            .cloned()
            .expect("consumed input leg");
        seal_allocation_leg(&mut leg);
        resource.allocation_legs.insert(leg_id.clone(), leg.clone());
        project.inputs[0].allocation_leg = ResourceAllocationLegVersionV1::from(&leg);
        canonicalize_archived_resource_input(&mut project.inputs[0]);
        let sequence = resource.next_admitted_sequence;
        resource.next_admitted_sequence = sequence + 1;
        resource
            .terminal_archive_candidates
            .insert(sequence, Key::AllocationLeg(leg_id));
        resource
            .refresh_hot_terminal_ledger()
            .expect("hot terminal ledger with the consumed leg");
        let store = TestProductionArchiveStore::default();
        archive_resource_input(&mut resource, &store, &project.inputs[0]);
        resource
            .validate()
            .expect("resource root under the horizon limit");

        let project_id = project.id.clone();
        let input = project.inputs[0].clone();
        for (step, operation) in [
            (
                "create",
                ProductionOperation::CreateFacilityProject {
                    project: project.clone(),
                },
            ),
            (
                "authorize",
                ProductionOperation::AuthorizeFacilityProject {
                    project: project_id.clone(),
                },
            ),
        ] {
            production
                .apply_operation(
                    &command(
                        &production,
                        &holder,
                        &format!("production:{label}:{step}"),
                        operation,
                    ),
                    SimTime::EPOCH,
                )
                .expect("held leg project fixture");
        }
        let mut scenario = scenario_with_production(production);
        scenario
            .domain_records
            .extend(resource.into_records().expect("resource root"));
        scenario.domain_records.extend(technology_records);
        let production_plugin = ProductionPlugin;
        let resource_plugin = ResourcePlugin::default();
        let technology_plugin = canwu_technology::TechnologyPlugin;
        let plugins: [&dyn canwu_api::SimulationPlugin; 3] = if reversed {
            [&technology_plugin, &resource_plugin, &production_plugin]
        } else {
            [&production_plugin, &resource_plugin, &technology_plugin]
        };
        let mut canwu =
            Canwu::new_with_plugins(240, scenario, &plugins).expect("held leg project runtime");
        canwu.set_plugin_archive_object_provider(Arc::new(store.clone()));
        (canwu, store, project_id, input)
    }

    /// The input keys a project holds: consumption, consume outcome, leg.
    fn input_keys(input: &ResourceInputBinding) -> [Key; 3] {
        [
            Key::Consumption(input.consumption.id.clone()),
            Key::Outcome(input.consumption_outcome.operation_key.clone()),
            Key::AllocationLeg(input.allocation_leg.id.clone()),
        ]
    }

    /// Test 14. A long facility project keeps its witness, its inputs (the
    /// leg included) and its participant acknowledgement readable across
    /// three horizons, each followed by a sweep and a restore; every held
    /// input key that leaves the window is carried, twice.
    ///
    /// The witness names the archive head of revision 3; once the cut has
    /// passed it, its directory may be swept, and the restore accepts it by
    /// its record count (N3). The participant's record stays hot while the
    /// project runs, so it is pinned but never carried.
    ///
    /// It fails if the production participant does not pin a project's
    /// inputs (a step refuses or the swept restore cannot read an input), or
    /// if the restore walks the chain past the cut or refuses a witness
    /// behind it.
    #[test]
    fn a_long_facility_project_restores_across_sweeps() {
        let (mut canwu, store, project_id, input) = held_leg_project("g140-long-project");
        let production_plugin = ProductionPlugin;
        let resource_plugin = ResourcePlugin::default();
        let technology_plugin = canwu_technology::TechnologyPlugin;
        let plugins: [&dyn canwu_api::SimulationPlugin; 3] =
            [&production_plugin, &resource_plugin, &technology_plugin];

        // Revision 2 takes the leg and starts the horizon (F = 2); revision
        // 3 takes revision 2's receipt, so a line can be drawn at 3.
        ordinary_commit(&mut canwu, &store, SimTime::from_minutes(1));
        assert_eq!(horizon(&canwu).first_limited_revision, 2);
        ordinary_commit(&mut canwu, &store, SimTime::from_minutes(2));

        let participant = Key::ExternalCompletionParticipant(
            production_state(&canwu).facility_projects[&project_id]
                .completion_certificate
                .acquisition
                .clone(),
        );
        enqueue_production_resource_continuation(&mut canwu, &project_id, &store)
            .expect("the continuation witness ingress");
        settle_at(
            &mut canwu,
            SimTime::from_minutes(3),
            "continuation witness boundary",
        );
        let witness = production_state(&canwu).resource_continuation_witnesses[&project_id].clone();

        let inputs: BTreeSet<Key> = input_keys(&input).into_iter().collect();
        let mut held = inputs.clone();
        held.insert(participant);
        for key in &held {
            assert_pinned_by(&canwu, key, "project", project_id.as_str());
        }
        advance_until_carried_twice(&mut canwu, &store, &plugins, &held, &inputs, 3);

        let cut = horizon(&canwu).cut.expect("a cut in force");
        assert!(
            witness.resource_archive_record_count <= cut.behind_record_count,
            "the witness names a head behind the cut"
        );
        let restored = assert_restores(&canwu, &store, &plugins);
        assert_eq!(
            production_state(&restored).resource_continuation_witnesses[&project_id],
            witness,
            "the witness behind the cut is kept and accepted by its count"
        );
        validate_production_resource_continuation(&resource_root(&restored), &store, &input)
            .expect("the restored project reads its carried inputs");
    }

    /// Test 18 (S9), on top of `e-prd-leg`. A project's input leg is
    /// archived by an ordinary commit, carried across a cut, swept behind
    /// (its first commit's directory is deleted), and the project restores
    /// from the carried copy. A forged pin set that leaves the leg out makes
    /// the closing step a `RejectedStale` commit with `PinNotCarried`
    /// naming the leg's pin key and the production holder.
    ///
    /// It assumes the advance that moves the cut past the leg opens and
    /// closes in one step, which it does at the default step budget for
    /// this handful of records.
    ///
    /// It fails if the boundary does not check the closing step's carry
    /// against the pins, if the production participant does not pin the
    /// leg, or if the restore cannot read the leg once its first commit is
    /// swept.
    #[test]
    fn a_held_input_leg_carried_across_a_cut_restores() {
        let (mut canwu, store, project_id, input) = held_leg_project("g140-held-leg");
        let production_plugin = ProductionPlugin;
        let resource_plugin = ResourcePlugin::default();
        let technology_plugin = canwu_technology::TechnologyPlugin;
        let plugins: [&dyn canwu_api::SimulationPlugin; 3] =
            [&production_plugin, &resource_plugin, &technology_plugin];
        let leg_key = Key::AllocationLeg(input.allocation_leg.id.clone());
        let leg_pin = pin_key(&leg_key);

        let first = ordinary_commit(&mut canwu, &store, SimTime::from_minutes(1));
        assert!(
            !resource_root(&canwu)
                .allocation_legs
                .contains_key(&input.allocation_leg.id),
            "the ordinary commit took the consumed leg out of the hot root"
        );
        ordinary_commit(&mut canwu, &store, SimTime::from_minutes(2));
        assert_pinned_by(&canwu, &leg_key, "project", project_id.as_str());

        // The first advance draws a line and cuts nothing.
        let at = SimTime::from_minutes(20);
        assert!(advance(&mut canwu, &store, at).is_empty());
        assert_eq!(horizon(&canwu).cut_revision(), 1);

        // The second cuts at the first line, past the leg's commit. With
        // the leg's pin taken out, the step leaves it behind and the
        // boundary refuses the closing commit.
        let at = SimTime::from_minutes(40);
        canwu
            .settle_boundary(BoundaryRequest::at(at))
            .expect("advance to the second horizon");
        let mut forged = canwu
            .archive_pins(RESOURCE_ARCHIVE_PIN_ARCHIVE)
            .expect("resource archive pins");
        assert!(forged.pins.remove(&leg_pin).is_some(), "the leg is pinned");
        let prepared =
            prepare_step(&canwu, &store, at, true, &forged).expect("the second advance opens");
        assert!(!prepared.carried.contains(&leg_key));
        let refused = settle_commit(&mut canwu, &store, &prepared, at);
        assert_eq!(
            refused.disposition,
            ResourceArchiveMaintenanceDispositionV1::RejectedStale
        );
        match refused.horizon_refusal {
            Some(ResourceArchiveHorizonRefusalV1::PinNotCarried { key, holder }) => {
                assert_eq!(key, leg_pin);
                assert_eq!(holder.plugin, canwu_production::PLUGIN_NAME);
                assert!(
                    holder
                        .holder
                        .ends_with(&format!("project:{}", project_id.as_str()))
                );
            }
            other => panic!("the forged closing step is refused for the leg: {other:?}"),
        }
        assert_eq!(
            horizon(&canwu).cut_revision(),
            1,
            "the refusal moved nothing"
        );

        // The same advance with the run's own pins carries the leg.
        let carried = advance(&mut canwu, &store, at);
        assert!(carried.contains(&leg_key), "the leg is carried");
        assert!(
            horizon(&canwu).cut_revision() > 2,
            "the cut passed the leg's commit"
        );

        sweep(&canwu, &store);
        assert!(
            !store.objects.read().unwrap().contains_key(&(
                canwu_resource::RESOURCE_ARCHIVE_INDEX_DIRECTORY_NAMESPACE.to_owned(),
                first.directory_root.clone(),
            )),
            "the leg's first commit is swept"
        );
        let restored = assert_restores(&canwu, &store, &plugins);
        validate_production_resource_continuation(&resource_root(&restored), &store, &input)
            .expect("the restored project reads its carried leg");
        assert!(
            production_state(&restored)
                .facility_projects
                .contains_key(&project_id)
        );
    }

    /// Test 19 (B1). A settled execution the production root keeps holds its
    /// output outcomes and its resource participant. Under the horizon
    /// limit an ordinary commit archives them, and across three horizons
    /// each is carried, twice, with a sweep and a restore after every
    /// advance.
    ///
    /// It fails if the production participant does not pin an execution's
    /// output outcomes or its participant: the closing step that leaves one
    /// behind is refused, or the swept restore cannot read it.
    ///
    /// Every binding of the execution has a real body (the restorable
    /// fixture), so each restore reads the whole execution: its evidence
    /// and technology records, its inputs (consumption and outcome in the
    /// fixture's pre-limit commit, the leg in the first limited one), its
    /// outputs and its participant.
    #[test]
    fn a_settled_execution_kept_in_the_root_restores_across_three_horizons() {
        let RestorableCompletionFixture {
            live:
                LiveCompletionFixture {
                    production,
                    mut resource,
                    holder,
                    execution,
                    acquisition,
                    ..
                },
            store,
            records,
        } = restorable_live_completion_fixture();
        resource.limits.archive_horizon = Some(horizon_limits());
        let mut scenario = scenario_with_production(production);
        scenario
            .domain_records
            .extend(resource.into_records().expect("resource output root"));
        scenario.domain_records.extend(records);
        let production_plugin = ProductionPlugin;
        let resource_plugin = ResourcePlugin::default();
        let technology_plugin = canwu_technology::TechnologyPlugin;
        let plugins: [&dyn canwu_api::SimulationPlugin; 3] =
            [&production_plugin, &resource_plugin, &technology_plugin];
        let mut canwu =
            Canwu::new_with_plugins(241, scenario, &plugins).expect("live-completion runtime");
        canwu.set_plugin_archive_object_provider(Arc::new(store.clone()));
        let later = SimTime::from_minutes(30);
        complete_live_execution(&mut canwu, &holder, &execution, later);
        for boundary in 0..12 {
            canwu
                .settle_boundary(BoundaryRequest::at(later))
                .unwrap_or_else(|error| panic!("live completion boundary {boundary}: {error}"));
            if production_state(&canwu).completion_acquisitions[&acquisition].state
                == canwu_resource::CompletionLeaseAcquisitionStateV1::Released
            {
                break;
            }
        }
        let settled = production_state(&canwu).executions[&execution].clone();
        assert_eq!(settled.lifecycle, WorkOrderLifecycle::Settled);

        // The first commit under the limit takes the outputs, the completed
        // participant and the consumed leg (F = 2: revision 1 is the
        // fixture's pre-limit commit of the input's consumption and outcome).
        ordinary_commit(&mut canwu, &store, SimTime::from_minutes(31));
        assert_eq!(horizon(&canwu).first_limited_revision, 2);
        // Revision 1 has no maintenance receipt, so no line can be drawn at
        // revision 2 (the line's previous commit must have one). Revision 3
        // takes revision 2's receipt, so a line can be drawn at 3, as in
        // `a_long_facility_project_restores_across_sweeps`.
        ordinary_commit(&mut canwu, &store, SimTime::from_minutes(32));
        let mut carried: BTreeSet<Key> = settled
            .output_requests
            .iter()
            .map(|request| Key::Outcome(request.operation_key.clone()))
            .collect();
        assert!(!carried.is_empty(), "the execution has output outcomes");
        carried.insert(Key::ExternalCompletionParticipant(acquisition.clone()));
        for key in &carried {
            assert_pinned_by(&canwu, key, "execution", execution.as_str());
        }
        advance_until_carried_twice(&mut canwu, &store, &plugins, &carried, &carried, 32);
        assert!(
            production_state(&canwu).executions.contains_key(&execution),
            "the settled execution stays in the production root"
        );
        let root = resource_root(&canwu);
        for key in &carried {
            assert!(
                canwu_resource::archived_resource_terminal_record(&root, &store, key)
                    .expect("resource archive lookup")
                    .as_found()
                    .is_some(),
                "{key:?} is found in the window"
            );
        }
    }

    /// B6 and S17 with the real plugins (r1b R13). The production plugin,
    /// a pin participant of the resource archive, activates without the
    /// resource plugin that owns it, settles a boundary, and restores from a
    /// snapshot and from a continuation checkpoint; each run lists
    /// `(canwu-production, <resource archive>)` as its one unowned target,
    /// and asking it for the archive's pins fails with `InvalidInput` naming
    /// the archive. A kernel that refuses a participant without its owner,
    /// or one that hands back an empty pin set, fails here.
    #[test]
    fn the_production_participant_runs_without_the_resource_owner() {
        let (production, ..) = base_state();
        let production_plugin = ProductionPlugin;
        let plugins: [&dyn canwu_api::SimulationPlugin; 1] = [&production_plugin];
        let mut canwu =
            Canwu::new_with_plugins(242, scenario_with_production(production), &plugins)
                .expect("production activates without the archive's owner");
        canwu
            .settle_boundary(BoundaryRequest::at(SimTime::from_minutes(1)))
            .expect("a boundary settles without the owner");
        let unowned = BTreeSet::from([(
            canwu_production::PLUGIN_NAME.to_owned(),
            RESOURCE_ARCHIVE_PIN_ARCHIVE.to_owned(),
        )]);
        assert_eq!(canwu.unowned_archive_pin_targets(), unowned);
        let error = canwu
            .archive_pins(RESOURCE_ARCHIVE_PIN_ARCHIVE)
            .expect_err("no owner, no pins");
        assert_eq!(error.code, canwu_api::ErrorCode::InvalidInput);
        assert!(
            error.message.contains(RESOURCE_ARCHIVE_PIN_ARCHIVE),
            "{error:?}"
        );

        let restored = Canwu::from_snapshot_json_with_plugins(
            &canwu.snapshot_json().expect("snapshot"),
            &plugins,
        )
        .expect("the run restores from a snapshot without the owner");
        assert_eq!(restored.unowned_archive_pin_targets(), unowned);
        assert_eq!(production_state(&restored), production_state(&canwu));
        let (checkpoint, hash) = canwu
            .continuation_checkpoint()
            .expect("continuation checkpoint");
        let continued = canwu_api::CompactedCanwu::from_continuation_checkpoint_verified(
            checkpoint, &hash, &plugins,
        )
        .expect("the run continues from a checkpoint without the owner");
        assert_eq!(continued.unowned_archive_pin_targets(), unowned);
        assert_eq!(
            continued
                .archive_pins(RESOURCE_ARCHIVE_PIN_ARCHIVE)
                .expect_err("no owner, no pins")
                .code,
            canwu_api::ErrorCode::InvalidInput
        );
    }

    /// S17 with the real plugins (r1b R13). With production and resource
    /// registered in either order, nothing is unowned, the production
    /// participant pins a project's input leg, and the boundary collects that
    /// pin at a close: a closing step prepared with the leg's pin removed is
    /// a `RejectedStale` commit with `PinNotCarried` naming production as the
    /// holder, and the same advance with the run's pins carries the leg. A
    /// kernel whose collection depends on the registration order leaves the
    /// leg behind in one of the orders, so it fails.
    #[test]
    fn production_pins_are_collected_at_a_close_in_either_registration_order() {
        for reversed in [false, true] {
            let (mut canwu, store, project_id, input) = held_leg_project_in("g140-order", reversed);
            assert!(
                canwu.unowned_archive_pin_targets().is_empty(),
                "reversed {reversed}: every pin target is owned"
            );
            let leg_key = Key::AllocationLeg(input.allocation_leg.id.clone());
            let leg_pin = pin_key(&leg_key);
            ordinary_commit(&mut canwu, &store, SimTime::from_minutes(1));
            ordinary_commit(&mut canwu, &store, SimTime::from_minutes(2));
            assert_pinned_by(&canwu, &leg_key, "project", project_id.as_str());
            assert!(advance(&mut canwu, &store, SimTime::from_minutes(20)).is_empty());

            let at = SimTime::from_minutes(40);
            canwu
                .settle_boundary(BoundaryRequest::at(at))
                .expect("advance to the second horizon");
            let mut forged = canwu
                .archive_pins(RESOURCE_ARCHIVE_PIN_ARCHIVE)
                .expect("resource archive pins");
            assert!(forged.pins.remove(&leg_pin).is_some(), "the leg is pinned");
            let prepared =
                prepare_step(&canwu, &store, at, true, &forged).expect("the advance opens");
            let refused = settle_commit(&mut canwu, &store, &prepared, at);
            assert_eq!(
                refused.disposition,
                ResourceArchiveMaintenanceDispositionV1::RejectedStale,
                "reversed {reversed}"
            );
            match refused.horizon_refusal {
                Some(ResourceArchiveHorizonRefusalV1::PinNotCarried { key, holder }) => {
                    assert_eq!(key, leg_pin);
                    assert_eq!(holder.plugin, canwu_production::PLUGIN_NAME);
                }
                other => panic!("reversed {reversed}: the close is refused for the leg: {other:?}"),
            }
            let carried = advance(&mut canwu, &store, at);
            assert!(carried.contains(&leg_key), "reversed {reversed}");
        }
    }
}

/// G-141 fix 1: the receipt checks of the production validators on a handle
/// restored from a continuation checkpoint, whose history begins at its
/// continuation base. Each save is checked on the live `Canwu` that wrote it
/// (no cut) and on the `CompactedCanwu` restored from its continuation
/// checkpoint, through the verified restore. None of these tests has been
/// run by its author (the package rules forbid it).
mod gap_g141_history_cut {
    use super::*;
    use canwu_api::{
        BoundaryWindow, CanwuError, CanwuRun, CommandAttemptId, CompactedCanwu, ContinuationBase,
        DomainRecord, DomainRecordKind, DomainRecordRef, ErrorCode, EvidenceCursor, IngressReceipt,
        IngressRecord, KnowledgeHeads, KnowledgeQuery, KnowledgeQueryResult, KnowledgeRecordKind,
        KnowledgeRecordView, KnowledgeSubject, PluginIngressPermit, SimDuration,
    };

    /// A run handle that answers for the production root with a forged copy
    /// and reads everything else from the run it wraps, as the resource
    /// host-reader tests' `Altered` handle does. Restores refuse a forged
    /// root by the state commitment or the continuation hash, so this is how
    /// a test puts one in front of the validator on either handle.
    struct ForgedRoot<'r> {
        run: &'r dyn CanwuRun,
        root: Arc<DomainRecord>,
    }

    impl<'r> ForgedRoot<'r> {
        /// Decodes the run's production root, applies `edit`, and encodes
        /// it canonically: the forged root passes the root's own checks.
        fn new(run: &'r dyn CanwuRun, edit: impl FnOnce(&mut ProductionState)) -> Self {
            let mut state = production_root_state(run, None)
                .expect("production query")
                .expect("production root");
            edit(&mut state);
            let reference = state.runtime_reference().into_untyped();
            let live = run.domain_record(&reference).expect("live root").clone();
            let encoded = state.into_initial_record().expect("forged root encodes");
            Self {
                run,
                root: Arc::new(DomainRecord {
                    payload: encoded.payload,
                    references: encoded.references,
                    ..live
                }),
            }
        }

        fn read<'a>(&'a self, record: &'a DomainRecord) -> &'a DomainRecord {
            if record.reference == self.root.reference {
                self.root.as_ref()
            } else {
                record
            }
        }
    }

    impl CanwuRun for ForgedRoot<'_> {
        fn time(&self) -> SimTime {
            self.run.time()
        }
        fn revision(&self) -> u64 {
            self.run.revision()
        }
        fn checkpoint_hash(&self) -> &str {
            self.run.checkpoint_hash()
        }
        fn entity_exists(&self, entity: &EntityRef) -> bool {
            self.run.entity_exists(entity)
        }
        fn domain_record(&self, reference: &DomainRecordRef) -> Option<&DomainRecord> {
            self.run
                .domain_record(reference)
                .map(|record| self.read(record))
        }
        fn domain_records(&self) -> Box<dyn Iterator<Item = &DomainRecord> + '_> {
            Box::new(self.run.domain_records().map(|record| self.read(record)))
        }
        fn current_domain_record_version(
            &self,
            reference: &DomainRecordRef,
        ) -> Result<Option<DomainRecordVersionRef>, CanwuError> {
            self.run.current_domain_record_version(reference)
        }
        fn domain_record_version_evidence_exists(
            &self,
            reference: &DomainRecordVersionRef,
        ) -> bool {
            self.run.domain_record_version_evidence_exists(reference)
        }
        fn replay_stable_domain_record_version(
            &self,
            reference: &DomainRecordVersionRef,
        ) -> Option<(DomainRecord, SimTime)> {
            self.run.replay_stable_domain_record_version(reference)
        }
        fn kept_domain_record_version(
            &self,
            reference: &DomainRecordVersionRef,
        ) -> Option<(DomainRecord, SimTime)> {
            self.run.kept_domain_record_version(reference)
        }
        fn evidence_cursor(&self) -> Result<EvidenceCursor, CanwuError> {
            self.run.evidence_cursor()
        }
        fn sealed_evidence_cursor(&self) -> Option<EvidenceCursor> {
            self.run.sealed_evidence_cursor()
        }
        fn boundaries_between(
            &self,
            from: SimTime,
            to: SimTime,
        ) -> Result<BoundaryWindow, CanwuError> {
            self.run.boundaries_between(from, to)
        }
        fn boundary_schedule_horizon(&self) -> SimDuration {
            self.run.boundary_schedule_horizon()
        }
        fn pending_ingress(&self) -> Box<dyn Iterator<Item = &IngressRecord> + '_> {
            self.run.pending_ingress()
        }
        fn enqueue_plugin_ingress(
            &mut self,
            _request: PluginIngressRequest,
        ) -> Result<IngressReceipt, CanwuError> {
            unreachable!("the handle only reads")
        }
        fn enqueue_permitted_plugin_ingress(
            &mut self,
            _request: PluginIngressRequest,
            _permit: &PluginIngressPermit,
        ) -> Result<IngressReceipt, CanwuError> {
            unreachable!("the handle only reads")
        }
        fn admin_query_knowledge(
            &self,
            holder: KnowledgeHolderRef,
            query: &KnowledgeQuery,
        ) -> Result<KnowledgeQueryResult, CanwuError> {
            self.run.admin_query_knowledge(holder, query)
        }
        fn knowledge_heads(
            &self,
            holder: &KnowledgeHolderRef,
            kind: &KnowledgeRecordKind,
            subjects: &[KnowledgeSubject],
        ) -> Result<KnowledgeHeads, CanwuError> {
            self.run.knowledge_heads(holder, kind, subjects)
        }
        fn knowledge_current_records<'a>(
            &'a self,
            holder: &'a KnowledgeHolderRef,
            kind: &'a KnowledgeRecordKind,
            subjects: &'a [KnowledgeSubject],
        ) -> Box<dyn Iterator<Item = KnowledgeRecordView> + 'a> {
            self.run.knowledge_current_records(holder, kind, subjects)
        }
        fn domain_record_shared(&self, reference: &DomainRecordRef) -> Option<Arc<DomainRecord>> {
            if *reference == self.root.reference {
                return Some(Arc::clone(&self.root));
            }
            self.run.domain_record_shared(reference)
        }
        fn domain_records_of_kind(
            &self,
            kind: &DomainRecordKind,
        ) -> Box<dyn Iterator<Item = &DomainRecord> + '_> {
            Box::new(
                self.run
                    .domain_records_of_kind(kind)
                    .map(|record| self.read(record)),
            )
        }
        fn domain_record_version(
            &self,
            reference: &DomainRecordVersionRef,
        ) -> Option<DomainRecord> {
            // The root's current version reads as the forged body, as
            // `domain_record` does; every other version is the run's own.
            if reference.record == self.root.reference
                && self
                    .run
                    .current_domain_record_version(&reference.record)
                    .ok()
                    .flatten()
                    .as_ref()
                    == Some(reference)
            {
                return Some(self.root.as_ref().clone());
            }
            self.run.domain_record_version(reference)
        }
        fn knowledge(&self) -> &KnowledgeSnapshot {
            self.run.knowledge()
        }
        fn boundaries(&self) -> &[canwu_api::BoundaryRecord] {
            self.run.boundaries()
        }
        fn command_attempts(&self) -> &[canwu_api::CommandAttemptRecord] {
            self.run.command_attempts()
        }
        fn random_draws(&self) -> &[canwu_api::RandomDrawRecord] {
            self.run.random_draws()
        }
        fn decision_ticket(
            &self,
            id: canwu_api::DecisionTicketId,
        ) -> Option<&canwu_api::DecisionTicket> {
            self.run.decision_ticket(id)
        }
        fn decision_trace(
            &self,
            id: canwu_api::DecisionTraceId,
        ) -> Option<&canwu_api::DecisionTrace> {
            self.run.decision_trace(id)
        }
        fn continuation_base(&self) -> Option<&ContinuationBase> {
            self.run.continuation_base()
        }
        fn evidence_exists(&self, reference: &EvidenceRef) -> bool {
            self.run.evidence_exists(reference)
        }
    }

    /// Saves `run` as a continuation checkpoint and restores it compacted
    /// through the verified restore.
    fn restore(run: &Canwu) -> CompactedCanwu {
        let plugin = ProductionPlugin;
        let (checkpoint, hash) = run.continuation_checkpoint().expect("a save");
        let restored = CompactedCanwu::from_continuation_checkpoint_verified(
            checkpoint,
            &hash,
            &[&plugin as &dyn canwu_api::SimulationPlugin],
        )
        .expect("the save restores");
        assert_eq!(restored.checkpoint_hash(), run.checkpoint_hash());
        assert!(run.continuation_base().is_none(), "a live run has no cut");
        restored
    }

    /// The restored handle's history cut.
    fn cut(restored: &CompactedCanwu) -> EvidenceCursor {
        assert!(restored.sealed_evidence_cursor().is_none());
        restored
            .continuation_base()
            .expect("a continuation-restored run has a base")
            .cut
    }

    /// A production-only run whose root holds one incident receipt, as in
    /// `phase_ten_only_stages_and_phase_eleven_atomically_commits_incidents`.
    fn incident_run() -> Canwu {
        let plugin = ProductionPlugin;
        let (mut state, holder, site_id, facility_id) = base_state();
        let facility = state.facilities.get_mut(&facility_id).expect("facility");
        facility.incident_risk_per_mille = 1_000;
        facility.incident_max_severity_per_mille = 200;
        let mut canwu = Canwu::new_with_plugins(73, scenario_with_production(state), &[&plugin])
            .expect("production runtime");
        enqueue_tracked_production_operation(
            &mut canwu,
            &holder,
            9_001,
            "production:g141-incident:create",
            ProductionOperation::CreateWorkOrder {
                work_order: work_order(
                    "production:order:g141-incident",
                    &holder,
                    &ProcessRevisionId::new("production:household-process:v1").expect("process ID"),
                    &site_id,
                ),
            },
        );
        settle_at_epoch(&mut canwu, "incident command admission");
        settle_at_epoch(&mut canwu, "incident boundary");
        assert!(
            !production_state(&canwu).incident_receipts.is_empty(),
            "the boundary wrote an incident receipt"
        );
        canwu
    }

    /// A production-only run whose root holds one decision receipt with a
    /// command attempt, as in
    /// `persisted_decision_tickets_fork_trace_and_replay_all_degraded_choices`
    /// (its defer branch).
    fn decision_run() -> (Canwu, canwu_api::DecisionTicketId) {
        let plugin = ProductionPlugin;
        let (mut state, holder, site_id, facility_id) = base_state();
        let facility = state.facilities.get_mut(&facility_id).expect("facility");
        facility.lifecycle = FacilityLifecycle::Degraded;
        facility.condition_per_mille = 600;
        let process_id = ProcessRevisionId::new("production:household-process:v1").expect("ID");
        let mut order = work_order(
            "production:order:g141-decision",
            &holder,
            &process_id,
            &site_id,
        );
        order.lifecycle = WorkOrderLifecycle::Authorized;
        let order_id = order.id.clone();
        state.work_orders.insert(order.id.clone(), order);
        state
            .materialize_observation_head(
                &ProductionObservationHeadKeyV1 {
                    holder: holder.clone(),
                    scope: site_id,
                },
                SimTime::EPOCH,
                EvidenceRef::DomainRecordVersion(version::<ProductionRuntimeRecord>(
                    PRODUCTION_RUNTIME_ID,
                )),
            )
            .expect("decision observation cut");
        let mut canwu = Canwu::new_with_plugins(91, scenario_with_production(state), &[&plugin])
            .expect("production decision runtime");
        let ticket_id = canwu_api::DecisionTicketId::new(1);
        let controller = DecisionControllerBinding::new(
            "workshop-controller",
            DecisionPolicyIdentity::new(DecisionPolicyKind::Utility, "workshop-choice", "1"),
            DecisionAuthority::Actor {
                actor: PersonId::new(1),
            },
        );
        let mut ticket = degraded_facility_decision_ticket(
            &canwu,
            ticket_id,
            "workshop-controller",
            &holder,
            &order_id,
            &facility_id,
            None,
        )
        .expect("degraded facility decision ticket");
        for option in &mut ticket.options {
            option.utility_inputs.insert(
                "defer".to_owned(),
                i64::from(option.id == "defer_order") * 100,
            );
        }
        for (request_id, mutation) in [
            (
                DecisionRequestId::new(1),
                DecisionMutation::RegisterController { controller },
            ),
            (DecisionRequestId::new(2), DecisionMutation::Open { ticket }),
        ] {
            canwu
                .enqueue_decision(
                    canwu.time(),
                    0,
                    DecisionIngressRequest::new(request_id, canwu.revision(), mutation),
                )
                .expect("decision ingress");
        }
        canwu
            .step_canonical()
            .expect("decision intake")
            .expect("decision intake boundary");
        let policy = WeightedUtilityPolicy::new(
            "workshop-choice",
            "1",
            UtilityProfile {
                weights: BTreeMap::from([("defer".to_owned(), 1)]),
            },
        );
        assert!(matches!(
            canwu
                .drive_decision(
                    canwu.time(),
                    0,
                    DecisionRequestId::new(3),
                    Some(CommandRequestId::new(1)),
                    ticket_id,
                    &policy,
                )
                .expect("decision preparation"),
            DecisionEvaluation::Prepared(_)
        ));
        canwu
            .step_canonical()
            .expect("decision resolution")
            .expect("decision resolution boundary");
        canwu
            .step_canonical()
            .expect("production command ingress")
            .expect("production command boundary");
        assert!(
            production_state(&canwu).decision_receipts[&ticket_id]
                .command_attempt_id
                .is_some(),
            "the receipt names its command attempt"
        );
        (canwu, ticket_id)
    }

    /// Test 1. The incident receipt was evaluated before the save, so it lies
    /// behind the restored handle's cut, which no longer holds its draws or
    /// the boundary that wrote its source version. Both handles validate.
    #[test]
    fn a_pre_cut_incident_receipt_validates_alike_on_both_handles() {
        let live = incident_run();
        let restored = restore(&live);
        for receipt in production_state(&live).incident_receipts.values() {
            assert!(
                receipt.evaluation_boundary.get() <= cut(&restored).boundary_count,
                "the receipt lies behind the cut"
            );
        }
        validate_production_runtime(&live).expect("the live run checks the receipt in full");
        validate_production_runtime(&restored).expect("the restored run validates");
    }

    /// Test 2. The decision receipt's command attempt lies behind the
    /// restored handle's cut; the run's counters still answer that it
    /// exists. Both handles validate.
    #[test]
    fn a_pre_cut_decision_receipt_validates_alike_on_both_handles() {
        let (live, ticket_id) = decision_run();
        let restored = restore(&live);
        let attempt = production_state(&live).decision_receipts[&ticket_id]
            .command_attempt_id
            .expect("a command attempt");
        assert!(
            attempt.get() <= cut(&restored).command_attempt_count,
            "the attempt lies behind the cut"
        );
        validate_production_runtime(&live).expect("the live run validates");
        validate_production_runtime(&restored).expect("the restored run validates");
    }

    /// Test 3. A receipt behind the cut is covered by the continuation hash:
    /// a checkpoint whose incident receipt was changed is refused by the
    /// verified restore. `Canwu` has no restore from a continuation
    /// checkpoint, so that is the only route. The live run, which has no
    /// cut, still checks the same receipt in full: a root whose receipt names
    /// another draw value is refused on it, while the restored handle, which
    /// trusts its verified hash for that receipt, does not read it. The
    /// live save route refuses the same tamper too: a full snapshot with a
    /// changed draw value is refused by `from_production_snapshot_json` in
    /// `phase_ten_only_stages_and_phase_eleven_atomically_commits_incidents`.
    #[test]
    fn a_tampered_pre_cut_incident_receipt_is_refused_by_the_continuation_hash() {
        let plugin = ProductionPlugin;
        let live = incident_run();
        let (checkpoint, hash) = live.continuation_checkpoint().expect("a save");
        let mut tampered = serde_json::to_value(&checkpoint).expect("checkpoint JSON");
        assert!(tamper_incident_random_value(&mut tampered));
        let tampered: canwu_api::ContinuationCheckpoint =
            serde_json::from_value(tampered).expect("tampered checkpoint decodes");
        let Err(error) = CompactedCanwu::from_continuation_checkpoint_verified(
            tampered,
            &hash,
            &[&plugin as &dyn canwu_api::SimulationPlugin],
        ) else {
            panic!("the continuation hash refuses a changed receipt");
        };
        assert!(
            error
                .message
                .contains("does not match the stored continuation hash"),
            "{error:?}"
        );

        let restored = restore(&live);
        let forge = |state: &mut ProductionState| {
            let receipt = state
                .incident_receipts
                .values_mut()
                .next()
                .expect("incident receipt");
            receipt.random.trigger.value = (receipt.random.trigger.value + 1) % 1_000;
            receipt.canonical_digest = String::new();
            receipt.canonical_digest =
                canwu_api::canonical_hash("canwu.production.incident-transition.v1", &*receipt)
                    .expect("receipt digest");
        };
        let live_error = validate_production_runtime(&ForgedRoot::new(&live, forge))
            .expect_err("the live run checks the receipt against its draw journal");
        assert_eq!(live_error.code, ErrorCode::InvalidDomainRecord);
        assert!(
            live_error
                .message
                .contains("random evidence differs from the authoritative draw journal"),
            "{live_error:?}"
        );
        validate_production_runtime(&ForgedRoot::new(&restored, forge))
            .expect("behind the cut the restored handle relies on its verified hash");
    }

    /// Test 4. A decision receipt behind the cut that names a command attempt
    /// the run never issued is refused on both handles with the same error.
    /// Two IDs are forged: `0`, the only never-issued ID at or below any cut,
    /// which a skip of every ID behind the cut would accept; and the first ID
    /// above the counter, the counter's edge. The counters answer for every
    /// issued ID and for no other.
    #[test]
    fn forged_pre_cut_attempt_ids_are_refused_alike_on_both_handles() {
        let (live, ticket_id) = decision_run();
        let restored = restore(&live);
        let next = live
            .evidence_cursor()
            .expect("evidence cursor")
            .command_attempt_count
            + 1;
        for forged in [CommandAttemptId::new(0), CommandAttemptId::new(next)] {
            for run in [&live as &dyn CanwuRun, &restored] {
                assert!(
                    !run.evidence_exists(&EvidenceRef::CommandAttempt(forged)),
                    "attempt {forged} was never issued"
                );
            }
            let forge = |state: &mut ProductionState| {
                let receipt = state
                    .decision_receipts
                    .get_mut(&ticket_id)
                    .expect("decision receipt");
                receipt.command_attempt_id = Some(forged);
                receipt.canonical_digest = String::new();
                receipt.canonical_digest =
                    canwu_api::canonical_hash("canwu.production.decision-receipt.v1", &*receipt)
                        .expect("receipt digest");
            };
            let live_error = validate_production_runtime(&ForgedRoot::new(&live, forge))
                .expect_err("the live run refuses an attempt never issued");
            let restored_error = validate_production_runtime(&ForgedRoot::new(&restored, forge))
                .expect_err("the restored run refuses an attempt never issued");
            assert_eq!(live_error.code, ErrorCode::InvalidDomainRecord);
            assert!(
                live_error
                    .message
                    .contains("does not match its ticket, trace, and command attempt"),
                "{live_error:?}"
            );
            assert_eq!(live_error.code, restored_error.code, "attempt {forged}");
            assert_eq!(
                live_error.message, restored_error.message,
                "attempt {forged}"
            );
        }
    }

    /// Drives a run through one more root-changing operation and the
    /// incident boundary it wakes, as `incident_run` does.
    trait Drive: CanwuRun {
        fn queue(&mut self, request: CommandRequest);
        fn settle(&mut self, label: &str);
    }

    impl Drive for Canwu {
        fn queue(&mut self, request: CommandRequest) {
            self.enqueue_command(self.time(), 0, request)
                .expect("tracked production command");
        }
        fn settle(&mut self, label: &str) {
            settle_at_epoch(self, label);
        }
    }

    impl Drive for CompactedCanwu {
        fn queue(&mut self, request: CommandRequest) {
            self.enqueue_command(self.time(), 0, request)
                .expect("tracked production command");
        }
        fn settle(&mut self, label: &str) {
            self.settle_boundary(BoundaryRequest::at(SimTime::EPOCH))
                .unwrap_or_else(|error| panic!("{label}: {error}"));
        }
    }

    /// Queues one more root-changing operation and settles the boundary
    /// that admits it; the next boundary applies it and evaluates incidents.
    fn admit_second_incident<R: Drive>(run: &mut R) {
        let (_, holder, site_id, _) = base_state();
        let expected_runtime_revision = production_root_state(&*run, None)
            .expect("production query")
            .expect("production root")
            .revision;
        let request = CommandRequest::new(
            CommandRequestId::new(9_002),
            run.revision(),
            CommandEnvelope::new(
                Issuer::Actor(PersonId::new(1)),
                Command::Plugin {
                    plugin: canwu_production::PLUGIN_NAME.to_owned(),
                    command: PRODUCTION_COMMAND.to_owned(),
                    payload: serde_json::to_value(ProductionCommandEnvelope {
                        operation_id: ProductionOperationOutcomeId::new(
                            "production:g141-incident:second",
                        )
                        .expect("operation ID"),
                        holder: holder.clone(),
                        expected_runtime_revision,
                        operation: ProductionOperation::CreateWorkOrder {
                            work_order: work_order(
                                "production:order:g141-incident-second",
                                &holder,
                                &ProcessRevisionId::new("production:household-process:v1")
                                    .expect("process ID"),
                                &site_id,
                            ),
                        },
                        scope: None,
                    })
                    .expect("production command payload"),
                },
            )
            .at_time(run.time()),
        );
        run.queue(request);
        run.settle("second incident command admission");
    }

    /// Test 5. A receipt after the cut is checked in full on the restored
    /// handle. The live run and its continuation restore go through the
    /// same second incident boundary; its receipt lies past the cut, and the
    /// boundary also wrote its source version, so the restored handle holds
    /// both its draws and its source boundary. Both validate. A root whose
    /// post-cut receipt names another draw value, and separately one whose
    /// receipt names a source version never written, is refused on both
    /// handles with the same error.
    #[test]
    fn a_post_cut_incident_receipt_is_checked_in_full_on_both_handles() {
        let mut live = incident_run();
        // The second operation is admitted before the save, so the first
        // boundary after the cut applies it and evaluates its incident: the
        // receipt sits at cut + 1, the tightest bound a skip could cover.
        admit_second_incident(&mut live);
        let mut restored = restore(&live);
        let cut_at = cut(&restored);
        live.settle("second incident boundary");
        restored.settle("second incident boundary");
        let state = production_state(&live);
        assert_eq!(
            production_root_state(&restored, None)
                .expect("production query")
                .expect("production root"),
            state,
            "both handles settled the same boundaries"
        );
        assert!(!state.incident_receipts.is_empty(), "a second receipt");
        for receipt in state.incident_receipts.values() {
            assert_eq!(
                receipt.evaluation_boundary.get(),
                cut_at.boundary_count + 1,
                "the receipt lies just after the cut"
            );
        }
        validate_production_runtime(&live).expect("the live run validates");
        validate_production_runtime(&restored).expect("the restored run validates in full");
        // A continuation of a continuation: the advanced restore saved and
        // restored again activates and validates, its receipt now behind the
        // new base.
        let (checkpoint, hash) = restored.continuation_checkpoint().expect("a second save");
        let plugin = ProductionPlugin;
        let again = CompactedCanwu::from_continuation_checkpoint_verified(
            checkpoint,
            &hash,
            &[&plugin as &dyn canwu_api::SimulationPlugin],
        )
        .expect("a continuation of a continuation restores");
        validate_production_runtime(&again).expect("the second restore validates");

        // A record version of the root that no boundary has written.
        let unwritten = live
            .typed_domain_record(&production_runtime_reference())
            .expect("production root record")
            .version
            + 1;
        let draw = |state: &mut ProductionState| {
            let receipt = state
                .incident_receipts
                .values_mut()
                .next()
                .expect("incident receipt");
            receipt.random.trigger.value = (receipt.random.trigger.value + 1) % 1_000;
            receipt.canonical_digest = String::new();
            receipt.canonical_digest =
                canwu_api::canonical_hash("canwu.production.incident-transition.v1", &*receipt)
                    .expect("receipt digest");
        };
        let source = |state: &mut ProductionState| {
            let receipt = state
                .incident_receipts
                .values_mut()
                .next()
                .expect("incident receipt");
            receipt.source_record_revision = unwritten;
            receipt.canonical_digest = String::new();
            receipt.canonical_digest =
                canwu_api::canonical_hash("canwu.production.incident-transition.v1", &*receipt)
                    .expect("receipt digest");
        };
        for (forgery, expected) in [
            (
                &draw as &dyn Fn(&mut ProductionState),
                "random evidence differs from the authoritative draw journal",
            ),
            (
                &source as &dyn Fn(&mut ProductionState),
                "source runtime version is unavailable at restore",
            ),
        ] {
            let live_error = validate_production_runtime(&ForgedRoot::new(&live, forgery))
                .expect_err("the live run refuses the forged receipt");
            let restored_error = validate_production_runtime(&ForgedRoot::new(&restored, forgery))
                .expect_err("the restored run checks the post-cut receipt in full");
            assert_eq!(live_error.code, ErrorCode::InvalidDomainRecord);
            assert!(live_error.message.contains(expected), "{live_error:?}");
            assert_eq!(live_error.code, restored_error.code);
            assert_eq!(live_error.message, restored_error.message);
        }
    }

    /// The initial scenario of `incident_run` carrying the receipt that run's
    /// incident boundary wrote: a receipt no boundary of the new run checked.
    fn injected_scenario() -> Scenario {
        let receipt = production_state(&incident_run())
            .incident_receipts
            .into_values()
            .next()
            .expect("incident receipt");
        let (mut state, _, _, _) = base_state();
        state
            .incident_receipts
            .insert(receipt.operation_key.clone(), receipt);
        scenario_with_production(state)
    }

    const UNCOMMITTED: &str =
        "production activation holds an incident receipt that no committed boundary evaluated";
    const UNWRITTEN: &str = "production activation holds an incident receipt whose source version its evaluation boundary did not write";
    const UNDRAWN: &str = "production activation holds an incident receipt whose draws its evaluation boundary did not make";

    fn assert_refused(error: &CanwuError, message: &str) {
        assert_eq!(error.code, ErrorCode::InvalidDomainRecord, "{error:?}");
        assert_eq!(error.message, message);
    }

    /// Fix 3 test 1. A run created from an initial scenario has committed
    /// no boundary, so activation refuses an incident receipt the scenario
    /// carries. The only other way to start a run, `Canwu::new` followed by
    /// registering the plugin, does not exist for a scenario that holds a
    /// domain record: `Canwu::new` refuses it before any plugin is known. No
    /// run can hold the receipt, so no later seal can skip it.
    #[test]
    fn an_initial_incident_receipt_is_refused_at_activation() {
        let plugin = ProductionPlugin;
        let Err(error) = Canwu::new_with_plugins(73, injected_scenario(), &[&plugin]) else {
            panic!("activation refuses a receipt no boundary wrote");
        };
        assert_refused(&error, UNCOMMITTED);
        let Err(bare) = Canwu::new(73, injected_scenario()) else {
            panic!("a scenario with records needs a plugin-aware constructor");
        };
        assert_eq!(bare.code, ErrorCode::PluginNotActive, "{bare:?}");
        assert_eq!(
            bare.message,
            "scenarios with initial domain records require a plugin-aware constructor"
        );
    }

    /// Fix 3 test 2. Receipts that boundaries wrote pass activation on every
    /// restore route, and each restored run validates:
    /// - a snapshot rehydration and a checkpoint-and-journal restore, where
    ///   the receipt's boundary is retained, so its source version, digest,
    ///   and draws are checked against the kernel's journal;
    /// - a verified and an unverified continuation restore, where nothing is
    ///   retained;
    /// - a verified continuation restore of a sealed run, where the receipt
    ///   lies behind the seal.
    #[test]
    fn boundary_written_receipts_pass_rehydration_and_continuation_restore() {
        let plugin = ProductionPlugin;
        let plugins = [&plugin as &dyn canwu_api::SimulationPlugin];
        let live = incident_run();
        let receipt_boundary = production_state(&live)
            .incident_receipts
            .values()
            .map(|receipt| receipt.evaluation_boundary)
            .max()
            .expect("incident receipt");
        assert!(
            live.boundaries()
                .iter()
                .any(|boundary| boundary.id == receipt_boundary),
            "the live run retains the receipt's boundary"
        );

        let rehydrated = Canwu::from_snapshot_json_with_plugins(
            &live.snapshot_json().expect("a snapshot"),
            &plugins,
        )
        .expect("a snapshot with boundary-written receipts rehydrates");
        assert_eq!(production_state(&rehydrated), production_state(&live));
        validate_production_runtime(&rehydrated).expect("the rehydrated run validates");

        let journaled = Canwu::from_checkpoint_journal_with_plugins(
            live.checkpoint_journal().expect("a checkpoint journal"),
            &plugins,
        )
        .expect("a checkpoint journal with boundary-written receipts restores");
        validate_production_runtime(&journaled).expect("the journaled run validates");

        let restored = restore(&live);
        validate_production_runtime(&restored).expect("the restored run validates");
        let (checkpoint, _) = live.continuation_checkpoint().expect("a save");
        let unverified =
            CompactedCanwu::from_continuation_checkpoint_with_plugins(checkpoint, &plugins)
                .expect("an unverified continuation restore activates");
        validate_production_runtime(&unverified).expect("the unverified restore validates");

        let mut sealed = incident_run().into_compacted().expect("compact run");
        sealed.seal_evidence().expect("the settled history seals");
        assert!(
            sealed
                .sealed_evidence_cursor()
                .is_some_and(|cut| receipt_boundary.get() <= cut.boundary_count),
            "the receipt lies behind the seal"
        );
        let (checkpoint, hash) = sealed.continuation_checkpoint().expect("a sealed save");
        let restored =
            CompactedCanwu::from_continuation_checkpoint_verified(checkpoint, &hash, &plugins)
                .expect("a sealed run's save restores");
        validate_production_runtime(&restored).expect("the restored sealed run validates");
    }

    /// `ProductionPlugin` with the same descriptor, so a save restores
    /// through it, whose activation hands production a copy of the records
    /// with the production root's receipt changed by `forge` (its digest
    /// recomputed and the root re-encoded canonically), together with the
    /// kernel's real `PluginActivationContext`. It stands for a full-history
    /// save whose state commitments a host recomputed after forging it,
    /// which no public API can produce.
    struct ForgingProduction {
        forge: fn(&mut ProductionIncidentTransitionV1),
    }

    impl canwu_api::SimulationPlugin for ForgingProduction {
        fn name(&self) -> &str {
            canwu_api::SimulationPlugin::name(&ProductionPlugin)
        }
        fn version(&self) -> &str {
            canwu_api::SimulationPlugin::version(&ProductionPlugin)
        }
        fn semantic_hash(&self) -> &str {
            canwu_api::SimulationPlugin::semantic_hash(&ProductionPlugin)
        }
        fn register(
            &self,
            registrar: &mut canwu_api::PluginRegistrar<'_>,
        ) -> Result<(), CanwuError> {
            canwu_api::SimulationPlugin::register(&ProductionPlugin, registrar)
        }
        fn validate_activation_in(
            &self,
            records: &[DomainRecord],
            context: &canwu_api::PluginActivationContext<'_>,
        ) -> Result<(), CanwuError> {
            let forged = records
                .iter()
                .map(|record| {
                    if !record
                        .reference
                        .kind
                        .matches_type::<ProductionRuntimeRecord>()
                    {
                        return record.clone();
                    }
                    let mut state = record
                        .decode_payload::<ProductionRuntimeRecord>()
                        .expect("production root");
                    for receipt in state.incident_receipts.values_mut() {
                        (self.forge)(receipt);
                        receipt.canonical_digest = String::new();
                        receipt.canonical_digest = canwu_api::canonical_hash(
                            "canwu.production.incident-transition.v1",
                            &*receipt,
                        )
                        .expect("receipt digest");
                    }
                    let encoded = state.into_initial_record().expect("forged root encodes");
                    DomainRecord {
                        payload: encoded.payload,
                        references: encoded.references,
                        ..record.clone()
                    }
                })
                .collect::<Vec<_>>();
            canwu_api::SimulationPlugin::validate_activation_in(&ProductionPlugin, &forged, context)
        }
    }

    /// Rehydrates `live`'s snapshot through `plugin`; only the outcome of
    /// activation matters here.
    fn rehydrate(live: &Canwu, plugin: &ForgingProduction) -> Result<(), CanwuError> {
        Canwu::from_snapshot_json_with_plugins(
            &live.snapshot_json().expect("a snapshot"),
            &[plugin as &dyn canwu_api::SimulationPlugin],
        )
        .map(drop)
    }

    /// Fix 4 (r2 S1). A real rehydration whose receipt cites a source its
    /// retained boundary did not write is refused, through the kernel's own
    /// context. The control (no change) passes, so the refusals come from the
    /// forgeries. Were `boundary_is_retained` to answer `false` for a
    /// retained boundary, both forgeries would be skipped and pass; were
    /// `record_version_written_by` to miss the version the boundary wrote,
    /// the control would be refused. A verified continuation restore through
    /// the same wrapper passes: nothing is retained there, so the receipt is
    /// not re-read.
    #[test]
    fn a_forged_source_is_refused_on_a_real_rehydration() {
        let live = incident_run();
        let unchanged = ForgingProduction { forge: |_| {} };
        rehydrate(&live, &unchanged).expect("the unchanged root rehydrates");
        let next_version = ForgingProduction {
            forge: |receipt| receipt.source_record_revision += 1,
        };
        assert_refused(
            &rehydrate(&live, &next_version).expect_err("another source version is refused"),
            UNWRITTEN,
        );
        // A version far past any the root reached: no boundary wrote it, so
        // the lookup itself finds nothing (`next_version` above finds the
        // version the incident write made and fails on its digest). Both
        // paths end in the same refusal.
        let unwritten_version = ForgingProduction {
            forge: |receipt| receipt.source_record_revision += 1_000,
        };
        assert_refused(
            &rehydrate(&live, &unwritten_version).expect_err("an unwritten version is refused"),
            UNWRITTEN,
        );
        let other_digest = ForgingProduction {
            forge: |receipt| receipt.source_record_digest = "0".repeat(64),
        };
        assert_refused(
            &rehydrate(&live, &other_digest).expect_err("another source digest is refused"),
            UNWRITTEN,
        );
        let (checkpoint, hash) = live.continuation_checkpoint().expect("a save");
        CompactedCanwu::from_continuation_checkpoint_verified(
            checkpoint,
            &hash,
            &[&next_version as &dyn canwu_api::SimulationPlugin],
        )
        .expect("behind the cut activation does not re-read the receipt");
    }

    /// Fix 4 (r2 S4, option b). A full-history save whose receipt names a
    /// real boundary and source but a forged draw is refused at activation,
    /// by both full-history routes, so no host can hold the run, let alone
    /// seal it before validating. The same save unforged restores, enters
    /// compact mode, seals at once, and validates.
    #[test]
    fn forged_draws_are_refused_on_a_full_history_restore() {
        let live = incident_run();
        let draw = ForgingProduction {
            forge: |receipt| {
                receipt.random.trigger.value = (receipt.random.trigger.value + 1) % 1_000;
            },
        };
        assert_refused(
            &rehydrate(&live, &draw).expect_err("a forged draw is refused at rehydration"),
            UNDRAWN,
        );
        let Err(error) = Canwu::from_checkpoint_journal_with_plugins(
            live.checkpoint_journal().expect("a checkpoint journal"),
            &[&draw as &dyn canwu_api::SimulationPlugin],
        ) else {
            panic!("a forged draw is refused by the checkpoint-journal restore");
        };
        assert_refused(&error, UNDRAWN);

        let plugin = ProductionPlugin;
        let mut sealed = Canwu::from_checkpoint_journal_with_plugins(
            live.checkpoint_journal().expect("a checkpoint journal"),
            &[&plugin as &dyn canwu_api::SimulationPlugin],
        )
        .expect("the unforged save restores")
        .into_compacted()
        .expect("compact run");
        sealed
            .seal_evidence()
            .expect("the restored run seals at once");
        validate_production_runtime(&sealed).expect("the sealed restore validates");
    }
}
