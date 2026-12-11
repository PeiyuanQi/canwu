//! A scope binding installed in a running campaign (G-124).
//!
//! `FiscalAction::InstallScope` adds a scope with an empty ledger under the
//! office of its institution, as `FiscalState::add_scope` adds one to an
//! authored state, admitted only under an authority binding of that
//! institution. The installed scope is assessed and collected on its own
//! ledger; it makes its region's jurisdiction and index when the region had
//! no scope, and moves the rows of the observers of its office, whose reports
//! are published again. An ID already bound is refused with a recorded
//! reason, and a refused install keeps nothing it would have changed. A save
//! taken after the install continues as the uninterrupted run, and a replay
//! of the same inputs gives the same digests. An install whose ID sorts last
//! rewrites no other ledger; one on a full index page carries the page's last
//! scope to the next page. An action on the new scope waits for the boundary
//! after the install: in the install's own boundary admission refuses it.

mod support;

use canwu_api::{Canwu, CompactedCanwu, EntityRef, PersonId, ResourceId, SimulationGranularity};
use canwu_fiscal::{
    FISCAL_INDEX_PAGE_SCOPES, FISCAL_SCOPE_ALREADY_BOUND, FiscalAction, FiscalActionDisposition,
    FiscalActionTarget, FiscalAdoptionStage, FiscalExecutionEvidence, FiscalExecutionKind,
    FiscalIndexOwner, FiscalIndexPage, FiscalMechanism, FiscalPaymentForm,
    FiscalReceiptDisposition, FiscalScopeBinding, FiscalState, enqueue_execution_receipts,
    fiscal_office_key, fiscal_office_reference,
};
use std::collections::{BTreeMap, BTreeSet};
use support::{
    Draft, Fixture, GRANARY_AUTHORITY, GRANARY_PRINCIPAL, GRANARY_SCOPE, PRINCIPAL, RULE,
    TREASURY_AUTHORITY, admission_rejection, assessment, base_state, catalog_with_regions, draft,
    enqueue_batches, enqueue_tick, fiscal_record_versions, fiscal_report, fiscal_state, granary,
    ledger_revision, observer_binding, outcome, receipt_packet, record_results, refusals,
    scenario_from_records, sealed_fiscal_state, settle, submit, submit_sealed, target_revision,
    treasury, treasury_scope,
};

const CYCLE: &str = "2026";
/// The captured county's scope: it sorts before the granary's authored
/// scope, so installing it moves that scope down one rank.
const CAPTURED: &str = "scope.captured.county";
/// A treasury scope that sorts before every authored treasury scope.
const CAPTURED_TREASURY: &str = "scope.captured.treasury";
const OBSERVER_OF_BOTH: &str = "observer.granary";
/// A catalog region no authored scope uses.
const SECOND_REGION: &str = "region.b";
/// The reason admission refuses an action on a scope that has no ledger.
const SCOPE_UNAVAILABLE: &str = "fiscal action scope is unavailable";

/// The base state with an observer that sees both offices, so that an
/// install under either office lays its rows out again, and a catalog with
/// a region no scope uses yet, after `configure`.
fn campaign_with(fixture: &Fixture, configure: impl FnOnce(&mut FiscalState)) -> Canwu {
    let catalog = catalog_with_regions(&[SECOND_REGION]);
    let mut state = base_state();
    state.add_observer(observer_binding(
        OBSERVER_OF_BOTH,
        GRANARY_PRINCIPAL,
        BTreeSet::from([treasury(), granary()]),
    ));
    configure(&mut state);
    let records = state.into_records(&catalog).expect("fiscal records");
    fixture.runtime(scenario_from_records(
        catalog.into_record().expect("catalog record"),
        records,
    ))
}

fn campaign(fixture: &Fixture) -> Canwu {
    campaign_with(fixture, |_| {})
}

/// The padding scope `index` of the granary: with its authored scope, the
/// first [`FISCAL_INDEX_PAGE_SCOPES`] of them fill its office's first index
/// page, and its region's.
fn pad(index: usize) -> String {
    format!("scope.granary.pad.{index:04}")
}

/// The campaign with the granary's office index one full page long.
fn full_page_campaign(fixture: &Fixture) -> Canwu {
    campaign_with(fixture, |state| {
        for index in 0..FISCAL_INDEX_PAGE_SCOPES - 1 {
            state.add_scope(binding(&pad(index), granary(), "region.a"));
        }
    })
}

