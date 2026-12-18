//! The 0.31.0 cross-package long run (review r1, fix pass 2 after r2):
//! G-122 demand expiry at the instant, G-125 batch leases, G-139 re-attach by
//! changed buckets, and G-138 step A's production archive horizon, in one
//! run of 144 minutes with one store, as a host keeps it.
//!
//! Each 12-minute period the west custodian takes a batch lease that accepts
//! the previous period's cart and credits the chest; the lease ends by itself
//! when its second member settles. The treasury custodian then takes one that
//! credits the treasury and starts this period's cart, and releases it; it
//! stays active until the cart arrives next period. Two demands fall due at
//! t0+5, one held by the cart on the road. Three production commits, a
//! production horizon commit from period 2, and a resource commit of every
//! candidate follow. From period 2 each period ends with the G-138 save,
//! sweep and restore, and the restored save drives the next period beside
//! the live run. In period 3 a member starts a cart on a demand that expired
//! at that instant, and is refused alone. A fork lives through period 7. The
//! whole run is driven twice and replayed exactly from an unswept copy.
//!
//! Room is deliberate: every period fits except period [`DEFERRED`], whose
//! previous resource commit leaves just enough records hot that its two
//! leases still fit but the closure of its demand `2p+1` does not at t0+5.
//! That demand waits with deferrals until the period's resource commit, and
//! no other boundary of the run defers.
//!
//! What it guards: G-122 (expiry at the instant, held closures, a capacity
//! deferral that counts what is due, expiry once a commit makes room),
//! G-125 (a batch lease ending with its last member, a released lease ending
//! with its cart, a member refused alone, locks given up), G-139 (a kept root
//! re-attaches to the whole root, decoding only the changed buckets, at every
//! boundary), and G-138 (save, sweep, restore check, `ArchiveBehindHorizon`,
//! exact replay, determinism). It does not guard integration fix X1: with
//! `ROOM`'s slack it passes on the code before X1 as well, so X1 is guarded
//! only by its unit test in `canwu-resource`
//! (`gap_g125_resource_batch_lease.rs`).
//!
//! Deviations from the review's plan, each for a reason the engine gives:
//! the cart advance at t0+1 is dropped (an advance is provider ingress, and
//! the plan drops it first); the west lease runs before the treasury lease
//! at t0, so that demand 7 expires in the first boundary at its instant and
//! the treasury lease is built from what the root then holds. No test here
//! has been run by its author (the package rules forbid it).

#![allow(clippy::too_many_lines, clippy::similar_names)]

mod support;

use canwu_api::{
    ArchiveSweepFloorV1, BoundaryRequest, Canwu, CanwuError, CanwuRun, CommandEnvelope,
    CommandRequest, CommandRequestId, CompactedCanwu, ContinuationCheckpoint, DomainRecord,
    DomainRecordClass, DomainRecordKind, DomainRecordLifecycle, DomainRecordRef,
    DomainRecordSchema, DomainRecordType, DomainRecordVersionRef, DomainRecordVersionSource,
    DomainValueKindClass, ErrorCode, Issuer, KnowledgeHolderRef, PayloadSchema, PersonId,
    PluginRegistrar, SimDuration, SimTime, SimulationPlugin, StatePageRetentionLedger,
    archive_sweep_keep_set,
};
use canwu_production::{
    PRODUCTION_ARCHIVE_BLOB_NAMESPACE, PRODUCTION_ARCHIVE_INDEX_DIRECTORY_NAMESPACE,
    PRODUCTION_ARCHIVE_LOOKUP_PAGE_NAMESPACE, PRODUCTION_ARCHIVE_MEMBERSHIP_PAGE_NAMESPACE,
    PRODUCTION_ARCHIVE_TEMPORAL_PAGE_NAMESPACE, ProductionPlugin, ProductionState,
    check_production_archive_restore, enqueue_production_archive,
    finalize_production_archive_retention, production_archive_sweep_floor, production_root_state,
    validate_production_archive,
};
use canwu_resource::*;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;
use support::{TestArchive, scenario, settled_state};

const AGE: i64 = 8;
const PERIOD: i64 = 12;
const PERIODS: i64 = 12;
/// Executions plus the head receipt each ordinary production commit takes.
const PER_COMMIT: usize = 9;
/// The resource root's `max_archive_candidates`.
///
/// Records by step (G-125 counts; review r2, Y2), with `B` what the previous
/// resource commit left hot and `a` a lease activation's records (its
/// outcome and its receipt):
///
/// | Step | Writes | Reserved after (X1) |
/// | --- | --- | --- |
/// | west lease taken | a | the pool's open cart 4 + release 2, its own 2 + 2 + 7 |
/// | accept (k = 1), with the cart's start receipt | 8 | its own 2 + 2; the pool lease ends |
/// | credit to the chest; the lease ends | 2 | 0 |
/// | pool lease taken | a | 2 + 2 + 5 = 9 (14 in period 3) |
/// | credit, start | 2 + 1 | open cart 4 + release 2 |
/// | release | 2 | open cart 4 + release 2 |
/// | t0+5: demand `2p+1`'s closure | 3 | |
///
/// So an ordinary t0+5 needs about `B + D + 9`, with `D` (about 19) what t0
/// writes, and period 3's pool lease about `B + D + 12` (demand 7's closure
/// and the fifth member). 40 leaves about 8 records of slack over the
/// estimate; the deferred period is set from what the run measures, not
/// from this estimate.
const ROOM: usize = 40;
/// The period whose t0+5 expiry of demand `2p+1` is deferred for room.
const DEFERRED: i64 = 5;
/// The period whose t0 writes are measured to size [`DEFERRED`]'s room.
const MEASURED: i64 = 2;
const POOL: u64 = 1;
const WEST: u64 = 2;
const NAMESPACE: &str = "fixture.resource";
const EVIDENCE_NAMESPACE: &str = "fixture.provider";
const PROVIDER: &str = "fixture-provider";
const PRODUCTION: [&str; 5] = [
    PRODUCTION_ARCHIVE_BLOB_NAMESPACE,
    PRODUCTION_ARCHIVE_MEMBERSHIP_PAGE_NAMESPACE,
    PRODUCTION_ARCHIVE_TEMPORAL_PAGE_NAMESPACE,
    PRODUCTION_ARCHIVE_LOOKUP_PAGE_NAMESPACE,
    PRODUCTION_ARCHIVE_INDEX_DIRECTORY_NAMESPACE,
];
const RESOURCE: [&str; 5] = [
    RESOURCE_ARCHIVE_BLOB_NAMESPACE,
    RESOURCE_ARCHIVE_MEMBERSHIP_PAGE_NAMESPACE,
    RESOURCE_ARCHIVE_TEMPORAL_PAGE_NAMESPACE,
    RESOURCE_ARCHIVE_LOOKUP_PAGE_NAMESPACE,
    RESOURCE_ARCHIVE_INDEX_DIRECTORY_NAMESPACE,
];

