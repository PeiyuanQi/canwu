//! Core person availability and runtime person creation.
//!
//! Availability is a separate ordered core map keyed by [`PersonId`]. It is
//! deliberately not a field of the legacy [`Person`] projection, so the map
//! applies to every person entity and survives a later world-model move.

use super::{
    BoundaryPhase, BoundaryRecord, BoundarySystemContract, CanwuError, CommandAuthority,
    DecisionAttemptErrorCode, DecisionAuthority, DecisionControllerBinding, DecisionCustodyAddress,
    DecisionMutation, DecisionOrigin, DecisionState, DecisionTicket, DecisionTicketId, EntityRef,
    ErrorCode, EvidenceRef, GovernmentId, Issuer, Person, PersonId, PluginRegistry, SimTime,
    Simulation, SimulationSnapshot, StateKey, StateVisibility, TerritoryId, canonical_text,
    claim_counter, invalid_snapshot, invalid_snapshot_error, runtime_entity_exists,
};
use canwu_core::collections::PersistentOrdMap;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

/// Cancellation reason recorded on an open ticket whose person decision maker
/// became unavailable.
///
/// A successor holder continues the decision as a new ticket of its own. When
/// the successor's controller is bound to the same seat as the cancelled
/// ticket's controller, the new ticket may name the cancelled one as its
/// `parent_ticket`.
pub const DECISION_MAKER_UNAVAILABLE_REASON: &str = "decision_maker_unavailable";

/// Cancellation reason recorded on an open ticket whose assigned controller's
/// authority person became unavailable.
///
/// The authority person is the actor of [`DecisionAuthority::Actor`], or the
/// responsible actor of [`DecisionAuthority::Institution`] when one is named.
/// Council and no-responsible-actor authorities never trigger this reason.
/// The cancellation happens at the end of the boundary that makes the person
/// unavailable, after the boundary's random decisions are materialized, and
/// the IDs are recorded in
/// [`BoundaryPersonAvailabilityChange::cancelled_controller_tickets`]. A
/// ticket whose decision maker became unavailable in the same boundary is
/// cancelled with [`DECISION_MAKER_UNAVAILABLE_REASON`] instead.
///
/// Decision ingress refuses to open a ticket for, or reassign one to, a
/// controller whose authority person is unavailable
/// ([`ErrorCode::IssuerUnavailable`]). The host may move an open ticket to an
/// available controller with `Reassign` before the cancellation; a cancelled
/// ticket stays cancelled, and the decision continues as a successor ticket
/// for a different, available controller with `parent_ticket` naming it.
pub const CONTROLLER_AUTHORITY_UNAVAILABLE_REASON: &str = "controller_authority_unavailable";

/// Cancellation reason recorded on an open custody-addressed ticket
/// ([`DecisionTicket::custody_addressed`]) whose decision maker is no longer
/// in custody: a change leaves him alive and available.
///
/// Like the other custody reasons, it is applied at the end of the boundary
/// that makes the change, and the IDs are recorded in
/// [`BoundaryPersonAvailabilityChange::cancelled_custody_tickets`].
pub const CUSTODY_ENDED_REASON: &str = "custody_ended";

/// Cancellation reason recorded on an open custody-addressed ticket whose
/// decision maker died ([`LifeState::Dead`]). It is distinct from
/// [`DECISION_MAKER_UNAVAILABLE_REASON`], which an ordinary ticket of a dead
/// decision maker carries. A custody-addressed ticket of a person who goes
/// [`LifeState::Missing`] carries [`DECISION_MAKER_UNAVAILABLE_REASON`] and is
/// listed in [`BoundaryPersonAvailabilityChange::cancelled_tickets`].
pub const DECISION_MAKER_DEAD_REASON: &str = "decision_maker_dead";

/// Cancellation reason recorded on an open custody-addressed ticket whose
/// decision maker stays alive and `Captive` or `Detained` but is held by a
/// custodian other than the ticket's
/// ([`DecisionCustodyAddress::custodian`]), including one that names no
/// custodian. The new custodian opens a ticket of his own.
pub const CUSTODY_TRANSFERRED_REASON: &str = "custody_transferred";

const MAX_PERSON_CORRELATION_BYTES: usize = 256;

/// Whether a person is alive. Absent availability means [`LifeState::Alive`].
#[derive(
    Clone, Copy, Debug, Default, Deserialize, Eq, Hash, Ord, PartialEq, PartialOrd, Serialize,
)]
#[serde(rename_all = "snake_case")]
pub enum LifeState {
    #[default]
    Alive,
    Dead,
    Missing,
}

/// Whether a person is free to act. Absent availability means
/// [`CustodyState::Free`].
#[derive(
    Clone, Copy, Debug, Default, Deserialize, Eq, Hash, Ord, PartialEq, PartialOrd, Serialize,
)]
#[serde(rename_all = "snake_case")]
pub enum CustodyState {
    #[default]
    Free,
    Detained,
    Hostage,
    Captive,
    Hiding,
    Exile,
}

/// Core life and custody state of one person.
///
/// A person is unavailable for command issuance and decision making when it
/// is not alive or is detained or captive. Hostage, hiding, and exile remain
/// admissible by default; applications may restrict them further.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct PersonAvailability {
    pub life: LifeState,
    pub custody: CustodyState,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub custodian: Option<EntityRef>,
    pub since: SimTime,
}

impl PersonAvailability {
    #[must_use]
    pub const fn new(life: LifeState, custody: CustodyState, since: SimTime) -> Self {
        Self {
            life,
            custody,
            custodian: None,
            since,
        }
    }

    #[must_use]
    pub fn with_custodian(mut self, custodian: EntityRef) -> Self {
        self.custodian = Some(custodian);
        self
    }

    /// Returns whether the person may issue commands or make decisions.
    #[must_use]
    pub const fn is_available(&self) -> bool {
        matches!(self.life, LifeState::Alive)
            && !matches!(self.custody, CustodyState::Detained | CustodyState::Captive)
    }

    /// Returns whether the person is alive and `Captive` or `Detained` by
    /// exactly `custodian`: the custody a custody-addressed ticket
    /// ([`DecisionCustodyAddress`]) is opened and kept in.
    #[must_use]
    pub fn is_held_by(&self, custodian: &EntityRef) -> bool {
        matches!(self.life, LifeState::Alive)
            && matches!(self.custody, CustodyState::Detained | CustodyState::Captive)
            && self.custodian.as_ref() == Some(custodian)
    }
}