fn binding(id: &str, institution: EntityRef, region: &str) -> FiscalScopeBinding {
    FiscalScopeBinding {
        id: id.to_owned(),
        institution,
        jurisdiction_id: region.to_owned(),
        subject_scope: "registered_land".to_owned(),
        mechanism: FiscalMechanism::LandTax,
        authoritative_granularity: SimulationGranularity::Aggregate,
    }
}

fn captured_binding(id: &str) -> FiscalScopeBinding {
    binding(id, granary(), "region.a")
}

fn install(action_id: &str, authority: &str, binding: FiscalScopeBinding) -> Draft {
    draft(action_id, authority, FiscalAction::InstallScope { binding })
}

/// Adopts the fixture's rule as implemented on the granary's `scope`. An
/// installed scope starts with an empty ledger, with no adoption, and an
/// assessment needs its rule operational in its scope.
fn adoption(action_id: &str, scope: &str) -> Draft {
    draft(
        action_id,
        GRANARY_AUTHORITY,
        FiscalAction::ChangeAdoption {
            adoption_id: scope.replacen("scope", "adopt", 1),
            rule_id: RULE.to_owned(),
            scope_binding_id: scope.to_owned(),
            stage: FiscalAdoptionStage::Implemented,
        },
    )
}

/// A collection of `quantity` from the principal into the granary.
fn granary_collection(action_id: &str, scope: &str, assessment: &str, request: &str) -> Draft {
    draft(
        action_id,
        GRANARY_AUTHORITY,
        FiscalAction::AuthorizeExecution {
            request_id: request.to_owned(),
            scope_binding_id: scope.to_owned(),
            assessment_id: assessment.to_owned(),
            kind: FiscalExecutionKind::Collect,
            quantity: 40,
            unit: "grain".to_owned(),
            resource: ResourceId::new(1),
            source: EntityRef::Person(PRINCIPAL),
            target: granary(),
            purpose: "captured county collection".to_owned(),
        },
    )
}

fn granary_claim(id: &str, scope: &str, request: &str) -> FiscalExecutionEvidence {
    FiscalExecutionEvidence {
        id: id.to_owned(),
        external_operation_id: format!("operation.{id}"),
        scope_binding_id: scope.to_owned(),
        request_id: request.to_owned(),
        quantity: 40,
        parts: Vec::new(),
        unit: "grain".to_owned(),
        payment_form: FiscalPaymentForm::Grain,
        execution_kind: FiscalExecutionKind::Collect,
        resource: ResourceId::new(1),
        source: EntityRef::Person(PRINCIPAL),
        target: granary(),
        disposition: FiscalReceiptDisposition::Fulfilled,
    }
}

fn applied(canwu: &Canwu, action_id: &str) -> bool {
    outcome(canwu, action_id)
        .is_some_and(|settled| settled.disposition == FiscalActionDisposition::Applied)
}

/// Installs the captured scope under the granary, mid-campaign: after the
/// treasury has already assessed one of its own scopes.
fn install_mid_campaign(canwu: &mut Canwu) {
    submit(
        canwu,
        vec![(
            PRINCIPAL,
            assessment(
                "treasury.assess",
                TREASURY_AUTHORITY,
                &treasury_scope(0),
                CYCLE,
            ),
        )],
    );
    assert!(applied(canwu, "treasury.assess"));
    submit(
        canwu,
        vec![(
            GRANARY_PRINCIPAL,
            install("install", GRANARY_AUTHORITY, captured_binding(CAPTURED)),
        )],
    );
    assert!(applied(canwu, "install"), "{:?}", outcome(canwu, "install"));
}