fn minute(value: i64) -> SimTime {
    SimTime::EPOCH + SimDuration::minutes(value)
}
fn holder(value: u64) -> KnowledgeHolderRef {
    KnowledgeHolderRef::Person(PersonId::new(value))
}
fn key(value: &str) -> ResourceOperationKey {
    ResourceOperationKey::new(value).expect("operation key")
}
fn account(name: &str) -> ResourceAccountId {
    ResourceAccountId::new(format!("fixture:account:{name}")).expect("account")
}
fn demand_id(index: i64) -> ResourceDemandId {
    ResourceDemandId::new(format!("fixture:demand:d{index:02}")).expect("demand")
}
fn transfer(index: i64) -> ResourceTransferId {
    ResourceTransferId::new(format!("fixture:transfer:d{index:02}")).expect("transfer")
}
fn acquisition(suffix: &str) -> CompletionLeaseAcquisitionId {
    CompletionLeaseAcquisitionId::new(format!("fixture:lease:{suffix}")).expect("acquisition")
}
fn grant(suffix: &str) -> CompletionCapacityGrantId {
    CompletionCapacityGrantId::new(format!("fixture:grant:{suffix}")).expect("grant")
}
fn evidence(id: &str) -> DomainRecordVersionRef {
    DomainRecordVersionRef {
        record: DomainRecordRef::new(EVIDENCE_NAMESPACE, "evidence", id),
        version: 1,
        established_by: DomainRecordVersionSource::InitialScenario,
    }
}
fn evidence_record(version: &DomainRecordVersionRef) -> DomainRecord {
    DomainRecord {
        reference: version.record.clone(),
        owner: PROVIDER.to_owned(),
        class: DomainRecordClass::Record,
        version: version.version,
        lifecycle: DomainRecordLifecycle::Active,
        payload: serde_json::json!({ "remittance": version.record.id }),
        references: Vec::new(),
    }
}

/// The provider's remittance and handover records, which prove an inflow
/// or an arrival.
struct EvidenceRecord;
impl DomainRecordType for EvidenceRecord {
    type Payload = serde_json::Value;
    type Class = DomainValueKindClass;
    const NAMESPACE: &'static str = EVIDENCE_NAMESPACE;
    const NAME: &'static str = "evidence";
}
struct ProviderPlugin;
impl SimulationPlugin for ProviderPlugin {
    fn name(&self) -> &'static str {
        PROVIDER
    }
    fn version(&self) -> &'static str {
        "1"
    }
    fn semantic_hash(&self) -> &'static str {
        "0000000000000000000000000000000000000000000000000000000000000031"
    }
    fn register(&self, registrar: &mut PluginRegistrar<'_>) -> Result<(), CanwuError> {
        let mut schema = DomainRecordSchema::for_record::<EvidenceRecord>();
        schema.payload_schema = PayloadSchema::Any;
        registrar.register_record_schema(schema)
    }
}

fn partition(authority: KnowledgeHolderRef) -> CompletionCapacityPartitionV1 {
    CompletionCapacityPartitionV1 {
        authority,
        operation_namespace: NAMESPACE.to_owned(),
        guaranteed_units: 400_000,
        reserved_pending_slots: 8,
        maximum_burst_units: 100_000,
        request_token_capacity: 16,
        request_token_refill_minutes: 1,
        reacquire_cooldown_minutes: 1,
        root_acquisition_cap_per_sim_time: 4,
        guaranteed_max_wait_boundaries: 4,
    }
}

