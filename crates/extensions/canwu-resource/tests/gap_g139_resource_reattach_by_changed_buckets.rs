//! Downstream gap G-139: a whole-root re-attach costs what changed.
//!
//! A host keeps a whole reader of the resource root between steps
//! (`ResourceRootReader::keep`) and re-attaches it after each step
//! (`ResourceRootReader::reattach`). The root holds over a hundred accounts,
//! one custodian index per custodian, and a backlog of hot terminal
//! outcomes, so it stores well over 64 buckets. Each step changes a few of
//! them: a protected floor on one account, floors on eight accounts at once,
//! a demand submitted, an allocation pass, and the demand cancelled (which
//! moves the demand and its reservations out of the live root into hot
//! terminal buckets).
//!
//! 1. `an_unchanged_live_root_checks_no_bucket_and_equals_a_fresh_read`: a
//!    re-attach with nothing settled in between compares no bucket with the
//!    run, decodes none, attaches no record, and equals a fresh read, for a
//!    whole reader and for a reader of named records.
//! 2. `a_step_changing_k_of_n_buckets_reattaches_in_proportion_to_k`: after
//!    a step that changes `k` of the `n` stored buckets, the re-attach
//!    decodes exactly the `k` buckets and attaches exactly the records they
//!    store, while a fresh whole read attaches every stored record; the
//!    attach work grows with `k` (floors on eight accounts attach more than
//!    a floor on one); the re-attached state and live root equal a fresh
//!    whole read's. From the second step on, the kept reader comes from a
//!    whole re-attach and carries its live root decoded.

#![allow(clippy::too_many_lines)]

use canwu_api::{
    BoundaryRequest, Canwu, CanwuRun, CommandEnvelope, CommandRequest, CommandRequestId,
    DomainRecord, EntityRef, Issuer, KnowledgeHolderRef, PersonId, Scenario, SimDuration, SimTime,
    SimulationPlugin, SystemCadence,
};
use canwu_resource::*;
use std::collections::{BTreeMap, BTreeSet};

const CUSTODIAN: u64 = 1;
/// Accounts of the custodian whose floors the steps set.
const OWN_ACCOUNTS: usize = 12;
/// Accounts of other custodians, each with its own custodian index.
const WORLD_ACCOUNTS: u64 = 96;

fn holder() -> KnowledgeHolderRef {
    KnowledgeHolderRef::Person(PersonId::new(CUSTODIAN))
}

fn key(value: &str) -> ResourceOperationKey {
    ResourceOperationKey::new(value).expect("operation key")
}

fn account(name: &str) -> ResourceAccountId {
    ResourceAccountId::new(format!("fixture:account:{name}")).expect("account")
}

fn own(index: usize) -> ResourceAccountId {
    account(&format!("own:{index}"))
}

fn unit() -> ResourceUnitRevisionId {
    ResourceUnitRevisionId::new("fixture:unit:measure:v1").expect("unit")
}

fn resource() -> ResourceDefinitionRevisionId {
    ResourceDefinitionRevisionId::new("fixture:resource:stock:v1").expect("resource")
}

fn floor() -> ProtectedFloorPolicyRevisionId {
    ProtectedFloorPolicyRevisionId::new("fixture:floor:reserve:v1").expect("floor")
}

fn demand_id() -> ResourceDemandId {
    ResourceDemandId::new("fixture:demand:drawn").expect("demand")
}

fn new_account(
    id: ResourceAccountId,
    custodian: KnowledgeHolderRef,
    balance: u64,
) -> ResourceAccount {
    ResourceAccount {
        id,
        revision: ResourceRevision::INITIAL,
        custodian,
        resource_revision: resource(),
        unit_revision: unit(),
        balance,
        capacity: None,
        protected_floor_policy: None,
        closed: false,
        place_scope: None,
    }
}

