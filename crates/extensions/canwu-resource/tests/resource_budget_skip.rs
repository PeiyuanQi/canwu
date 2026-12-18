//! A resource operation whose result does not fit the root is skipped, never
//! a failed boundary.
//!
//! Room is measured on what an operation would leave: a refused operation
//! needs room for its own outcome only, an applied one for every terminal
//! record it adds and every reservation it makes. An operation that does not
//! fit changes nothing, its boundary commits, and one skip event names its
//! packet, its operation key, and whether an archive commit makes room. The
//! key stays free, so the same request settles when it is sent again.
//!
//! The first fixture queues more operations in one boundary than an archive
//! commit can make room for: the ones that fit settle, the rest are skipped,
//! and every one settles exactly once as the host application sends the
//! skipped ones again behind further commits. The second fixture fills the
//! candidate budget with the reservations of active single-step leases: the
//! next lease is skipped, an archive commit does not make room for it, a
//! refused lease is still recorded because it needs room for its outcome
//! only, and releasing a lease makes room. The third settles the same skips
//! in a sealed run, an unsealed fork, a run restored from the sealed
//! segments, and an exact replay, and all four agree.

use canwu_api::{
    BoundaryRequest, Canwu, CommandEnvelope, CommandRequest, CommandRequestId, CompactedCanwu,
    EntityRef, IngressId, Issuer, KnowledgeHolderRef, PersonId, PluginIngressRequest, Scenario,
    SimEvent, SimTime,
};
use canwu_resource::*;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;
use std::sync::RwLock;

/// Stored archive objects by namespace and object id.
type ArchiveObjects = BTreeMap<(String, String), Vec<u8>>;

#[derive(Clone, Default)]
struct MemoryArchive {
    objects: Arc<RwLock<ArchiveObjects>>,
}

impl ResourceArchiveStore for MemoryArchive {
    fn store_resource_archive_object(
        &self,
        namespace: &str,
        object_id: &str,
        bytes: &[u8],
    ) -> Result<(), ResourceError> {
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
    ) -> Result<Option<Vec<u8>>, ResourceError> {
        Ok(self
            .objects
            .read()
            .unwrap()
            .get(&(namespace.to_owned(), object_id.to_owned()))
            .cloned())
    }

    fn persist_resource_archive_retention(
        &self,
        _handle: &ResourceArchiveRetentionHandleV1,
    ) -> Result<(), ResourceError> {
        Ok(())
    }

    fn finalize_resource_archive_retention(
        &self,
        _handle_id: &str,
        _phase: ResourceArchiveRetentionPhaseV1,
    ) -> Result<(), ResourceError> {
        Ok(())
    }
}