/// A person's placement in the [`WorldSnapshot`](super::WorldSnapshot)
/// projection: the government it belongs to and the territory it is in.
///
/// The two always travel together, so a person is either placed or not: a
/// value with only one of them cannot be built or decoded.
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct PersonPlacement {
    pub government: GovernmentId,
    pub current_location: TerritoryId,
}

/// Application-supplied content for a person created at a boundary.
///
/// - A placed draft carries a [`PersonPlacement`] whose government and
///   territory exist in the `WorldSnapshot` projection. The created person
///   gets a [`Person`] record there.
/// - An unplaced draft carries none. The created person is an identity in
///   the entity registry with core availability and a creation receipt, like
///   a person that a scenario lists only in [`Scenario::entities`]. It has no
///   [`Person`] record, so the projection needs no government or territory
///   for it and an application keeps the person's attributes in its own
///   records. The draft's name and roles are recorded on the creation
///   evidence only.
///
/// A draft decoded on its own, or as a field of another value, rejects
/// unknown fields. A draft written in the 0.14.0 shape, with `government` and
/// `current_location` beside `name`, then fails to decode instead of silently
/// becoming an unplaced draft. A draft flattened into another struct with
/// `#[serde(flatten)]` is not protected: the old shape decodes there with no
/// placement, so an application must not flatten a `PersonDraft`.
///
/// [`Scenario::entities`]: super::Scenario::entities
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct PersonDraft {
    pub name: String,
    /// Where a placed person belongs and is; `None` for an unplaced person.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub placement: Option<PersonPlacement>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub roles: Vec<String>,
    pub availability: PersonAvailability,
    /// Committed evidence that justifies the creation.
    pub provenance: EvidenceRef,
}

/// The person a boundary created, as recorded on its creation evidence.
///
/// The record stays flat: a placed person serializes exactly as its
/// [`Person`] record does at creation, so evidence written for placed persons
/// keeps its canonical bytes and hashes. An unplaced person omits
/// `government` and `current_location`. Settlement writes both fields or
/// neither, and a load refuses evidence that carries only one.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct BoundaryCreatedPerson {
    /// Engine-allocated identity.
    pub id: PersonId,
    pub name: String,
    /// Government of a placed person; `None` for an unplaced person.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub government: Option<GovernmentId>,
    /// Territory of a placed person; `None` for an unplaced person.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub current_location: Option<TerritoryId>,
    pub roles: Vec<String>,
}

impl BoundaryCreatedPerson {
    /// Returns the placement the person was created with, or `None` for an
    /// unplaced person.
    #[must_use]
    pub const fn placement(&self) -> Option<PersonPlacement> {
        match (self.government, self.current_location) {
            (Some(government), Some(current_location)) => Some(PersonPlacement {
                government,
                current_location,
            }),
            _ => None,
        }
    }

    /// Returns whether the person was created with a [`Person`] record in the
    /// `WorldSnapshot` projection.
    #[must_use]
    pub const fn is_placed(&self) -> bool {
        self.placement().is_some()
    }

    /// Returns the [`Person`] record a placed person was created with, or
    /// `None` for an unplaced person.
    #[must_use]
    pub fn person_record(&self) -> Option<Person> {
        let placement = self.placement()?;
        Some(Person {
            id: self.id,
            name: self.name.clone(),
            government: placement.government,
            current_location: placement.current_location,
            roles: self.roles.clone(),
            transit: None,
        })
    }
}

/// Committed availability change evidence in a boundary record.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct BoundaryPersonAvailabilityChange {
    pub plugin: String,
    pub system: String,
    pub phase: BoundaryPhase,
    pub person: PersonId,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub previous: Option<PersonAvailability>,
    pub availability: PersonAvailability,
    pub visibility: StateVisibility,
    pub summary: String,
    /// Open tickets closed in the same boundary because this person, their
    /// decision maker, became unavailable, in ticket-ID order.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub cancelled_tickets: Vec<DecisionTicketId>,
    /// Open tickets closed in the same boundary with
    /// [`CONTROLLER_AUTHORITY_UNAVAILABLE_REASON`] because this person, the
    /// authority person of their assigned controller, became unavailable, in
    /// ticket-ID order. A ticket closed for its decision maker by any change
    /// of the boundary is listed only in that change's `cancelled_tickets`
    /// or `cancelled_custody_tickets`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub cancelled_controller_tickets: Vec<DecisionTicketId>,
    /// Open custody-addressed tickets of this person, their decision maker,
    /// closed in the same boundary because the custody they were addressed
    /// in no longer holds, in ticket-ID order. All carry one reason, chosen
    /// by the new availability: [`DECISION_MAKER_DEAD_REASON`] when he is
    /// dead, [`CUSTODY_ENDED_REASON`] when he is available, and otherwise
    /// [`CUSTODY_TRANSFERRED_REASON`] for each ticket whose custodian is not
    /// his new one. A missing person's custody-addressed tickets are listed
    /// in `cancelled_tickets` instead.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub cancelled_custody_tickets: Vec<DecisionTicketId>,
}

/// Committed person-creation evidence in a boundary record.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct BoundaryPersonCreation {
    pub plugin: String,
    pub system: String,
    pub correlation: String,
    /// The created person: its allocated ID with the draft's name, roles,
    /// and placement, if any.
    pub person: BoundaryCreatedPerson,
    pub availability: PersonAvailability,
    pub provenance: EvidenceRef,
    pub summary: String,
}

/// Receipt entry binding a creation correlation to its engine-allocated ID.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct CreatedPerson {
    pub plugin: String,
    pub system: String,
    pub correlation: String,
    pub person: PersonId,
}

impl From<&BoundaryPersonCreation> for CreatedPerson {
    fn from(value: &BoundaryPersonCreation) -> Self {
        Self {
            plugin: value.plugin.clone(),
            system: value.system.clone(),
            correlation: value.correlation.clone(),
            person: value.person.id,
        }
    }
}

/// A person-availability table: the runtime's persistent map, or an ordered
/// map that validation rebuilds from evidence.
pub(super) trait AvailabilityLookup {
    fn availability_of(&self, person: PersonId) -> Option<&PersonAvailability>;
}

impl AvailabilityLookup for BTreeMap<PersonId, PersonAvailability> {
    fn availability_of(&self, person: PersonId) -> Option<&PersonAvailability> {
        self.get(&person)
    }
}

impl AvailabilityLookup for PersistentOrdMap<PersonId, PersonAvailability> {
    fn availability_of(&self, person: PersonId) -> Option<&PersonAvailability> {
        self.get(&person)
    }
}