/// A demand of the custodian on its first two accounts, more than they hold.
fn demand() -> ResourceDemand {
    ResourceDemand {
        id: demand_id(),
        revision: ResourceRevision::INITIAL,
        requester: holder(),
        source_policy: ResourceDemandSourcePolicyV1::ExactAccounts(vec![own(0), own(1)]),
        resource_revision: resource(),
        unit_revision: unit(),
        requested: 500,
        fulfilled: 0,
        minimum_useful: 1,
        partial_fulfillment: PartialFulfillmentPolicy::AcceptPartial,
        alternative_group: None,
        due_at: SimTime::EPOCH,
        expires_at: SimTime::EPOCH + SimDuration::days(30),
        priority: 1,
        tie_break: ResourceTieBreakKey::new("fixture:tie:drawn").expect("tie"),
        admitted_sequence: 0,
        protected_floor_policy: None,
        protection_override_class: None,
        status: DemandStatus::Open,
        rejection_reason: None,
    }
}

/// The custodian's accounts, the world's accounts, and a backlog of durable
/// rejections, all as one whole root.
fn opening_root() -> Vec<DomainRecord> {
    let mut limits = ResourceLimitsV1::canonical();
    limits.max_archive_candidates = 256;
    limits.max_archive_maintenance_receipts = 256;
    let mut state = ResourceState::empty(limits).expect("state");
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
    state
        .install_protected_floor_policy(ProtectedFloorPolicyRevision {
            id: floor(),
            revision: ResourceRevision::INITIAL,
            floor: 10,
            override_classes: BTreeSet::new(),
            semantic_digest: "2".repeat(64),
        })
        .expect("floor policy");
    for index in 0..OWN_ACCOUNTS {
        state
            .install_opening_account(new_account(own(index), holder(), 100))
            .expect("account");
    }
    for index in 0..WORLD_ACCOUNTS {
        state
            .install_opening_account(new_account(
                account(&format!("world:{index}")),
                KnowledgeHolderRef::Person(PersonId::new(index + 2)),
                7,
            ))
            .expect("account");
    }
    for index in 0..24 {
        state
            .apply_operation(&ResourceOperationRequestV1::CancelDemand(
                ResourceCancelDemandRequestV1 {
                    operation_key: key(&format!("fixture:backlog:{index}")),
                    demand: ResourceDemandId::new(format!("fixture:missing:{index}"))
                        .expect("demand"),
                    expected_demand_revision: ResourceRevision::INITIAL,
                },
            ))
            .expect("durable rejection");
    }
    state.into_records().expect("the root persists")
}

fn plugins() -> [&'static dyn SimulationPlugin; 1] {
    static RESOURCE: std::sync::OnceLock<ResourcePlugin> = std::sync::OnceLock::new();
    [RESOURCE.get_or_init(ResourcePlugin::default)]
}

/// A run, the next command request ID, and the commands queued for the next
/// boundary.
#[allow(clippy::struct_field_names)]
struct Run {
    run: Canwu,
    next_request: u64,
    queued: u64,
}

impl Run {
    fn new() -> Self {
        let scenario = Scenario::new(SimTime::EPOCH, vec![EntityRef::Person(PersonId::new(1))])
            .with_domain_records(opening_root());
        Self {
            run: Canwu::new_with_plugins(139, scenario, &plugins()).expect("runtime"),
            next_request: 1,
            queued: 0,
        }
    }

    fn state(&self) -> ResourceState {
        resource_state(&self.run)
            .expect("resource query")
            .expect("resource root")
            .1
    }

    /// Queues one tracked resource command of the custodian. Each command
    /// admitted before it in the same boundary advances the simulation
    /// revision once, so it expects the revision those leave.
    fn command(&mut self, request: ResourceOperationRequestV1) {
        let at = self.run.time();
        let id = CommandRequestId::new(self.next_request);
        self.next_request += 1;
        let expected_revision = self.run.revision() + self.queued;
        self.queued += 1;
        let request = CommandRequest::new(
            id,
            expected_revision,
            CommandEnvelope::new(
                Issuer::Actor(PersonId::new(CUSTODIAN)),
                resource_command(&ResourceCommandV1 {
                    subject: holder(),
                    request,
                })
                .expect("command"),
            )
            .at_time(at),
        );
        self.run
            .enqueue_command(at, 0, request)
            .expect("the command queues");
    }