/// Adopts the rule on the captured scope, assesses it, authorizes a
/// collection against it, and settles one receipt of the collection.
fn assess_and_collect(canwu: &mut Canwu) {
    submit(
        canwu,
        vec![(GRANARY_PRINCIPAL, adoption("captured.adopt", CAPTURED))],
    );
    assert!(applied(canwu, "captured.adopt"));
    submit(
        canwu,
        vec![(
            GRANARY_PRINCIPAL,
            assessment("captured.assess", GRANARY_AUTHORITY, CAPTURED, CYCLE),
        )],
    );
    assert!(applied(canwu, "captured.assess"));
    submit(
        canwu,
        vec![(
            GRANARY_PRINCIPAL,
            granary_collection(
                "captured.collect",
                CAPTURED,
                "captured.assess.assessment",
                "captured.request",
            ),
        )],
    );
    assert!(applied(canwu, "captured.collect"));
    let evidence = record_results(
        canwu,
        &[(
            false,
            granary_claim("captured.result", CAPTURED, "captured.request"),
        )],
    );
    let now = canwu.time();
    enqueue_execution_receipts(
        canwu,
        now,
        &[receipt_packet(
            "captured.receipt",
            CAPTURED,
            "captured.request",
            evidence,
        )],
    )
    .expect("the receipt");
    settle(canwu);
    assert!(refusals(canwu).is_empty(), "{:#?}", refusals(canwu));
}

/// Whether the scope's ledger holds the receipt, hot or settled.
fn holds_receipt(state: &FiscalState, scope: &str) -> bool {
    let ledger = state.ledger(scope).expect("the ledger");
    ledger
        .books
        .get(CYCLE)
        .is_some_and(|book| book.execution_receipts.contains_key("captured.receipt"))
        || state
            .settled_execution(scope, "captured.request")
            .is_some_and(|entry| entry.receipts.contains_key("captured.receipt"))
}

/// The version of each fiscal record of `kind`, by record ID.
fn versions_of(canwu: &Canwu, kind: &str) -> BTreeMap<String, u64> {
    canwu
        .domain_records()
        .filter(|record| {
            record.reference.kind.namespace == "canwu.fiscal" && record.reference.kind.name == kind
        })
        .map(|record| (record.reference.id.clone(), record.version))
        .collect()
}

/// Page `page` of one scope index, with its record's version; `None` when
/// the index has no such page.
fn index_page(canwu: &Canwu, owner: &FiscalIndexOwner, page: u32) -> Option<(u64, Vec<String>)> {
    let id = owner.page_id(page);
    canwu
        .domain_records()
        .find(|record| {
            record.reference.kind.namespace == "canwu.fiscal"
                && record.reference.kind.name == "index"
                && record.reference.id == id
        })
        .map(|record| {
            let decoded: FiscalIndexPage =
                serde_json::from_value(record.payload.clone()).expect("an index page");
            (record.version, decoded.scopes)
        })
}

/// The row of `scope`'s fact for the cycle in the report `actor` holds.
fn report_row(canwu: &Canwu, actor: PersonId, scope: &str) -> u32 {
    let report = fiscal_report(canwu, actor);
    let fact = report
        .projection
        .facts
        .values()
        .find(|fact| fact.scope_binding_id == scope && fact.accounting_cycle_id == CYCLE)
        .expect("the scope's fact");
    fact.id
        .split(':')
        .nth(1)
        .and_then(|row| row.parse().ok())
        .expect("a fact label of cycle, row, and place")
}

/// Where the granary's block begins among the rows of the observer of both
/// offices.
fn granary_first_row(state: &FiscalState) -> u32 {
    state
        .office(&granary())
        .expect("the granary's office")
        .observers
        .get(OBSERVER_OF_BOTH)
        .expect("the observer of both offices")
        .first_row
}