pub(super) fn person_is_available<A: AvailabilityLookup + ?Sized>(
    availability: &A,
    person: PersonId,
) -> bool {
    availability
        .availability_of(person)
        .is_none_or(PersonAvailability::is_available)
}

/// Returns the plugin-owned subset of a boundary contract's writes after
/// checking the kernel-guarded core keys a boundary system may declare.
///
/// `canwu.core.person_availability` is writable in phases 7 and 10,
/// `canwu.core.people` (person creation) in phase 7, and
/// `canwu.core.transitions` (transition manifests) in phases 7, 10, and 12.
/// None is owned by a plugin, so several systems may declare them. Per-person
/// conflicts fail the boundary at settlement; a repeated pending lineage or an
/// exceeded pending bound fails it when the registration is admitted.
pub(super) fn plugin_owned_boundary_writes(
    contract: &BoundarySystemContract,
) -> Result<Vec<StateKey>, CanwuError> {
    let availability = StateKey::core_person_availability();
    let people = StateKey::core_people();
    let transitions = StateKey::core_transitions();
    let mut owned = Vec::with_capacity(contract.writes.len());
    for key in &contract.writes {
        let allowed = if *key == availability {
            matches!(
                contract.phase,
                BoundaryPhase::DomainDeltaProposal | BoundaryPhase::HistoricalCandidateEvaluation
            )
        } else if *key == people {
            contract.phase == BoundaryPhase::DomainDeltaProposal
        } else if *key == transitions {
            matches!(
                contract.phase,
                BoundaryPhase::DomainDeltaProposal
                    | BoundaryPhase::HistoricalCandidateEvaluation
                    | BoundaryPhase::StrategicAggregation
            )
        } else {
            owned.push(key.clone());
            continue;
        };
        if !allowed {
            return Err(CanwuError::new(
                ErrorCode::InvalidPluginRegistration,
                format!(
                    "boundary system {} cannot write core state {}.{} in phase {:?}",
                    contract.name, key.namespace, key.name, contract.phase
                ),
            ));
        }
    }
    Ok(owned)
}

pub(super) fn validate_availability_value(
    person: PersonId,
    availability: &PersonAvailability,
    at: SimTime,
    entity_exists: &dyn Fn(&EntityRef) -> bool,
) -> Result<(), CanwuError> {
    if availability.since > at {
        return Err(CanwuError::new(
            ErrorCode::InvalidBoundary,
            format!("availability of person {person} cannot start after its boundary time"),
        ));
    }
    if let Some(custodian) = &availability.custodian {
        if availability.custody == CustodyState::Free || *custodian == EntityRef::Person(person) {
            return Err(CanwuError::new(
                ErrorCode::InvalidBoundary,
                format!("person {person} names an invalid custodian"),
            ));
        }
        if !entity_exists(custodian) {
            return Err(CanwuError::new(
                ErrorCode::EntityNotFound,
                format!("person {person} names missing custodian {custodian}"),
            )
            .with_entity(custodian.clone()));
        }
    }
    Ok(())
}

fn require_core_write(
    plugin: &str,
    contract: &BoundarySystemContract,
    key: &StateKey,
    phases: &[BoundaryPhase],
) -> Result<(), CanwuError> {
    if !contract.writes.contains(key) || !phases.contains(&contract.phase) {
        return Err(CanwuError::new(
            ErrorCode::UndeclaredStateWrite,
            format!(
                "boundary system {plugin}.{} did not declare core write {}.{}",
                contract.name, key.namespace, key.name
            ),
        ));
    }
    Ok(())
}

pub(super) fn validate_availability_directive(
    plugin: &str,
    contract: &BoundarySystemContract,
    now: SimTime,
    person: PersonId,
    availability: &PersonAvailability,
    summary: &str,
    entity_exists: &dyn Fn(&EntityRef) -> bool,
) -> Result<(), CanwuError> {
    require_core_write(
        plugin,
        contract,
        &StateKey::core_person_availability(),
        &[
            BoundaryPhase::DomainDeltaProposal,
            BoundaryPhase::HistoricalCandidateEvaluation,
        ],
    )?;
    if !canonical_text(summary) {
        return Err(CanwuError::new(
            ErrorCode::InvalidBoundary,
            "person availability summaries must be canonical text",
        ));
    }
    let entity = EntityRef::Person(person);
    if !entity_exists(&entity) {
        return Err(CanwuError::new(
            ErrorCode::EntityNotFound,
            format!(
                "boundary system {plugin}.{} set availability of missing person {person}",
                contract.name
            ),
        )
        .with_entity(entity));
    }
    validate_availability_value(person, availability, now, entity_exists)
}

pub(super) struct PersonDraftContext<'a> {
    pub(super) plugin: &'a str,
    pub(super) contract: &'a BoundarySystemContract,
    pub(super) now: SimTime,
    pub(super) government_exists: &'a dyn Fn(GovernmentId) -> bool,
    pub(super) territory_exists: &'a dyn Fn(TerritoryId) -> bool,
    pub(super) entity_exists: &'a dyn Fn(&EntityRef) -> bool,
}

pub(super) fn validate_person_draft(
    context: &PersonDraftContext<'_>,
    draft: &PersonDraft,
    correlation: &str,
    summary: &str,
) -> Result<(), CanwuError> {
    require_core_write(
        context.plugin,
        context.contract,
        &StateKey::core_people(),
        &[BoundaryPhase::DomainDeltaProposal],
    )?;
    if !canonical_text(summary)
        || !canonical_text(correlation)
        || correlation.len() > MAX_PERSON_CORRELATION_BYTES
        || !canonical_text(&draft.name)
        || draft.roles.iter().any(|role| !canonical_text(role))
    {
        return Err(CanwuError::new(
            ErrorCode::InvalidBoundary,
            "person drafts require canonical name, roles, correlation, and summary",
        ));
    }
    if let Some(placement) = draft.placement
        && (!(context.government_exists)(placement.government)
            || !(context.territory_exists)(placement.current_location))
    {
        return Err(CanwuError::new(
            ErrorCode::EntityNotFound,
            "person draft references a missing government or location",
        ));
    }
    // The ID is not allocated yet; validate against an impossible identity so
    // a draft cannot name itself as custodian.
    validate_availability_value(
        PersonId::new(0),
        &draft.availability,
        context.now,
        context.entity_exists,
    )
}