impl canwu_api::PluginArchiveObjectProvider for MemoryArchive {
    fn load_plugin_archive_object(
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
}

const NAMESPACE: &str = "fixture.resource";
const CUSTODIAN: u64 = 1;

fn holder() -> KnowledgeHolderRef {
    KnowledgeHolderRef::Person(PersonId::new(CUSTODIAN))
}

fn key(value: &str) -> ResourceOperationKey {
    ResourceOperationKey::new(value).expect("operation key")
}

fn account(name: &str) -> ResourceAccountId {
    ResourceAccountId::new(format!("fixture:account:{name}")).expect("account")
}

fn unit() -> ResourceUnitRevisionId {
    ResourceUnitRevisionId::new("fixture:unit:measure:v1").expect("unit")
}

fn resource() -> ResourceDefinitionRevisionId {
    ResourceDefinitionRevisionId::new("fixture:resource:stock:v1").expect("resource")
}

/// A root under `limits` with one custodian, a completion-capacity partition
/// for it, and four of its accounts.
fn world(limits: ResourceLimitsV1) -> ResourceState {
    let mut state = ResourceState::empty(limits).expect("state");
    state
        .install_run_budget(
            RunBudgetRevisionV1 {
                revision: ResourceRevision::INITIAL,
                total_completion_units: 2_000_000,
                shared_pending_slots: 4,
                partitions: vec![CompletionCapacityPartitionV1 {
                    authority: holder(),
                    operation_namespace: NAMESPACE.to_owned(),
                    guaranteed_units: 400_000,
                    reserved_pending_slots: 8,
                    maximum_burst_units: 100_000,
                    request_token_capacity: 16,
                    request_token_refill_minutes: 1,
                    reacquire_cooldown_minutes: 1,
                    root_acquisition_cap_per_sim_time: 8,
                    guaranteed_max_wait_boundaries: 4,
                }],
                semantic_digest: String::new(),
            }
            .seal()
            .expect("budget"),
        )
        .expect("install budget");
    state
        .install_unit(ResourceUnitRevision {
            id: unit(),
            revision: ResourceRevision::INITIAL,
            symbol: "u".to_owned(),
            scale_numerator: 1,
            scale_denominator: 1,
            semantic_digest: "0".repeat(64),
        })
        .expect("unit");
    state
        .install_definition(ResourceDefinitionRevision {
            id: resource(),
            resource: ResourceDefinitionId::new("fixture:resource:stock").expect("definition"),
            revision: ResourceRevision::INITIAL,
            canonical_unit: unit(),
            quality: ResourceQualityId::new("fixture:quality:standard").expect("quality"),
            scope: ResourceScopeId::new("fixture:scope:market").expect("scope"),
            effective_from: SimTime::EPOCH,
            effective_until: None,
            process_suitability: BTreeSet::new(),
            semantic_digest: "1".repeat(64),
        })
        .expect("definition");
    for index in 0..4 {
        state
            .install_opening_account(new_account(&format!("opening-{index}"), 10))
            .expect("account");
    }
    state
}

fn new_account(name: &str, balance: u64) -> ResourceAccount {
    ResourceAccount {
        id: account(name),
        revision: ResourceRevision::INITIAL,
        custodian: holder(),
        resource_revision: resource(),
        unit_revision: unit(),
        balance,
        capacity: None,
        protected_floor_policy: None,
        closed: false,
        place_scope: None,
    }
}

/// One durable rejection: cancelling a demand that does not exist leaves a
/// terminal outcome and nothing else.
fn reject(state: &mut ResourceState, index: usize) {
    state
        .apply_operation(&ResourceOperationRequestV1::CancelDemand(
            ResourceCancelDemandRequestV1 {
                operation_key: key(&format!("fixture:cancel:{index}")),
                demand: ResourceDemandId::new(format!("fixture:missing:{index}")).expect("demand"),
                expected_demand_revision: ResourceRevision::INITIAL,
            },
        ))
        .expect("durable rejection");
}

fn runtime(resource: ResourceState, archive: &MemoryArchive) -> Canwu {
    let scenario = Scenario::new(SimTime::EPOCH, vec![EntityRef::Person(PersonId::new(1))])
        .with_domain_records(resource.into_records().expect("resource record"));
    let mut canwu =
        Canwu::new_with_plugins(16, scenario, &[&ResourcePlugin::default()]).expect("runtime");
    canwu.set_plugin_archive_object_provider(Arc::new(archive.clone()));
    canwu
}

fn state(canwu: &Canwu) -> ResourceState {
    resource_state(canwu)
        .expect("resource query")
        .expect("resource state")
        .1
}

fn settle(canwu: &mut Canwu) {
    canwu
        .settle_boundary(BoundaryRequest::at(canwu.time()))
        .expect("a resource boundary never fails in this fixture");
}

fn skips(events: &[SimEvent]) -> Vec<ResourceIngressSkipV1> {
    events
        .iter()
        .filter_map(ResourceIngressSkipV1::from_event)
        .collect()
}

/// Queues one commit of every hot candidate.
fn queue_archive_commit(canwu: &mut Canwu, archive: &MemoryArchive) {
    let hot = state(canwu);
    let prepared = hot
        .prepare_resource_archive(hot.terminal_archive_candidates.len(), archive)
        .expect("prepare archive commit");
    enqueue_resource_archive(canwu, &prepared, archive).expect("enqueue archive commit");
}

/// The outcome of `operation_key`, in the root or the archive.
fn recorded(canwu: &Canwu, archive: &MemoryArchive, operation_key: &ResourceOperationKey) -> bool {
    let root = state(canwu);
    root.outcomes.contains_key(operation_key)
        || archived_resource_operation_outcome(&root, archive, operation_key)
            .expect("archive lookup")
            .as_found()
            .is_some()
}

#[test]
fn operations_past_the_room_of_one_archive_commit_are_skipped_and_settle_when_sent_again() {
    let mut limits = ResourceLimitsV1::canonical();
    limits.max_archive_candidates = 4;
    let mut resource = world(limits);
    for index in 0..4 {
        reject(&mut resource, index);
    }
    let archive = MemoryArchive::default();
    let mut canwu = runtime(resource, &archive);

    // Seven allocation passes and the commit of the four hot records, in one
    // boundary. The commit settles first and leaves its own receipt, so it
    // makes room for three operations, fewer than are due: before this
    // change, such a boundary could never settle.
    let at = canwu.time();
    let mut pending: Vec<ResourceAllocationRequestV1> = (0..7)
        .map(|index| ResourceAllocationRequestV1 {
            operation_key: key(&format!("fixture:allocate:{index}")),
            expected_state_revision: state(&canwu).state_revision,
            at,
            candidate_limit: 1,
        })
        .collect();
    queue_archive_commit(&mut canwu, &archive);
    let mut settled_per_round = Vec::new();
    while !pending.is_empty() {
        assert!(settled_per_round.len() < 4, "the skipped operations settle");
        let events = canwu.events().len();
        let queued: BTreeMap<IngressId, ResourceAllocationRequestV1> = pending
            .iter()
            .map(|request| {
                let receipt = enqueue_resource_allocation(&mut canwu, at, &holder(), request)
                    .expect("enqueue allocation");
                (receipt.ingress_id, request.clone())
            })
            .collect();
        settle(&mut canwu);

        // Every packet that did not fit is named once, with its key, as an
        // archive backlog: a commit makes room for it. Nothing of it was
        // recorded, so its key is still free.
        let skipped = skips(&canwu.events()[events..]);
        for skip in &skipped {
            assert_eq!(skip.reason, ResourceIngressSkipReasonV1::ArchiveBacklog);
            assert_eq!(
                skip.operation_key.as_ref(),
                Some(&queued[&skip.ingress].operation_key)
            );
            assert!(!recorded(
                &canwu,
                &archive,
                &queued[&skip.ingress].operation_key
            ));
        }
        let skipped_ingress: BTreeSet<_> = skipped.iter().map(|skip| skip.ingress).collect();
        assert_eq!(skipped_ingress.len(), skipped.len());
        for (ingress, request) in &queued {
            if !skipped_ingress.contains(ingress) {
                assert!(recorded(&canwu, &archive, &request.operation_key));
            }
        }
        settled_per_round.push(queued.len() - skipped.len());
        pending = skipped
            .iter()
            .map(|skip| queued[&skip.ingress].clone())
            .collect();
        // The host application archives and sends the skipped requests again.
        if !pending.is_empty() {
            queue_archive_commit(&mut canwu, &archive);
        }
    }
    // Each commit makes room for three outcomes beside its receipt.
    assert_eq!(settled_per_round, [3, 3, 1]);
    for index in 0..7 {
        assert!(recorded(
            &canwu,
            &archive,
            &key(&format!("fixture:allocate:{index}"))
        ));
    }
}

/// The custodian's acquisition `name`, whose only participant is the
/// resource plugin.
fn lease_request(name: &str, eligible_at: SimTime) -> RequestCompletionLeaseV1 {
    RequestCompletionLeaseV1 {
        id: CompletionLeaseAcquisitionId::new(format!("fixture:lease:{name}"))
            .expect("acquisition"),
        operation_key: key(&format!("fixture:operation:{name}")),
        holder: holder(),
        operation_namespace: NAMESPACE.to_owned(),
        eligibility_time: eligible_at,
        eligibility_envelope: EligibilityEnvelopeV1::new(
            Vec::new(),
            BTreeMap::new(),
            BTreeSet::new(),
            Vec::new(),
            Vec::new(),
        )
        .expect("envelope"),
        recipe: CompletionCapacityRecipeV1 {
            receipts: MAX_COMPLETION_RECEIPTS_PER_LIFECYCLE,
            mutations: 2,
            reports_per_holder: 0,
            holders: 0,
            bytes: 1_024,
        },
        expected_participants: BTreeSet::from([PLUGIN_NAME.to_owned()]),
        policy_class: CompletionPolicyClassV1::Guaranteed,
    }
}

/// A single-step lease of the custodian on one opening account.
fn lease(
    canwu: &Canwu,
    name: &str,
    target: usize,
    eligible_at: SimTime,
) -> SingleStepCompletionLeaseV1 {
    let current = state(canwu);
    let id = account(&format!("opening-{target}"));
    let targets = vec![CompletionLockedTargetV1::Account {
        id: id.clone(),
        revision: current.accounts[&id].revision,
    }];
    SingleStepCompletionLeaseV1 {
        lease: lease_request(name, eligible_at),
        grant_id: CompletionCapacityGrantId::new(format!("fixture:grant:{name}")).expect("grant"),
        target_versions: targets,
        current_boundary: canwu
            .boundaries()
            .last()
            .map_or(1, |boundary| boundary.id.get() + 1),
    }
}

/// Settles one completion operation in a boundary of its own at `at` and
/// returns the skips that boundary emitted.
fn complete(
    canwu: &mut Canwu,
    at: SimTime,
    operation: &ResourceCompletionOperationV1,
) -> Vec<ResourceIngressSkipV1> {
    let events = canwu.events().len();
    let receipt =
        enqueue_resource_completion_operation(canwu, at, operation).expect("completion ingress");
    canwu
        .settle_boundary(BoundaryRequest::at(at))
        .expect("a resource boundary never fails in this fixture");
    let skipped = skips(&canwu.events()[events..]);
    for skip in &skipped {
        assert_eq!(skip.ingress, receipt.ingress_id);
        assert_eq!(skip.operation_key, Some(operation.operation_key()));
    }
    skipped
}

fn reasons(skips: &[ResourceIngressSkipV1]) -> Vec<ResourceIngressSkipReasonV1> {
    skips.iter().map(|skip| skip.reason).collect()
}

#[test]
fn a_lease_without_room_beside_reserved_capacity_is_skipped_and_a_refused_one_is_recorded() {
    // Each active lease leaves two records and reserves sixteen slots, so
    // two leases fit a budget of 40 and a third does not. Each lease is
    // taken a minute after the last, as the custodian's partition allows.
    let mut limits = ResourceLimitsV1::canonical();
    limits.max_archive_candidates = 40;
    let archive = MemoryArchive::default();
    let mut canwu = runtime(world(limits), &archive);
    let minute = |value: i64| SimTime::EPOCH + canwu_api::SimDuration::minutes(value);
    for (at, name, target) in [(minute(0), "first", 0), (minute(1), "second", 1)] {
        let operation =
            ResourceCompletionOperationV1::SingleStepLease(lease(&canwu, name, target, at));
        assert!(complete(&mut canwu, at, &operation).is_empty());
    }
    let two_leases = state(&canwu);
    assert_eq!(two_leases.completion_leases.certificates.len(), 2);
    assert_eq!(two_leases.terminal_archive_candidates.len(), 4);

    // The third lease would hold 4 + 2 records beside 48 reserved slots. It
    // is skipped, its boundary commits, and nothing of it is recorded. Before
    // this change the boundary failed.
    let third = |canwu: &Canwu, at: SimTime| {
        ResourceCompletionOperationV1::SingleStepLease(lease(canwu, "third", 2, at))
    };
    let operation = third(&canwu, minute(2));
    assert_eq!(
        reasons(&complete(&mut canwu, minute(2), &operation)),
        [ResourceIngressSkipReasonV1::ReservedCapacity]
    );
    assert_eq!(state(&canwu), two_leases);

    // A lease the simulation view refuses, eligible a minute after its
    // boundary, needs room for its outcome only, so its rejection is
    // recorded. Before this change it asked for the room of a whole lease
    // and failed the boundary.
    let refused =
        ResourceCompletionOperationV1::SingleStepLease(lease(&canwu, "refused", 3, minute(4)));
    assert!(complete(&mut canwu, minute(3), &refused).is_empty());
    let outcome = &state(&canwu).outcomes[&refused.operation_key()];
    assert_eq!(outcome.status, ResourceOperationStatus::Rejected);
    assert_eq!(outcome.rejection_code.as_deref(), Some("invalid_authority"));

    // An archive commit does not make room for the third lease: the room is
    // reserved by the two active leases.
    queue_archive_commit(&mut canwu, &archive);
    settle(&mut canwu);
    assert_eq!(state(&canwu).terminal_archive_candidates.len(), 1);
    let operation = third(&canwu, minute(4));
    assert_eq!(
        reasons(&complete(&mut canwu, minute(4), &operation)),
        [ResourceIngressSkipReasonV1::ReservedCapacity]
    );

    // Releasing the first lease frees its reservation, and the third lease,
    // sent again under the same key, settles.
    let current = state(&canwu);
    let first = CompletionLeaseAcquisitionId::new("fixture:lease:first").expect("acquisition");
    let (grant, expected_grant_revision) =
        current.completion_leases.certificates[&first].prepared_grants[0].clone();
    let release = ResourceCompletionOperationV1::Release(ReleaseCompletionCapacityV1 {
        acquisition: first.clone(),
        expected_acquisition_revision: current.completion_leases.acquisitions[&first].revision,
        grant,
        expected_grant_revision,
        reason: "the custodian gives the lease up".to_owned(),
    });
    assert!(complete(&mut canwu, minute(5), &release).is_empty());
    let operation = third(&canwu, minute(6));
    assert!(complete(&mut canwu, minute(6), &operation).is_empty());
    let third_id = CompletionLeaseAcquisitionId::new("fixture:lease:third").expect("acquisition");
    assert!(
        state(&canwu)
            .completion_leases
            .certificates
            .contains_key(&third_id)
    );
}

/// One tracked `CreateAccount` of the custodian.
fn create_account(
    request_id: u64,
    revision: u64,
    at: SimTime,
    operation_key: &str,
    name: &str,
) -> CommandRequest {
    CommandRequest::new(
        CommandRequestId::new(request_id),
        revision,
        CommandEnvelope::new(
            Issuer::Actor(PersonId::new(CUSTODIAN)),
            resource_command(&ResourceCommandV1 {
                subject: holder(),
                request: ResourceOperationRequestV1::CreateAccount(
                    ResourceCreateAccountRequestV1 {
                        operation_key: key(operation_key),
                        account: new_account(name, 0),
                    },
                ),
            })
            .expect("command"),
        )
        .at_time(at),
    )
}

/// The commands and packets after the seal: one that fits the last free
/// slot, one admitted with the same key that settles behind it, one that
/// does not fit, and a resource command packet that no command produced.
fn after_seal(run: &mut CompactedCanwu) {
    let at = run.time();
    let forged = ResourceCommandV1 {
        subject: holder(),
        request: ResourceOperationRequestV1::CancelDemand(ResourceCancelDemandRequestV1 {
            operation_key: key("fixture:forged"),
            demand: ResourceDemandId::new("fixture:demand:forged").expect("demand"),
            expected_demand_revision: ResourceRevision::INITIAL,
        }),
    };
    run.enqueue_plugin_ingress(PluginIngressRequest::new(
        PLUGIN_NAME,
        RESOURCE_COMMAND_INGRESS,
        at,
        serde_json::json!({ "command": 1, "value": forged }),
    ))
    .expect("an untrusted resource command packet queues");
    // Each admitted command advances the revision the next one expects.
    let revision = run.revision();
    for (offset, (operation_key, name)) in (0_u64..).zip([
        ("fixture:create:third", "third"),
        ("fixture:create:third", "duplicate"),
        ("fixture:create:fifth", "fifth"),
    ]) {
        run.enqueue_command(
            at,
            0,
            create_account(3 + offset, revision + offset, at, operation_key, name),
        )
        .expect("tracked command ingress");
    }
    // The first boundary admits the commands and skips the forged packet;
    // the second settles the commands.
    for _ in 0..2 {
        run.settle_boundary(BoundaryRequest::at(at))
            .expect("a resource boundary never fails in this fixture");
    }
}

#[test]
fn skips_agree_across_a_seal_a_fork_a_restore_and_an_exact_replay() {
    let mut limits = ResourceLimitsV1::canonical();
    limits.max_archive_candidates = 3;
    let plugin = ResourcePlugin::default();
    let plugins: [&dyn canwu_api::SimulationPlugin; 1] = [&plugin];
    let scenario = Scenario::new(SimTime::EPOCH, vec![EntityRef::Person(PersonId::new(1))])
        .with_domain_records(world(limits).into_records().expect("resource record"));
    let mut base = Canwu::new_with_plugins(16, scenario, &plugins).expect("runtime");
    let revision = base.revision();
    for (offset, (operation_key, name)) in (0_u64..).zip([
        ("fixture:create:first", "first"),
        ("fixture:create:second", "second"),
    ]) {
        base.enqueue_command(
            SimTime::EPOCH,
            0,
            create_account(
                1 + offset,
                revision + offset,
                SimTime::EPOCH,
                operation_key,
                name,
            ),
        )
        .expect("tracked command ingress");
    }
    for _ in 0..3 {
        settle(&mut base);
    }
    assert!(skips(base.events()).is_empty());

    // Seal everything settled so far, and keep an unsealed fork and a run
    // restored from the sealed segments.
    let mut unsealed = base.fork().into_compacted().expect("compact interface");
    let mut sealed = base.into_compacted().expect("compact interface");
    let segment = sealed
        .seal_evidence()
        .expect("the settled history seals")
        .expect("the settled history holds evidence");
    let mut restored = CompactedCanwu::from_checkpoint_and_journal_with_plugins(
        sealed.checkpoint().expect("sealed checkpoint"),
        vec![segment.clone()],
        &plugins,
    )
    .expect("the sealed segments restore the run");

    for run in [&mut unsealed, &mut sealed, &mut restored] {
        after_seal(run);
    }
    assert_eq!(sealed.checkpoint_hash(), unsealed.checkpoint_hash());
    assert_eq!(restored.checkpoint_hash(), unsealed.checkpoint_hash());

    // Exact replay of the sealed run regenerates every boundary, skip events
    // included, and equals the unsealed fork.
    let journal = sealed
        .replay_journal_with_segments(vec![segment.clone()])
        .expect("the sealed run produces an exact replay journal");
    let replayed = Canwu::replay_from_journal(&plugins, &journal).expect("exact replay");
    let reconstructed = sealed
        .snapshot_with_segments(vec![segment])
        .expect("the sealed run reconstructs a full snapshot");
    assert_eq!(replayed.snapshot(), reconstructed);
    assert_eq!(
        unsealed
            .snapshot_with_segments(Vec::new())
            .expect("the unsealed fork's snapshot"),
        reconstructed
    );
    let skipped = skips(replayed.events());
    assert_eq!(
        skipped
            .iter()
            .map(|skip| (skip.reason, skip.operation_key.clone()))
            .collect::<Vec<_>>(),
        [
            (
                ResourceIngressSkipReasonV1::FailedSettlementChecks,
                Some(key("fixture:forged"))
            ),
            (
                ResourceIngressSkipReasonV1::OperationKeyTaken,
                Some(key("fixture:create:third"))
            ),
            (
                ResourceIngressSkipReasonV1::ArchiveBacklog,
                Some(key("fixture:create:fifth"))
            ),
        ]
    );
    let root = resource_state(&replayed)
        .expect("resource query")
        .expect("resource state")
        .1;
    assert_eq!(
        root.accounts
            .keys()
            .filter(|id| !id.as_str().contains("opening"))
            .collect::<Vec<_>>(),
        [&account("first"), &account("second"), &account("third")]
    );
}

#[test]
fn an_expiry_without_room_is_skipped_and_schedules_no_tick_at_the_same_instant() {
    // A requested acquisition and a held grant, whose expiry is due at the
    // eighth boundary, in a root restored with a candidate budget that its
    // records fill.
    let mut resource = world(ResourceLimitsV1::canonical());
    let request = lease_request("expiring", SimTime::EPOCH);
    let acquisition = request.id.clone();
    resource
        .apply_operation(&ResourceOperationRequestV1::Completion(
            ResourceCompletionOperationV1::Acquire(request),
        ))
        .expect("acquire");
    let account_id = account("opening-0");
    resource
        .apply_operation(&ResourceOperationRequestV1::Completion(
            ResourceCompletionOperationV1::Grant(GrantCompletionCapacityV1 {
                grant_id: CompletionCapacityGrantId::new("fixture:grant:expiring").expect("grant"),
                acquisition: acquisition.clone(),
                expected_acquisition_revision: resource.completion_leases.acquisitions
                    [&acquisition]
                    .revision,
                owner_plugin: PLUGIN_NAME.to_owned(),
                target_versions: vec![CompletionLockedTargetV1::Account {
                    id: account_id.clone(),
                    revision: resource.accounts[&account_id].revision,
                }],
                current_boundary: 0,
            }),
        ))
        .expect("grant");
    assert!(!resource.completion_leases.expiry_due.is_empty());
    resource.limits.max_archive_candidates = resource.terminal_archive_candidates.len();
    resource.validate().expect("a full root is a valid root");
    let archive = MemoryArchive::default();
    let mut canwu = runtime(resource, &archive);
    while canwu.boundaries().len() < 8 {
        settle(&mut canwu);
    }

    // The expiry does not fit. It is skipped, the boundary commits, and the
    // tick schedules no successor: one at this instant would meet the same
    // root, and canonical advancement would never leave the instant.
    let at = canwu.time();
    let tick = enqueue_resource_completion_expiry_tick(&mut canwu, at).expect("tick");
    let full = state(&canwu);
    let events = canwu.events().len();
    settle(&mut canwu);
    let skipped = skips(&canwu.events()[events..]);
    assert_eq!(skipped.len(), 1);
    assert_eq!(skipped[0].ingress, tick.ingress_id);
    assert!(skipped[0].reason.is_capacity());
    assert_eq!(state(&canwu), full);
    assert!(canwu.step_canonical().expect("nothing is due").is_none());

    // The archive commit that makes room schedules a tick while the expiry is
    // due, so expiry resumes without the host application: the tick settles
    // at the same instant and expires the grant.
    queue_archive_commit(&mut canwu, &archive);
    settle(&mut canwu);
    let events = canwu.events().len();
    assert!(canwu.step_canonical().expect("the tick settles").is_some());
    assert!(skips(&canwu.events()[events..]).is_empty());
    assert!(state(&canwu).completion_leases.expiry_due.is_empty());
    // A host application may still queue a tick; with nothing due it changes
    // nothing.
    let quiet = state(&canwu);
    enqueue_resource_completion_expiry_tick(&mut canwu, at).expect("tick");
    settle(&mut canwu);
    assert_eq!(state(&canwu), quiet);
}

/// The production plugin's name: the resource plugin settles output batches
/// only from it. This fixture owns a production runtime record and, when a
/// host packet asks it to, schedules the output batch or the completion step
/// that packet carries, as the production plugin schedules a completed
/// execution's batch and its participant's completion.
const PRODUCTION: &str = "canwu-production";
const DISPATCH_OUTPUT: &str = "fixture_dispatch_output_v1";
const DISPATCH_COMPLETION: &str = "fixture_dispatch_completion_v1";

struct ProductionRecord;

impl canwu_api::DomainRecordType for ProductionRecord {
    type Payload = serde_json::Value;
    type Class = canwu_api::DomainValueKindClass;
    const NAMESPACE: &'static str = "canwu.production";
    const NAME: &'static str = "runtime";
}

struct ProductionFixture;

impl canwu_api::SimulationPlugin for ProductionFixture {
    fn name(&self) -> &'static str {
        PRODUCTION
    }