/// The treasury (the pool's), west and the chest (the west custodian's), and
/// 24 demands of 1 on the treasury, all allocated at minute 0. Demand `2p`
/// is period p's cart; it and demand `2p+1` expire at t0+5, except demand 7,
/// which expires at period 3's t0.
fn resource_root() -> ResourceState {
    let mut limits = ResourceLimitsV1::canonical();
    limits.max_archive_candidates = ROOM;
    let mut state = ResourceState::empty(limits).expect("state");
    let budget = RunBudgetRevisionV1 {
        revision: ResourceRevision::INITIAL,
        total_completion_units: 2_000_000,
        shared_pending_slots: 4,
        partitions: vec![partition(holder(POOL)), partition(holder(WEST))],
        semantic_digest: String::new(),
    };
    state
        .install_run_budget(budget.seal().expect("budget"))
        .expect("install budget");
    let unit = ResourceUnitRevisionId::new("fixture:unit:tael:v1").expect("unit");
    state
        .install_unit(ResourceUnitRevision {
            id: unit.clone(),
            revision: ResourceRevision::INITIAL,
            symbol: "t".to_owned(),
            scale_numerator: 1,
            scale_denominator: 1,
            semantic_digest: "0".repeat(64),
        })
        .expect("unit");
    let resource = ResourceDefinitionRevisionId::new("fixture:resource:silver:v1").expect("id");
    state
        .install_definition(ResourceDefinitionRevision {
            id: resource.clone(),
            resource: ResourceDefinitionId::new("fixture:resource:silver").expect("definition"),
            revision: ResourceRevision::INITIAL,
            canonical_unit: unit.clone(),
            quality: ResourceQualityId::new("fixture:quality:standard").expect("quality"),
            scope: ResourceScopeId::new("fixture:scope:realm").expect("scope"),
            effective_from: SimTime::EPOCH,
            effective_until: None,
            process_suitability: BTreeSet::new(),
            semantic_digest: "1".repeat(64),
        })
        .expect("definition");
    for (name, custodian, balance) in [
        ("treasury", POOL, 100),
        ("west", WEST, 0),
        ("chest", WEST, 0),
    ] {
        state
            .install_opening_account(ResourceAccount {
                id: account(name),
                revision: ResourceRevision::INITIAL,
                custodian: holder(custodian),
                resource_revision: resource.clone(),
                unit_revision: unit.clone(),
                balance,
                capacity: None,
                protected_floor_policy: None,
                closed: false,
                place_scope: Some(ResourceScopeId::new("fixture:place:capital").expect("place")),
            })
            .expect("account");
    }
    for index in 0..24 {
        let expires_at = if index == 7 {
            minute(36)
        } else {
            minute(PERIOD * (index / 2) + 5)
        };
        state
            .install_demand(ResourceDemand {
                id: demand_id(index),
                revision: ResourceRevision::INITIAL,
                requester: holder(POOL),
                source_policy: ResourceDemandSourcePolicyV1::ExactAccounts(vec![account(
                    "treasury",
                )]),
                resource_revision: resource.clone(),
                unit_revision: unit.clone(),
                requested: 1,
                fulfilled: 0,
                minimum_useful: 1,
                partial_fulfillment: PartialFulfillmentPolicy::RejectPartial,
                alternative_group: None,
                due_at: SimTime::EPOCH,
                expires_at,
                priority: 1,
                tie_break: ResourceTieBreakKey::new(format!("fixture:tie:d{index:02}"))
                    .expect("tie"),
                admitted_sequence: 0,
                protected_floor_policy: None,
                protection_override_class: None,
                status: DemandStatus::Open,
                rejection_reason: None,
            })
            .expect("demand");
    }
    let expected_state_revision = state.state_revision;
    let request = ResourceOperationRequestV1::Allocate(ResourceAllocationRequestV1 {
        operation_key: key("fixture:allocate:all"),
        expected_state_revision,
        at: SimTime::EPOCH,
        candidate_limit: 32,
    });
    let outcome = state.apply_operation(&request).expect("allocation");
    assert_eq!(outcome.status, ResourceOperationStatus::Applied);
    for index in 0..24 {
        assert_eq!(
            state.reservation_by_demand[&demand_id(index)].len(),
            1,
            "k = 1"
        );
    }
    state
}