    /// Settles what is queued.
    fn settle(&mut self) {
        let at = self.run.time();
        self.queued = 0;
        for _ in 0..2 {
            self.run
                .settle_boundary(BoundaryRequest::at(at).with_cadence(SystemCadence::Daily))
                .expect("the boundary settles");
        }
    }

    /// Sets the protected floor on the custodian's accounts `accounts`.
    fn set_floors(&mut self, step: usize, accounts: std::ops::Range<usize>) {
        let state = self.state();
        for index in accounts {
            self.command(ResourceOperationRequestV1::SetProtectedFloor(
                ResourceProtectedFloorRequestV1 {
                    operation_key: key(&format!("fixture:floor:{step}:{index}")),
                    account: own(index),
                    expected_account_revision: state.accounts[&own(index)].revision,
                    policy: Some(floor()),
                    install: None,
                },
            ));
        }
        self.settle();
    }

    /// One step of the fixture, which changes a few buckets.
    fn step(&mut self, step: usize) {
        match step {
            0 => self.set_floors(step, 2..3),
            1 => self.set_floors(step, 3..11),
            2 => {
                self.command(ResourceOperationRequestV1::SubmitDemand(
                    ResourceSubmitDemandRequestV1 {
                        operation_key: key("fixture:submit"),
                        demand: demand(),
                    },
                ));
                self.settle();
            }
            3 => {
                let at = self.run.time();
                let request = ResourceAllocationRequestV1 {
                    operation_key: key("fixture:pass"),
                    expected_state_revision: self.state().state_revision,
                    at,
                    candidate_limit: 4,
                };
                enqueue_resource_allocation(&mut self.run, at, &holder(), &request)
                    .expect("allocation pass");
                self.settle();
            }
            4 => {
                let revision = self
                    .state()
                    .demands
                    .get(&demand_id())
                    .map_or(ResourceRevision::INITIAL, |demand| demand.revision);
                self.command(ResourceOperationRequestV1::CancelDemand(
                    ResourceCancelDemandRequestV1 {
                        operation_key: key("fixture:cancel"),
                        demand: demand_id(),
                        expected_demand_revision: revision,
                    },
                ));
                self.settle();
            }
            _ => unreachable!("the fixture has five steps"),
        }
    }
}

/// The resource bucket records of a run, by reference.
fn buckets(run: &dyn CanwuRun) -> BTreeMap<String, DomainRecord> {
    run.domain_records()
        .filter(|record| record.reference.kind.matches_type::<ResourceBucketRecord>())
        .map(|record| (record.reference.to_string(), record.clone()))
        .collect()
}

/// The entries a bucket record stores.
fn entries(record: &DomainRecord) -> usize {
    record.payload["entries"].as_array().map_or(0, Vec::len)
}

/// A whole reader of the run, loaded afresh.
fn whole_reader(run: &Canwu) -> ResourceRootReader<'_, '_> {
    let mut reader = ResourceRootReader::load_run(run)
        .expect("load")
        .expect("the run has a resource root");
    reader.attach_all().expect("the whole root attaches");
    reader
}

/// The requests of a reader of named records.
fn named(reader: &mut ResourceRootReader<'_, '_>) {
    reader
        .attach_custodian_accounts(&holder())
        .expect("the custodian's accounts attach");
    reader
        .attach([ResourceTerminalRecordKeyV1::Outcome(key(
            "fixture:backlog:5",
        ))])
        .expect("an outcome attaches");
}

/// Re-attaches `kept` to an unchanged run and checks that it compared,
/// decoded, and attached nothing and equals `fresh`.
fn unchanged(run: &Canwu, kept: KeptResourceRoot, fresh: &ResourceState) -> KeptResourceRoot {
    let reader = ResourceRootReader::reattach(run, kept)
        .expect("the reader re-attaches")
        .expect("the run has a resource root");
    assert_eq!(reader.buckets_checked(), 0, "no bucket is compared");
    assert_eq!(reader.buckets_decoded(), 0, "no bucket is decoded");
    assert_eq!(reader.records_attached(), 0, "no record is attached");
    assert_eq!(reader.state(), fresh);
    reader.keep()
}