    fn version(&self) -> &'static str {
        "1"
    }

    fn semantic_hash(&self) -> &'static str {
        "00000000000000000000000000000000000000000000000000000000000000f7"
    }

    fn register(
        &self,
        registrar: &mut canwu_api::PluginRegistrar<'_>,
    ) -> Result<(), canwu_api::CanwuError> {
        let mut schema = canwu_api::DomainRecordSchema::for_record::<ProductionRecord>();
        schema.payload_schema = canwu_api::PayloadSchema::Any;
        registrar.register_record_schema(schema)?;
        for name in [
            DISPATCH_OUTPUT,
            DISPATCH_COMPLETION,
            "production_output_ack_v1",
            "production_completion_operation_v1",
        ] {
            registrar.register_ingress(canwu_api::PluginIngressDescriptor {
                name: name.to_owned(),
                description: "Production fixture ingress".to_owned(),
                class: canwu_api::IngressClass::ScheduledSystem,
                payload_schema: canwu_api::PayloadSchema::Any,
            })?;
        }
        let mut dispatch = canwu_api::BoundarySystemContract::new(
            "dispatch-fixture-work",
            canwu_api::BoundaryPhase::StrategicAggregation,
            canwu_api::SystemCadence::EventDriven,
        );
        dispatch.reads = vec![canwu_api::StateKey::core_ingress()];
        dispatch.plugin_ingress_targets = [
            RESOURCE_PRODUCTION_OUTPUT_BATCH_INGRESS,
            RESOURCE_COMPLETION_INGRESS,
        ]
        .map(|packet_type| canwu_api::PluginIngressTarget {
            target_plugin: PLUGIN_NAME.to_owned(),
            packet_type: packet_type.to_owned(),
        })
        .to_vec();
        dispatch.visibility = canwu_api::StateVisibility::SameBoundary;
        registrar.register_boundary_system(dispatch, dispatch_fixture_work)
    }
}

/// Schedules to the resource plugin the work each admitted dispatch packet
/// carries: a dispatch of output is an output batch, a dispatch of a
/// completion a completion step.
fn dispatch_fixture_work(
    view: &canwu_api::SimulationView<'_>,
    context: &canwu_api::BoundaryContext,
) -> Result<canwu_api::BoundaryProposal, canwu_api::CanwuError> {
    let mut directives = Vec::new();
    for ingress_id in &context.admitted_ingress {
        let Some(ingress) = view.ingress(*ingress_id)? else {
            continue;
        };
        let canwu_api::IngressPayload::Plugin {
            plugin,
            packet_type,
            payload,
            ..
        } = &ingress.payload
        else {
            continue;
        };
        let target = match packet_type.as_str() {
            DISPATCH_OUTPUT => RESOURCE_PRODUCTION_OUTPUT_BATCH_INGRESS,
            DISPATCH_COMPLETION => RESOURCE_COMPLETION_INGRESS,
            _ => continue,
        };
        if plugin == PRODUCTION {
            directives.push(canwu_api::BoundaryDirective::SchedulePluginIngress {
                target_plugin: PLUGIN_NAME.to_owned(),
                after: canwu_api::SimDuration::ZERO,
                packet_type: target.to_owned(),
                priority: 0,
                payload: payload.clone(),
                affected: Vec::new(),
            });
        }
    }
    Ok(canwu_api::BoundaryProposal {
        directives,
        ..canwu_api::BoundaryProposal::default()
    })
}

/// The production record version the participant and the batch cite.
fn production_source() -> canwu_api::DomainRecordVersionRef {
    canwu_api::DomainRecordVersionRef {
        record: canwu_api::DomainRecordRef::new("canwu.production", "runtime", "fixture"),
        version: 1,
        established_by: canwu_api::DomainRecordVersionSource::InitialScenario,
    }
}

fn output_account(index: usize) -> ResourceAccountId {
    account(&format!("output-{index}"))
}

/// A root whose one external participant, coordinated by the production
/// plugin, has consumed its grant for an execution that credits five units
/// to each of `outputs` accounts, and whose candidate budget its records
/// fill.
fn consumed_participant(outputs: usize) -> (ResourceState, CompletionLeaseActivationCertificateV1) {
    let (mut state, certificate) = production_participant(true, outputs);
    state.limits.max_archive_candidates = state.terminal_archive_candidates.len();
    state.validate().expect("a full root is a valid root");
    (state, certificate)
}

/// A root whose one external participant, coordinated by the production
/// plugin and locking `outputs` output accounts of ten units, is prepared,
/// and has consumed its grant when `consume` is set, with the certificate of
/// that consumption.
fn production_participant(
    consume: bool,
    outputs: usize,
) -> (ResourceState, CompletionLeaseActivationCertificateV1) {
    let mut state = world(ResourceLimitsV1::canonical());
    for index in 0..outputs {
        state
            .install_opening_account(new_account(&format!("output-{index}"), 10))
            .expect("output account");
    }
    let targets = (0..outputs)
        .map(|index| CompletionLockedTargetV1::Account {
            id: output_account(index),
            revision: ResourceRevision::INITIAL,
        })
        .chain(std::iter::once(CompletionLockedTargetV1::ExternalRecord {
            version: production_source(),
        }))
        .collect();
    let recipe = CompletionCapacityRecipeV1 {
        receipts: MAX_COMPLETION_RECEIPTS_PER_LIFECYCLE,
        mutations: 1,
        reports_per_holder: 0,
        holders: 0,
        bytes: 1_024,
    };
    let certificate = external_participant(&mut state, "output", targets, &recipe, consume);
    (state, certificate)
}