fn account_target(state: &ResourceState, name: &str) -> CompletionLockedTargetV1 {
    CompletionLockedTargetV1::Account {
        id: account(name),
        revision: state.accounts[&account(name)].revision,
    }
}
fn leg(state: &ResourceState, index: i64) -> ResourceAllocationLeg {
    let demand = demand_id(index);
    state
        .allocation_legs
        .values()
        .find(|leg| leg.demand == demand)
        .cloned()
        .expect("allocation")
}
fn credit_member(name: &str, to: &CompletionLockedTargetV1) -> CompletionBatchMemberV1 {
    let binding = CompletionOperationBindingV1::new(ResourceOperationKind::Credit, 1);
    let targets = vec![
        to.clone(),
        CompletionLockedTargetV1::ExternalRecord {
            version: evidence(name),
        },
    ];
    CompletionBatchMemberV1::new(key(&format!("fixture:inflow:{name}")), binding, targets)
}
/// The start of cart `index`: the treasury, its leg and its demand as the
/// root holds them now (an expired demand's too, which the start refuses).
fn start_member(state: &ResourceState, index: i64) -> CompletionBatchMemberV1 {
    let leg = leg(state, index);
    let targets = vec![
        account_target(state, "treasury"),
        CompletionLockedTargetV1::AllocationLeg {
            id: leg.id.clone(),
            revision: leg.revision,
        },
        CompletionLockedTargetV1::Demand {
            id: leg.demand.clone(),
            revision: state.demands[&leg.demand].revision,
        },
    ];
    let binding = CompletionOperationBindingV1::new(ResourceOperationKind::BeginTransfer, 1);
    CompletionBatchMemberV1::new(key(&format!("fixture:start:d{index:02}")), binding, targets)
}
fn accept_member(state: &ResourceState, index: i64) -> CompletionBatchMemberV1 {
    let reservations = state
        .demand_closure_reservations(&transfer(index))
        .expect("the cart's demand");
    let binding = CompletionOperationBindingV1::new(ResourceOperationKind::CompleteTransfer, 1)
        .with_disposition(ResourceTransferDispositionKindV1::AcceptLocal);
    let targets = vec![
        CompletionLockedTargetV1::Transfer {
            id: transfer(index),
            revision: state.transfers[&transfer(index)].revision,
        },
        account_target(state, "west"),
        CompletionLockedTargetV1::ExternalRecord {
            version: evidence(&format!("handover-d{index:02}")),
        },
    ];
    CompletionBatchMemberV1::new(
        key(&format!("fixture:accept:d{index:02}")),
        binding,
        targets,
    )
    .with_closure_reservations(u16::try_from(reservations).expect("few"))
}
fn credit(
    state: &ResourceState,
    name: &str,
    to: &str,
    revision: ResourceRevision,
    at: SimTime,
    certificate: CompletionLeaseActivationCertificateV1,
) -> ResourceOperationRequestV1 {
    let target = &state.accounts[&account(to)];
    ResourceOperationRequestV1::Credit(ResourceCreditRequestV1 {
        operation_key: key(&format!("fixture:inflow:{name}")),
        account: account(to),
        expected_account_revision: revision,
        resource_revision: target.resource_revision.clone(),
        unit_revision: target.unit_revision.clone(),
        quantity: 1,
        source: ResourceCreditSourceV1::ExternalInflow(evidence(name)),
        at,
        completion_certificate: certificate,
    })
}
fn start(
    state: &ResourceState,
    index: i64,
    revision: ResourceRevision,
    at: SimTime,
    certificate: CompletionLeaseActivationCertificateV1,
) -> ResourceOperationRequestV1 {
    ResourceOperationRequestV1::BeginTransfer(ResourceTransferStartRequestV1 {
        operation_key: key(&format!("fixture:start:d{index:02}")),
        transfer_id: transfer(index),
        allocation: (&leg(state, index)).into(),
        expected_account_revision: revision,
        destination: Some(account("west")),
        at,
        completion_certificate: certificate,
    })
}
fn accept(
    state: &ResourceState,
    index: i64,
    west: ResourceRevision,
    at: SimTime,
    certificate: CompletionLeaseActivationCertificateV1,
) -> ResourceOperationRequestV1 {
    ResourceOperationRequestV1::CompleteTransfer(ResourceTransferDispositionRequestV1 {
        operation_key: key(&format!("fixture:accept:d{index:02}")),
        transfer: transfer(index),
        expected_transfer_revision: state.transfers[&transfer(index)].revision,
        at,
        disposition: ResourceTransferDispositionV1::AcceptLocal {
            destination: account("west"),
            expected_destination_revision: west,
            handover_evidence: evidence(&format!("handover-d{index:02}")),
        },
        exact_transport_evidence: None,
        completion_certificate: certificate,
    })
}
fn release(state: &ResourceState, suffix: &str) -> ResourceCompletionOperationV1 {
    ResourceCompletionOperationV1::Release(ReleaseCompletionCapacityV1 {
        acquisition: acquisition(suffix),
        expected_acquisition_revision: state.completion_leases.acquisitions[&acquisition(suffix)]
            .revision,
        grant: grant(suffix),
        expected_grant_revision: state.completion_leases.grants[&grant(suffix)].revision,
        reason: "the period's work is sent".to_owned(),
    })
}

/// A run the host drives: the live full run, its continuation twin, a fork.
trait Run: CanwuRun {
    fn settle_at(&mut self, at: SimTime);
    fn command(&mut self, at: SimTime, request: CommandRequest);
}
impl Run for Canwu {
    fn settle_at(&mut self, at: SimTime) {
        self.settle_boundary(BoundaryRequest::at(at))
            .expect("the boundary settles");
    }
    fn command(&mut self, at: SimTime, request: CommandRequest) {
        self.enqueue_command(at, 0, request)
            .expect("tracked command");
    }
}
impl Run for CompactedCanwu {
    fn settle_at(&mut self, at: SimTime) {
        self.settle_boundary(BoundaryRequest::at(at))
            .expect("the twin's boundary settles");
    }
    fn command(&mut self, at: SimTime, request: CommandRequest) {
        self.enqueue_command(at, 0, request)
            .expect("the twin's tracked command");
    }
}

fn buckets(run: &Canwu) -> BTreeMap<String, DomainRecord> {
    run.domain_records()
        .filter(|record| record.reference.kind.matches_type::<ResourceBucketRecord>())
        .map(|record| (record.reference.to_string(), record.clone()))
        .collect()
}
fn whole_reader(run: &Canwu) -> ResourceRootReader<'_, '_> {
    let mut reader = ResourceRootReader::load_run(run)
        .expect("load")
        .expect("a resource root");
    reader.attach_all().expect("the whole root attaches");
    reader
}
fn objects(store: &TestArchive, namespaces: &[&str]) -> BTreeMap<(String, String), Vec<u8>> {
    let objects = store.objects.read().unwrap();
    objects
        .iter()
        .filter(|((namespace, _), _)| namespaces.contains(&namespace.as_str()))
        .map(|(key, bytes)| (key.clone(), bytes.clone()))
        .collect()
}
/// Deletes every production or resource object `keep` does not hold.
fn delete_unkept(store: &TestArchive, keep: &BTreeMap<String, BTreeSet<String>>) -> usize {
    let mut objects = store.objects.write().unwrap();
    let before = objects.len();
    objects.retain(|(namespace, id), _| {
        !(PRODUCTION.contains(&namespace.as_str()) || RESOURCE.contains(&namespace.as_str()))
            || keep.get(namespace).is_some_and(|ids| ids.contains(id))
    });
    before - objects.len()
}
fn production(run: &dyn CanwuRun) -> ProductionState {
    production_root_state(run, None)
        .expect("production state")
        .expect("a production root")
}
fn restore(
    save: &(ContinuationCheckpoint, String),
    plugins: &[&dyn SimulationPlugin],
    store: &TestArchive,
) -> CompactedCanwu {
    let mut run =
        CompactedCanwu::from_continuation_checkpoint_verified(save.0.clone(), &save.1, plugins)
            .expect("the save restores");
    run.set_plugin_archive_object_provider(Arc::new(store.clone()));
    run
}

