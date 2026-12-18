//! The archive pin hook and the archive attachment (G-140, test 15 "K").
//!
//! Registration is checked pairwise when the later plugin of a pair
//! registers, whatever the order, and on rehydration; the names are part of
//! the descriptor; only an archive's owner collects its pins, each
//! participant through a view of its own states; a participant whose owner
//! is absent is never called. The attachment's object cache stays under its
//! cap, is shared by forks, and is new for every attached provider.

#![allow(clippy::unnecessary_wraps)]

use canwu_core::{DomainRecordKind, DomainRecordRef};
use canwu_sim::{
    ArchivePinHolder, ArchivePins, BoundaryContext, BoundaryPhase, BoundaryProposal,
    BoundaryRequest, BoundarySystemContract, BoundarySystemHandler, CanwuError,
    DEFAULT_ARCHIVE_OBJECT_CACHE_BYTES, DomainRecordClass, DomainRecordSchema, ErrorCode,
    PayloadSchema, PluginArchiveObjectProvider, PluginArchivePinParticipant, PluginRegistrar,
    Simulation, SimulationPlugin, SimulationView, SystemCadence,
};
use canwu_time::SimTime;
use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

const ARCHIVE: &str = "owner/archive";
const SLOT_NAMESPACE: &str = "fixture-slot";

thread_local! {
    static COLLECTED: RefCell<Vec<canwu_sim::ArchivePinSet>> = const { RefCell::new(Vec::new()) };
    static UNOWNED_CALLS: Cell<u32> = const { Cell::new(0) };
}

/// A test plugin: each `owns` entry is one owner call, each `targets` entry
/// one participant call, each `systems` entry one boundary system.
#[derive(Clone, Copy)]
struct Fixture {
    name: &'static str,
    owns: &'static [&'static str],
    targets: &'static [&'static [&'static str]],
    handler: PluginArchivePinParticipant,
    systems: &'static [(&'static str, BoundarySystemHandler)],
    records: bool,
}

const fn fixture(name: &'static str) -> Fixture {
    Fixture {
        name,
        owns: &[],
        targets: &[],
        handler: pin_constants,
        systems: &[],
        records: false,
    }
}

impl SimulationPlugin for Fixture {
    fn name(&self) -> &str {
        self.name
    }

    fn version(&self) -> &'static str {
        "1"
    }

    fn semantic_hash(&self) -> &'static str {
        "00000000000000000000000000000000000000000000000000000000000140a1"
    }

    fn register(&self, registrar: &mut PluginRegistrar<'_>) -> Result<(), CanwuError> {
        if self.records {
            let mut schema = DomainRecordSchema::new(owner_kind(), DomainRecordClass::Record);
            schema.payload_schema = PayloadSchema::Any;
            registrar.register_record_schema(schema)?;
        }
        for archive in self.owns {
            registrar.register_archive_pin_owner(archive)?;
        }
        for targets in self.targets {
            registrar.register_archive_pin_participant(targets, self.handler)?;
        }
        for (name, handler) in self.systems {
            registrar.register_boundary_system(
                BoundarySystemContract::new(
                    *name,
                    BoundaryPhase::DomainDeltaProposal,
                    SystemCadence::Daily,
                ),
                *handler,
            )?;
        }
        Ok(())
    }
}

fn owner_kind() -> DomainRecordKind {
    DomainRecordKind::new("fixture-pin-owner", "entry")
}

/// Pins two keys, and a third when the scope slot holds what the owner's
/// boundary system put there.
fn pin_constants(view: &SimulationView<'_>, pins: &mut ArchivePins<'_>) -> Result<(), CanwuError> {
    assert_eq!(pins.archive(), ARCHIVE);
    pins.pin("key-b", "holder-1")?;
    pins.pin("key-a", "holder-2")?;
    pins.pin("key-a", "holder-1")?;
    if view
        .archive_scope_slot()
        .get(SLOT_NAMESPACE, "root")
        .is_some()
    {
        pins.pin("slot-seen", "holder-1")?;
    }
    Ok(())
}

fn pin_other(_view: &SimulationView<'_>, pins: &mut ArchivePins<'_>) -> Result<(), CanwuError> {
    if pins.archive() == ARCHIVE {
        pins.pin("key-a", "q-holder")?;
    }
    Ok(())
}