/// (a) A scope installed mid-campaign under the second office opens an
/// assessment and collects it, the receipt on its own ledger and on no
/// other; the office, the region, the root, and the observer that sees the
/// office count it, and the records stay the partition of a valid state. A
/// treasury scope ranked first moves the granary's rows of the observer of
/// both offices, whose report shows the treasury's assessed scope one row
/// lower; a scope in a region no scope used makes the region's jurisdiction
/// and its index.
#[test]
#[allow(clippy::too_many_lines)]
fn a_scope_installed_under_a_second_office_assesses_and_collects() {
    let fixture = Fixture::new();
    let mut canwu = campaign(&fixture);
    let before = fiscal_state(&canwu);
    install_mid_campaign(&mut canwu);

    // The install made an empty ledger at revision 1, ranked before the
    // granary's authored scope, which moved down one rank.
    let installed = fiscal_state(&canwu);
    let ledger = installed.ledger(CAPTURED).expect("the installed ledger");
    assert_eq!(ledger.revision, 1);
    assert!(ledger.books.is_empty());
    assert_eq!(ledger.rank, 0);
    assert_eq!(installed.ledger(GRANARY_SCOPE).expect("granary").rank, 1);
    assert_eq!(
        installed.office(&granary()).expect("office").scope_count,
        before.office(&granary()).expect("office").scope_count + 1
    );
    assert_eq!(installed.root.scope_count, before.root.scope_count + 1);
    assert_eq!(
        installed
            .jurisdiction("region.a")
            .expect("region")
            .scope_count,
        before.jurisdiction("region.a").expect("region").scope_count + 1
    );

    // The treasury's scope ranked first moves the granary's block of the
    // observer's rows down one, and the observer's report, published again,
    // shows the treasury's assessed scope one row lower.
    assert_eq!(report_row(&canwu, GRANARY_PRINCIPAL, &treasury_scope(0)), 0);
    submit(
        &mut canwu,
        vec![(
            PRINCIPAL,
            install(
                "install.treasury",
                TREASURY_AUTHORITY,
                binding(CAPTURED_TREASURY, treasury(), "region.a"),
            ),
        )],
    );
    assert!(applied(&canwu, "install.treasury"));
    let moved = fiscal_state(&canwu);
    assert_eq!(granary_first_row(&moved), granary_first_row(&installed) + 1);
    assert_eq!(moved.ledger(&treasury_scope(0)).expect("treasury").rank, 1);
    assert_eq!(report_row(&canwu, GRANARY_PRINCIPAL, &treasury_scope(0)), 1);

    // A scope in a region no scope used makes the region's jurisdiction and
    // the first page of its index.
    let second = "scope.granary.second";
    assert!(before.jurisdiction(SECOND_REGION).is_none());
    submit(
        &mut canwu,
        vec![(
            GRANARY_PRINCIPAL,
            install(
                "install.second",
                GRANARY_AUTHORITY,
                binding(second, granary(), SECOND_REGION),
            ),
        )],
    );
    assert!(applied(&canwu, "install.second"));
    let state = fiscal_state(&canwu);
    let jurisdiction = state
        .jurisdiction(SECOND_REGION)
        .expect("the new jurisdiction");
    assert_eq!(jurisdiction.scope_count, 1);
    assert_eq!(
        index_page(
            &canwu,
            &FiscalIndexOwner::Jurisdiction(SECOND_REGION.to_owned()),
            0
        )
        .map(|(_, scopes)| scopes),
        Some(vec![second.to_owned()])
    );

    assess_and_collect(&mut canwu);
    let state = fiscal_state(&canwu);
    assert!(holds_receipt(&state, CAPTURED));
    let book = &state.ledger(CAPTURED).expect("ledger").books[CYCLE];
    assert!(book.assessments.contains_key("captured.assess.assessment"));
    // No other ledger holds the receipt, and the granary's authored scope
    // was never assessed.
    for scope in state.ledgers.keys().filter(|scope| *scope != CAPTURED) {
        assert!(!holds_receipt(&state, scope), "{scope}");
    }
    assert!(
        state
            .ledger(GRANARY_SCOPE)
            .expect("granary")
            .books
            .is_empty()
    );
}

/// (b) A second install of an ID already bound, whether installed or
/// authored, is settled as a rejection with its reason, and changes nothing
/// but its target's outcome ring and revision. An install under an
/// authority binding of another institution is refused at admission.
#[test]
fn a_second_install_of_the_same_id_is_refused_with_a_reason() {
    let fixture = Fixture::new();
    let mut canwu = campaign(&fixture);
    install_mid_campaign(&mut canwu);
    let ledgers = fiscal_state(&canwu).ledgers;
    let office = FiscalActionTarget::Office(granary());
    let revision = target_revision(&canwu, &office);

    submit(
        &mut canwu,
        vec![
            (
                GRANARY_PRINCIPAL,
                install(
                    "install.again",
                    GRANARY_AUTHORITY,
                    captured_binding(CAPTURED),
                ),
            ),
            (
                GRANARY_PRINCIPAL,
                install(
                    "install.authored",
                    GRANARY_AUTHORITY,
                    captured_binding(GRANARY_SCOPE),
                ),
            ),
            // The treasury's principal, under the treasury's binding, cannot
            // put a scope into the granary's office.
            (
                PRINCIPAL,
                install(
                    "install.foreign",
                    TREASURY_AUTHORITY,
                    captured_binding("scope.captured.foreign"),
                ),
            ),
        ],
    );
    for action_id in ["install.again", "install.authored"] {
        let settled = outcome(&canwu, action_id).expect("a settled outcome");
        assert_eq!(settled.disposition, FiscalActionDisposition::Rejected);
        assert!(
            settled.reason.contains(FISCAL_SCOPE_ALREADY_BOUND),
            "{}",
            settled.reason
        );
    }
    let error = admission_rejection(&canwu, "install.foreign").expect("refused at admission");
    assert!(
        error
            .message
            .contains("installed only under an authority binding of its own institution"),
        "{}",
        error.message
    );
    assert!(outcome(&canwu, "install.foreign").is_none());
    let state = fiscal_state(&canwu);
    assert!(state.ledger("scope.captured.foreign").is_none());
    assert_eq!(state.ledgers, ledgers);
    assert_eq!(target_revision(&canwu, &office), revision + 2);
}