struct Host {
    run: Canwu,
    twin: CompactedCanwu,
    fork: Option<Canwu>,
    store: TestArchive,
    mirror: TestArchive,
    kept: Option<KeptResourceRoot>,
    buckets: BTreeMap<String, DomainRecord>,
    live_version: u64,
    hashes: Vec<String>,
    deferred: Vec<ResourceDemandExpiryDeferredV1>,
    requests: u64,
    refused: usize,
    /// What period [`MEASURED`]'s t0 wrote: its hot records after the pool's
    /// release less those at its start.
    writes: Option<usize>,
}

impl Host {
    fn each(&mut self) -> Vec<&mut dyn Run> {
        let mut runs: Vec<&mut dyn Run> = vec![&mut self.run, &mut self.twin];
        if let Some(fork) = &mut self.fork {
            runs.push(fork);
        }
        runs
    }

    fn resource(&self) -> ResourceState {
        resource_state(&self.run)
            .expect("resource query")
            .expect("resource root")
            .1
    }

    /// Settles one boundary at `at` on every run, and more at `at` while
    /// ingress is due there, checking each on the live run.
    fn settle(&mut self, at: SimTime) {
        loop {
            let from = self.run.events().len();
            for run in self.each() {
                run.settle_at(at);
            }
            self.check(at, from);
            if !self
                .run
                .pending_ingress()
                .any(|ingress| ingress.due_at <= at)
            {
                return;
            }
        }
    }

    fn check(&mut self, at: SimTime, from: usize) {
        let emitted = &self.run.events()[from..];
        assert!(
            emitted
                .iter()
                .all(|event| ResourceIngressSkipV1::from_event(event).is_none()),
            "no resource ingress is skipped at {at:?}"
        );
        let deferred: Vec<_> = emitted
            .iter()
            .filter_map(ResourceDemandExpiryDeferredV1::from_event)
            .collect();
        // G-139: the kept root re-attaches the changed buckets only.
        let after = buckets(&self.run);
        let k = after
            .iter()
            .filter(|(reference, record)| self.buckets.get(*reference) != Some(*record))
            .count();
        let reader = ResourceRootReader::reattach(&self.run, self.kept.take().expect("kept"))
            .expect("re-attach")
            .expect("a resource root");
        let fresh = whole_reader(&self.run);
        assert_eq!(reader.state(), fresh.state(), "at {at:?}");
        assert_eq!(reader.live_record(), fresh.live_record(), "at {at:?}");
        assert_eq!(
            reader.buckets_decoded(),
            k,
            "at {at:?}: only the changed buckets decode"
        );
        if reader.live_record().version == self.live_version {
            assert_eq!(
                reader.buckets_checked(),
                0,
                "at {at:?}: an unchanged root checks nothing"
            );
        }
        // G-122: a deferral counts the demands still due.
        for deferral in &deferred {
            let due = reader
                .state()
                .demands
                .values()
                .filter(|demand| {
                    matches!(
                        demand.status,
                        DemandStatus::Open | DemandStatus::PartiallyFulfilled
                    ) && demand.expires_at <= at
                })
                .count();
            assert_eq!(deferral.due, u64::try_from(due).unwrap(), "at {at:?}");
        }
        self.live_version = reader.live_record().version;
        self.kept = Some(reader.keep());
        self.buckets = after;
        self.deferred.extend(deferred);
        self.hashes.push(self.run.checkpoint_hash().to_owned());
    }

    fn completion(&mut self, at: SimTime, operation: &ResourceCompletionOperationV1) {
        for run in self.each() {
            enqueue_resource_completion_operation(run, at, operation).expect("completion ingress");
        }
        self.settle(at);
    }

    /// One tracked member command of `subject`, admitted and settled at
    /// `at`; its outcome's status.
    fn command(
        &mut self,
        at: SimTime,
        subject: u64,
        request: ResourceOperationRequestV1,
    ) -> ResourceOperationStatus {
        self.requests += 1;
        let operation_key = request.operation_key();
        let payload = resource_command(&ResourceCommandV1 {
            subject: holder(subject),
            request,
        })
        .expect("command");
        let envelope =
            CommandEnvelope::new(Issuer::Actor(PersonId::new(subject)), payload).at_time(at);
        let request = CommandRequest::new(
            CommandRequestId::new(self.requests),
            self.run.revision(),
            envelope,
        );
        for run in self.each() {
            run.command(at, request.clone());
        }
        self.settle(at);
        let status = self.resource().outcomes[&operation_key].status;
        if status == ResourceOperationStatus::Rejected {
            self.refused += 1;
        }
        status
    }

    /// Takes the batch lease `suffix` of `members` at `at`; its certificate.
    fn lease(
        &mut self,
        lease_holder: u64,
        suffix: &str,
        members: Vec<CompletionBatchMemberV1>,
        at: SimTime,
    ) -> CompletionLeaseActivationCertificateV1 {
        let targets: Vec<_> = members
            .iter()
            .flat_map(|member| member.targets.iter().cloned())
            .collect::<BTreeSet<_>>()
            .into_iter()
            .collect();
        let evidence = targets.iter().filter_map(|target| match target {
            CompletionLockedTargetV1::ExternalRecord { version } => Some(version.clone()),
            _ => None,
        });
        let receipts = batch_lease_can_fit(&members).unwrap_or(MAX_BATCH_COMPLETION_RECEIPTS);
        let envelope = EligibilityEnvelopeV1::new(
            evidence.collect(),
            BTreeMap::new(),
            BTreeSet::new(),
            Vec::new(),
            Vec::new(),
        )
        .expect("envelope")
        .bound_to_batch(members)
        .expect("batch");
        let current_boundary = self
            .run
            .boundaries()
            .last()
            .map_or(1, |boundary| boundary.id.get() + 1);
        let operation =
            ResourceCompletionOperationV1::SingleStepLease(SingleStepCompletionLeaseV1 {
                lease: RequestCompletionLeaseV1 {
                    id: acquisition(suffix),
                    operation_key: key(&format!("fixture:lease-for:{suffix}")),
                    holder: holder(lease_holder),
                    operation_namespace: NAMESPACE.to_owned(),
                    eligibility_time: at,
                    eligibility_envelope: envelope,
                    recipe: CompletionCapacityRecipeV1 {
                        receipts,
                        mutations: 2,
                        reports_per_holder: 0,
                        holders: 0,
                        bytes: 1_024,
                    },
                    expected_participants: BTreeSet::from([PLUGIN_NAME.to_owned()]),
                    policy_class: CompletionPolicyClassV1::Guaranteed,
                },
                grant_id: grant(suffix),
                target_versions: targets,
                current_boundary,
            });
        let before = self.resource().hot_terminal_records();
        self.completion(at, &operation);
        let state = self.resource();
        let activated = state
            .completion_leases
            .acquisitions
            .get(&acquisition(suffix))
            .is_some_and(|value| value.state == CompletionLeaseAcquisitionStateV1::Activated);
        assert!(
            activated,
            "lease {suffix} reserving {receipts} is active (hot {before} before, {} after; \
             ROOM {ROOM}; see the table at ROOM)",
            state.hot_terminal_records()
        );
        state.completion_leases.certificates[&acquisition(suffix)].clone()
    }