/// Grants and prepares the external participant `name` of the production
/// plugin, locking `targets`, and consumes its grant when `consume` is set.
/// Returns the certificate of that consumption.
fn external_participant(
    state: &mut ResourceState,
    name: &str,
    targets: Vec<CompletionLockedTargetV1>,
    recipe: &CompletionCapacityRecipeV1,
    consume: bool,
) -> CompletionLeaseActivationCertificateV1 {
    let acquisition =
        CompletionLeaseAcquisitionId::new(format!("fixture:lease:{name}")).expect("id");
    let source = production_source();
    let envelope_digest = "e".repeat(64);
    let operation_key = key(&format!("fixture:execution:{name}"));
    state
        .apply_operation(&ResourceOperationRequestV1::Completion(
            ResourceCompletionOperationV1::GrantExternalParticipant(
                RequestExternalCompletionParticipantGrantV1 {
                    coordinator_plugin: PRODUCTION.to_owned(),
                    coordinator_source: source.clone(),
                    coordinator_acquisition_revision: ResourceRevision::INITIAL,
                    acquisition: acquisition.clone(),
                    operation_key: operation_key.clone(),
                    holder: holder(),
                    operation_namespace: NAMESPACE.to_owned(),
                    eligibility_time: SimTime::EPOCH,
                    eligibility_envelope_digest: envelope_digest.clone(),
                    recipe: recipe.clone(),
                    policy_class: CompletionPolicyClassV1::Guaranteed,
                    grant_id: CompletionCapacityGrantId::new(format!("fixture:grant:{name}"))
                        .expect("grant"),
                    target_versions: targets.clone(),
                    current_boundary: 1,
                },
            ),
        ))
        .expect("grant the participant");
    let held = state.external_completion_participants.grants[&acquisition]
        .grant
        .clone();
    state
        .apply_operation(&ResourceOperationRequestV1::Completion(
            ResourceCompletionOperationV1::PrepareExternalParticipant(
                PrepareExternalCompletionParticipantGrantV1 {
                    coordinator_source: source.clone(),
                    acquisition: acquisition.clone(),
                    expected_grant_revision: held.revision,
                    current_boundary: 2,
                    eligibility_envelope_digest: envelope_digest.clone(),
                },
            ),
        ))
        .expect("prepare the participant");
    let prepared = state.external_completion_participants.grants[&acquisition]
        .grant
        .clone();
    let mut certificate = CompletionLeaseActivationCertificateV1 {
        acquisition,
        acquisition_revision: ResourceRevision::INITIAL,
        operation_key,
        prepared_grants: vec![(prepared.id.clone(), prepared.revision)],
        locked_target_versions: targets,
        recipe_digest: recipe.digest().expect("recipe digest"),
        eligibility_time: SimTime::EPOCH,
        eligibility_envelope_digest: envelope_digest,
        activation_boundary: 3,
        semantic_digest: String::new(),
    };
    certificate.semantic_digest = canonical_digest(
        "canwu.resource.completion-activation-certificate.v1",
        &certificate,
    )
    .expect("certificate digest");
    if consume {
        state
            .apply_operation(&ResourceOperationRequestV1::Completion(
                ResourceCompletionOperationV1::ConsumeExternalParticipant(
                    ConsumeExternalCompletionParticipantGrantV1 {
                        coordinator_source: source,
                        certificate: certificate.clone(),
                        at: SimTime::EPOCH,
                    },
                ),
            ))
            .expect("consume the participant");
    }
    certificate
}

/// The custodian's one report grant, which the completions of reporting
/// participants reserve.
fn waiting_report_grant() -> ResourceReportGrantId {
    ResourceReportGrantId::new("fixture:report:waiting").expect("report grant")
}

/// Installs [`waiting_report_grant`] in `state`, with no observation head.
fn install_waiting_report_grant(state: &mut ResourceState) {
    state
        .install_report_grant(ResourceReportGrantV1 {
            id: waiting_report_grant(),
            holder: holder(),
            scope: ResourceScopeId::new("fixture:scope:market").expect("scope"),
            accounts: BTreeSet::new(),
            demands: BTreeSet::new(),
            include_transfer_details: false,
            confidence_per_mille: 1_000,
            cadence_minutes: 10_000,
            delay_minutes: 0,
        })
        .expect("report grant");
}

/// The production plugin's observation head of [`waiting_report_grant`] at
/// `revision`, observing the resource root at `provider_state_revision`.
fn waiting_report_head(
    revision: ResourceRevision,
    provider_state_revision: ResourceRevision,
) -> ResourceObservationHeadV1 {
    ResourceObservationHeadV1 {
        id: ResourceObservationHeadId::new("fixture:observation:waiting").expect("head"),
        revision,
        provider_plugin: PRODUCTION.to_owned(),
        provider_version: "1".to_owned(),
        provider_semantic_hash: "f".repeat(64),
        provider_source: production_source(),
        holder: holder(),
        grant: waiting_report_grant(),
        provider_state_revision,
        observed_at: SimTime::EPOCH,
        confidence_per_mille: 1_000,
        stock: Vec::new(),
        demands: Vec::new(),
        allocations: Vec::new(),
        fulfillments: Vec::new(),
        transfers: Vec::new(),
        consumptions: Vec::new(),
        losses: Vec::new(),
        source_versions: vec![production_source()],
        semantic_digest: String::new(),
    }
    .seal()
    .expect("observation head")
}

/// The recipe of a participant whose completion reserves its holder's one
/// report, as every production completion does.
fn reporting_recipe() -> CompletionCapacityRecipeV1 {
    CompletionCapacityRecipeV1 {
        receipts: MAX_COMPLETION_RECEIPTS_PER_LIFECYCLE,
        mutations: 1,
        reports_per_holder: 1,
        holders: 1,
        bytes: 1_024,
    }
}

/// Grants, prepares, and consumes in `state` the reporting participant
/// `name` of the production plugin on the opening account `target`, and
/// returns its certificate.
fn consumed_reporting_participant(
    state: &mut ResourceState,
    name: &str,
    target: usize,
) -> CompletionLeaseActivationCertificateV1 {
    external_participant(
        state,
        name,
        vec![CompletionLockedTargetV1::Account {
            id: account(&format!("opening-{target}")),
            revision: ResourceRevision::INITIAL,
        }],
        &reporting_recipe(),
        true,
    )
}

/// The completion step of the participant `certificate` names.
fn completion_of(
    certificate: &CompletionLeaseActivationCertificateV1,
) -> ResourceCompletionOperationV1 {
    ResourceCompletionOperationV1::CompleteExternalParticipant(
        CompleteExternalCompletionParticipantGrantV1 {
            acquisition: certificate.acquisition.clone(),
            operation_key: certificate.operation_key.clone(),
        },
    )
}

/// Completes in `state` a second external participant of the production
/// plugin whose holder's one report must publish before the participant's
/// record can join the archive queue, and schedules that report to publish
/// at minute `publish_at`. The participant reserves no candidate slot
/// meanwhile.
fn complete_participant_with_waiting_report(state: &mut ResourceState, publish_at: i64) {
    install_waiting_report_grant(state);
    let report = waiting_report_grant();
    state
        .record_observation_head(waiting_report_head(
            ResourceRevision::INITIAL,
            state.state_revision,
        ))
        .expect("record the observation");
    let certificate = consumed_reporting_participant(state, "reporting", 0);
    state
        .apply_operation(&ResourceOperationRequestV1::Completion(completion_of(
            &certificate,
        )))
        .expect("complete the participant");
    // An observation as fresh as the completion, so the report the
    // completion waits for can publish; it is due at `publish_at`.
    state
        .record_observation_head(waiting_report_head(
            ResourceRevision::INITIAL.next().expect("revision"),
            state.state_revision,
        ))
        .expect("record the fresh observation");
    state.report_dirty_grants.remove(&report);
    state
        .report_due_index
        .entry(SimTime::from_minutes(publish_at).as_minutes())
        .or_default()
        .insert(report);
}

/// The output batch of five units to each of `outputs` accounts.
fn output_batch(
    certificate: &CompletionLeaseActivationCertificateV1,
    at: SimTime,
    outputs: usize,
) -> ResourceProductionOutputBatchV1 {
    ResourceProductionOutputBatchV1 {
        provider_plugin: PRODUCTION.to_owned(),
        provider_source: production_source(),
        requests: (0..outputs)
            .map(|index| ResourceCreditRequestV1 {
                operation_key: key(&format!("fixture:output:{index}")),
                account: output_account(index),
                expected_account_revision: ResourceRevision::INITIAL,
                resource_revision: resource(),
                unit_revision: unit(),
                quantity: 5,
                source: ResourceCreditSourceV1::Production(production_source()),
                at,
                completion_certificate: certificate.clone(),
            })
            .collect(),
    }
}

/// The production record: one completed execution waiting for its output,
/// pinned to the record's own first version.
fn production_record(
    certificate: &CompletionLeaseActivationCertificateV1,
    outputs: usize,
) -> canwu_api::DomainRecord {
    let source = production_source();
    let output_requests: Vec<_> = (0..outputs)
        .map(|index| {
            serde_json::json!({
                "operation_key": format!("fixture:output:{index}"),
                "account": output_account(index),
                "expected_account_revision": ResourceRevision::INITIAL,
                "resource": resource(),
                "unit": unit(),
                "quantity": 5,
            })
        })
        .collect();
    canwu_api::DomainRecord {
        reference: source.record.clone(),
        owner: PRODUCTION.to_owned(),
        class: canwu_api::DomainRecordClass::Record,
        version: 1,
        lifecycle: canwu_api::DomainRecordLifecycle::Active,
        payload: serde_json::json!({
            "executions": {
                "fixture:execution": {
                    "id": "fixture:execution",
                    "lifecycle": "completed_pending_output_settlement",
                    "output_outcomes": [],
                    "completion_certificate": certificate,
                    "output_requests": output_requests,
                    "output_source": source,
                },
            },
        }),
        references: Vec::new(),
    }
}

/// A run of the production fixture and the resource plugin over `resource`
/// and the production record of `outputs` outputs.
fn production_run(
    resource: ResourceState,
    certificate: &CompletionLeaseActivationCertificateV1,
    outputs: usize,
    archive: &MemoryArchive,
) -> Canwu {
    let scenario = Scenario::new(SimTime::EPOCH, vec![EntityRef::Person(PersonId::new(1))])
        .with_domain_records(
            [
                vec![production_record(certificate, outputs)],
                resource.into_records().expect("resource record"),
            ]
            .concat(),
        );
    let mut canwu = Canwu::new_with_plugins(
        18,
        scenario,
        &[&ProductionFixture, &ResourcePlugin::default()],
    )
    .expect("runtime");
    canwu.set_plugin_archive_object_provider(Arc::new(archive.clone()));
    canwu
}

/// Settles one boundary at `minute` and returns its skip events.
fn settle_at(canwu: &mut Canwu, minute: i64) -> Vec<ResourceIngressSkipV1> {
    let events = canwu.events().len();
    canwu
        .settle_boundary(BoundaryRequest::at(SimTime::from_minutes(minute)))
        .expect("a resource boundary never fails in this fixture");
    skips(&canwu.events()[events..])
}

/// The summaries of the skip events since `events`.
fn skip_summaries(canwu: &Canwu, events: usize) -> Vec<String> {
    canwu.events()[events..]
        .iter()
        .filter(|event| ResourceIngressSkipV1::from_event(event).is_some())
        .map(|event| {
            assert!(event.affected_entities.is_empty());
            event.summary.clone()
        })
        .collect()
}

fn dispatch(packet_type: &str, at: SimTime, payload: serde_json::Value) -> PluginIngressRequest {
    PluginIngressRequest::new(PRODUCTION, packet_type, at, payload)
}

fn dispatch_output(at: SimTime, batch: &ResourceProductionOutputBatchV1) -> PluginIngressRequest {
    dispatch(
        DISPATCH_OUTPUT,
        at,
        serde_json::to_value(batch).expect("batch payload"),
    )
}

fn balance(root: &ResourceState, index: usize) -> u64 {
    root.accounts[&output_account(index)].balance
}