/// (c) A continuation save taken after the install restores with the scope
/// and its ledger, and the restored run continues, assessing the installed
/// scope, exactly as the uninterrupted one.
#[test]
fn a_save_after_the_install_keeps_the_scope_and_its_ledger() {
    let fixture = Fixture::new();
    let plugins = fixture.plugins();
    let mut base = campaign(&fixture);
    install_mid_campaign(&mut base);

    let (checkpoint, hash) = base
        .continuation_checkpoint()
        .expect("a continuation checkpoint");
    let mut continued =
        CompactedCanwu::from_continuation_checkpoint_verified(checkpoint, &hash, &plugins)
            .expect("the save after an install restores");
    assert_eq!(continued.checkpoint_hash(), base.checkpoint_hash());
    let restored = sealed_fiscal_state(&continued);
    let state = fiscal_state(&base);
    assert_eq!(restored.ledger(CAPTURED), state.ledger(CAPTURED));
    assert_eq!(restored.office(&granary()), state.office(&granary()));
    assert_eq!(restored.root, state.root);

    let adopt = || vec![(GRANARY_PRINCIPAL, adoption("captured.adopt", CAPTURED))];
    let assess = || {
        vec![(
            GRANARY_PRINCIPAL,
            assessment("captured.assess", GRANARY_AUTHORITY, CAPTURED, CYCLE),
        )]
    };
    submit(&mut base, adopt());
    assert!(applied(&base, "captured.adopt"));
    submit(&mut base, assess());
    assert!(applied(&base, "captured.assess"));
    submit_sealed(&mut continued, adopt());
    submit_sealed(&mut continued, assess());
    assert_eq!(continued.checkpoint_hash(), base.checkpoint_hash());
    assert_eq!(
        continued.authoritative_state_hash().expect("state hash"),
        base.authoritative_state_hash().expect("state hash")
    );
    assert_eq!(
        sealed_fiscal_state(&continued).ledger(CAPTURED),
        fiscal_state(&base).ledger(CAPTURED)
    );
}

/// (d) The same inputs, run twice, give the same digests; the run restores
/// from its snapshot and replays from its journal to the same snapshot.
#[test]
fn a_replay_of_the_same_inputs_gives_the_same_digests() {
    let fixture = Fixture::new();
    let run = || {
        let mut canwu = campaign(&fixture);
        install_mid_campaign(&mut canwu);
        assess_and_collect(&mut canwu);
        canwu
    };
    let first = run();
    let second = run();
    assert_eq!(first.checkpoint_hash(), second.checkpoint_hash());
    assert_eq!(
        first.authoritative_state_hash().expect("state hash"),
        second.authoritative_state_hash().expect("state hash")
    );
    fixture.assert_restore_and_replay(&first);
}