    /// `B_p`: the west custodian accepts the previous cart and credits the
    /// chest. The lease ends by itself when its second member settles: no
    /// `Release` is sent (review r2, Y1).
    fn west(&mut self, p: i64, at: SimTime) {
        let (cart, suffix) = (2 * (p - 1), format!("b{p}"));
        let state = self.resource();
        let (west, chest) = (
            state.accounts[&account("west")].revision,
            state.accounts[&account("chest")].revision,
        );
        let members = vec![
            accept_member(&state, cart),
            credit_member(&format!("chest-{p}"), &account_target(&state, "chest")),
        ];
        let certificate = self.lease(WEST, &suffix, members, at);
        let request = accept(&self.resource(), cart, west, at, certificate.clone());
        assert_eq!(
            self.command(at, WEST, request),
            ResourceOperationStatus::Applied
        );
        let request = credit(
            &self.resource(),
            &format!("chest-{p}"),
            "chest",
            chest,
            at,
            certificate,
        );
        assert_eq!(
            self.command(at, WEST, request),
            ResourceOperationStatus::Applied
        );
        let state = self.resource();
        assert!(
            state
                .completion_leases
                .acquisitions
                .get(&acquisition(&suffix))
                .is_none_or(|value| value.state == CompletionLeaseAcquisitionStateV1::Released),
            "the west lease ended with its last member"
        );
        assert!(
            !state.active_transfers.contains(&transfer(cart)),
            "cart {cart} arrived"
        );
        let demand = &state.demands[&demand_id(cart)];
        assert_eq!(
            (demand.status, demand.fulfilled),
            (DemandStatus::Expired, 1)
        );
        let previous = acquisition(&format!("a{}", p - 1));
        assert!(
            state
                .completion_leases
                .acquisitions
                .get(&previous)
                .is_none_or(|value| value.state == CompletionLeaseAcquisitionStateV1::Released)
        );
        let (a, b) = (grant(&format!("a{}", p - 1)), grant(&suffix));
        assert!(
            !state
                .completion_leases
                .target_locks
                .values()
                .any(|owner| owner == &a || owner == &b)
        );
    }

    /// `A_p`: the pool credits the treasury and starts cart `2p` (in period 3
    /// also cart 7, on a demand that expired at t0), then releases. The lease
    /// stays active until the cart arrives; in period 3 the release also
    /// gives up the refused member.
    fn pool(&mut self, p: i64, at: SimTime) {
        let suffix = format!("a{p}");
        let state = self.resource();
        let found = state.accounts[&account("treasury")].revision;
        let mut members = vec![
            credit_member(&format!("tax-{p}"), &account_target(&state, "treasury")),
            start_member(&state, 2 * p),
        ];
        if p == 3 {
            assert_eq!(
                state.demands[&demand_id(7)].status,
                DemandStatus::Expired,
                "demand 7 expired at its instant"
            );
            members.push(start_member(&state, 7));
        }
        let certificate = self.lease(POOL, &suffix, members, at);
        let request = credit(
            &self.resource(),
            &format!("tax-{p}"),
            "treasury",
            found,
            at,
            certificate.clone(),
        );
        assert_eq!(
            self.command(at, POOL, request),
            ResourceOperationStatus::Applied
        );
        let request = start(&self.resource(), 2 * p, found, at, certificate.clone());
        assert_eq!(
            self.command(at, POOL, request),
            ResourceOperationStatus::Applied
        );
        if p == 3 {
            let request = start(&self.resource(), 7, found, at, certificate);
            assert_eq!(
                self.command(at, POOL, request),
                ResourceOperationStatus::Rejected,
                "the member on demand 7 is refused alone"
            );
        }
        let operation = release(&self.resource(), &suffix);
        self.completion(at, &operation);
    }

    /// An ordinary or horizon production commit at `at` and its
    /// acknowledgement a minute later.
    fn production_commit(&mut self, at: i64, horizon: bool) {
        self.settle(minute(at));
        let head = production(&self.run);
        let prepared = if horizon {
            head.prepare_production_archive_horizon(PER_COMMIT, &self.store, self.run.time())
        } else {
            head.prepare_production_archive(PER_COMMIT, &self.store)
        }
        .expect("a production batch");
        assert!(!horizon || prepared.directory.horizon.is_some());
        let store = self.store.clone();
        let receipts: Vec<_> = self
            .each()
            .into_iter()
            .map(|run| enqueue_production_archive(run, &prepared, &store).expect("queued"))
            .collect();
        self.settle(minute(at));
        self.settle(minute(at + 1));
        for (run, receipt) in self.each().into_iter().zip(&receipts) {
            finalize_production_archive_retention(run, &store, receipt).expect("finalized");
        }
        self.settle(minute(at + 1));
        if horizon {
            assert_eq!(
                production(&self.run).archive.horizon,
                prepared.directory.horizon
            );
        }
    }

