//! The cancel of a continuation restore, and what a restore checks since it
//! copies and hashes less (gap G-148).

use super::record_changes::{ALL_WATCHED, RecordChangePlugin, new_run, settle_through};
use super::*;
use crate::runtime::scenario::scenario_is_canonical;
use crate::runtime::watched_json::decode_own_encoding;
use std::sync::atomic::{AtomicBool, Ordering};

const LABEL: &str = "continuation checkpoint";

type RunChange = fn(&mut Simulation);
type ScenarioChange = fn(&mut Scenario);

/// A run with domain records, record changes, and boundary history, and the
/// JSON and hash of its continuation checkpoint.
fn saved_run() -> (ContinuationCheckpoint, String, String) {
    let mut run = new_run(5);
    settle_through(&mut run, 4);
    let (checkpoint, hash) = run
        .continuation_checkpoint()
        .expect("the run writes a continuation checkpoint");
    assert!(!checkpoint.state.domain_records.is_empty());
    let json = checkpoint.to_json().expect("the checkpoint serializes");
    (checkpoint, json, hash)
}

fn refusal(result: Result<CompactedSimulation, CanwuError>) -> CanwuError {
    result.err().expect("the restore must fail")
}

/// Whichever check first sees the flag, the restore stops there and answers
/// `RestoreCancelled`, whatever message the layers between wrapped the stop
/// in. The checks while the text is read are sampled; every later one is
/// tried.
#[test]
fn a_cancel_seen_by_any_check_ends_the_restore() {
    let (_, json, hash) = saved_run();
    let reading = RestoreCancel::firing_at(u64::MAX);
    ContinuationCheckpoint::from_json_watched(&json, &reading).expect("the text decodes");
    let whole = RestoreCancel::firing_at(u64::MAX);
    CompactedSimulation::restore_json_verified(&json, &hash, &[&ALL_WATCHED], &whole)
        .expect("a restore nobody cancels succeeds");
    let (reading, whole) = (reading.checks(), whole.checks());
    assert!(reading > 0 && whole > reading);

    let stride = usize::try_from(reading / 100 + 1).expect("the stride fits");
    for check in (1..=reading).step_by(stride).chain(reading..=whole) {
        let cancel = RestoreCancel::firing_at(check);
        let stopped =
            CompactedSimulation::restore_json_verified(&json, &hash, &[&ALL_WATCHED], &cancel);
        assert!(stopped.is_err(), "check {check} of {whole} stops the work");
        assert!(
            cancel.checks() <= check + 3,
            "no stage starts after check {check} of {whole}"
        );
        assert_eq!(
            refusal(cancel.settle(stopped)).code,
            ErrorCode::RestoreCancelled,
            "check {check} of {whole}"
        );
    }
}

#[test]
fn a_flag_that_stays_clear_changes_nothing() {
    let (checkpoint, json, hash) = saved_run();
    let cancel = AtomicBool::new(false);
    let restored = CompactedSimulation::from_continuation_checkpoint_json_verified_cancellable(
        &json,
        &hash,
        &[&ALL_WATCHED],
        &cancel,
    )
    .expect("the restore succeeds");
    let plain = CompactedSimulation::from_continuation_checkpoint_json_verified(
        &json,
        &hash,
        &[&ALL_WATCHED],
    )
    .expect("the restore succeeds");
    assert_eq!(restored.checkpoint_hash(), plain.checkpoint_hash());
    assert_eq!(restored.checkpoint_hash(), checkpoint.state.checkpoint_hash);
    let written = restored
        .continuation_checkpoint()
        .expect("the restored run writes its checkpoint");
    assert_eq!(written, (checkpoint, hash));
}

/// A wrapper whose activation check plays the host: it sets the flag as the
/// player would, sees the stop itself, and then ignores it.
struct CancelledWhileActivating<'a> {
    plugin: RecordChangePlugin,
    flag: &'a AtomicBool,
}