/// (e) An install whose ID sorts after every scope of its office rewrites
/// no other ledger: it is ranked last, the office's full first index page
/// is left as it was, and the scope opens the next page. In its region it
/// joins the page it sorts into, and the pages before it are left as they
/// were.
#[test]
fn an_install_whose_id_sorts_last_rewrites_no_other_ledger() {
    const LAST: &str = "scope.granary.zz";
    let fixture = Fixture::new();
    let mut canwu = full_page_campaign(&fixture);
    let office = FiscalIndexOwner::Office(fiscal_office_key(&granary()));
    let region = FiscalIndexOwner::Jurisdiction("region.a".to_owned());
    let ledgers = versions_of(&canwu, "ledger");
    let office_first = index_page(&canwu, &office, 0).expect("the office's first page");
    assert_eq!(office_first.1.len(), FISCAL_INDEX_PAGE_SCOPES);
    assert!(index_page(&canwu, &office, 1).is_none());
    // The region lists the granary's scopes, then the treasury's.
    let region_first = index_page(&canwu, &region, 0).expect("the region's first page");
    assert_eq!(
        region_first.1.last(),
        Some(&pad(FISCAL_INDEX_PAGE_SCOPES - 2))
    );

    submit(
        &mut canwu,
        vec![(
            GRANARY_PRINCIPAL,
            install("install.last", GRANARY_AUTHORITY, captured_binding(LAST)),
        )],
    );
    assert!(applied(&canwu, "install.last"));

    let mut written = versions_of(&canwu, "ledger");
    assert!(written.remove(LAST).is_some());
    assert_eq!(written, ledgers);
    let state = fiscal_state(&canwu);
    assert_eq!(
        usize::try_from(state.ledger(LAST).expect("the installed ledger").rank),
        Ok(FISCAL_INDEX_PAGE_SCOPES)
    );
    assert_eq!(index_page(&canwu, &office, 0), Some(office_first));
    assert_eq!(
        index_page(&canwu, &office, 1).map(|(_, scopes)| scopes),
        Some(vec![LAST.to_owned()])
    );
    assert_eq!(index_page(&canwu, &region, 0), Some(region_first));
    assert_eq!(
        index_page(&canwu, &region, 1).and_then(|(_, scopes)| scopes.first().cloned()),
        Some(LAST.to_owned())
    );
}

/// An install near the start of a full index page carries the page's last
/// scope to a new page of its office's index, and to the next page of its
/// region's, and every scope after it moves down one rank; the records stay
/// the partition of the state.
#[test]
fn an_install_on_a_full_index_page_carries_its_last_scope_to_the_next_page() {
    const EARLY: &str = "scope.granary.00";
    let fixture = Fixture::new();
    let mut canwu = full_page_campaign(&fixture);
    let office = FiscalIndexOwner::Office(fiscal_office_key(&granary()));
    let region = FiscalIndexOwner::Jurisdiction("region.a".to_owned());
    let carried = pad(FISCAL_INDEX_PAGE_SCOPES - 2);

    submit(
        &mut canwu,
        vec![(
            GRANARY_PRINCIPAL,
            install("install.early", GRANARY_AUTHORITY, captured_binding(EARLY)),
        )],
    );
    assert!(applied(&canwu, "install.early"));

    // `fiscal_state` audits every page against the state's partition.
    let state = fiscal_state(&canwu);
    assert_eq!(state.ledger(EARLY).expect("the installed ledger").rank, 1);
    assert_eq!(
        usize::try_from(state.ledger(&carried).expect("the carried scope").rank),
        Ok(FISCAL_INDEX_PAGE_SCOPES)
    );
    let (_, first) = index_page(&canwu, &office, 0).expect("the office's first page");
    assert_eq!(first.len(), FISCAL_INDEX_PAGE_SCOPES);
    assert_eq!(first[..2], [GRANARY_SCOPE.to_owned(), EARLY.to_owned()]);
    assert_eq!(
        index_page(&canwu, &office, 1).map(|(_, scopes)| scopes),
        Some(vec![carried.clone()])
    );
    assert_eq!(
        index_page(&canwu, &region, 1).and_then(|(_, scopes)| scopes.first().cloned()),
        Some(carried)
    );
}