/// Reads a record kind its own plugin does not own.
fn read_owner_state(
    view: &SimulationView<'_>,
    _pins: &mut ArchivePins<'_>,
) -> Result<(), CanwuError> {
    view.domain_record(&DomainRecordRef {
        kind: owner_kind(),
        id: "x".to_owned(),
    })?;
    Ok(())
}

fn count_unowned_call(
    _view: &SimulationView<'_>,
    _pins: &mut ArchivePins<'_>,
) -> Result<(), CanwuError> {
    UNOWNED_CALLS.with(|calls| calls.set(calls.get() + 1));
    Ok(())
}

fn collect_pins(
    view: &SimulationView<'_>,
    _context: &BoundaryContext,
) -> Result<BoundaryProposal, CanwuError> {
    view.archive_scope_slot()
        .insert(SLOT_NAMESPACE, "root", Arc::new(1_u8));
    let set = view.archive_pins(ARCHIVE)?;
    COLLECTED.with(|collected| collected.borrow_mut().push(set));
    Ok(BoundaryProposal::default())
}

const OWNER: Fixture = Fixture {
    owns: &[ARCHIVE],
    records: true,
    ..fixture("owner")
};
const COLLECTING_OWNER: Fixture = Fixture {
    systems: &[("collect", collect_pins)],
    ..OWNER
};
const PARTICIPANT: Fixture = Fixture {
    targets: &[&[ARCHIVE]],
    ..fixture("p")
};

const TWO_OWNER_CALLS: Fixture = Fixture {
    owns: &["dup/a", "dup/b"],
    ..fixture("dup")
};
const TWO_PARTICIPANT_CALLS: Fixture = Fixture {
    targets: &[&["x/a"], &["x/b"]],
    ..fixture("dup")
};
const NAMED_TWICE: Fixture = Fixture {
    targets: &[&["x/a", "y/b", "x/a"]],
    ..fixture("dup")
};
const NO_TARGETS: Fixture = Fixture {
    targets: &[&[]],
    ..fixture("dup")
};
const BAD_OWNED: [Fixture; 7] = [
    Fixture {
        owns: &[""],
        ..fixture("own")
    },
    Fixture {
        owns: &[" own/x"],
        ..fixture("own")
    },
    Fixture {
        owns: &["own/x\u{7}"],
        ..fixture("own")
    },
    Fixture {
        owns: &["ownx"],
        ..fixture("own")
    },
    Fixture {
        owns: &["own/"],
        ..fixture("own")
    },
    Fixture {
        owns: &["own/x/y"],
        ..fixture("own")
    },
    Fixture {
        owns: &["other/x"],
        ..fixture("own")
    },
];
const BAD_TARGETS: [Fixture; 5] = [
    Fixture {
        targets: &[&[""]],
        ..fixture("p")
    },
    Fixture {
        targets: &[&["owner/archive "]],
        ..fixture("p")
    },
    Fixture {
        targets: &[&["ownerarchive"]],
        ..fixture("p")
    },
    Fixture {
        targets: &[&["owner/"]],
        ..fixture("p")
    },
    Fixture {
        targets: &[&["/archive"]],
        ..fixture("p")
    },
];
const CANWU: Fixture = Fixture {
    owns: &["canwu-resource/archive"],
    ..fixture("canwu")
};
const X: Fixture = Fixture {
    owns: &["x/archive"],
    ..fixture("x")
};
const Y: Fixture = Fixture {
    owns: &["x/archive"],
    ..fixture("y")
};
const MISSPELLED: Fixture = Fixture {
    targets: &[&["owner/archve"]],
    ..fixture("p")
};
const A: Fixture = Fixture {
    owns: &["a/archive"],
    ..fixture("a")
};
const AB_OWNS: Fixture = Fixture {
    owns: &["a/b/x"],
    ..fixture("a/b")
};
const AB_OTHER: Fixture = Fixture {
    owns: &["a/b/y"],
    ..fixture("a/b")
};
const ABX: Fixture = Fixture {
    targets: &[&["a/b/x"]],
    ..fixture("abx")
};
const PLAIN: Fixture = fixture("plain");
const Q: Fixture = Fixture {
    targets: &[&["zz/archive", ARCHIVE]],
    handler: pin_other,
    ..fixture("q")
};
const OWNER_ELSEWHERE: Fixture = Fixture {
    owns: &["owner/other"],
    ..OWNER
};
const ALONE: Fixture = Fixture {
    targets: &[&[ARCHIVE]],
    handler: count_unowned_call,
    ..fixture("p")
};
const Q_ONLY: Fixture = Fixture {
    targets: &[&[ARCHIVE]],
    handler: pin_other,
    ..fixture("q")
};
const BAD: Fixture = Fixture {
    targets: &[&[ARCHIVE]],
    handler: read_owner_state,
    ..fixture("r")
};
const INTRUDER: Fixture = Fixture {
    systems: &[("collect", collect_pins)],
    ..fixture("intruder")
};

