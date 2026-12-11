//! Owner-authorized maintenance drops a watermarked kind's marker below its
//! watermark in the maintenance commit itself, and the run's continuation
//! checkpoint restores (downstream gap G-137, review r1 R3).
//!
//! The kind `fixture.watermark-maintenance/entry` declares
//! `DomainRecordIdentityReuse::Watermarked` and starts with three active
//! entries. A first maintenance commit retires entry 1. A second one updates
//! entry 2 and deletes entry 1, which is not the kind's greatest identity, so
//! its marker leaves at once. The current-version index must drop it with the
//! store, or the continuation restore finds the indexes and the live records
//! apart.

use canwu_core::{DomainRecordKind, DomainRecordRef};
use canwu_sim::{
    CompactedSimulation, DomainRecord, DomainRecordClass, DomainRecordDraft,
    DomainRecordIdentityReuse, DomainRecordLifecycle, DomainRecordMutation, DomainRecordSchema,
    ErrorCode, OwnerAuthorizedMaintenanceRequest, OwnerAuthorizedMutation,
    OwnerAuthorizedParticipantDraft, OwnerAuthorizedParticipantRole,
    OwnerAuthorizedRecordExpectation, PayloadSchema, Scenario, Simulation, SimulationPlugin,
    SimulationView, StateVisibility,
};
use canwu_time::SimTime;

const PLUGIN: &str = "fixture-watermark-maintenance";

fn kind() -> DomainRecordKind {
    DomainRecordKind::new("fixture.watermark-maintenance", "entry")
}

fn entry(n: u64) -> DomainRecordRef {
    DomainRecordRef {
        kind: kind(),
        id: format!("{n:04}"),
    }
}

struct Fixture;

impl SimulationPlugin for Fixture {
    fn name(&self) -> &'static str {
        PLUGIN
    }

    fn version(&self) -> &'static str {
        "1"
    }

    fn semantic_hash(&self) -> &'static str {
        "00000000000000000000000000000000000000000000000000000000000137d1"
    }

    fn register(
        &self,
        registrar: &mut canwu_sim::PluginRegistrar<'_>,
    ) -> Result<(), canwu_sim::CanwuError> {
        let mut schema = DomainRecordSchema::new(kind(), DomainRecordClass::Record);
        schema.payload_schema = PayloadSchema::Any;
        schema.identity_reuse = DomainRecordIdentityReuse::Watermarked;
        registrar.register_record_schema(schema)?;
        registrar.register_owner_authorized_maintenance_participant(participant)
    }
}

/// Retires the target, or, when the request names a retired entry to
/// delete, updates the target and deletes that entry in the same commit.
fn participant(
    view: &SimulationView<'_>,
    request: &OwnerAuthorizedMaintenanceRequest,
    role: OwnerAuthorizedParticipantRole,
) -> Result<OwnerAuthorizedParticipantDraft, canwu_sim::CanwuError> {
    let mut expected_records = vec![request.target.clone()];
    let mutations = if let Some(delete) = request.payload.get("delete") {
        let reference: DomainRecordRef =
            serde_json::from_value(delete.clone()).map_err(|error| {
                canwu_sim::CanwuError::new(ErrorCode::InvalidPayload, error.to_string())
            })?;
        let deleted = view.domain_record(&reference)?.ok_or_else(|| {
            canwu_sim::CanwuError::new(ErrorCode::InvalidDomainRecord, "entry missing")
        })?;
        expected_records.push(OwnerAuthorizedRecordExpectation {
            record: reference.clone(),
            version: deleted.version,
        });
        vec![
            OwnerAuthorizedMutation {
                mutation: DomainRecordMutation::Update {
                    record: DomainRecordDraft::new(
                        request.target.record.clone(),
                        serde_json::json!({ "touched": true }),
                    ),
                    expected_version: request.target.version,
                },
                visibility: StateVisibility::NextBoundary,
                summary: "Touch the target entry".to_owned(),
            },
            OwnerAuthorizedMutation {
                mutation: DomainRecordMutation::Delete {
                    record: reference,
                    expected_version: deleted.version,
                },
                visibility: StateVisibility::NextBoundary,
                summary: "Delete a retired entry".to_owned(),
            },
        ]
    } else {
        vec![OwnerAuthorizedMutation {
            mutation: DomainRecordMutation::Retire {
                record: request.target.record.clone(),
                expected_version: request.target.version,
                successor: None,
            },
            visibility: StateVisibility::NextBoundary,
            summary: "Retire the target entry".to_owned(),
        }]
    };
    Ok(OwnerAuthorizedParticipantDraft {
        plugin: PLUGIN.to_owned(),
        role,
        accepted: true,
        rejection_reason: None,
        expected_records,
        mutations,
    })
}

fn scenario() -> Scenario {
    let mut scenario = Scenario::new(SimTime::EPOCH, Vec::new());
    scenario.domain_records = (1..=3)
        .map(|n| DomainRecord {
            reference: entry(n),
            owner: PLUGIN.to_owned(),
            class: DomainRecordClass::Record,
            version: 1,
            lifecycle: DomainRecordLifecycle::Active,
            payload: serde_json::json!({ "n": n }),
            references: Vec::new(),
        })
        .collect();
    scenario
}

fn maintain(simulation: &mut Simulation, request_id: &str, target: u64, delete: Option<u64>) {
    let version = simulation
        .domain_record(&entry(target))
        .expect("the target exists")
        .version;
    let request = OwnerAuthorizedMaintenanceRequest {
        request_id: request_id.to_owned(),
        target: OwnerAuthorizedRecordExpectation {
            record: entry(target),
            version,
        },
        requested_at: simulation.time(),
        payload: delete.map_or(
            serde_json::Value::Null,
            |n| serde_json::json!({ "delete": entry(n) }),
        ),
    };
    simulation
        .schedule_owner_authorized_maintenance(simulation.time(), 0, request)
        .expect("the maintenance commit queues");
    simulation
        .step_canonical()
        .expect("the maintenance boundary settles")
        .expect("a maintenance boundary");
}

#[test]
fn owner_authorized_maintenance_drops_a_marker_below_the_watermark_and_restores() {
    let plugins: [&dyn SimulationPlugin; 1] = [&Fixture];
    let mut simulation =
        Simulation::new_with_plugins(137, scenario(), &plugins).expect("fixture starts");
    maintain(&mut simulation, "retire-entry-1", 1, None);
    assert!(matches!(
        simulation
            .domain_record(&entry(1))
            .expect("entry 1 is retired")
            .lifecycle,
        DomainRecordLifecycle::Retired { .. }
    ));

    maintain(&mut simulation, "delete-entry-1", 2, Some(1));
    assert!(
        simulation.domain_record(&entry(1)).is_none(),
        "the marker below the watermark leaves in the maintenance commit"
    );
    assert_eq!(
        simulation
            .domain_record(&entry(2))
            .expect("entry 2 is current")
            .version,
        2
    );
    assert!(simulation.domain_record(&entry(3)).is_some());

    let (checkpoint, hash) = simulation
        .continuation_checkpoint()
        .expect("the continuation checkpoint builds");
    let restored =
        CompactedSimulation::from_continuation_checkpoint_verified(checkpoint, &hash, &plugins)
            .expect("the indexes and the live records agree after the maintenance drop");
    assert_eq!(restored.checkpoint_hash(), simulation.checkpoint_hash());
    assert!(restored.domain_record(&entry(1)).is_none());
}