    /// A resource commit at `at` of every candidate but `keep`, acknowledged
    /// a minute later.
    fn resource_commit(&mut self, at: i64, keep: usize) {
        self.settle(minute(at));
        let candidates = self.resource().terminal_archive_candidates.len();
        assert!(
            candidates > keep,
            "{candidates} candidates at minute {at}, {keep} to keep"
        );
        let prepared = self
            .resource()
            .prepare_resource_archive((candidates - keep).min(ROOM), &self.store)
            .expect("a resource batch");
        let store = self.store.clone();
        let receipts: Vec<_> = self
            .each()
            .into_iter()
            .map(|run| enqueue_resource_archive(run, &prepared, &store).expect("queued"))
            .collect();
        self.settle(minute(at));
        self.settle(minute(at + 1));
        for (run, receipt) in self.each().into_iter().zip(&receipts) {
            finalize_resource_archive_retention(run, &store, receipt).expect("finalized");
        }
        self.settle(minute(at + 1));
    }

    /// G-138's save, sweep and restore at the end of period `p`; the
    /// restored save replaces the twin.
    fn sweep(
        &mut self,
        p: i64,
        plugins: &[&dyn SimulationPlugin],
        floor: &mut ArchiveSweepFloorV1,
        saves: &mut Vec<(ContinuationCheckpoint, String)>,
    ) {
        let save = self.run.continuation_checkpoint().expect("a save");
        let live = production_archive_sweep_floor(&self.run).expect("a floor");
        floor.merge(&ArchiveSweepFloorV1::lowest([&live]));
        let manifest = self
            .run
            .archive_reachability_manifest(
                &[],
                &StatePageRetentionLedger::default(),
                &(),
                &self.store,
            )
            .expect("a manifest");
        let keep = archive_sweep_keep_set(&manifest, &[]).expect("a keep set");
        let all = self.store.objects.read().unwrap().clone();
        self.mirror.objects.write().unwrap().extend(all);
        let resource_before = objects(&self.store, &RESOURCE);
        let deleted = delete_unkept(&self.store, &keep);
        assert_eq!(
            objects(&self.store, &RESOURCE),
            resource_before,
            "a 0.31.0 sweep deletes no resource object"
        );
        assert!(
            p < 3 || deleted > 0,
            "period {p}: the sweep levels the production archive"
        );
        validate_production_archive(&self.store, &production(&self.run)).expect("the store audits");
        let restored = restore(&save, plugins, &self.store);
        assert_eq!(restored.checkpoint_hash(), self.run.checkpoint_hash());
        check_production_archive_restore(&restored, &self.store, floor)
            .expect("the latest save loads");
        saves.push(save);
        if p >= 4 {
            let old = restore(
                &saves[usize::try_from(p - 4).unwrap()],
                plugins,
                &self.store,
            );
            let error = check_production_archive_restore(&old, &self.store, floor)
                .expect_err("a swept save");
            assert_eq!(error.code, ErrorCode::ArchiveBehindHorizon, "{error:?}");
        }
        self.twin = restored;
    }

    fn period(
        &mut self,
        p: i64,
        plugins: &[&dyn SimulationPlugin],
        floor: &mut ArchiveSweepFloorV1,
        saves: &mut Vec<(ContinuationCheckpoint, String)>,
    ) {
        let t0 = PERIOD * p;
        let at = minute(t0);
        self.settle(at);
        let base = self.resource().hot_terminal_records();
        if p >= 1 {
            self.west(p, at);
        }
        self.pool(p, at);
        let written = self.resource().hot_terminal_records() - base;
        if p == MEASURED {
            self.writes = Some(written);
        }
        self.settle(minute(t0 + 1));
        self.production_commit(t0 + 2, false);
        self.production_commit(t0 + 4, false);
        // t0+5: the cart's demand expires held by its open cart. The other
        // expires at once, except in the deferred period, where it waits for
        // room with a capacity deferral counting it alone.
        let state = self.resource();
        assert_eq!(
            state.demands[&demand_id(2 * p)].status,
            DemandStatus::Expired
        );
        assert!(state.active_transfers.contains(&transfer(2 * p)));
        let expected = if p == DEFERRED {
            DemandStatus::Open
        } else {
            DemandStatus::Expired
        };
        assert_eq!(
            state.demands[&demand_id(2 * p + 1)].status,
            expected,
            "period {p} at t0+5: {base} records hot at t0, {written} written at t0, {} hot \
             now, ROOM {ROOM} (an open cart and the release reserve 6, the closure needs 3)",
            state.hot_terminal_records()
        );
        if p == DEFERRED {
            let first = self.deferred.first().expect("the deferred period defers");
            assert_eq!(
                (first.at, first.due),
                (minute(t0 + 5), 1),
                "the first deferral"
            );
            assert!(first.reason.is_capacity());
        }
        self.production_commit(t0 + 6, false);
        if p >= 2 {
            self.production_commit(t0 + 8, true);
        } else {
            self.settle(minute(t0 + 8));
            self.settle(minute(t0 + 9));
        }
        // The commit before the deferred period keeps `ROOM - writes - 6`
        // records hot. At that period's t0+5 the hot records and the open
        // cart's 6 then fill `ROOM`, so the closure's 3 do not fit, while the
        // pool lease's peak (its 9 reserved before the credit, start and
        // release write) stays within `ROOM`.
        let keep = if p == DEFERRED - 1 {
            let writes = self.writes.expect("measured in an earlier period");
            let target = ROOM
                .checked_sub(writes + 6)
                .expect("ROOM holds a period's writes");
            target
                .checked_sub(base)
                .expect("the base is below the target")
        } else {
            0
        };
        self.resource_commit(t0 + 10, keep);
        // Only the deferred period defers, from its t0+5 until its commit.
        let window = minute(PERIOD * DEFERRED + 5)..=minute(PERIOD * DEFERRED + 10);
        for deferral in &self.deferred {
            assert!(
                window.contains(&deferral.at) && deferral.due == 1 && deferral.reason.is_capacity(),
                "period {p}: an unplanned deferral {deferral:?} ({base} hot at t0, {written} \
                 written at t0, ROOM {ROOM})"
            );
        }

        let state = self.resource();
        let now = self.run.time();
        assert!(
            !state
                .demands
                .values()
                .any(|demand| demand.status == DemandStatus::Open && demand.expires_at <= now),
            "period {p}: the commit made room"
        );
        validate_resource_archive_store(&state, &self.store).expect("the resource archive audits");
        for index in (0..24).filter(|index| !state.demands.contains_key(&demand_id(*index))) {
            let record = archived_resource_terminal_record(
                &state,
                &self.store,
                &ResourceTerminalRecordKeyV1::Demand(demand_id(index)),
            )
            .expect("lookup")
            .found()
            .expect("archived");
            let ResourceTerminalArchivePayloadV1::Demand(demand) = record.payload else {
                panic!("a demand")
            };
            assert_eq!(demand.status, DemandStatus::Expired);
        }
        assert_eq!(
            self.twin.checkpoint_hash(),
            self.run.checkpoint_hash(),
            "period {p}: the twin"
        );
        if let Some(fork) = self.fork.take() {
            assert_eq!(
                fork.checkpoint_hash(),
                self.run.checkpoint_hash(),
                "period {p}: the fork"
            );
        }
        if p >= 2 {
            self.sweep(p, plugins, floor, saves);
        }
        if p == 6 {
            self.fork = Some(self.run.fork());
        }
    }
}