/// Registers `plugins` in order on a fresh run; on a refusal, the index of
/// the plugin whose registration failed and the error.
fn register_all(plugins: &[&dyn SimulationPlugin]) -> Result<Simulation, (usize, CanwuError)> {
    let (scenario, _) = canwu_sim::demo_scenario();
    let mut simulation = Simulation::new(140, scenario).expect("the fixture run starts");
    for (index, plugin) in plugins.iter().enumerate() {
        simulation
            .register_plugin(*plugin)
            .map_err(|error| (index, error))?;
    }
    Ok(simulation)
}

fn boundary(simulation: &mut Simulation) -> Result<(), CanwuError> {
    simulation
        .settle_boundary(BoundaryRequest::at(SimTime::EPOCH).with_cadence(SystemCadence::Daily))
        .map(|_| ())
}

fn refused_at(result: Result<Simulation, (usize, CanwuError)>, index: usize) {
    match result {
        Ok(_) => panic!("registration must be refused at plugin {index}"),
        Err((at, error)) => {
            assert_eq!(at, index, "refused at the wrong registration: {error:?}");
            assert_eq!(
                error.code,
                ErrorCode::InvalidPluginRegistration,
                "{error:?}"
            );
        }
    }
}

fn permutations(
    items: &[&'static dyn SimulationPlugin],
) -> Vec<Vec<&'static dyn SimulationPlugin>> {
    if items.len() <= 1 {
        return vec![items.to_vec()];
    }
    let mut all = Vec::new();
    for index in 0..items.len() {
        let mut rest = items.to_vec();
        let first = rest.remove(index);
        for mut tail in permutations(&rest) {
            tail.insert(0, first);
            all.push(tail);
        }
    }
    all
}

#[test]
fn archive_pin_registration_refuses_malformed_names_on_one_plugin() {
    refused_at(register_all(&[&TWO_OWNER_CALLS]), 0);
    refused_at(register_all(&[&TWO_PARTICIPANT_CALLS]), 0);
    refused_at(register_all(&[&NAMED_TWICE]), 0);
    refused_at(register_all(&[&NO_TARGETS]), 0);
    for plugin in &BAD_OWNED {
        refused_at(register_all(&[plugin]), 0);
    }
    for plugin in &BAD_TARGETS {
        refused_at(register_all(&[plugin]), 0);
    }
    // Plugin `canwu` cannot own `canwu-resource/archive`: the name must start
    // with "canwu/".
    refused_at(register_all(&[&CANWU]), 0);
}

#[test]
fn archive_pin_names_are_checked_pairwise_in_every_order() {
    // Two owners of one archive, both orders: the second is refused, as the
    // name is not its own.
    refused_at(register_all(&[&X, &Y]), 1);
    refused_at(register_all(&[&Y, &X]), 0);

    // A misspelled suffix while the owner is registered: refused at the
    // later member's registration, either order.
    refused_at(register_all(&[&OWNER, &MISSPELLED]), 1);
    refused_at(register_all(&[&MISSPELLED, &OWNER]), 1);

    // Plugins `a` and `a/b`: `a/b/x` is checked only against `a/b`, in all
    // six orders.
    for order in permutations(&[&A, &AB_OWNS, &ABX]) {
        let simulation = register_all(&order).unwrap_or_else(|(at, error)| {
            panic!("a/b owns a/b/x, yet registration {at} failed: {error:?}")
        });
        assert!(simulation.unowned_archive_pin_targets().is_empty());
    }
    for order in permutations(&[&A, &AB_OTHER, &ABX]) {
        let later = order
            .iter()
            .enumerate()
            .filter(|(_, plugin)| matches!(plugin.name(), "a/b" | "abx"))
            .map(|(index, _)| index)
            .max()
            .expect("both members are listed");
        refused_at(register_all(&order), later);
    }
}