/// Boundary-wide staging guard for person directives.
#[derive(Default)]
pub(super) struct BoundaryPersonWrites {
    availability_writers: BTreeMap<PersonId, (String, String)>,
    correlations: BTreeSet<(String, String, String)>,
}

impl BoundaryPersonWrites {
    pub(super) fn stage(
        &mut self,
        plugin: &str,
        system: &str,
        directives: &[super::BoundaryDirective],
    ) -> Result<(), CanwuError> {
        for directive in directives {
            match directive {
                super::BoundaryDirective::SetPersonAvailability { person, .. } => {
                    if let Some((existing_plugin, existing_system)) = self
                        .availability_writers
                        .insert(*person, (plugin.to_owned(), system.to_owned()))
                    {
                        return Err(CanwuError::new(
                            ErrorCode::DuplicateBoundaryWriter,
                            format!(
                                "availability of person {person} is written by both {existing_plugin}.{existing_system} and {plugin}.{system} in one boundary"
                            ),
                        )
                        .with_entity(EntityRef::Person(*person)));
                    }
                }
                super::BoundaryDirective::CreatePerson { correlation, .. } => {
                    let key = (plugin.to_owned(), system.to_owned(), correlation.clone());
                    if !self.correlations.insert(key) {
                        return Err(CanwuError::new(
                            ErrorCode::InvalidBoundary,
                            format!(
                                "person creation correlation {correlation} is duplicated by {plugin}.{system} in one boundary"
                            ),
                        ));
                    }
                }
                _ => {}
            }
        }
        Ok(())
    }
}

fn command_persons(issuer: &Issuer, authority: &CommandAuthority) -> BTreeSet<PersonId> {
    let mut persons = BTreeSet::new();
    if let Issuer::Actor(actor) = issuer {
        persons.insert(*actor);
    }
    match &authority.decision_origin {
        DecisionOrigin::Actor { actor }
        | DecisionOrigin::Institution {
            responsible_actor: Some(actor),
            ..
        } => {
            persons.insert(*actor);
        }
        DecisionOrigin::Institution {
            responsible_actor: None,
            ..
        }
        | DecisionOrigin::Council { .. }
        | DecisionOrigin::NoResponsibleActor { .. } => {}
    }
    persons
}

/// Rejects a command whose issuing person is dead, missing, detained, or
/// captive. Non-person issuers and authorities are unaffected.
pub(super) fn validate_command_issuer_availability<A: AvailabilityLookup + ?Sized>(
    availability: &A,
    issuer: &Issuer,
    authority: &CommandAuthority,
) -> Result<(), CanwuError> {
    for person in command_persons(issuer, authority) {
        if !person_is_available(availability, person) {
            return Err(CanwuError::new(
                ErrorCode::IssuerUnavailable,
                format!("command issuer person {person} is dead, missing, detained, or captive"),
            )
            .with_entity(EntityRef::Person(person)));
        }
    }
    Ok(())
}

pub(super) const fn authority_person(authority: &DecisionAuthority) -> Option<PersonId> {
    match authority {
        DecisionAuthority::Actor { actor } => Some(*actor),
        DecisionAuthority::Institution {
            responsible_actor, ..
        } => *responsible_actor,
        DecisionAuthority::Council { .. } | DecisionAuthority::NoResponsibleActor { .. } => None,
    }
}

fn decision_maker_message(person: PersonId) -> String {
    format!("decision maker person {person} is dead, missing, detained, or captive")
}

fn controller_issuer_message(controller: &str, person: PersonId) -> String {
    format!(
        "decision controller {controller} acts for person {person}, who is dead, missing, detained, or captive"
    )
}

fn custody_address_message(person: PersonId, address: &DecisionCustodyAddress) -> String {
    format!(
        "custody-addressed decision maker person {person} is not alive and captive or detained by {}",
        address.custodian
    )
}

/// Whether the custody a ticket is addressed in holds for `person` in
/// `availability`. Absent availability is a free person, so it never holds.
fn custody_holds<A: AvailabilityLookup + ?Sized>(
    availability: &A,
    person: PersonId,
    address: &DecisionCustodyAddress,
) -> bool {
    availability
        .availability_of(person)
        .is_some_and(|value| value.is_held_by(&address.custodian))
}

/// The person a custody-addressed ticket exempts from the availability
/// gates: its decision maker, while the custody it is addressed in holds.
fn custody_exempt_person<A: AvailabilityLookup + ?Sized>(
    availability: &A,
    ticket: &DecisionTicket,
) -> Option<PersonId> {
    match (&ticket.decision_maker, &ticket.custody_addressed) {
        (EntityRef::Person(person), Some(address))
            if custody_holds(availability, *person, address) =>
        {
            Some(*person)
        }
        _ => None,
    }
}

/// Refusal of a custody-addressed `Open` whose custody does not hold: a
/// person who is not alive is unavailable, and one alive but free or held
/// by another custodian is an invalid address.
fn custody_open_error<A: AvailabilityLookup + ?Sized>(
    availability: &A,
    person: PersonId,
    address: &DecisionCustodyAddress,
) -> Option<(DecisionAttemptErrorCode, String)> {
    if custody_holds(availability, person, address) {
        return None;
    }
    let alive = availability
        .availability_of(person)
        .is_none_or(|value| value.life == LifeState::Alive);
    Some(if alive {
        (
            DecisionAttemptErrorCode::InvalidDecision,
            custody_address_message(person, address),
        )
    } else {
        (
            DecisionAttemptErrorCode::DecisionMakerUnavailable,
            decision_maker_message(person),
        )
    })
}

/// Refuses a controller whose authority person is unavailable, unless that
/// person is `exempt`: the decision maker of a custody-addressed ticket whose
/// custody holds, who answers his captor through his own controller.
fn controller_authority_availability_error<A: AvailabilityLookup + ?Sized>(
    decisions: &DecisionState,
    controller_id: &str,
    availability: &A,
    exempt: Option<PersonId>,
) -> Option<(DecisionAttemptErrorCode, String)> {
    decisions
        .controller(controller_id)
        .and_then(|controller| authority_person(&controller.authority))
        .filter(|person| Some(*person) != exempt && !person_is_available(availability, *person))
        .map(|person| {
            (
                DecisionAttemptErrorCode::IssuerUnavailable,
                controller_issuer_message(controller_id, person),
            )
        })
}