/// An action on the new scope waits for the boundary after the install.
/// Carried in one batch with the install, it refuses the whole batch at
/// admission, the install included. Sent as its own command in the
/// install's boundary, it is refused at admission, which reads the records
/// as they stood before the install settled, and the install still
/// settles. In the boundary after, against the new ledger's revision 1, an
/// action on it (the adoption its assessment needs) is applied, and the
/// assessment is applied after that.
#[test]
fn an_action_on_the_new_scope_waits_for_the_boundary_after_the_install() {
    let fixture = Fixture::new();
    let mut canwu = campaign(&fixture);

    enqueue_batches(
        &mut canwu,
        vec![
            (
                GRANARY_PRINCIPAL,
                install(
                    "batch.install",
                    GRANARY_AUTHORITY,
                    captured_binding(CAPTURED),
                ),
            ),
            (
                GRANARY_PRINCIPAL,
                assessment("batch.assess", GRANARY_AUTHORITY, CAPTURED, CYCLE),
            ),
        ],
    );
    settle(&mut canwu);
    let error = admission_rejection(&canwu, "batch.install").expect("the batch is refused");
    assert!(
        error.message.starts_with("entry 1: ") && error.message.contains(SCOPE_UNAVAILABLE),
        "{}",
        error.message
    );
    assert!(outcome(&canwu, "batch.install").is_none());
    assert!(fiscal_state(&canwu).ledger(CAPTURED).is_none());

    submit(
        &mut canwu,
        vec![
            (
                GRANARY_PRINCIPAL,
                install("install", GRANARY_AUTHORITY, captured_binding(CAPTURED)),
            ),
            (
                GRANARY_PRINCIPAL,
                assessment("captured.assess", GRANARY_AUTHORITY, CAPTURED, CYCLE),
            ),
        ],
    );
    assert!(applied(&canwu, "install"));
    let error = admission_rejection(&canwu, "captured.assess").expect("refused at admission");
    assert!(
        error.message.contains(SCOPE_UNAVAILABLE),
        "{}",
        error.message
    );
    assert!(outcome(&canwu, "captured.assess").is_none());
    assert!(
        fiscal_state(&canwu)
            .ledger(CAPTURED)
            .expect("the installed ledger")
            .books
            .is_empty()
    );

    assert_eq!(ledger_revision(&canwu, CAPTURED), 1);
    submit(
        &mut canwu,
        vec![(
            GRANARY_PRINCIPAL,
            adoption("captured.adopt.after", CAPTURED),
        )],
    );
    assert!(applied(&canwu, "captured.adopt.after"));
    submit(
        &mut canwu,
        vec![(
            GRANARY_PRINCIPAL,
            assessment("captured.assess.after", GRANARY_AUTHORITY, CAPTURED, CYCLE),
        )],
    );
    assert!(applied(&canwu, "captured.assess.after"));
}

/// An install refused at settlement keeps nothing it would have changed:
/// no ledger, no index page, no jurisdiction, no re-ranked scope, and no
/// observer row; only its office's record moves, for the outcome on its
/// ring. The install below is built whole on settlement's copy (ranked
/// before the granary's authored scope, in a region of its own, with the
/// observers' rows laid out again) before the ledger check refuses its
/// region, which the catalog does not have.
#[test]
fn a_refused_install_leaves_no_index_page_ledger_or_observer_row_behind() {
    const NOWHERE: &str = "scope.captured.nowhere";
    const UNKNOWN_REGION: &str = "region.unknown";
    let fixture = Fixture::new();
    let mut canwu = campaign(&fixture);
    // The authored observers are owed their first reports, which the first
    // event-bearing boundary publishes (gap G-41); publish them first, so
    // that the install's boundary writes nothing else.
    enqueue_tick(&mut canwu);
    settle(&mut canwu);
    let before = fiscal_state(&canwu);
    assert!(before.report_queue.is_empty());
    let versions = fiscal_record_versions(&canwu);

    submit(
        &mut canwu,
        vec![(
            GRANARY_PRINCIPAL,
            install(
                "install.nowhere",
                GRANARY_AUTHORITY,
                binding(NOWHERE, granary(), UNKNOWN_REGION),
            ),
        )],
    );
    let settled = outcome(&canwu, "install.nowhere").expect("a settled outcome");
    assert_eq!(settled.disposition, FiscalActionDisposition::Rejected);
    assert!(
        settled.reason.contains("unavailable jurisdiction"),
        "{}",
        settled.reason
    );

    let office = fiscal_office_reference(&granary())
        .into_untyped()
        .to_string();
    let mut after = fiscal_record_versions(&canwu);
    assert!(after[&office] > versions[&office]);
    after.insert(office.clone(), versions[&office]);
    assert_eq!(after, versions);
    assert!(
        index_page(
            &canwu,
            &FiscalIndexOwner::Jurisdiction(UNKNOWN_REGION.to_owned()),
            0
        )
        .is_none()
    );
    let state = fiscal_state(&canwu);
    assert!(state.ledger(NOWHERE).is_none());
    assert!(state.jurisdiction(UNKNOWN_REGION).is_none());
    assert_eq!(state.ledgers, before.ledgers);
    assert_eq!(state.observers, before.observers);
    assert_eq!(state.root.scope_count, before.root.scope_count);
}