impl SimulationPlugin for CancelledWhileActivating<'_> {
    fn name(&self) -> &str {
        self.plugin.name()
    }

    fn version(&self) -> &str {
        self.plugin.version()
    }

    fn semantic_hash(&self) -> &str {
        self.plugin.semantic_hash()
    }

    fn register(&self, registrar: &mut PluginRegistrar<'_>) -> Result<(), CanwuError> {
        self.plugin.register(registrar)
    }

    fn validate_activation_in(
        &self,
        _records: &[DomainRecord],
        context: &PluginActivationContext<'_>,
    ) -> Result<(), CanwuError> {
        context.check_cancelled()?;
        self.flag.store(true, Ordering::Relaxed);
        assert_eq!(
            context.check_cancelled().map_err(|error| error.code),
            Err(ErrorCode::RestoreCancelled)
        );
        Ok(())
    }
}

#[test]
fn the_host_flag_stops_a_restore_before_it_starts_and_inside_a_plugin() {
    let (_, json, hash) = saved_run();
    let cancel = AtomicBool::new(true);
    let error = refusal(
        CompactedSimulation::from_continuation_checkpoint_json_verified_cancellable(
            &json,
            &hash,
            &[&ALL_WATCHED],
            &cancel,
        ),
    );
    assert_eq!(error.code, ErrorCode::RestoreCancelled);

    cancel.store(false, Ordering::Relaxed);
    let plugin = CancelledWhileActivating {
        plugin: ALL_WATCHED,
        flag: &cancel,
    };
    let error = refusal(
        CompactedSimulation::from_continuation_checkpoint_json_verified_cancellable(
            &json,
            &hash,
            &[&plugin],
            &cancel,
        ),
    );
    assert_eq!(error.code, ErrorCode::RestoreCancelled);
    assert!(
        PluginActivationContext::for_tests("fixture", 0)
            .check_cancelled()
            .is_ok(),
        "nothing cancels an activation outside a cancellable restore"
    );
}

/// A damaged checkpoint fails with its own error while no check has seen the
/// flag, also when the next check would have.
#[test]
fn a_damaged_checkpoint_keeps_its_own_error() {
    let (checkpoint, json, hash) = saved_run();
    let rehashed = |tamper: &dyn Fn(&mut ContinuationCheckpoint)| {
        let mut tampered = checkpoint.clone();
        tamper(&mut tampered);
        tampered.continuation_hash = tampered
            .compute_continuation_hash()
            .expect("the tampered checkpoint hashes");
        let json = tampered.to_json().expect("the tampered checkpoint encodes");
        (json, tampered.continuation_hash)
    };
    let mut unhashed = checkpoint.clone();
    unhashed.state.state_revision += 1;
    let material = unhashed
        .compute_continuation_hash()
        .expect("the tampered checkpoint hashes");
    let unhashed = unhashed.to_json().expect("the tampered checkpoint encodes");
    let wrong_root = rehashed(&|tampered| tampered.state.checkpoint_hash = "0".repeat(64));
    let wrong_order = rehashed(&|tampered| tampered.state.domain_records.reverse());
    let wrong_index = rehashed(&|tampered| {
        tampered
            .record_changes
            .last_mut()
            .expect("the window holds changes")
            .version += 1;
    });
    let cases = [
        (
            "text cut short",
            json[..json.len() - 1].to_owned(),
            hash,
            "could not parse",
        ),
        (
            "another stored hash",
            json,
            "0".repeat(64),
            "does not match the stored continuation hash",
        ),
        (
            "material its own hash does not cover",
            unhashed,
            material,
            "does not match the checkpoint's material",
        ),
        (
            "records out of order",
            wrong_order.0,
            wrong_order.1,
            "canonical stable-reference order",
        ),
        (
            "another checkpoint hash",
            wrong_root.0,
            wrong_root.1,
            "do not reproduce the checkpoint hash after the plugins were registered",
        ),
        (
            "a change its record store does not hold",
            wrong_index.0,
            wrong_index.1,
            "record change index",
        ),
    ];
    let clear = AtomicBool::new(false);
    for (label, json, hash, message) in &cases {
        let plain = refusal(
            CompactedSimulation::from_continuation_checkpoint_json_verified(
                json,
                hash,
                &[&ALL_WATCHED],
            ),
        );
        assert_ne!(plain.code, ErrorCode::RestoreCancelled, "{label}");
        assert!(
            plain.message.contains(*message),
            "{label}: {}",
            plain.message
        );
        let watched = refusal(
            CompactedSimulation::from_continuation_checkpoint_json_verified_cancellable(
                json,
                hash,
                &[&ALL_WATCHED],
                &clear,
            ),
        );
        assert_eq!(watched, plain, "{label}");

        let restore = |cancel: &RestoreCancel<'_>| {
            refusal(cancel.settle(CompactedSimulation::restore_json_verified(
                json,
                hash,
                &[&ALL_WATCHED],
                cancel,
            )))
        };
        let counted = RestoreCancel::firing_at(u64::MAX);
        assert_eq!(restore(&counted), plain, "{label}");
        let next = RestoreCancel::firing_at(counted.checks() + 1);
        assert_eq!(restore(&next), plain, "{label}");
        let last = RestoreCancel::firing_at(counted.checks());
        assert_eq!(restore(&last).code, ErrorCode::RestoreCancelled, "{label}");
    }
}