/// Deterministic availability admission rule for decision ingress, shared by
/// the runtime and snapshot reconstruction.
///
/// `Open` refuses an unavailable person decision maker first, then an
/// assigned controller whose authority person is unavailable, so a ticket is
/// never opened for a controller that could not resolve it. `Reassign`
/// refuses, for the same reason, a new controller whose authority person is
/// unavailable. `Resolve` refuses a controller whose authority person is
/// unavailable.
///
/// A custody-addressed `Open` (`DecisionTicketDraft::custody_addressed`)
/// instead requires its person decision maker to be alive and `Captive` or
/// `Detained` by the ticket's custodian: one who is not alive is refused with
/// `DecisionMakerUnavailable`, one alive but free or held by another with
/// `InvalidDecision`. While that custody holds, the controller-authority
/// check of `Open`, `Reassign`, and `Resolve` does not count the decision
/// maker himself as an unavailable authority person; any other unavailable
/// authority person is refused as for an ordinary ticket.
pub(super) fn decision_mutation_availability_error<A: AvailabilityLookup + ?Sized>(
    mutation: &DecisionMutation,
    decisions: &DecisionState,
    availability: &A,
) -> Option<(DecisionAttemptErrorCode, String)> {
    match mutation {
        DecisionMutation::Open { ticket } => {
            match (&ticket.decision_maker, &ticket.custody_addressed) {
                (EntityRef::Person(person), Some(address)) => {
                    custody_open_error(availability, *person, address).or_else(|| {
                        controller_authority_availability_error(
                            decisions,
                            &ticket.assigned_controller,
                            availability,
                            Some(*person),
                        )
                    })
                }
                (EntityRef::Person(person), None)
                    if !person_is_available(availability, *person) =>
                {
                    Some((
                        DecisionAttemptErrorCode::DecisionMakerUnavailable,
                        decision_maker_message(*person),
                    ))
                }
                // A custody address on a non-person decision maker is left to
                // draft validation, which refuses it with `InvalidDecision`.
                (_, Some(_)) => None,
                _ => controller_authority_availability_error(
                    decisions,
                    &ticket.assigned_controller,
                    availability,
                    None,
                ),
            }
        }
        DecisionMutation::Resolve {
            ticket_id,
            controller_id,
            ..
        }
        | DecisionMutation::Reassign {
            ticket_id,
            controller_id,
            ..
        } => {
            let exempt = decisions
                .ticket(*ticket_id)
                .and_then(|ticket| custody_exempt_person(availability, ticket));
            controller_authority_availability_error(decisions, controller_id, availability, exempt)
        }
        DecisionMutation::RegisterController { .. }
        | DecisionMutation::ReplaceOptions { .. }
        | DecisionMutation::ExtendDeadline { .. }
        | DecisionMutation::Cancel { .. } => None,
    }
}

/// Availability guard for resolving one ticket through its controller, used
/// by host decision preparation and by boundary random decision resolutions.
///
/// A custody-addressed ticket is prepared while its custody holds, and its
/// decision maker is then not an unavailable authority person of its
/// controller; once the custody no longer holds it is refused with
/// `DecisionMakerUnavailable`, as the sweep at the end of the changing
/// boundary will cancel it.
pub(super) fn validate_decision_preparation<A: AvailabilityLookup + ?Sized>(
    availability: &A,
    ticket: &DecisionTicket,
    controller: &DecisionControllerBinding,
) -> Result<(), CanwuError> {
    let exempt = custody_exempt_person(availability, ticket);
    if let EntityRef::Person(person) = ticket.decision_maker
        && exempt.is_none()
        && (ticket.custody_addressed.is_some() || !person_is_available(availability, person))
    {
        let message = match &ticket.custody_addressed {
            Some(address) => custody_address_message(person, address),
            None => decision_maker_message(person),
        };
        return Err(
            CanwuError::new(ErrorCode::DecisionMakerUnavailable, message)
                .with_entity(EntityRef::Person(person)),
        );
    }
    if let Some(person) = authority_person(&controller.authority)
        && Some(person) != exempt
        && !person_is_available(availability, person)
    {
        return Err(CanwuError::new(
            ErrorCode::IssuerUnavailable,
            controller_issuer_message(&controller.id, person),
        )
        .with_entity(EntityRef::Person(person)));
    }
    Ok(())
}

/// Cancels the open tickets selected by `matches`, in ticket-ID order, with
/// `reason` and returns the cancelled IDs.
pub(super) fn cancel_open_tickets(
    decisions: &mut DecisionState,
    matches: impl Fn(&DecisionState, &DecisionTicket) -> bool,
    reason: &str,
    at: SimTime,
) -> Result<Vec<DecisionTicketId>, CanwuError> {
    let state: &DecisionState = decisions;
    let open: Vec<_> = state
        .open_tickets()
        .filter(|ticket| matches(state, ticket))
        .map(|ticket| (ticket.id, ticket.version))
        .collect();
    for (ticket_id, expected_version) in &open {
        decisions
            .apply(
                DecisionMutation::Cancel {
                    ticket_id: *ticket_id,
                    expected_version: *expected_version,
                    reason: reason.to_owned(),
                },
                at,
                None,
            )
            .map_err(super::decision::decision_error)?;
    }
    Ok(open.into_iter().map(|(ticket_id, _)| ticket_id).collect())
}