/// Drives the whole run from fresh fixtures.
fn drive(plugins: &[&dyn SimulationPlugin]) -> Host {
    let mut production = settled_state(120);
    production.limits.archive_horizon_min_age = Some(SimDuration::minutes(AGE));
    production.validate().expect("the opted-in root validates");
    let mut scenario = scenario(production);
    let mut west = scenario.world.people[0].clone();
    west.id = PersonId::new(WEST);
    "West custodian".clone_into(&mut west.name);
    scenario.world.people.push(west);
    scenario.entities = scenario.world.entities();
    scenario
        .domain_records
        .extend(resource_root().into_records().expect("resource records"));
    for p in 0..PERIODS {
        for name in [
            format!("tax-{p}"),
            format!("chest-{p}"),
            format!("handover-d{:02}", 2 * p),
        ] {
            scenario
                .domain_records
                .push(evidence_record(&evidence(&name)));
        }
    }
    let store = TestArchive::default();
    let mut run = Canwu::new_with_plugins(31, scenario, plugins).expect("runtime");
    run.set_plugin_archive_object_provider(Arc::new(store.clone()));
    enqueue_resource_demand_expiry_wake(&mut run)
        .expect("the wake queues")
        .expect("a wake");
    let mut twin = run.fork().into_compacted().expect("compact interface");
    twin.set_plugin_archive_object_provider(Arc::new(store.clone()));
    let reader = whole_reader(&run);
    let live_version = reader.live_record().version;
    let kept = reader.keep();
    let mut host = Host {
        buckets: buckets(&run),
        live_version,
        run,
        twin,
        fork: None,
        store,
        mirror: TestArchive::default(),
        kept: Some(kept),
        hashes: Vec::new(),
        deferred: Vec::new(),
        requests: 0,
        refused: 0,
        writes: None,
    };
    let (mut floor, mut saves) = (ArchiveSweepFloorV1::default(), Vec::new());
    for p in 0..PERIODS {
        host.period(p, plugins, &mut floor, &mut saves);
    }
    let all = host.store.objects.read().unwrap().clone();
    host.mirror.objects.write().unwrap().extend(all);
    host
}

#[test]
fn a_long_run_saves_sweeps_restores_and_replays_exactly() {
    let resource_plugin =
        ResourcePlugin::new([DomainRecordKind::new(EVIDENCE_NAMESPACE, "evidence")]);
    let plugins: [&dyn SimulationPlugin; 3] =
        [&ProductionPlugin, &resource_plugin, &ProviderPlugin];
    let host = drive(&plugins);
    assert!(
        !host.deferred.is_empty(),
        "period {DEFERRED} deferred an expiry"
    );
    assert_eq!(host.refused, 1, "exactly one refused batch member");

    let snapshot = host.run.snapshot_json().expect("snapshot");
    let replayed = Canwu::replay_from_journal_with_archive_provider(
        &plugins,
        &host.run.replay_journal(),
        Arc::new(host.mirror.clone()),
    )
    .expect("exact replay");
    assert_eq!(
        replayed.snapshot_json().expect("replayed snapshot"),
        snapshot
    );
    assert_eq!(replayed.checkpoint_hash(), host.run.checkpoint_hash());
    let restored =
        Canwu::from_snapshot_json_with_plugins(&snapshot, &plugins).expect("snapshot restore");
    assert_eq!(
        restored.snapshot_json().expect("restored snapshot"),
        snapshot
    );
    assert_eq!(restored.checkpoint_hash(), host.run.checkpoint_hash());

    let again = drive(&plugins);
    assert_eq!(
        again.hashes, host.hashes,
        "the run is deterministic boundary by boundary"
    );
}