/// An owner that refuses its records at activation.
struct RefusedAtActivation {
    plugin: RecordChangePlugin,
}

impl SimulationPlugin for RefusedAtActivation {
    fn name(&self) -> &str {
        self.plugin.name()
    }

    fn version(&self) -> &str {
        self.plugin.version()
    }

    fn semantic_hash(&self) -> &str {
        self.plugin.semantic_hash()
    }

    fn register(&self, registrar: &mut PluginRegistrar<'_>) -> Result<(), CanwuError> {
        self.plugin.register(registrar)
    }

    fn validate_activation(&self, _records: &[DomainRecord]) -> Result<(), CanwuError> {
        Err(CanwuError::new(
            ErrorCode::InvalidDomainRecord,
            "the fixture refuses its records",
        ))
    }
}

/// The checkpoint hash is compared once, after every plugin is registered.
/// So of a checkpoint that a plugin refuses and that states another
/// checkpoint hash as well, the plugin's error is reported.
#[test]
fn a_plugin_refuses_before_the_checkpoint_hash_is_compared() {
    let (mut checkpoint, _, _) = saved_run();
    checkpoint.state.checkpoint_hash = "0".repeat(64);
    checkpoint.continuation_hash = checkpoint
        .compute_continuation_hash()
        .expect("the tampered checkpoint hashes");
    let restore = |plugin: &dyn SimulationPlugin| {
        refusal(
            CompactedSimulation::from_continuation_checkpoint_with_plugins(
                checkpoint.clone(),
                &[plugin],
            ),
        )
    };
    let error = restore(&RefusedAtActivation {
        plugin: ALL_WATCHED,
    });
    assert_eq!(error.code, ErrorCode::InvalidDomainRecord);
    let error = restore(&ALL_WATCHED);
    assert_eq!(error.code, ErrorCode::InvalidSnapshot);
    assert!(
        error
            .message
            .contains("do not reproduce the checkpoint hash"),
        "{}",
        error.message
    );
}