/// End-of-boundary sweep shared by the runtime and snapshot reconstruction.
///
/// First, for every change, the decision-maker pass. When the change leaves
/// its person unavailable it cancels the open ordinary tickets whose decision
/// maker is that person ([`DECISION_MAKER_UNAVAILABLE_REASON`]), and also his
/// custody-addressed ones when he is missing. It then cancels his open
/// custody-addressed tickets whose custody no longer holds, also on a change
/// that leaves him available: [`DECISION_MAKER_DEAD_REASON`],
/// [`CUSTODY_ENDED_REASON`], or [`CUSTODY_TRANSFERRED_REASON`]. Then, for
/// every change that leaves its person unavailable, the controller-authority
/// pass cancels the remaining open tickets whose assigned controller's
/// authority person is that person
/// ([`CONTROLLER_AUTHORITY_UNAVAILABLE_REASON`]), except his own
/// custody-addressed tickets, which the first pass kept because their
/// custody holds. The decision-maker pass runs for all changes first, so a
/// ticket that qualifies for both passes carries the decision-maker pass's
/// reason. The three lists are rewritten on every change, in ticket-ID order.
pub(super) fn sweep_unavailable_person_tickets(
    decisions: &mut DecisionState,
    changes: &mut [BoundaryPersonAvailabilityChange],
    at: SimTime,
) -> Result<(), CanwuError> {
    for change in changes.iter_mut() {
        let maker = EntityRef::Person(change.person);
        let availability = &change.availability;
        change.cancelled_tickets = if availability.is_available() {
            Vec::new()
        } else {
            let missing = availability.life == LifeState::Missing;
            cancel_open_tickets(
                decisions,
                |_, ticket| {
                    ticket.decision_maker == maker
                        && (missing || ticket.custody_addressed.is_none())
                },
                DECISION_MAKER_UNAVAILABLE_REASON,
                at,
            )?
        };
        // The custody pass scans hot history, so it runs only for a person
        // whose open tickets (read through the decision-maker index) include
        // a custody-addressed one.
        let reason = match availability.life {
            LifeState::Missing => None,
            _ if !decisions
                .open_tickets_of_decision_maker(&maker)
                .any(|ticket| ticket.custody_addressed.is_some()) =>
            {
                None
            }
            LifeState::Dead => Some(DECISION_MAKER_DEAD_REASON),
            LifeState::Alive if availability.is_available() => Some(CUSTODY_ENDED_REASON),
            LifeState::Alive => Some(CUSTODY_TRANSFERRED_REASON),
        };
        let Some(reason) = reason else {
            change.cancelled_custody_tickets = Vec::new();
            continue;
        };
        change.cancelled_custody_tickets = cancel_open_tickets(
            decisions,
            |_, ticket| {
                ticket.decision_maker == maker
                    && ticket
                        .custody_addressed
                        .as_ref()
                        .is_some_and(|address| !availability.is_held_by(&address.custodian))
            },
            reason,
            at,
        )?;
    }
    for change in changes.iter_mut() {
        let person = change.person;
        let maker = EntityRef::Person(person);
        change.cancelled_controller_tickets = if change.availability.is_available() {
            Vec::new()
        } else {
            cancel_open_tickets(
                decisions,
                |decisions, ticket| {
                    !(ticket.custody_addressed.is_some() && ticket.decision_maker == maker)
                        && decisions
                            .controller(&ticket.assigned_controller)
                            .and_then(|controller| authority_person(&controller.authority))
                            == Some(person)
                },
                CONTROLLER_AUTHORITY_UNAVAILABLE_REASON,
                at,
            )?
        };
    }
    Ok(())
}

/// First runtime-allocated person ID: one past every initial person identity.
pub(super) fn first_runtime_person_id(
    initial_entities: &[EntityRef],
    initial_people: &[Person],
) -> Result<u64, CanwuError> {
    initial_entities
        .iter()
        .filter_map(|entity| match entity {
            EntityRef::Person(person) => Some(person.get()),
            _ => None,
        })
        .chain(initial_people.iter().map(|person| person.id.get()))
        .max()
        .unwrap_or(0)
        .checked_add(1)
        .ok_or_else(|| {
            CanwuError::new(
                ErrorCode::IdentifierExhausted,
                "person identifier space is exhausted",
            )
        })
}

impl Simulation {
    /// Returns committed availability for a person. `None` means no change
    /// has been committed: the person is alive and free.
    #[must_use]
    pub fn person_availability(&self, person: PersonId) -> Option<&PersonAvailability> {
        self.state.current.person_availability.get(&person)
    }

    /// Returns every committed person availability in person-ID order.
    pub fn person_availabilities(&self) -> impl Iterator<Item = (&PersonId, &PersonAvailability)> {
        self.state.current.person_availability.iter()
    }

    pub(super) fn validate_command_issuer(
        &self,
        issuer: &Issuer,
        authority: &CommandAuthority,
    ) -> Result<(), CanwuError> {
        validate_command_issuer_availability(
            &self.state.current.person_availability,
            issuer,
            authority,
        )
    }

    pub(super) fn apply_person_availability(
        &mut self,
        staged: (&str, &str, BoundaryPhase, StateVisibility),
        person: PersonId,
        availability: PersonAvailability,
        summary: String,
    ) -> Result<BoundaryPersonAvailabilityChange, CanwuError> {
        let (plugin, system, phase, visibility) = staged;
        let now = self.state.scheduler.now;
        let entity = EntityRef::Person(person);
        if !runtime_entity_exists(&self.state, &entity) {
            return Err(CanwuError::new(
                ErrorCode::EntityNotFound,
                format!("boundary stage {plugin}.{system} references unavailable person {person}"),
            )
            .with_entity(entity));
        }
        validate_availability_value(person, &availability, now, &|entity| {
            runtime_entity_exists(&self.state, entity)
        })?;
        self.invalidate_commitments(super::CommitmentDomains::WORLD);
        let previous = self
            .state
            .current
            .person_availability
            .insert(person, availability.clone());
        Ok(BoundaryPersonAvailabilityChange {
            plugin: plugin.to_owned(),
            system: system.to_owned(),
            phase,
            person,
            previous,
            availability,
            visibility,
            summary,
            cancelled_tickets: Vec::new(),
            cancelled_controller_tickets: Vec::new(),
            cancelled_custody_tickets: Vec::new(),
        })
    }

    /// Closes, at the end of the boundary and after random-decision ingress is
    /// materialized, every open ticket whose person decision maker or whose
    /// assigned controller's authority person became unavailable in this
    /// boundary, and every custody-addressed ticket whose custody no longer
    /// holds. The IDs are recorded on each change.
    pub(super) fn cancel_unavailable_person_tickets(
        &mut self,
        changes: &mut [BoundaryPersonAvailabilityChange],
    ) -> Result<(), CanwuError> {
        let decisions = &self.state.current.decisions;
        if changes.iter().all(|change| {
            change.availability.is_available()
                && decisions
                    .open_tickets_of_decision_maker(&EntityRef::Person(change.person))
                    .all(|ticket| ticket.custody_addressed.is_none())
        }) {
            return Ok(());
        }
        let mut decisions = self.state.current.decisions.clone();
        sweep_unavailable_person_tickets(&mut decisions, changes, self.state.scheduler.now)?;
        if changes.iter().any(|change| {
            !change.cancelled_tickets.is_empty()
                || !change.cancelled_controller_tickets.is_empty()
                || !change.cancelled_custody_tickets.is_empty()
        }) {
            self.invalidate_commitments(super::CommitmentDomains::DECISIONS);
            self.state.current.decisions = decisions;
        }
        Ok(())
    }