#[test]
fn a_plugin_scheduled_output_batch_without_room_is_deferred_until_it_fits() {
    let (resource, certificate) = consumed_participant(1);
    let archive = MemoryArchive::default();
    let plugin = ResourcePlugin::default();
    let plugins: [&dyn canwu_api::SimulationPlugin; 2] = [&ProductionFixture, &plugin];
    let mut canwu = production_run(resource, &certificate, 1, &archive);
    let full = state(&canwu);

    // The production plugin schedules the batch of a completed execution.
    // Its credit does not fit, and the production plugin would never send
    // the batch again, so the resource plugin defers it a minute and names
    // the participant's holder in the event's detail. Nothing is credited.
    canwu
        .enqueue_plugin_ingress(dispatch_output(
            SimTime::EPOCH,
            &output_batch(&certificate, SimTime::EPOCH, 1),
        ))
        .expect("dispatch");
    assert!(settle_at(&mut canwu, 0).is_empty());
    let events = canwu.events().len();
    let deferred = settle_at(&mut canwu, 0);
    assert_eq!(deferred.len(), 1);
    assert_eq!(
        deferred[0].reason,
        ResourceIngressSkipReasonV1::ArchiveBacklog
    );
    assert_eq!(deferred[0].operation_key, Some(key("fixture:output:0")));
    assert_eq!(deferred[0].deferred_until, Some(SimTime::from_minutes(1)));
    assert!(skip_summaries(&canwu, events)[0].ends_with("the work belongs to holder person:1"));
    assert_eq!(state(&canwu), full);
    // While the work waits, the run seals: the waiting batch and the evidence
    // its acknowledgement reads stay pinned in the continuation closure.
    assert!(
        canwu
            .fork()
            .into_compacted()
            .expect("compact interface")
            .seal_evidence()
            .is_ok()
    );

    // Still no room a minute later: deferred again, two minutes this time.
    let again = settle_at(&mut canwu, 1);
    assert_eq!(again.len(), 1);
    assert_eq!(again[0].deferred_until, Some(SimTime::from_minutes(3)));
    assert_eq!(state(&canwu), full);

    // An archive commit makes room, and the batch settles when it comes due,
    // retimed to that instant. The acknowledgement to the production plugin
    // carries that instant.
    queue_archive_commit(&mut canwu, &archive);
    assert!(settle_at(&mut canwu, 1).is_empty());
    assert!(settle_at(&mut canwu, 3).is_empty());
    let credited = state(&canwu);
    assert_eq!(balance(&credited, 0), 15);
    let outcome = &credited.outcomes[&key("fixture:output:0")];
    assert_eq!(outcome.status, ResourceOperationStatus::Applied);
    let acknowledgement = canwu
        .ingress_log()
        .iter()
        .find_map(|record| match &record.payload {
            canwu_api::IngressPayload::Plugin {
                plugin,
                packet_type,
                payload,
                ..
            } if plugin == PRODUCTION && packet_type == "production_output_ack_v1" => {
                Some(payload.clone())
            }
            _ => None,
        })
        .expect("the acknowledgement");
    assert_eq!(
        acknowledgement["settled_at"],
        serde_json::to_value(SimTime::from_minutes(3)).expect("time")
    );
    // The production plugin's acknowledgement is admitted.
    assert!(settle_at(&mut canwu, 3).is_empty());
    assert!(canwu.step_canonical().expect("nothing is due").is_none());

    // A seal in the middle: the sealed run, an unsealed fork, and an exact
    // replay of the sealed run agree as the batch is sent again, which its
    // recorded outcome answers.
    let mut unsealed = canwu.fork();
    unsealed.set_plugin_archive_object_provider(Arc::new(archive.clone()));
    let mut sealed = canwu.into_compacted().expect("compact interface");
    let segment = sealed
        .seal_evidence()
        .expect("the settled history seals")
        .expect("the settled history holds evidence");
    let resend = dispatch_output(
        SimTime::from_minutes(3),
        &output_batch(&certificate, SimTime::from_minutes(3), 1),
    );
    unsealed
        .enqueue_plugin_ingress(resend.clone())
        .expect("dispatch");
    sealed.enqueue_plugin_ingress(resend).expect("dispatch");
    for _ in 0..2 {
        assert!(settle_at(&mut unsealed, 3).is_empty());
        sealed
            .settle_boundary(BoundaryRequest::at(SimTime::from_minutes(3)))
            .expect("the sealed run settles");
    }
    assert_eq!(balance(&state(&unsealed), 0), 15);
    assert_eq!(sealed.checkpoint_hash(), unsealed.checkpoint_hash());
    let journal = sealed
        .replay_journal_with_segments(vec![segment.clone()])
        .expect("the sealed run produces an exact replay journal");
    let replayed =
        Canwu::replay_from_journal_with_archive_provider(&plugins, &journal, Arc::new(archive))
            .expect("exact replay");
    let reconstructed = sealed
        .snapshot_with_segments(vec![segment])
        .expect("the sealed run reconstructs a full snapshot");
    assert_eq!(replayed.snapshot(), reconstructed);
    assert_eq!(unsealed.snapshot(), reconstructed);
}

/// Queues, due at `minute`, an allocation pass of the custodian under
/// `name` at a state revision the root never reaches: settlement records
/// its rejection, an outcome that takes a slot of the archive room.
fn queue_rejected_pass(canwu: &mut Canwu, name: &str, minute: i64) {
    let stale = (0..100).fold(state(canwu).state_revision, |revision, _| {
        revision.next().expect("revision advances")
    });
    let at = SimTime::from_minutes(minute);
    enqueue_resource_allocation(
        canwu,
        at,
        &holder(),
        &ResourceAllocationRequestV1 {
            operation_key: key(name),
            expected_state_revision: stale,
            at,
            candidate_limit: 1,
        },
    )
    .expect("allocation enqueues");
}

/// G-142 gap (b): a plugin-scheduled output batch that settles behind an
/// outcome an earlier packet of its boundary recorded, which the fast path
/// moves aside after that packet. The room is full, so the batch is
/// deferred at minute 0 and again at minute 1. An archive commit then
/// makes room at minute 1, beside `fillers` rejected passes that take some
/// of it back. With `ahead`, one more rejected pass, queued before the
/// batch's second deferral, settles ahead of the batch in its boundary at
/// minute 3. Returns the skips of that boundary and the root after it.
fn batch_behind_an_outcome(
    fillers: usize,
    ahead: bool,
) -> (Vec<ResourceIngressSkipV1>, ResourceState) {
    let (resource, certificate) = consumed_participant(1);
    let archive = MemoryArchive::default();
    let mut canwu = production_run(resource, &certificate, 1, &archive);
    canwu
        .enqueue_plugin_ingress(dispatch_output(
            SimTime::EPOCH,
            &output_batch(&certificate, SimTime::EPOCH, 1),
        ))
        .expect("dispatch");
    assert!(settle_at(&mut canwu, 0).is_empty());
    assert_eq!(settle_at(&mut canwu, 0).len(), 1, "no room at minute 0");
    // Issued before the batch's second deferral, so that it is admitted
    // ahead of the batch at minute 3.
    if ahead {
        queue_rejected_pass(&mut canwu, "fixture:ahead", 3);
    }
    let again = settle_at(&mut canwu, 1);
    assert_eq!(again.len(), 1, "no room at minute 1");
    assert_eq!(again[0].deferred_until, Some(SimTime::from_minutes(3)));
    queue_archive_commit(&mut canwu, &archive);
    for index in 0..fillers {
        queue_rejected_pass(&mut canwu, &format!("fixture:filler:{index}"), 1);
    }
    canwu
        .settle_boundary(BoundaryRequest::at(SimTime::from_minutes(1)))
        .expect("the commit settles");
    let skips = settle_at(&mut canwu, 3);
    (skips, state(&canwu))
}

/// G-142 gap (b). The fast path moves an outcome aside after the packet
/// that recorded it; a production output batch later in the same boundary
/// must still count it when it measures its room. With room to spare the
/// batch applies behind it. With exactly the room the batch needs, which
/// the same run without the outcome ahead shows, the outcome takes a slot,
/// and the batch is deferred for the archive backlog, as on the
/// per-operation path, which validates the whole root after every
/// operation. A fast path that measured the room without the records it
/// moved aside would apply the batch, and its boundary would fail its end
/// validation and fall back, which a debug build refuses.
#[test]
fn a_plugin_scheduled_output_batch_counts_the_room_an_earlier_packet_of_its_boundary_took() {
    let applied = |root: &ResourceState, name: &str| {
        root.outcomes
            .get(&key(name))
            .is_some_and(|outcome| outcome.status == ResourceOperationStatus::Applied)
    };
    // Room to spare: the batch applies behind the outcome.
    let (skips, root) = batch_behind_an_outcome(0, true);
    assert!(skips.is_empty(), "{skips:?}");
    assert!(applied(&root, "fixture:output:0"));
    assert_eq!(
        root.outcomes[&key("fixture:ahead")].status,
        ResourceOperationStatus::Rejected
    );
    assert_eq!(balance(&root, 0), 15);

    // The room variant: the most fillers under which the batch still fits
    // without the outcome ahead of it.
    let fits = |fillers: usize| {
        let (skips, root) = batch_behind_an_outcome(fillers, false);
        skips.is_empty() && applied(&root, "fixture:output:0")
    };
    let fillers = (0..64)
        .take_while(|&fillers| fits(fillers))
        .last()
        .expect("the batch fits after the commit");
    let (skips, root) = batch_behind_an_outcome(fillers, true);
    assert_eq!(skips.len(), 1, "{skips:?}");
    assert_eq!(skips[0].reason, ResourceIngressSkipReasonV1::ArchiveBacklog);
    assert_eq!(skips[0].operation_key, Some(key("fixture:output:0")));
    assert!(!applied(&root, "fixture:output:0"));
    assert_eq!(
        root.outcomes[&key("fixture:ahead")].status,
        ResourceOperationStatus::Rejected
    );
}

#[test]
fn a_plugin_scheduled_output_batch_that_can_never_fit_is_skipped_and_the_run_seals() {
    // A batch of as many credits as the candidate budget holds: even after
    // an archive commit, beside that commit's receipt, it cannot fit, and no
    // lease release helps work its own lease certifies.
    let outputs = production_participant(true, 1)
        .0
        .terminal_archive_candidates
        .len();
    let (resource, certificate) = consumed_participant(outputs);
    assert_eq!(resource.limits.max_archive_candidates, outputs);
    let archive = MemoryArchive::default();
    let mut canwu = production_run(resource, &certificate, outputs, &archive);
    queue_archive_commit(&mut canwu, &archive);
    assert!(settle_at(&mut canwu, 0).is_empty());
    let empty = state(&canwu);
    assert_eq!(empty.terminal_archive_candidates.len(), 1);

    // The batch is skipped at once, as room no commit can make. Before, each
    // credit was measured beside the earlier ones and every retry was told an
    // archive commit would help, so the batch was deferred without end and
    // the run could never seal again.
    canwu
        .enqueue_plugin_ingress(dispatch_output(
            SimTime::EPOCH,
            &output_batch(&certificate, SimTime::EPOCH, outputs),
        ))
        .expect("dispatch");
    assert!(settle_at(&mut canwu, 0).is_empty());
    let skipped = settle_at(&mut canwu, 0);
    assert_eq!(
        skipped,
        [ResourceIngressSkipV1 {
            ingress: skipped[0].ingress,
            reason: ResourceIngressSkipReasonV1::ReservedCapacity,
            operation_key: Some(key("fixture:output:0")),
            deferred_until: None,
        }]
    );
    assert_eq!(state(&canwu), empty);
    assert!(canwu.step_canonical().expect("nothing is due").is_none());
    // A later boundary admits the skip event, and nothing waits in the
    // queue, so the run seals.
    assert!(settle_at(&mut canwu, 1).is_empty());
    canwu
        .into_compacted()
        .expect("compact interface")
        .seal_evidence()
        .expect("the queue is empty, so the run seals")
        .expect("the settled history holds evidence");
}