#[test]
fn archive_pin_registration_is_checked_and_part_of_the_descriptor() {
    // The descriptor carries the names; plugins that use neither keep their
    // bytes.
    let simulation =
        register_all(&[&OWNER, &PARTICIPANT, &Q, &PLAIN]).expect("the pin plugins register");
    let descriptors = simulation
        .plugin_descriptors()
        .map(|descriptor| {
            (
                descriptor.name.clone(),
                serde_json::to_value(descriptor).expect("descriptors serialize"),
            )
        })
        .collect::<BTreeMap<_, _>>();
    assert_eq!(descriptors["owner"]["archive_pin_owner"], ARCHIVE);
    assert!(descriptors["owner"].get("archive_pin_targets").is_none());
    assert_eq!(
        descriptors["q"]["archive_pin_targets"],
        serde_json::json!([ARCHIVE, "zz/archive"])
    );
    assert!(descriptors["q"].get("archive_pin_owner").is_none());
    for key in ["archive_pin_owner", "archive_pin_targets"] {
        assert!(descriptors["plain"].get(key).is_none());
    }
    assert_eq!(
        simulation.unowned_archive_pin_targets(),
        BTreeSet::from([("q".to_owned(), "zz/archive".to_owned())])
    );

    // A restore whose plugin set drops the participant is refused.
    let snapshot = simulation.snapshot();
    let dropped = Simulation::from_snapshot_with_plugins(snapshot.clone(), &[&OWNER, &Q, &PLAIN])
        .err()
        .expect("a restore without the participant is refused");
    assert_eq!(dropped.code, ErrorCode::PluginNotActive);
    Simulation::from_snapshot_with_plugins(snapshot.clone(), &[&PLAIN, &Q, &PARTICIPANT, &OWNER])
        .expect("the full plugin set restores, in any order");

    // Rehydration runs the same pairwise check: the owner coming back owning
    // another name is refused at its registration, after the participant.
    let rehydrated = Simulation::from_snapshot_with_plugins(
        snapshot,
        &[&PARTICIPANT, &Q, &OWNER_ELSEWHERE, &PLAIN],
    )
    .err()
    .expect("the owner's new name is refused");
    assert_eq!(rehydrated.code, ErrorCode::InvalidPluginRegistration);
}

#[test]
fn a_participant_without_its_owner_is_accepted_and_never_called() {
    let mut simulation = register_all(&[&ALONE]).expect("a participant activates alone");
    boundary(&mut simulation).expect("a boundary settles without the owner");
    let restored = Simulation::from_snapshot_with_plugins(simulation.snapshot(), &[&ALONE])
        .expect("the run restores alone");
    assert_eq!(UNOWNED_CALLS.with(Cell::get), 0);
    assert_eq!(
        restored.unowned_archive_pin_targets(),
        BTreeSet::from([("p".to_owned(), ARCHIVE.to_owned())])
    );
    let error = simulation
        .archive_pins(ARCHIVE)
        .expect_err("no owner, no pins");
    assert_eq!(error.code, ErrorCode::InvalidInput);
    assert!(error.message.contains(ARCHIVE), "{error:?}");
}