    pub(super) fn apply_person_creation(
        &mut self,
        plugin: &str,
        system: &str,
        draft: PersonDraft,
        correlation: String,
        summary: String,
    ) -> Result<BoundaryPersonCreation, CanwuError> {
        let now = self.state.scheduler.now;
        if let Some(placement) = draft.placement
            && (!self
                .state
                .current
                .governments
                .contains_key(&placement.government)
                || !self
                    .state
                    .current
                    .territories
                    .contains_key(&placement.current_location))
        {
            return Err(CanwuError::new(
                ErrorCode::EntityNotFound,
                "person draft references a missing government or location",
            ));
        }
        let next = if self.state.counters.next_person_id == 0 {
            let scenario = self
                .state
                .metadata
                .initial_scenario
                .as_deref()
                .ok_or_else(|| {
                    CanwuError::new(
                        ErrorCode::InvalidSnapshot,
                        "runtime person creation requires the bound initial scenario",
                    )
                })?;
            first_runtime_person_id(&scenario.entities, &scenario.world.people)?
        } else {
            self.state.counters.next_person_id
        };
        let (id, next_id) = claim_counter(next, "person ID")?;
        let id = PersonId::new(id);
        let entity = EntityRef::Person(id);
        if self.state.current.entities.contains(&entity)
            || self.state.current.people.contains_key(&id)
        {
            return Err(CanwuError::new(
                ErrorCode::InvalidSnapshot,
                "runtime person allocation collided with an existing identity",
            ));
        }
        validate_availability_value(id, &draft.availability, now, &|entity| {
            runtime_entity_exists(&self.state, entity)
        })?;
        let person = BoundaryCreatedPerson {
            id,
            name: draft.name,
            government: draft.placement.map(|placement| placement.government),
            current_location: draft.placement.map(|placement| placement.current_location),
            roles: draft.roles,
        };
        self.invalidate_commitments(super::CommitmentDomains::WORLD);
        self.state.counters.next_person_id = next_id;
        self.state.current.entities.insert(entity);
        // Only a placed person joins the `WorldSnapshot` projection; an
        // unplaced person stays a registry identity.
        if let Some(record) = person.person_record() {
            self.state
                .current
                .people
                .insert(id, std::sync::Arc::new(record));
        }
        self.state
            .current
            .person_availability
            .insert(id, draft.availability.clone());
        let creation = BoundaryPersonCreation {
            plugin: plugin.to_owned(),
            system: system.to_owned(),
            correlation,
            person,
            availability: draft.availability,
            provenance: draft.provenance,
            summary,
        };
        self.state
            .current
            .created_persons
            .push_back(CreatedPerson::from(&creation));
        Ok(creation)
    }
}

/// Person state reconstructed boundary by boundary during snapshot
/// validation, so decision-ingress reconstruction sees the same availability
/// and person identities that the runtime saw at admission.
pub(super) struct PersonReplayCut {
    pub(super) availability: BTreeMap<PersonId, PersonAvailability>,
    runtime_created: BTreeSet<PersonId>,
    created: BTreeSet<PersonId>,
}

impl PersonReplayCut {
    pub(super) fn new(snapshot: &SimulationSnapshot) -> Self {
        Self {
            availability: BTreeMap::new(),
            runtime_created: snapshot
                .boundaries
                .iter()
                .flat_map(|boundary| &boundary.created_persons)
                .map(|creation| creation.person.id)
                .collect(),
            created: BTreeSet::new(),
        }
    }

    /// Returns `None` for identities not created at runtime, whose existence
    /// is then decided by the persisted entity registry.
    pub(super) fn runtime_person_exists(&self, person: PersonId) -> Option<bool> {
        self.runtime_created
            .contains(&person)
            .then(|| self.created.contains(&person))
    }

    /// Advances through one committed boundary, re-deriving the same-boundary
    /// ticket cancellations on the reconstructed decision state.
    pub(super) fn apply_boundary(
        &mut self,
        record: &BoundaryRecord,
        decisions: &mut DecisionState,
    ) -> Result<(), CanwuError> {
        let mut expected = record.person_availability_changes.clone();
        sweep_unavailable_person_tickets(decisions, &mut expected, record.at)?;
        if expected != record.person_availability_changes {
            return invalid_snapshot(
                "person availability changes do not match their same-boundary ticket cancellations",
            );
        }
        for change in &record.person_availability_changes {
            self.availability
                .insert(change.person, change.availability.clone());
        }
        for creation in &record.created_persons {
            self.created.insert(creation.person.id);
            self.availability
                .insert(creation.person.id, creation.availability.clone());
        }
        Ok(())
    }
}

/// Checks the persisted entity registry: the initial scenario registry plus
/// exactly the persons created by committed boundaries. Only placed creations
/// add a `Person` record to the `WorldSnapshot` projection.
pub(super) fn validate_snapshot_entity_registry(
    snapshot: &SimulationSnapshot,
) -> Result<(), CanwuError> {
    let Some(initial) = snapshot.initial_scenario.as_ref() else {
        return Ok(());
    };
    let mut expected_entities: BTreeSet<_> = initial.entities.iter().cloned().collect();
    let mut expected_people: BTreeSet<_> = initial
        .world
        .people
        .iter()
        .map(|person| person.id)
        .collect();
    for creation in snapshot
        .boundaries
        .iter()
        .flat_map(|boundary| &boundary.created_persons)
    {
        let person = creation.person.id;
        if !expected_entities.insert(EntityRef::Person(person))
            || (creation.person.is_placed() && !expected_people.insert(person))
        {
            return invalid_snapshot("runtime-created person reuses an existing identity");
        }
    }
    if expected_entities.into_iter().collect::<Vec<_>>() != snapshot.entities
        || expected_people
            != snapshot
                .world
                .people
                .iter()
                .map(|person| person.id)
                .collect::<BTreeSet<_>>()
    {
        return invalid_snapshot(
            "snapshot entity registry does not match its manifest-bound initial scenario and committed person creations",
        );
    }
    Ok(())
}