#[test]
fn a_plugin_scheduled_output_batch_beside_waiting_reports_waits_only_for_the_archive() {
    // The candidate budget holds the hot records and one slot more, beside
    // a finished participant whose report waits. A completed participant
    // awaiting reports reserves nothing, so a batch with as many credits as
    // there are hot records waits for an archive commit only.
    let build = |outputs| {
        let (mut resource, certificate) = production_participant(true, outputs);
        complete_participant_with_waiting_report(&mut resource, 1);
        (resource, certificate)
    };
    let outputs = build(1).0.terminal_archive_candidates.len();
    let (mut resource, certificate) = build(outputs);
    assert_eq!(resource.terminal_archive_candidates.len(), outputs);
    assert_eq!(resource.completion_report_ready.len(), 1);
    resource.limits.max_archive_candidates = outputs + 1;
    resource.validate().expect("a full root is a valid root");
    let archive = MemoryArchive::default();
    let mut canwu = production_run(resource, &certificate, outputs, &archive);
    let full = state(&canwu);

    // The shortage is an archive backlog, which an archive commit cures, so
    // the batch is deferred. Before, the waiting report held a slot as
    // reserved capacity, and enough such reports could hold the room for
    // good.
    canwu
        .enqueue_plugin_ingress(dispatch_output(
            SimTime::EPOCH,
            &output_batch(&certificate, SimTime::EPOCH, outputs),
        ))
        .expect("dispatch");
    assert!(settle_at(&mut canwu, 0).is_empty());
    let deferred = settle_at(&mut canwu, 0);
    assert_eq!(
        deferred,
        [ResourceIngressSkipV1 {
            ingress: deferred[0].ingress,
            reason: ResourceIngressSkipReasonV1::ArchiveBacklog,
            operation_key: Some(key("fixture:output:0")),
            deferred_until: Some(SimTime::from_minutes(1)),
        }]
    );
    assert_eq!(state(&canwu), full);

    // At minute 1 the batch still finds no room and is deferred again; the
    // report then publishes, and its participant's record takes the free
    // slot.
    let again = settle_at(&mut canwu, 1);
    assert_eq!(again.len(), 1);
    assert_eq!(again[0].reason, ResourceIngressSkipReasonV1::ArchiveBacklog);
    assert_eq!(again[0].deferred_until, Some(SimTime::from_minutes(3)));
    let published = state(&canwu);
    assert!(published.completion_report_ready.is_empty());
    assert!(published.terminal_archive_waiting.is_empty());
    assert_eq!(published.terminal_archive_candidates.len(), outputs + 1);

    // An archive commit clears the backlog, and the batch settles when it
    // comes due.
    queue_archive_commit(&mut canwu, &archive);
    assert!(settle_at(&mut canwu, 1).is_empty());
    assert!(settle_at(&mut canwu, 3).is_empty());
    let credited = state(&canwu);
    for index in 0..outputs {
        assert_eq!(balance(&credited, index), 15);
    }
    assert_eq!(
        credited.outcomes[&key("fixture:output:0")].status,
        ResourceOperationStatus::Applied
    );
}

/// A completion that reserves a report, at a full room behind an older
/// waiting record: its outcome queues when it settles, and its participant's
/// record joins the queue later, when the report system gives the report up
/// (the grant has no observation head). The participant's record therefore
/// follows its completion's outcome, the order a released or expired
/// participant never takes; the boundary still validates, and an archive
/// commit promotes all four records in that order.
#[test]
fn a_completion_that_reserves_a_report_at_a_full_room_queues_its_record_behind_its_outcome() {
    let mut resource = world(ResourceLimitsV1::canonical());
    install_waiting_report_grant(&mut resource);
    let certificate = consumed_reporting_participant(&mut resource, "reporting", 0);
    let older = held_participant(&mut resource, "older", 1, 1);
    // Enough hot records that one commit's room takes all four waiting
    // records below.
    for index in 0..4 {
        reject(&mut resource, index);
    }
    resource.limits.max_archive_candidates = resource.hot_terminal_records();
    let held = resource.external_completion_participants.grants[&older].clone();
    let release = resource
        .apply_operation(&ResourceOperationRequestV1::Completion(
            ResourceCompletionOperationV1::ReleaseExternalParticipant(
                ReleaseExternalCompletionParticipantGrantV1 {
                    coordinator_source: held.coordinator_source,
                    acquisition: older.clone(),
                    expected_grant_revision: held.grant.revision,
                    reason: "the coordinated work was given up".to_owned(),
                },
            ),
        ))
        .expect("a release never waits for room");
    assert_eq!(release.status, ResourceOperationStatus::Applied);
    resource
        .validate()
        .expect("root with an older waiting record");
    let archive = MemoryArchive::default();
    let mut canwu = production_run(resource, &certificate, 0, &archive);

    let complete = completion_of(&certificate);
    canwu
        .enqueue_plugin_ingress(dispatch(
            DISPATCH_COMPLETION,
            SimTime::EPOCH,
            serde_json::to_value(&complete).expect("completion payload"),
        ))
        .expect("dispatch");
    for _ in 0..3 {
        assert!(settle_at(&mut canwu, 0).is_empty());
    }
    let completed = state(&canwu);
    assert_eq!(
        completed.outcomes[&complete.operation_key()].status,
        ResourceOperationStatus::Applied
    );
    assert!(completed.completion_report_reservations.is_empty());
    assert!(completed.completion_report_ready.is_empty());
    let expected = [
        ResourceTerminalRecordKeyV1::ExternalCompletionParticipant(older),
        ResourceTerminalRecordKeyV1::Outcome(release.operation_key.clone()),
        ResourceTerminalRecordKeyV1::Outcome(complete.operation_key()),
        ResourceTerminalRecordKeyV1::ExternalCompletionParticipant(certificate.acquisition.clone()),
    ];
    assert_eq!(
        completed
            .terminal_archive_waiting
            .values()
            .cloned()
            .collect::<Vec<_>>(),
        expected
    );
    assert_eq!(
        completed.hot_terminal_records(),
        completed.limits.max_archive_candidates
    );
    completed
        .validate()
        .expect("a record behind its completion's outcome is a valid root");

    queue_archive_commit(&mut canwu, &archive);
    assert!(settle_at(&mut canwu, 0).is_empty());
    let promoted = state(&canwu);
    assert!(promoted.terminal_archive_waiting.is_empty());
    for (sequence, key) in &completed.terminal_archive_waiting {
        assert_eq!(
            promoted.terminal_archive_candidates.get(sequence),
            Some(key)
        );
    }
}

/// Completed participants awaiting their reports reserve no room, so the
/// observation head their reports wait for still fits a full room, and the
/// reports then settle. Before, each such participant reserved a candidate
/// slot, and once they held every free slot no head could be recorded: the
/// reports never published and the root wedged.
#[test]
fn completions_awaiting_reports_leave_room_for_the_head_they_wait_for() {
    let mut resource = world(ResourceLimitsV1::canonical());
    install_waiting_report_grant(&mut resource);
    // The provider's head predates every completion, so each report waits
    // for a newer one.
    resource
        .record_observation_head(waiting_report_head(
            ResourceRevision::INITIAL,
            resource.state_revision,
        ))
        .expect("record the old observation");
    let certificates: Vec<_> = (0..3)
        .map(|index| {
            let certificate =
                consumed_reporting_participant(&mut resource, &format!("awaiting-{index}"), index);
            let completed = resource
                .apply_operation(&ResourceOperationRequestV1::Completion(completion_of(
                    &certificate,
                )))
                .expect("complete the participant");
            assert_eq!(completed.status, ResourceOperationStatus::Applied);
            certificate
        })
        .collect();
    assert_eq!(resource.completion_report_ready.len(), 3);
    // One slot is free: fewer than the three completed participants.
    resource.limits.max_archive_candidates = resource.hot_terminal_records() + 1;
    resource
        .validate()
        .expect("a root with three pending reports and one free slot");

    // The provider sends the head through the adapter, at a boundary of its
    // own: it is measured for room in the run, and its boundary wakes the
    // report system.
    let fresh = ResourceObservationRequestV1 {
        operation_key: key("fixture:observation:fresh"),
        head: waiting_report_head(
            ResourceRevision::INITIAL.next().expect("revision"),
            resource.state_revision,
        ),
    };
    let archive = MemoryArchive::default();
    let mut canwu = production_run(resource, &certificates[0], 0, &archive);
    enqueue_resource_adapter_operation(
        &mut canwu,
        SimTime::EPOCH,
        &ResourceAdapterOperationV1 {
            provider_plugin: PRODUCTION.to_owned(),
            provider_source: production_source(),
            request: ResourceOperationRequestV1::RecordObservation(fresh.clone()),
        },
    )
    .expect("adapter ingress");
    assert!(
        settle_at(&mut canwu, 0).is_empty(),
        "the head fits beside the pending reports"
    );

    // The head took the last free slot, the report system published the
    // report every completion waits for, and each participant's record
    // joined the archive queue.
    let settled = state(&canwu);
    assert_eq!(
        settled.outcomes[&fresh.operation_key].status,
        ResourceOperationStatus::Applied
    );
    assert_eq!(
        settled.hot_terminal_records(),
        settled.limits.max_archive_candidates
    );
    assert!(settled.completion_report_reservations.is_empty());
    assert!(settled.completion_report_ready.is_empty());
    assert_eq!(
        settled
            .terminal_archive_waiting
            .values()
            .cloned()
            .collect::<Vec<_>>(),
        certificates
            .iter()
            .map(
                |certificate| ResourceTerminalRecordKeyV1::ExternalCompletionParticipant(
                    certificate.acquisition.clone()
                )
            )
            .collect::<Vec<_>>()
    );
    settled.validate().expect("root after the reports settled");

    // An archive commit drains the queue.
    queue_archive_commit(&mut canwu, &archive);
    assert!(settle_at(&mut canwu, 0).is_empty());
    assert!(state(&canwu).terminal_archive_waiting.is_empty());
}

#[test]
fn a_plugin_scheduled_output_batch_kept_out_by_the_byte_cap_waits_a_bounded_time() {
    // A root whose byte cap leaves operations no room for one more outcome.
    let (mut resource, certificate) = production_participant(true, 1);
    let bytes = serde_json::to_vec(&resource).expect("root bytes").len();
    let mut limits = resource.limits;
    limits.max_state_bytes = bytes;
    while limits.operation_state_bytes() < bytes {
        limits.max_state_bytes += 1;
    }
    resource.limits = limits;
    resource.validate().expect("the root fits its cap");
    let archive = MemoryArchive::default();
    let mut canwu = production_run(resource, &certificate, 1, &archive);
    let before = state(&canwu);
    canwu
        .enqueue_plugin_ingress(dispatch_output(
            SimTime::EPOCH,
            &output_batch(&certificate, SimTime::EPOCH, 1),
        ))
        .expect("dispatch");

    // The byte cap may never pass, so the batch waits only until its delay
    // has reached the 1,024-minute cap: eleven deferrals, then a skip. Before,
    // it was deferred without end and the run could never seal again.
    let mut trace = Vec::new();
    for _ in 0..16 {
        let events = canwu.events().len();
        if canwu.step_canonical().expect("no boundary fails").is_none() {
            break;
        }
        trace.extend(skips(&canwu.events()[events..]));
    }
    let mut due = 0;
    let mut expected: Vec<_> = (0..11)
        .map(|deferral| {
            due += 1_i64 << deferral;
            Some(SimTime::from_minutes(due))
        })
        .collect();
    expected.push(None);
    assert_eq!(
        trace
            .iter()
            .map(|skip| skip.deferred_until)
            .collect::<Vec<_>>(),
        expected
    );
    assert!(
        trace
            .iter()
            .all(|skip| skip.reason == ResourceIngressSkipReasonV1::RootLimit)
    );
    assert_eq!(due, 2_047);
    assert_eq!(state(&canwu).accounts, before.accounts);
    assert!(
        !state(&canwu)
            .outcomes
            .contains_key(&key("fixture:output:0"))
    );
    assert!(canwu.step_canonical().expect("nothing is due").is_none());
}