/// The last check of a restore hashes what the run holds. So a run in which
/// any one of the large parts is not the checkpoint's is refused, and so is
/// one whose checkpoint hash nobody computed.
#[test]
fn the_last_check_reads_every_large_part_from_the_restored_run() {
    let (checkpoint, _, hash) = saved_run();
    let never = RestoreCancel::never();
    let refused = |run: &Simulation, part: &str| {
        let Err(error) = run.verify_continuation_round_trip(&hash, &never) else {
            panic!("{part}: the run is not the checkpoint's, but it passed");
        };
        assert_eq!(error.code, ErrorCode::InvalidSnapshot, "{part}");
        assert!(
            error
                .message
                .contains("is not the closure of the state it restores"),
            "{part}: {}",
            error.message
        );
    };
    let (mut run, carried) = Simulation::restore_continuation(checkpoint, None, &never)
        .expect("the checkpoint restores");
    run.register_plugin_watched(&ALL_WATCHED, false, &never)
        .expect("the plugin registers");
    refused(&run, "a checkpoint hash not computed");
    run.reproduce_checkpoint_hash(&carried, &never)
        .expect("the run reproduces the checkpoint hash");
    run.verify_continuation_round_trip(&hash, &never)
        .expect("the unchanged run is the checkpoint's");

    let changes: [(&str, RunChange); 5] = [
        ("initial scenario", |run| {
            let mut scenario = run
                .bound_initial_scenario()
                .expect("the run binds its scenario")
                .clone();
            scenario.world.people[0].name.push('x');
            run.state.metadata.initial_scenario = Some(Arc::new(scenario));
        }),
        ("knowledge", |run| {
            let actors = &mut Arc::make_mut(&mut run.state.current.knowledge).actors;
            assert!(actors.pop_first().is_some(), "an actor knows something");
        }),
        ("plugin components", |run| {
            let record = PluginComponentRecord {
                plugin: ALL_WATCHED.name().to_owned(),
                state: StateKey::core_ingress(),
                entity: EntityRef::Person(PersonId::new(1)),
                component: "added".to_owned(),
                value: Value::Null,
            };
            let key = component_key(
                &record.plugin,
                &record.state,
                &record.entity,
                &record.component,
            );
            run.state
                .current
                .plugin_components
                .insert(Arc::new(key), Arc::new(record));
        }),
        ("domain records", |run| {
            let mut records: BTreeMap<DomainRecordRef, DomainRecord> = run
                .state
                .current
                .domain_records
                .values()
                .map(|record| (record.reference.clone(), record.clone()))
                .collect();
            records
                .values_mut()
                .next()
                .expect("the run holds records")
                .payload = serde_json::json!({ "boundary": 99 });
            run.state.current.domain_records = PersistentDomainRecordStore::from_records(records)
                .expect("the changed records build a store");
        }),
        ("decisions", |run| {
            // Not an empty log that has moved on: a snapshot leaves out a
            // decision state without controllers, tickets, or entries.
            let controller = DecisionControllerBinding::new(
                "added",
                DecisionPolicyIdentity::new(DecisionPolicyKind::Rule, "added", "1"),
                DecisionAuthority::Actor {
                    actor: PersonId::new(1),
                },
            );
            run.state.current.decisions = serde_json::from_value(serde_json::json!({
                "controllers": { "added": controller }
            }))
            .expect("a decision state with one controller");
        }),
    ];
    for (part, change) in changes {
        let mut altered = run.fork();
        change(&mut altered);
        refused(&altered, part);
    }
}