/// Checks the entity registry of a state without history: the initial
/// scenario registry plus exactly the persons the created-person index
/// names, with every initial person and only initial or created persons in
/// the `WorldSnapshot` projection. Whether a created person is placed is
/// history, so the projection is not checked further.
pub(super) fn validate_state_entity_registry(
    snapshot: &SimulationSnapshot,
) -> Result<(), CanwuError> {
    let Some(initial) = snapshot.initial_scenario.as_ref() else {
        return Ok(());
    };
    let mut expected_entities: BTreeSet<_> = initial.entities.iter().cloned().collect();
    let initial_people: BTreeSet<_> = initial
        .world
        .people
        .iter()
        .map(|person| person.id)
        .collect();
    let mut created_people = BTreeSet::new();
    for creation in &snapshot.created_persons {
        if !expected_entities.insert(EntityRef::Person(creation.person))
            || initial_people.contains(&creation.person)
        {
            return invalid_snapshot("runtime-created person reuses an existing identity");
        }
        created_people.insert(creation.person);
    }
    let people: BTreeSet<_> = snapshot
        .world
        .people
        .iter()
        .map(|person| person.id)
        .collect();
    if expected_entities.into_iter().collect::<Vec<_>>() != snapshot.entities
        || !initial_people.is_subset(&people)
        || people
            .iter()
            .any(|person| !initial_people.contains(person) && !created_people.contains(person))
    {
        return invalid_snapshot(
            "snapshot entity registry does not match its manifest-bound initial scenario and committed person creations",
        );
    }
    Ok(())
}

fn snapshot_availability_is_valid(
    snapshot: &SimulationSnapshot,
    person: PersonId,
    availability: &PersonAvailability,
    at: SimTime,
) -> bool {
    validate_availability_value(person, availability, at, &|entity| {
        super::validation::snapshot_entity_identity_exists(snapshot, entity)
    })
    .is_ok()
}

fn snapshot_core_writer<'a>(
    plugins: &'a PluginRegistry,
    record: &BoundaryRecord,
    source: (&str, &str),
    key: &StateKey,
    phases: &[BoundaryPhase],
) -> Option<&'a BoundarySystemContract> {
    super::validation::snapshot_boundary_contract(plugins, source.0, source.1).filter(|contract| {
        contract.writes.contains(key)
            && phases.contains(&contract.phase)
            && super::boundary_record_system_due(contract, record)
    })
}

/// Validates committed availability and creation evidence and proves that it
/// reconstructs the persisted availability map and person counter.
pub(super) fn validate_snapshot_persons(
    snapshot: &SimulationSnapshot,
    plugins: &PluginRegistry,
) -> Result<(), CanwuError> {
    let Some(initial) = snapshot.initial_scenario.as_ref() else {
        return invalid_snapshot("person evidence requires the manifest-bound initial scenario");
    };
    let first_id = first_runtime_person_id(&initial.entities, &initial.world.people)
        .map_err(|error| invalid_snapshot_error(error.message))?;
    let mut next_id = first_id;
    let mut availability = BTreeMap::new();
    let availability_key = StateKey::core_person_availability();
    let people_key = StateKey::core_people();
    let evidence = super::validation::SnapshotValidationContext::new(snapshot);
    for record in &snapshot.boundaries {
        let mut touched = BTreeSet::new();
        for change in &record.person_availability_changes {
            let Some(contract) = snapshot_core_writer(
                plugins,
                record,
                (&change.plugin, &change.system),
                &availability_key,
                &[
                    BoundaryPhase::DomainDeltaProposal,
                    BoundaryPhase::HistoricalCandidateEvaluation,
                ],
            ) else {
                return invalid_snapshot("person availability change has no declared writer");
            };
            if change.phase != contract.phase
                || change.visibility != contract.visibility
                || !canonical_text(&change.summary)
                || !touched.insert(change.person)
                || !super::validation::snapshot_entity_exists(
                    snapshot,
                    &EntityRef::Person(change.person),
                )
                || change.previous.as_ref() != availability.get(&change.person)
                || !snapshot_availability_is_valid(
                    snapshot,
                    change.person,
                    &change.availability,
                    record.at,
                )
                || [
                    &change.cancelled_tickets,
                    &change.cancelled_controller_tickets,
                    &change.cancelled_custody_tickets,
                ]
                .into_iter()
                .any(|tickets| tickets.windows(2).any(|pair| pair[0] >= pair[1]))
            {
                return invalid_snapshot("person availability change evidence is inconsistent");
            }
            availability.insert(change.person, change.availability.clone());
        }
        let mut correlations = BTreeSet::new();
        for creation in &record.created_persons {
            let person = &creation.person;
            let valid_writer = snapshot_core_writer(
                plugins,
                record,
                (&creation.plugin, &creation.system),
                &people_key,
                &[BoundaryPhase::DomainDeltaProposal],
            )
            .is_some();
            // A placed person has a `Person` record and names a government
            // and a territory of the scenario; an unplaced person has none of
            // the three. `validate_snapshot_entity_registry` compares the
            // full sets of identities and records.
            let valid_placement = match (person.government, person.current_location) {
                (Some(government), Some(location)) => {
                    snapshot.world.person(person.id).is_some()
                        && initial.world.government(government).is_some()
                        && initial.world.territory(location).is_some()
                }
                (None, None) => snapshot.world.person(person.id).is_none(),
                _ => false,
            };
            if !valid_writer
                || !valid_placement
                || person.id.get() != next_id
                || !canonical_text(&person.name)
                || person.roles.iter().any(|role| !canonical_text(role))
                || !canonical_text(&creation.summary)
                || !canonical_text(&creation.correlation)
                || creation.correlation.len() > MAX_PERSON_CORRELATION_BYTES
                || !correlations.insert((
                    creation.plugin.as_str(),
                    creation.system.as_str(),
                    creation.correlation.as_str(),
                ))
                || touched.contains(&person.id)
                || !snapshot_availability_is_valid(
                    snapshot,
                    person.id,
                    &creation.availability,
                    record.at,
                )
                || super::validation::resolve_evidence_reference(&evidence, &creation.provenance)
                    != super::validation::EvidenceAvailability::Retained
                || availability
                    .insert(person.id, creation.availability.clone())
                    .is_some()
            {
                return invalid_snapshot("person creation evidence is inconsistent");
            }
            next_id = next_id.checked_add(1).ok_or_else(|| {
                invalid_snapshot_error("runtime person identifier space is exhausted")
            })?;
        }
    }
    let registry: Vec<_> = snapshot
        .boundaries
        .iter()
        .flat_map(|boundary| &boundary.created_persons)
        .map(CreatedPerson::from)
        .collect();
    if registry != snapshot.created_persons {
        return invalid_snapshot(
            "boundary person creations do not reconstruct the persisted created-person registry",
        );
    }
    let expected_counter = if next_id == first_id { 0 } else { next_id };
    if snapshot.next_person_id != expected_counter {
        return invalid_snapshot("runtime person counter does not follow committed creations");
    }
    if availability != snapshot.person_availability {
        return invalid_snapshot(
            "boundary availability changes do not reconstruct the persisted person availability",
        );
    }
    Ok(())
}