#[test]
fn a_plugin_scheduled_completion_at_a_full_room_settles_and_its_records_wait() {
    let (resource, certificate) = consumed_participant(1);
    let archive = MemoryArchive::default();
    let mut canwu = production_run(resource, &certificate, 1, &archive);
    let complete = ResourceCompletionOperationV1::CompleteExternalParticipant(
        CompleteExternalCompletionParticipantGrantV1 {
            acquisition: certificate.acquisition.clone(),
            operation_key: certificate.operation_key.clone(),
        },
    );

    // The production plugin completes its resource participant. A step that
    // ends a participant needs no room: it settles at once although no
    // candidate slot is free, and the participant's record and the step's
    // outcome wait in the archive queue, in that order. Before, the step was
    // deferred until an archive commit made room.
    canwu
        .enqueue_plugin_ingress(dispatch(
            DISPATCH_COMPLETION,
            SimTime::EPOCH,
            serde_json::to_value(&complete).expect("completion payload"),
        ))
        .expect("dispatch");
    assert!(settle_at(&mut canwu, 0).is_empty());
    assert!(settle_at(&mut canwu, 0).is_empty());
    let completed = state(&canwu);
    assert_eq!(
        completed.outcomes[&complete.operation_key()].status,
        ResourceOperationStatus::Applied
    );
    assert_eq!(
        completed
            .terminal_archive_waiting
            .values()
            .cloned()
            .collect::<Vec<_>>(),
        [
            ResourceTerminalRecordKeyV1::ExternalCompletionParticipant(
                certificate.acquisition.clone()
            ),
            ResourceTerminalRecordKeyV1::Outcome(complete.operation_key()),
        ]
    );
    assert_eq!(
        completed.hot_terminal_records(),
        completed.limits.max_archive_candidates
    );

    // The plugin sends the same completion again while its outcome waits:
    // the waiting outcome answers it, nothing is skipped, and the root does
    // not change.
    canwu
        .enqueue_plugin_ingress(dispatch(
            DISPATCH_COMPLETION,
            SimTime::EPOCH,
            serde_json::to_value(&complete).expect("completion payload"),
        ))
        .expect("dispatch again");
    assert!(settle_at(&mut canwu, 0).is_empty());
    assert!(settle_at(&mut canwu, 0).is_empty());
    assert_eq!(
        state(&canwu),
        completed,
        "a resend while the outcome waits changes nothing"
    );
    assert!(canwu.ingress_log().iter().any(|record| matches!(
        &record.payload,
        canwu_api::IngressPayload::Plugin { plugin, packet_type, .. }
            if plugin == PRODUCTION && packet_type == "production_completion_operation_v1"
    )));

    // An archive commit makes room, and both waiting records become archive
    // candidates under the sequences they took when the step settled.
    queue_archive_commit(&mut canwu, &archive);
    assert!(settle_at(&mut canwu, 0).is_empty());
    let promoted = state(&canwu);
    assert!(promoted.terminal_archive_waiting.is_empty());
    for (sequence, key) in &completed.terminal_archive_waiting {
        assert_eq!(
            promoted.terminal_archive_candidates.get(sequence),
            Some(key)
        );
    }
    assert!(settle_at(&mut canwu, 0).is_empty());
    assert!(canwu.step_canonical().expect("nothing is due").is_none());
}

#[test]
fn a_plugin_scheduled_completion_step_bound_to_its_boundary_is_skipped_not_deferred() {
    let (resource, certificate) = consumed_participant(1);
    let archive = MemoryArchive::default();
    let mut canwu = production_run(resource, &certificate, 1, &archive);
    let full = state(&canwu);
    // The dispatch settles at the next boundary and the expiry at the one
    // after it, which the expiry must name.
    let settling = canwu
        .boundaries()
        .last()
        .map_or(0, |boundary| boundary.id.get())
        + 2;
    let expire = ResourceCompletionOperationV1::Expire(ExpireCompletionCapacityV1 {
        at: SimTime::EPOCH,
        current_boundary: settling,
        candidate_limit: 1,
    });

    // The expiry must settle at the instant it names, so it could not settle
    // later as the same step. Although an archive commit would make room, it
    // is skipped, not deferred.
    canwu
        .enqueue_plugin_ingress(dispatch(
            DISPATCH_COMPLETION,
            SimTime::EPOCH,
            serde_json::to_value(&expire).expect("completion payload"),
        ))
        .expect("dispatch");
    assert!(settle_at(&mut canwu, 0).is_empty());
    let skipped = settle_at(&mut canwu, 0);
    assert_eq!(
        skipped,
        [ResourceIngressSkipV1 {
            ingress: skipped[0].ingress,
            reason: ResourceIngressSkipReasonV1::ArchiveBacklog,
            operation_key: Some(expire.operation_key()),
            deferred_until: None,
        }]
    );
    assert_eq!(state(&canwu), full);
    assert!(canwu.step_canonical().expect("nothing is due").is_none());
}

#[test]
fn a_refused_completion_step_sets_nothing_in_motion() {
    // The run has no production plugin, so an acknowledgement scheduled to
    // it would fail the boundary.
    let (resource, _) = production_participant(false, 1);
    let mut canwu = runtime(resource, &MemoryArchive::default());
    let at = canwu.time();
    // An unknown participant, and a known one whose grant is only prepared:
    // both completions are recorded rejections, and neither boundary fails
    // or tells the coordinator that the participant completed.
    for acquisition in ["fixture:lease:unknown", "fixture:lease:output"] {
        let complete = ResourceCompletionOperationV1::CompleteExternalParticipant(
            CompleteExternalCompletionParticipantGrantV1 {
                acquisition: CompletionLeaseAcquisitionId::new(acquisition).expect("id"),
                operation_key: key("fixture:execution:output"),
            },
        );
        enqueue_resource_completion_operation(&mut canwu, at, &complete).expect("completion");
        settle(&mut canwu);
        let outcome = &state(&canwu).outcomes[&complete.operation_key()];
        assert_eq!(
            outcome.status,
            ResourceOperationStatus::Rejected,
            "{acquisition}"
        );
    }
    assert!(!canwu.ingress_log().iter().any(|record| matches!(
        &record.payload,
        canwu_api::IngressPayload::Plugin { plugin, .. } if plugin == PRODUCTION
    )));
    assert_eq!(
        state(&canwu).external_completion_participants.grants
            [&CompletionLeaseAcquisitionId::new("fixture:lease:output").expect("id")]
            .grant
            .state,
        CompletionGrantStateV1::Prepared
    );
}

#[test]
fn a_result_past_the_byte_reserve_is_skipped_and_leaves_the_root_exact() {
    // A root whose byte cap leaves operations no room for one more outcome:
    // the operation share of the cap ends just above the root.
    let mut resource = world(ResourceLimitsV1::canonical());
    reject(&mut resource, 0);
    let bytes = serde_json::to_vec(&resource).expect("root bytes").len();
    let mut limits = resource.limits;
    limits.max_state_bytes = bytes;
    while limits.operation_state_bytes() < bytes {
        limits.max_state_bytes += 1;
    }
    assert!(limits.max_state_bytes - limits.operation_state_bytes() >= bytes / 4);
    resource.limits = limits;
    resource.validate().expect("the root fits its cap");
    let before = resource.clone();

    // A refusal and an applied operation that would pass the share record
    // nothing and leave the root exactly as it was: revision, sequence,
    // outcomes, candidates, and continuation.
    let refusal = resource.apply_operation(&ResourceOperationRequestV1::CancelDemand(
        ResourceCancelDemandRequestV1 {
            operation_key: key("fixture:cancel:bytes"),
            demand: ResourceDemandId::new("fixture:missing:bytes").expect("demand"),
            expected_demand_revision: ResourceRevision::INITIAL,
        },
    ));
    assert!(matches!(refusal, Err(ResourceError::LimitExceeded(_))));
    assert_eq!(resource, before);
    let applied = resource.apply_operation(&ResourceOperationRequestV1::CreateAccount(
        ResourceCreateAccountRequestV1 {
            operation_key: key("fixture:create:bytes"),
            account: new_account("bytes", 0),
        },
    ));
    assert!(matches!(applied, Err(ResourceError::LimitExceeded(_))));
    assert_eq!(resource, before);

    // The plugin skips such a packet as `root_limit`.
    let archive = MemoryArchive::default();
    let mut canwu = runtime(resource, &archive);
    let at = canwu.time();
    let pass = ResourceAllocationRequestV1 {
        operation_key: key("fixture:allocate:bytes"),
        expected_state_revision: state(&canwu).state_revision,
        at,
        candidate_limit: 1,
    };
    let queued = enqueue_resource_allocation(&mut canwu, at, &holder(), &pass).expect("enqueue");
    let events = canwu.events().len();
    settle(&mut canwu);
    assert_eq!(
        skips(&canwu.events()[events..]),
        [ResourceIngressSkipV1 {
            ingress: queued.ingress_id,
            reason: ResourceIngressSkipReasonV1::RootLimit,
            operation_key: Some(pass.operation_key.clone()),
            deferred_until: None,
        }]
    );
    assert_eq!(state(&canwu), before);
}

/// Grants, on `state`, the held external participant `name` of the
/// production plugin at `boundary`, locking the opening account `target`.
/// It expires after [`PREACTIVATION_LEASE_TTL_BOUNDARIES`] more boundaries.
fn held_participant(
    state: &mut ResourceState,
    name: &str,
    target: usize,
    boundary: u64,
) -> CompletionLeaseAcquisitionId {
    let acquisition =
        CompletionLeaseAcquisitionId::new(format!("fixture:lease:{name}")).expect("id");
    let id = account(&format!("opening-{target}"));
    let granted = state
        .apply_operation(&ResourceOperationRequestV1::Completion(
            ResourceCompletionOperationV1::GrantExternalParticipant(
                RequestExternalCompletionParticipantGrantV1 {
                    coordinator_plugin: PRODUCTION.to_owned(),
                    coordinator_source: production_source(),
                    coordinator_acquisition_revision: ResourceRevision::INITIAL,
                    acquisition: acquisition.clone(),
                    operation_key: key(&format!("fixture:execution:{name}")),
                    holder: holder(),
                    operation_namespace: NAMESPACE.to_owned(),
                    eligibility_time: SimTime::EPOCH,
                    eligibility_envelope_digest: "e".repeat(64),
                    recipe: CompletionCapacityRecipeV1 {
                        receipts: MAX_COMPLETION_RECEIPTS_PER_LIFECYCLE,
                        mutations: 1,
                        reports_per_holder: 0,
                        holders: 0,
                        bytes: 1_024,
                    },
                    policy_class: CompletionPolicyClassV1::Guaranteed,
                    grant_id: CompletionCapacityGrantId::new(format!("fixture:grant:{name}"))
                        .expect("grant"),
                    target_versions: vec![CompletionLockedTargetV1::Account {
                        revision: state.accounts[&id].revision,
                        id,
                    }],
                    current_boundary: boundary,
                },
            ),
        ))
        .expect("grant the participant");
    assert_eq!(granted.status, ResourceOperationStatus::Applied);
    acquisition
}