/// The order check of an initial scenario reads it in place. It must answer
/// what ordering a copy and comparing the two did.
#[test]
fn the_scenario_order_check_answers_as_ordering_a_copy_does() {
    let (mut canonical, ids) = demo_scenario();
    let world = &mut canonical.world;
    let mut government = world.governments[0].clone();
    government.id = GovernmentId::new(2);
    world.governments.push(government);
    let mut army = world.armies[0].clone();
    army.id = ArmyId::new(2);
    world.armies.push(army);
    world.letters = [1, 2]
        .map(|id| LetterCargo {
            id: LetterId::new(id),
            sender: ids.commander,
            recipient: ids.observer,
            body: "The army holds.".to_owned(),
            status: LetterStatus::HeldByPerson,
            carrier: None,
            location: None,
            delivered_at: None,
        })
        .to_vec();
    canonical.domain_records = ["first", "second"]
        .map(|id| DomainRecord {
            reference: DomainRecordRef::new("fixture.changes", "kind-00", id),
            owner: ALL_WATCHED.name().to_owned(),
            class: DomainRecordClass::Record,
            version: 1,
            lifecycle: DomainRecordLifecycle::Active,
            payload: Value::Null,
            references: Vec::new(),
        })
        .to_vec();
    canonicalize_scenario(&mut canonical);

    let changes: [(&str, bool, ScenarioChange); 16] = [
        ("canonical", true, |_| {}),
        ("entities reversed", false, |s| s.entities.reverse()),
        ("people reversed", false, |s| s.world.people.reverse()),
        ("governments reversed", false, |s| {
            s.world.governments.reverse();
        }),
        ("territories reversed", false, |s| {
            s.world.territories.reverse();
        }),
        ("routes reversed", false, |s| s.world.routes.reverse()),
        ("armies reversed", false, |s| s.world.armies.reverse()),
        ("letters reversed", false, |s| s.world.letters.reverse()),
        ("records reversed", false, |s| s.domain_records.reverse()),
        ("a repeated entity", false, |s| {
            let first = s.entities[0].clone();
            s.entities.insert(0, first);
        }),
        ("a repeated person", true, |s| {
            let first = s.world.people[0].clone();
            s.world.people.insert(0, first);
        }),
        ("a repeated record", true, |s| {
            let first = s.domain_records[0].clone();
            s.domain_records.insert(0, first);
        }),
        ("no registry over a filled world", false, |s| {
            s.entities.clear();
        }),
        ("no registry over an empty world", true, |s| {
            s.entities.clear();
            s.world = WorldSnapshot::default();
        }),
        ("a position with no x", false, |s| {
            s.world.territories[0].position.x = f32::NAN;
        }),
        ("a position with no y", false, |s| {
            s.world.territories[1].position.y = f32::NAN;
        }),
    ];
    for (label, expected, change) in changes {
        let mut scenario = canonical.clone();
        change(&mut scenario);
        let mut ordered = scenario.clone();
        canonicalize_scenario(&mut ordered);
        let unchanged = ordered == scenario;
        assert_eq!(unchanged, expected, "{label}: ordering a copy");
        assert_eq!(scenario_is_canonical(&scenario), expected, "{label}");
    }
}

/// Text a checkpoint did not write goes through the general path, which
/// accepts and refuses what it did before the direct one existed.
#[test]
fn the_direct_reading_of_the_text_accepts_and_refuses_what_the_general_one_does() {
    let (_, json, _) = saved_run();
    let tree: Value = serde_json::from_str(&json).expect("the text is JSON");
    let with_field = |json: &str, at: &str, field: &str| {
        assert!(json.contains(at));
        json.replacen(at, &format!("{at}{field}"), 1)
    };
    let cases = [
        ("the checkpoint's own text", json.clone(), true),
        ("sorted fields", tree.to_string(), true),
        (
            "indented text",
            serde_json::to_string_pretty(&tree).expect("the tree encodes"),
            true,
        ),
        ("space at the end", format!("{json}\n"), true),
        (
            "a repeated field",
            with_field(&json, "{", "\"format_version\":0,"),
            true,
        ),
        (
            "an unknown field",
            with_field(&json, "{", "\"unknown\":1,"),
            false,
        ),
        (
            "an unknown nested field",
            with_field(&json, "\"journal_end\":{", "\"unknown\":1,"),
            false,
        ),
        ("text after the end", format!("{json}{{}}"), false),
        (
            "a field of another type",
            json.replacen("\"format_version\":", "\"format_version\":-", 1),
            false,
        ),
    ];
    for (label, text, accepted) in cases {
        let general = deserialize_current_json::<ContinuationCheckpoint>(&text, LABEL);
        let direct = ContinuationCheckpoint::from_json(&text);
        assert_eq!(direct.is_ok(), accepted, "{label}");
        let same = direct == general;
        assert!(same, "{label}: the two readings differ");
        assert_eq!(
            decode_own_encoding::<ContinuationCheckpoint>(&text, &RestoreCancel::never()).is_some(),
            text == json,
            "{label}: only the checkpoint's own text is read directly"
        );
    }
}