#[test]
fn an_unchanged_live_root_checks_no_bucket_and_equals_a_fresh_read() {
    let mut run = Run::new();
    for step in 0..3 {
        let whole = whole_reader(&run.run);
        let fresh = whole.state().clone();
        let mut kept = whole.keep();
        // Twice: a reader built by a re-attach is kept and re-attached too.
        for _ in 0..2 {
            kept = unchanged(&run.run, kept, &fresh);
        }

        let mut partial = ResourceRootReader::load_run(&run.run)
            .expect("load")
            .expect("root");
        named(&mut partial);
        let fresh_partial = partial.state().clone();
        let mut partial_kept = partial.keep();
        for _ in 0..2 {
            partial_kept = unchanged(&run.run, partial_kept, &fresh_partial);
        }
        run.step(step);
    }
}

#[test]
fn a_step_changing_k_of_n_buckets_reattaches_in_proportion_to_k() {
    let mut run = Run::new();
    let mut kept = whole_reader(&run.run).keep();
    let mut cancelled = false;
    // Per step: the changed buckets and the records the re-attach attached.
    let mut work = Vec::new();
    for step in 0..5 {
        let before = buckets(&run.run);
        run.step(step);
        let after = buckets(&run.run);
        let n = after.len();
        let changed: Vec<&DomainRecord> = after
            .iter()
            .filter(|(reference, record)| before.get(*reference) != Some(*record))
            .map(|(_, record)| record)
            .collect();
        let k = changed.len();
        let changed_records: usize = changed.iter().map(|record| entries(record)).sum();
        let stored_records: usize = after.values().map(entries).sum();
        assert!(n >= 64, "step {step}: the root stores {n} buckets");
        assert!(
            k >= 1 && k * 4 <= n,
            "step {step}: the step changes {k} of {n} buckets"
        );

        let reader = ResourceRootReader::reattach(&run.run, kept)
            .expect("the reader re-attaches")
            .expect("the run has a resource root");
        assert_eq!(
            reader.buckets_decoded(),
            k,
            "step {step}: only the changed buckets are decoded"
        );
        assert_eq!(
            reader.records_attached(),
            changed_records,
            "step {step}: only the records of the changed buckets are attached"
        );
        assert_eq!(
            reader.buckets_checked(),
            n,
            "step {step}: one identity check per stored bucket"
        );
        work.push((k, reader.records_attached()));

        // A fresh whole read attaches every stored record, and holds what
        // the re-attached reader holds.
        let fresh = whole_reader(&run.run);
        assert_eq!(fresh.records_attached(), stored_records);
        assert!(changed_records < stored_records);
        assert_eq!(reader.state(), fresh.state(), "step {step}");
        assert_eq!(reader.live_record(), fresh.live_record(), "step {step}");
        let (live, whole) = resource_state(&run.run)
            .expect("resource query")
            .expect("resource root");
        assert_eq!(reader.state(), &whole, "step {step}");
        assert_eq!(reader.live_record(), &live, "step {step}");

        if step == 4 {
            cancelled = whole
                .terminal_archive_candidates
                .values()
                .any(|candidate| *candidate == ResourceTerminalRecordKeyV1::Demand(demand_id()));
        }
        kept = reader.keep();
    }
    assert!(
        cancelled,
        "the cancelled demand moved from the live root into a hot terminal bucket"
    );
    // Floors on eight accounts change more buckets than a floor on one, and
    // the attach work grows with them.
    let ((one_k, one_attached), (eight_k, eight_attached)) = (work[0], work[1]);
    assert!(
        eight_k > one_k && eight_attached > one_attached,
        "attach work follows k: {work:?}"
    );
}