/// Acquires and grants, on `state`, the custodian's local lease `name` on
/// the opening account `target` at boundary 0, so its grant expires at the
/// eighth boundary. The lease reserves its sixteen receipts.
fn held_local_lease(state: &mut ResourceState, name: &str, target: usize) {
    let request = lease_request(name, SimTime::EPOCH);
    let acquisition = request.id.clone();
    state
        .apply_operation(&ResourceOperationRequestV1::Completion(
            ResourceCompletionOperationV1::Acquire(request),
        ))
        .expect("acquire");
    let id = account(&format!("opening-{target}"));
    state
        .apply_operation(&ResourceOperationRequestV1::Completion(
            ResourceCompletionOperationV1::Grant(GrantCompletionCapacityV1 {
                grant_id: CompletionCapacityGrantId::new(format!("fixture:grant:{name}"))
                    .expect("grant"),
                acquisition: acquisition.clone(),
                expected_acquisition_revision: state.completion_leases.acquisitions[&acquisition]
                    .revision,
                owner_plugin: PLUGIN_NAME.to_owned(),
                target_versions: vec![CompletionLockedTargetV1::Account {
                    revision: state.accounts[&id].revision,
                    id,
                }],
                current_boundary: 0,
            }),
        ))
        .expect("grant");
}

fn last_boundary(canwu: &Canwu) -> u64 {
    canwu
        .boundaries()
        .last()
        .map_or(0, |boundary| boundary.id.get())
}

#[test]
fn a_local_expiry_without_room_leaves_a_later_external_expiry_on_its_own_boundary() {
    // A local lease's grant due at the eighth boundary and an external
    // participant due at the twelfth, in a root whose hot records fill its
    // candidate budget.
    let mut resource = world(ResourceLimitsV1::canonical());
    held_local_lease(&mut resource, "local", 0);
    let participant = held_participant(&mut resource, "later", 1, 4);
    let due = resource.external_completion_participants.grants[&participant]
        .grant
        .expires_after_boundary;
    resource.limits.max_archive_candidates = resource.terminal_archive_candidates.len();
    resource.validate().expect("a full root is a valid root");
    let archive = MemoryArchive::default();
    let mut canwu = runtime(resource, &archive);
    while canwu.boundaries().len() < 8 {
        settle(&mut canwu);
    }

    // The local expiry does not fit and is skipped, once.
    let at = canwu.time();
    let tick = enqueue_resource_completion_expiry_tick(&mut canwu, at).expect("tick");
    let events = canwu.events().len();
    settle(&mut canwu);
    let skipped = skips(&canwu.events()[events..]);
    assert_eq!(skipped.len(), 1);
    assert_eq!(skipped[0].ingress, tick.ingress_id);
    assert!(skipped[0].reason.is_capacity());
    assert!(last_boundary(&canwu) < due);

    // The tick keeps scheduling itself, at the same instant, for the
    // external participant only: it stays live until its own boundary and
    // expires on it, although no slot is free, and the local expiry is not
    // tried (or skipped) again meanwhile.
    loop {
        let root = state(&canwu);
        let live = root
            .external_completion_participants
            .grants
            .contains_key(&participant);
        if last_boundary(&canwu) < due {
            assert!(live, "the participant expired before its boundary");
            assert!(
                canwu
                    .step_canonical()
                    .expect("the external-only tick settles")
                    .is_some(),
                "the tick chain stopped before the participant's boundary"
            );
        } else {
            assert!(!live, "the participant outlived its boundary");
            break;
        }
    }
    assert_eq!(last_boundary(&canwu), due);
    assert_eq!(skips(&canwu.events()[events..]).len(), 1);
    let expired = state(&canwu);
    assert_eq!(
        expired
            .external_completion_participants
            .ended_without_completion(&participant)
            .expect("the expired participant waits in the root")
            .grant
            .state,
        CompletionGrantStateV1::Expired
    );
    assert!(expired.terminal_archive_waiting.values().any(|key| key
        == &ResourceTerminalRecordKeyV1::ExternalCompletionParticipant(participant.clone())));
    assert!(!expired.completion_leases.expiry_due.is_empty());
    // Nothing external is due any more, so the chain ends.
    assert!(canwu.step_canonical().expect("nothing is due").is_none());

    // The archive commit that makes room schedules a tick of every kind, and
    // the local expiry settles.
    queue_archive_commit(&mut canwu, &archive);
    settle(&mut canwu);
    let events = canwu.events().len();
    assert!(canwu.step_canonical().expect("the tick settles").is_some());
    assert!(skips(&canwu.events()[events..]).is_empty());
    let resumed = state(&canwu);
    assert!(resumed.completion_leases.expiry_due.is_empty());
    resumed.validate().expect("root after both expiries");
}

#[test]
fn an_external_expiry_past_the_byte_cap_is_skipped_and_resumes_after_an_archive_commit() {
    // Six held participants due at the eighth boundary and twelve hot
    // rejections, in a root whose byte cap leaves operations no room for
    // one more record.
    let mut resource = world(ResourceLimitsV1::canonical());
    let participants: Vec<_> = (0..6)
        .map(|index| held_participant(&mut resource, &format!("bytes-{index}"), index % 4, 0))
        .collect();
    for index in 0..12 {
        reject(&mut resource, index);
    }
    let bytes = serde_json::to_vec(&resource).expect("root bytes").len();
    let mut limits = resource.limits;
    limits.max_state_bytes = bytes;
    while limits.operation_state_bytes() < bytes {
        limits.max_state_bytes += 1;
    }
    resource.limits = limits;
    resource.validate().expect("the root fits its cap");
    let archive = MemoryArchive::default();
    let mut canwu = runtime(resource, &archive);
    while canwu.boundaries().len() < 8 {
        settle(&mut canwu);
    }

    // An ending needs no candidate room, but the byte cap still holds: the
    // expiry of all six is skipped as `root_limit`, and the tick schedules
    // no successor, which would meet the same root.
    let at = canwu.time();
    let tick = enqueue_resource_completion_expiry_tick(&mut canwu, at).expect("tick");
    let full = state(&canwu);
    let events = canwu.events().len();
    settle(&mut canwu);
    let skipped = skips(&canwu.events()[events..]);
    assert_eq!(skipped.len(), 1);
    assert_eq!(skipped[0].ingress, tick.ingress_id);
    assert_eq!(skipped[0].reason, ResourceIngressSkipReasonV1::RootLimit);
    assert_eq!(state(&canwu), full);
    assert!(canwu.step_canonical().expect("nothing is due").is_none());

    // An archive commit of the hot records frees their bytes and schedules
    // a tick while the expiry is due: every participant then expires.
    queue_archive_commit(&mut canwu, &archive);
    settle(&mut canwu);
    let events = canwu.events().len();
    assert!(canwu.step_canonical().expect("the tick settles").is_some());
    assert!(skips(&canwu.events()[events..]).is_empty());
    let expired = state(&canwu);
    assert!(expired.external_completion_participants.grants.is_empty());
    assert!(
        expired
            .external_completion_participants
            .expiry_due
            .is_empty()
    );
    for participant in &participants {
        assert_eq!(
            expired
                .external_completion_participants
                .participant(participant)
                .expect("an expired participant is in the root until archived")
                .grant
                .state,
            CompletionGrantStateV1::Expired
        );
    }
    expired.validate().expect("root after the expiry");
}

#[test]
fn cleaning_up_an_aborting_lease_at_the_end_of_an_expiry_tick_promotes_waiting_records() {
    // An aborting local lease still reserves its sixteen receipts. Beside it
    // the room has two free slots, too few for that reservation, so the
    // records of a participant released now wait.
    let mut resource = world(ResourceLimitsV1::canonical());
    held_local_lease(&mut resource, "aborting", 0);
    let participant = held_participant(&mut resource, "released", 1, 1);
    let acquisition = CompletionLeaseAcquisitionId::new("fixture:lease:aborting").expect("id");
    // A lease is left aborting only by a prepare refused for a stale target
    // (an `Abort` releases its grants at once): the locked account moved on
    // after the grant, so the prepare is rejected and the lease waits for
    // the expiry tick's cleanup.
    let grant_id = CompletionCapacityGrantId::new("fixture:grant:aborting").expect("grant");
    resource
        .accounts
        .get_mut(&account("opening-0"))
        .expect("account")
        .revision = ResourceRevision::new(2).expect("revision");
    let rejected = resource
        .apply_operation(&ResourceOperationRequestV1::Completion(
            ResourceCompletionOperationV1::Prepare(PrepareCompletionCapacityV1 {
                acquisition: acquisition.clone(),
                expected_acquisition_revision: resource.completion_leases.acquisitions
                    [&acquisition]
                    .revision,
                grant: grant_id.clone(),
                expected_grant_revision: resource.completion_leases.grants[&grant_id].revision,
                current_boundary: 1,
                eligibility_envelope_digest: resource.completion_leases.acquisitions[&acquisition]
                    .eligibility_envelope
                    .digest
                    .clone(),
            }),
        ))
        .expect("a stale prepare is a recorded rejection");
    assert_eq!(rejected.status, ResourceOperationStatus::Applied);
    assert_eq!(
        resource.completion_leases.grants[&grant_id].state,
        CompletionGrantStateV1::Rejected
    );
    assert_eq!(
        resource.completion_leases.acquisitions[&acquisition].state,
        CompletionLeaseAcquisitionStateV1::Aborting
    );
    resource.limits.max_archive_candidates = resource.hot_terminal_records() + 2;
    let held = resource.external_completion_participants.grants[&participant].clone();
    let release = resource
        .apply_operation(&ResourceOperationRequestV1::Completion(
            ResourceCompletionOperationV1::ReleaseExternalParticipant(
                ReleaseExternalCompletionParticipantGrantV1 {
                    coordinator_source: held.coordinator_source,
                    acquisition: participant.clone(),
                    expected_grant_revision: held.grant.revision,
                    reason: "the coordinated work was given up".to_owned(),
                },
            ),
        ))
        .expect("a release never waits for room");
    assert_eq!(release.status, ResourceOperationStatus::Applied);
    let waiting = resource.terminal_archive_waiting.clone();
    assert_eq!(
        waiting.values().cloned().collect::<Vec<_>>(),
        [
            ResourceTerminalRecordKeyV1::ExternalCompletionParticipant(participant.clone()),
            ResourceTerminalRecordKeyV1::Outcome(release.operation_key.clone()),
        ]
    );
    resource.validate().expect("root with waiting records");

    // The tick cleans the aborting lease up, which frees its reservation,
    // and ends by promoting both records into the free slots.
    let archive = MemoryArchive::default();
    let mut canwu = runtime(resource, &archive);
    let at = canwu.time();
    enqueue_resource_completion_expiry_tick(&mut canwu, at).expect("tick");
    let events = canwu.events().len();
    settle(&mut canwu);
    assert!(skips(&canwu.events()[events..]).is_empty());
    let cleaned = state(&canwu);
    assert!(
        !cleaned
            .completion_leases
            .acquisitions
            .contains_key(&acquisition)
    );
    assert!(cleaned.terminal_archive_waiting.is_empty());
    for (sequence, key) in &waiting {
        assert_eq!(cleaned.terminal_archive_candidates.get(sequence), Some(key));
    }
    cleaned.validate().expect("root after the cleanup");
}