#[test]
fn only_the_owner_collects_pins_through_scoped_participant_views() {
    let mut simulation = register_all(&[&Q_ONLY, &COLLECTING_OWNER, &PARTICIPANT])
        .expect("the pin plugins register");
    boundary(&mut simulation).expect("the owner collects in its boundary system");
    let collected = COLLECTED
        .with(|collected| collected.borrow_mut().pop())
        .expect("the owner's system collected");
    let holder = |plugin: &str, holder: &str| ArchivePinHolder {
        plugin: plugin.to_owned(),
        holder: holder.to_owned(),
    };
    assert_eq!(collected.archive, ARCHIVE);
    assert_eq!(
        collected.pins,
        BTreeMap::from([
            (
                "key-a".to_owned(),
                BTreeSet::from([
                    holder("p", "holder-1"),
                    holder("p", "holder-2"),
                    holder("q", "q-holder"),
                ]),
            ),
            (
                "key-b".to_owned(),
                BTreeSet::from([holder("p", "holder-1")])
            ),
            // The participant runs in the boundary's scope slot.
            (
                "slot-seen".to_owned(),
                BTreeSet::from([holder("p", "holder-1")])
            ),
        ])
    );
    // A host read has its own, fresh scope.
    let host = simulation
        .archive_pins(ARCHIVE)
        .expect("the host reads the pins");
    let mut expected = collected;
    expected.pins.remove("slot-seen");
    assert_eq!(host, expected);

    // A participant reading another plugin's state is refused, from the
    // host read and from the owner's boundary.
    let simulation = register_all(&[&OWNER, &BAD]).expect("the plugins register");
    assert_eq!(
        simulation
            .archive_pins(ARCHIVE)
            .expect_err("undeclared read")
            .code,
        ErrorCode::UndeclaredStateRead
    );
    let mut simulation = register_all(&[&COLLECTING_OWNER, &BAD]).expect("the plugins register");
    assert_eq!(
        boundary(&mut simulation).expect_err("undeclared read").code,
        ErrorCode::UndeclaredStateRead
    );

    // A system of another plugin cannot collect the owner's pins.
    let mut simulation =
        register_all(&[&OWNER, &PARTICIPANT, &INTRUDER]).expect("the plugins register");
    assert_eq!(
        boundary(&mut simulation).expect_err("not the owner").code,
        ErrorCode::UndeclaredStateRead
    );
}

/// Serves one fixed object.
struct Store;

impl PluginArchiveObjectProvider for Store {
    fn load_plugin_archive_object(
        &self,
        namespace: &str,
        object_id: &str,
    ) -> Result<Option<Vec<u8>>, CanwuError> {
        Ok((namespace == "ns" && object_id == "known").then(|| vec![7]))
    }
}

#[test]
fn the_object_cache_is_per_attachment_shared_by_forks_and_capped() {
    let mut simulation = register_all(&[]).expect("the run starts");
    assert!(
        simulation.archive_object_cache().is_none(),
        "no store attached"
    );

    simulation.set_plugin_archive_object_provider(Arc::new(Store));
    let handle = simulation
        .archive_object_cache()
        .expect("a store is attached");
    assert_eq!(
        handle.load_object("ns", "known").expect("loads"),
        Some(vec![7])
    );
    let cache = handle.cache();
    assert!(cache.is_empty());
    assert_eq!(cache.cap_bytes(), DEFAULT_ARCHIVE_OBJECT_CACHE_BYTES);

    simulation.set_archive_object_cache_bytes(100);
    for index in 0..10_u8 {
        cache.insert("ns", &format!("page-{index}"), Arc::new(index), 40);
        assert!(cache.cached_bytes() <= cache.cap_bytes());
        // Keep the newest page referenced.
        assert!(cache.get("ns", &format!("page-{index}")).is_some());
    }
    assert_eq!(cache.len(), 2);
    cache.insert("ns", "huge", Arc::new(()), 101);
    assert!(cache.get("ns", "huge").is_none(), "larger than the cap");
    let value = cache.get("ns", "page-9").expect("the newest page stays");
    assert_eq!(value.downcast_ref::<u8>(), Some(&9));

    // A fork shares the attachment: its cap is the parent's.
    let mut fork = simulation.fork();
    fork.set_archive_object_cache_bytes(50);
    assert_eq!(cache.cap_bytes(), 50);
    assert!(cache.cached_bytes() <= 50);
    assert_eq!(
        simulation
            .archive_object_cache()
            .expect("still attached")
            .cache()
            .cap_bytes(),
        50
    );

    // A new provider gets a new, empty cache at the default cap; the old
    // handle keeps the old one.
    simulation.set_plugin_archive_object_provider(Arc::new(Store));
    let fresh = simulation
        .archive_object_cache()
        .expect("a store is attached");
    assert!(fresh.cache().is_empty());
    assert_eq!(
        fresh.cache().cap_bytes(),
        DEFAULT_ARCHIVE_OBJECT_CACHE_BYTES
    );
    assert!(!cache.is_empty());
    assert_eq!(
        fork.archive_object_cache()
            .expect("attached")
            .cache()
            .cap_bytes(),
        50
    );
}
