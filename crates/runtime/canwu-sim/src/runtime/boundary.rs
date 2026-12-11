use super::{
    BoundaryPersonAvailabilityChange, BoundaryPersonCreation, CalendarMark, CanwuError,
    CreatedPerson, DecisionOptionWeight, DomainRecordChange, DomainRecordMutation,
    KeyedDrawRetirement, PersonAvailability, PersonDraft, PolicyDecision, RandomSample,
    RandomStreamKey, SimulationView, StateKey, StateVisibility, SystemCadence,
};
use canwu_core::{
    BoundaryId, CommandAttemptId, CommandId, CommandRequestId, DecisionRequestId, DecisionTicketId,
    EntityRef, EvaluationTraceRecord, EventId, IngressId, KnowledgeHolderRef, KnowledgeSchemaId,
    PersonId, RandomDrawId,
};
use canwu_knowledge::{HolderEntry, KnowledgeRecord, KnowledgeRecordBody, KnowledgeRecordDraft};
use canwu_time::{SimDuration, SimTime};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::sync::Arc;

#[derive(Clone, Debug, Deserialize, Eq, Ord, PartialEq, PartialOrd, Serialize)]
pub struct ReservationPoolKey {
    pub state: StateKey,
    pub entity: EntityRef,
    pub resource: String,
}

impl ReservationPoolKey {
    #[must_use]
    pub fn new(state: StateKey, entity: EntityRef, resource: impl Into<String>) -> Self {
        Self {
            state,
            entity,
            resource: resource.into(),
        }
    }
}

#[derive(Clone, Debug, Deserialize, Eq, Ord, PartialEq, PartialOrd, Serialize)]
pub struct ReservationRef {
    pub plugin: String,
    pub system: String,
    pub request: String,
}

impl ReservationRef {
    #[must_use]
    pub fn new(
        plugin: impl Into<String>,
        system: impl Into<String>,
        request: impl Into<String>,
    ) -> Self {
        Self {
            plugin: plugin.into(),
            system: system.into(),
            request: request.into(),
        }
    }
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct ReservationOffer {
    pub pool: ReservationPoolKey,
    pub capacity: u64,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct ReservationRequest {
    pub request: String,
    pub pool: ReservationPoolKey,
    pub quantity: u64,
    pub priority: i32,
    pub tie_break: String,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct ReservationOfferRecord {
    pub plugin: String,
    pub system: String,
    pub offer: ReservationOffer,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct ReservationRequestRecord {
    pub reservation: ReservationRef,
    pub request: ReservationRequest,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ReservationDisposition {
    Fulfilled,
    Partial,
    Rejected,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct ReservationAllocation {
    pub reservation: ReservationRef,
    pub pool: ReservationPoolKey,
    pub requested: u64,
    pub granted: u64,
    pub remaining_after: u64,
    pub disposition: ReservationDisposition,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum BoundaryDirective {
    SetComponent {
        state: StateKey,
        entity: EntityRef,
        component: String,
        value: Value,
        summary: String,
    },
    MutateRecord {
        mutation: DomainRecordMutation,
        summary: String,
    },
    Emit {
        event_type: String,
        summary: String,
        affected: Vec<EntityRef>,
    },
    ScheduleIngress {
        after: SimDuration,
        packet_type: String,
        priority: i32,
        payload: Value,
        affected: Vec<EntityRef>,
    },
    SchedulePluginIngress {
        target_plugin: String,
        after: SimDuration,
        packet_type: String,
        priority: i32,
        payload: Value,
        affected: Vec<EntityRef>,
    },
    /// Resolves an open ticket with an operation-keyed random draw bound to
    /// the ticket and its version, either for a controller with random policy
    /// identity or as a guarded utility policy's random tie-break. The
    /// boundary generates the `Resolve` decision ingress, admitted at the next
    /// boundary.
    ///
    /// Before any draw is committed, the directive fails the boundary when
    /// the ticket's person decision maker
    /// ([`crate::ErrorCode::DecisionMakerUnavailable`]) or its assigned
    /// controller's authority person ([`crate::ErrorCode::IssuerUnavailable`])
    /// is unavailable in the availability committed before this boundary. The
    /// authority person is the actor of an actor authority or the responsible
    /// actor of an institution authority. The decision maker of a
    /// custody-addressed ticket counts as available, as decision maker and as
    /// that authority person, while its custody holds, and as unavailable
    /// once it does not. Because the end-of-boundary sweep
    /// and `Open` admission keep such tickets from staying open, this is a
    /// safeguard. Any availability change made in the same boundary does not
    /// fail the directive, because failing would roll the change back and
    /// repeat on every retry; the draw is then committed, the end-of-boundary
    /// sweep cancels the ticket (see
    /// [`BoundaryDirective::SetPersonAvailability`]), and the generated
    /// resolution is rejected at admission. To avoid that wasted draw,
    /// tie-break and random-policy systems should skip tickets whose decision
    /// maker or controller authority person is unavailable, read through
    /// [`crate::SimulationView::person_availability`] (which requires
    /// declaring `StateKey::core_person_availability()` in the contract's
    /// reads).
    ResolveDecisionRandomly {
        resolution: RandomDecisionResolution,
    },
    /// Publishes knowledge records to holders' ledgers. Accepted from a
    /// phase-4 or phase-13 system that lists each record's schema in its
    /// `knowledge_writes` with this `visibility`, which applies to every
    /// group. Each draft of a group becomes one body, stored once, and every
    /// holder of the group receives an entry for it with its own local ID
    /// and relations. The records are committed at the end of the boundary;
    /// `SameBoundary` records are also readable by systems of later phases of
    /// the same boundary.
    ///
    /// A directive carries at most
    /// [`crate::KnowledgeLimitsV1::records_per_batch`] drafts over all of
    /// its groups and at most
    /// [`crate::KnowledgeLimitsV1::holder_entries_per_batch`] entries (the
    /// sum over groups of holders times drafts), and draws on the boundary's
    /// publication budget, which a system reads with
    /// [`crate::SimulationView::knowledge_publication_budget`]. A holder may
    /// appear in several groups of one directive but not twice in one group.
    ///
    /// An entry may name in `supersedes` or `contradicts` only entries of the
    /// same holder and schema kind that are visible at the publisher's cut:
    /// entries committed by an earlier boundary, whatever their learned time,
    /// and entries the same boundary published with `SameBoundary` visibility
    /// in an earlier phase. Under [`KnowledgeSupersession::Explicit`] the
    /// draft names them, for its group's one holder; a target that does not
    /// resolve fails the boundary with
    /// [`crate::ErrorCode::KnowledgeRecordNotFound`], and a target of another
    /// schema kind with [`crate::ErrorCode::InvalidKnowledgeRecord`]. Under
    /// [`KnowledgeSupersession::CurrentOnSubjects`] the engine computes each
    /// holder's list. Snapshot validation applies the same rules, so a load
    /// accepts exactly the relations that settlement admitted.
    PublishKnowledge {
        visibility: StateVisibility,
        producer_correlation: Option<String>,
        supersession: KnowledgeSupersession,
        groups: Vec<KnowledgePublicationGroup>,
        summary: String,
    },
    /// Replaces one person's core life and custody state. Accepted from a
    /// phase-7 or phase-10 system that declares
    /// `StateKey::core_person_availability()` as a write; two writes for the
    /// same person in one boundary fail the boundary.
    ///
    /// Making a person unavailable cancels, at the end of the same boundary
    /// and after the boundary's random decisions are materialized, every open
    /// decision ticket whose decision maker is that person
    /// ([`crate::DECISION_MAKER_UNAVAILABLE_REASON`]) and then every remaining
    /// open ticket whose assigned controller's authority person is that
    /// person ([`crate::CONTROLLER_AUTHORITY_UNAVAILABLE_REASON`]). The
    /// authority person is the actor of an actor authority or the responsible
    /// actor of an institution authority; council and no-responsible-actor
    /// authorities are never affected. A ticket that qualifies for both
    /// reasons carries the decision-maker reason. The cancelled IDs are
    /// recorded in ticket-ID order on the boundary's
    /// [`crate::BoundaryPersonAvailabilityChange`].
    ///
    /// A custody-addressed ticket ([`crate::DecisionTicket::custody_addressed`])
    /// is exempt from both cancellations while its decision maker stays alive
    /// and `Captive` or `Detained` by the ticket's custodian. Any change that
    /// ends that custody cancels it at the end of the same boundary, also a
    /// change that makes the person available:
    /// [`crate::DECISION_MAKER_DEAD_REASON`] when he dies,
    /// [`crate::CUSTODY_ENDED_REASON`] when he is available,
    /// [`crate::CUSTODY_TRANSFERRED_REASON`] when another custodian (or none)
    /// holds him, and [`crate::DECISION_MAKER_UNAVAILABLE_REASON`] when he is
    /// missing.
    SetPersonAvailability {
        person: PersonId,
        availability: PersonAvailability,
        summary: String,
    },
    /// Creates a person with an engine-allocated ID. Accepted from a phase-7
    /// system that declares `StateKey::core_people()` as a write. The person
    /// is committed at the end of the boundary and becomes visible to systems
    /// at the next boundary; `correlation` is unique per plugin, system, and
    /// boundary and binds the receipt's allocated ID.
    ///
    /// A draft with a [`crate::PersonPlacement`] creates a [`crate::Person`]
    /// record in the `WorldSnapshot` projection. A draft without one creates
    /// an identity in the entity registry with core availability and no
    /// `Person` record; see [`PersonDraft`].
    CreatePerson {
        draft: PersonDraft,
        correlation: String,
        summary: String,
    },
    /// Withdraws one still-pending plugin ingress item that this system's
    /// plugin scheduled inside the engine (through `ScheduleIngress`,
    /// `SchedulePluginIngress`, or a plugin command), strictly before the
    /// item's due time. The boundary records a terminal
    /// [`crate::IngressPayload::PluginCancellation`] entry among its generated
    /// ingress; the withdrawn item is never admitted.
    ///
    /// Take targets from [`crate::SimulationView::cancellable_plugin_ingress`]
    /// in the same boundary. A target that is foreign, already due, admitted,
    /// or cancelled, or that another proposal already cancels in this
    /// boundary, fails the whole boundary deterministically.
    CancelPluginIngress {
        ingress_id: IngressId,
        reason: String,
    },
    /// Records how an application rule produced one result for one subject.
    /// Accepted from any phase-7 or phase-12 system without a contract
    /// declaration. The trace must name this boundary, its subject identity
    /// must exist, and every term's evidence must be committed evidence
    /// visible to the proposal.
    ///
    /// The trace is recorded, with its producing system, in
    /// [`crate::BoundaryRecord::evaluation_traces`] as hash-chained boundary
    /// evidence. It is never state: it changes nothing, no system can read it
    /// back, and it is sealed and archived with its boundary record. The run
    /// configuration's [`crate::EvaluationLimitsV1`] bound the traces of the
    /// whole boundary and the terms of each trace; a proposal set that
    /// exceeds either bound fails the boundary with
    /// [`crate::ErrorCode::EvaluationTraceLimitExceeded`].
    RecordEvaluationTrace { trace: EvaluationTraceRecord },
    /// Registers a transition manifest coordinated by this system's plugin.
    /// Accepted from a phase-7, phase-10, or phase-12 system that declares
    /// `StateKey::core_transitions()` as a write.
    ///
    /// A manifest registered in phase 7 may be ready in the same boundary;
    /// one registered in phase 10 or 12 must name a later boundary, and none
    /// may be ready more than [`crate::MAX_TRANSITION_READY_HORIZON`]
    /// boundaries ahead. Every participant must be a registered plugin with a
    /// phase-10 system that declares the same write, and every expected record
    /// must be of a registered kind. One coordinator may have one pending
    /// manifest per lineage and at most
    /// [`crate::MAX_PENDING_TRANSITION_MANIFESTS_PER_COORDINATOR`] pending
    /// manifests, within [`crate::MAX_PENDING_TRANSITION_MANIFESTS`] overall.
    /// The registration becomes visible to the coordinator and participants
    /// from the next phase through
    /// [`crate::SimulationView::transition_manifests`] and is recorded in
    /// [`BoundaryRecord::transition_manifests`].
    RegisterTransitionManifest { manifest: crate::TransitionManifest },
    /// Stages ordinary directives as this plugin's part of a transition
    /// manifest that is ready at this boundary. Accepted only from a phase-10
    /// system of a listed participant that declares
    /// `StateKey::core_transitions()` as a write; another plugin's staging
    /// fails the boundary with [`crate::ErrorCode::InvalidAuthority`].
    ///
    /// Each staged write must be a directive this system could propose
    /// directly: its declared writes, ownership, and phase rules apply, and it
    /// commits with the system's visibility. An empty `writes` list records
    /// the participant's presence without writing. Before phase 11 commits,
    /// the kernel audits every ready manifest: when some, but not all,
    /// participants staged ([`crate::ErrorCode::TransitionParticipantMissing`])
    /// or an expected version differs
    /// ([`crate::ErrorCode::TransitionVersionMismatch`]), the whole boundary
    /// fails closed; when none staged, the manifest expires, so a
    /// single-participant manifest cannot fail for omission. The audit is
    /// recorded in [`BoundaryRecord::transition_audits`] and readable through
    /// [`crate::SimulationView::transition_audits`].
    StageTransitionWrite {
        manifest_id: crate::TransitionManifestId,
        writes: Vec<BoundaryDirective>,
    },
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct RandomDecisionResolution {
    pub priority: i32,
    pub decision_request_id: DecisionRequestId,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub command_request_id: Option<CommandRequestId>,
    pub ticket_id: DecisionTicketId,
    pub expected_version: u64,
    pub controller_id: String,
    pub sample: RandomSample,
    pub option_weights: Vec<DecisionOptionWeight>,
    /// The pending decision of a utility-policy controller whose
    /// `PendingRandom` candidates this draw resolves. `None` for a
    /// random-policy controller, whose weights cover every available option.
    /// When present, `option_weights` must equal the pending candidates, and
    /// the generated resolution keeps the pending evaluations, fired guards,
    /// and random stage.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tie_break: Option<Box<PolicyDecision>>,
}

#[derive(Clone, Debug, Default, Deserialize, PartialEq, Serialize)]
pub struct BoundaryProposal {
    pub offers: Vec<ReservationOffer>,
    pub requests: Vec<ReservationRequest>,
    pub directives: Vec<BoundaryDirective>,
}

/// Drafts published to every one of `holders`.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct KnowledgePublicationGroup {
    /// Sorted and unique. Every record of the group is published to every
    /// holder.
    pub holders: Vec<KnowledgeHolderRef>,
    /// The drafts, each stored once as a body and given to every holder of
    /// the group as an entry of its own. Under
    /// [`KnowledgeSupersession::CurrentOnSubjects`] a draft's `supersedes`
    /// and `contradicts` must be empty.
    pub records: Vec<KnowledgeRecordDraft>,
}

/// How a publication's entries name what they supersede.
#[derive(Clone, Copy, Debug, Deserialize, Eq, Ord, PartialEq, PartialOrd, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum KnowledgeSupersession {
    /// Each draft's `supersedes` and `contradicts` apply to the one holder of
    /// its group. Allowed only for groups of one holder.
    Explicit,
    /// The engine computes, per holder, the holder's current records of the
    /// draft's kind that carry every subject of the draft at the publisher's
    /// cut (the rule of [`crate::SimulationView::knowledge_heads`]) and names
    /// them in that holder's entry. Drafts must carry empty `supersedes` and
    /// `contradicts`. A draft whose match for some holder is truncated (more
    /// than [`crate::KnowledgeLimitsV1::relations_per_record`] current
    /// records) fails the boundary: a shared line is meant to have one head.
    CurrentOnSubjects,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct KnowledgeWriteGrant {
    pub schema: KnowledgeSchemaId,
    pub visibilities: Vec<StateVisibility>,
}

#[derive(Clone, Debug, Deserialize, Eq, Ord, PartialEq, PartialOrd, Serialize)]
pub struct PluginIngressTarget {
    pub target_plugin: String,
    pub packet_type: String,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct BoundarySystemContract {
    pub name: String,
    pub phase: crate::BoundaryPhase,
    pub cadence: SystemCadence,
    /// The host calendar whose `cadence` boundaries wake this system: with a
    /// key, the system is due only in a boundary that carries the
    /// [`crate::CalendarMark`] `(cadence, calendar)`; without one (the
    /// default) it is due in every boundary of its cadence, marked or not.
    /// A key requires a scheduled cadence (not `EventDriven`) and is a
    /// canonical label (no surrounding whitespace or control characters) of
    /// at most [`crate::MAX_CALENDAR_KEY_BYTES`] bytes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub calendar: Option<String>,
    pub reads: Vec<StateKey>,
    pub writes: Vec<StateKey>,
    /// The record kinds of `writes` whose records this system creates (G-137).
    /// Required for a kind that mints its identities in order
    /// ([`crate::DomainRecordIdentityReuse::Watermarked`]): a boundary
    /// refuses a create of such a kind from a system that does not list it,
    /// and registration refuses such a kind whose creating systems sit in two
    /// write stages. Other kinds may list it or not; nothing reads it for
    /// them. Updates, retirements and deletes need only `writes`. Every
    /// entry must be in `writes`; an entry that is not a watermarked record
    /// kind (another kind, a component or a core state) is ignored but
    /// still encoded, so listing one changes the plugin descriptor and an
    /// older save of the plugin no longer rehydrates exactly.
    /// Owner-authorized maintenance creates without a declaration: its
    /// commit is verified against, and applied only on, the exact source
    /// root before any system of the boundary runs.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub creates: Vec<StateKey>,
    pub emits: Vec<String>,
    pub reservation_offers: Vec<StateKey>,
    pub reservation_requests: Vec<StateKey>,
    pub reservation_reads: Vec<ReservationRef>,
    #[serde(default)]
    pub random_streams: Vec<RandomStreamKey>,
    /// The keyed-draw retirement of streams this system declares in
    /// `random_streams`, at most one per stream: an operation-keyed draw of
    /// such a stream leaves the keyed-draw ledger at the first boundary at
    /// or after its own boundary time plus `after` (see
    /// [`crate::KeyedDrawRetirement`]). A stream without one keeps its draws
    /// for the life of the run.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub keyed_draw_retirement: Vec<KeyedDrawRetirement>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub knowledge_writes: Vec<KnowledgeWriteGrant>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub plugin_ingress_targets: Vec<PluginIngressTarget>,
    pub visibility: StateVisibility,
    /// How far back before the boundary time this system reads settled
    /// boundaries through [`SimulationView::boundaries_between`]; a window
    /// that starts further back is refused, whatever other systems declare.
    /// The run keeps settled boundaries for the longest horizon any registered
    /// system declares, at most [`crate::MAX_BOUNDARY_SCHEDULE_HORIZON`]; a
    /// non-zero horizon requires the `canwu.core.boundary_schedule` read.
    #[serde(default, skip_serializing_if = "is_zero_duration")]
    pub boundary_schedule_horizon: SimDuration,
    /// The domain-record kinds whose changes this system reads through
    /// [`SimulationView::domain_record_changes_of_kind`] and
    /// [`SimulationView::domain_record_kinds_changed`] (gap G-129). The run
    /// indexes the changes of a kind only while some registered boundary
    /// system declares it here, and only for its
    /// [`crate::RunConfiguration::record_change_window`]; changes to every
    /// other kind cost nothing. Each kind's state key must also be in
    /// `reads`. Sorted and deduplicated at registration.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub record_change_reads: Vec<canwu_core::DomainRecordKind>,
}

#[allow(clippy::trivially_copy_pass_by_ref)]
fn is_zero_duration(value: &SimDuration) -> bool {
    *value == SimDuration::ZERO
}

impl BoundarySystemContract {
    #[must_use]
    pub fn new(
        name: impl Into<String>,
        phase: crate::BoundaryPhase,
        cadence: SystemCadence,
    ) -> Self {
        Self {
            name: name.into(),
            phase,
            cadence,
            calendar: None,
            reads: Vec::new(),
            writes: Vec::new(),
            creates: Vec::new(),
            emits: Vec::new(),
            reservation_offers: Vec::new(),
            reservation_requests: Vec::new(),
            reservation_reads: Vec::new(),
            random_streams: Vec::new(),
            keyed_draw_retirement: Vec::new(),
            knowledge_writes: Vec::new(),
            plugin_ingress_targets: Vec::new(),
            visibility: StateVisibility::NextBoundary,
            boundary_schedule_horizon: SimDuration::ZERO,
            record_change_reads: Vec::new(),
        }
    }
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct BoundaryContext {
    pub boundary_id: BoundaryId,
    pub at: SimTime,
    pub phase: crate::BoundaryPhase,
    pub plugin: String,
    pub system: String,
    pub admitted_attempts: Vec<CommandAttemptId>,
    pub admitted_commands: Vec<CommandId>,
    pub admitted_ingress: Vec<IngressId>,
    pub admitted_events: Vec<EventId>,
    pub emitted_events: Vec<EventId>,
}

pub type BoundarySystemHandler =
    fn(&SimulationView<'_>, &BoundaryContext) -> Result<BoundaryProposal, CanwuError>;

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct BoundaryRequest {
    pub at: SimTime,
    pub cadences: Vec<SystemCadence>,
}

impl BoundaryRequest {
    #[must_use]
    pub const fn at(at: SimTime) -> Self {
        Self {
            at,
            cadences: Vec::new(),
        }
    }

    #[must_use]
    pub fn with_cadence(mut self, cadence: SystemCadence) -> Self {
        self.cadences.push(cadence);
        self
    }
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
pub struct BoundaryChange {
    pub plugin: String,
    pub system: String,
    pub state: StateKey,
    pub entity: EntityRef,
    pub component: String,
    pub previous: Option<Value>,
    pub value: Value,
    pub visibility: StateVisibility,
    pub summary: String,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum BoundaryEmissionKind {
    Change { change_index: u64 },
    RecordChange { change_index: u64 },
    KnowledgeChange { change_index: u64 },
    Explicit,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct BoundaryEmission {
    pub plugin: String,
    pub system: String,
    pub event: EventId,
    pub kind: BoundaryEmissionKind,
}

/// Durable, idempotent external-delivery identity derived from committed
/// boundary evidence. The engine creates one entry for every emission; a host
/// may deliver it at least once and use `delivery_id` as its idempotency key.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct OutboxEntry {
    pub delivery_id: String,
    pub boundary: BoundaryId,
    pub event: EventId,
    pub emission_index: u64,
    pub plugin: String,
    pub system: String,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct BoundaryIngressGeneration {
    pub ingress: IngressId,
    pub plugin: String,
    pub system: String,
    pub phase: crate::BoundaryPhase,
    pub visibility: StateVisibility,
}

/// The evidence of one `PublishKnowledge` directive: the bodies it stored,
/// in global ID order, and each holder's entries, in holder order. The
/// bodies are the ledger's own: the journal shares them instead of copying
/// them. The entries are as published: a retention policy that later clears
/// an entry, or a name in it, does not change this evidence.
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
pub struct BoundaryKnowledgeChange {
    pub plugin: String,
    pub system: String,
    pub phase: crate::BoundaryPhase,
    pub producer_correlation: Option<String>,
    pub visibility: StateVisibility,
    pub summary: String,
    pub supersession: KnowledgeSupersession,
    pub records: Vec<Arc<KnowledgeRecordBody>>,
    pub holders: Vec<HolderPublication>,
}

/// One holder's entries of one publication, in local and global ID order.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct HolderPublication {
    /// The holder that received the entries.
    pub holder: KnowledgeHolderRef,
    /// The holder's entries, one per body of its group, each naming its body
    /// by global ID and carrying the holder-local ID and the supersession it
    /// was published with.
    pub entries: Vec<HolderEntry>,
}

impl BoundaryKnowledgeChange {
    /// The number of entries over every holder.
    #[must_use]
    pub fn entry_count(&self) -> usize {
        self.holders
            .iter()
            .map(|publication| publication.entries.len())
            .sum()
    }

    /// The body with a global ID among this publication's bodies.
    #[must_use]
    pub fn body(&self, id: canwu_core::KnowledgeRecordId) -> Option<&Arc<KnowledgeRecordBody>> {
        self.records
            .binary_search_by_key(&id, |body| body.id)
            .ok()
            .map(|index| &self.records[index])
    }

    /// The entries this publication gave `holder`, in ID order; none when
    /// the holder received nothing. `holders` is sorted, so this is a binary
    /// search.
    #[must_use]
    pub fn entries_of(&self, holder: &KnowledgeHolderRef) -> &[HolderEntry] {
        self.holders
            .binary_search_by(|publication| publication.holder.cmp(holder))
            .map_or(&[], |index| self.holders[index].entries.as_slice())
    }

    /// The bodies this publication gave `holder`, in ID order, without
    /// assembling records.
    pub fn bodies_of<'a>(
        &'a self,
        holder: &KnowledgeHolderRef,
    ) -> impl Iterator<Item = &'a KnowledgeRecordBody> + 'a {
        self.entries_of(holder)
            .iter()
            .filter_map(|entry| self.body(entry.record).map(Arc::as_ref))
    }

    /// The records this publication gave `holder`, assembled as published,
    /// in ID order; none when the holder received nothing.
    pub fn records_of<'a>(
        &'a self,
        holder: &'a KnowledgeHolderRef,
    ) -> impl Iterator<Item = KnowledgeRecord> + 'a {
        self.entries_of(holder).iter().filter_map(move |entry| {
            self.body(entry.record)
                .map(|body| KnowledgeRecord::assemble(holder, entry, body))
        })
    }
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
pub struct BoundaryRecord {
    pub id: BoundaryId,
    pub at: SimTime,
    pub correlation_id: u64,
    pub cadences: Vec<SystemCadence>,
    /// The calendar marks of the calendar ingress the boundary admitted, in
    /// canonical order; each mark's cadence is among `cadences`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub calendar_marks: Vec<CalendarMark>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub admitted_attempts: Vec<CommandAttemptId>,
    pub admitted_commands: Vec<CommandId>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub admitted_ingress: Vec<IngressId>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub generated_ingress: Vec<BoundaryIngressGeneration>,
    pub admitted_events: Vec<EventId>,
    pub reservation_offers: Vec<ReservationOfferRecord>,
    pub reservation_requests: Vec<ReservationRequestRecord>,
    pub allocations: Vec<ReservationAllocation>,
    #[serde(default)]
    pub random_draws: Vec<RandomDrawId>,
    pub changes: Vec<BoundaryChange>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub record_changes: Vec<DomainRecordChange>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub knowledge_changes: Vec<BoundaryKnowledgeChange>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub maintenance_changes: Vec<crate::MaintenanceChangeRecord>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub maintenance_terminal_root: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub person_availability_changes: Vec<BoundaryPersonAvailabilityChange>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub created_persons: Vec<BoundaryPersonCreation>,
    /// Rule-evaluation traces recorded by this boundary's systems, in system
    /// execution order.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub evaluation_traces: Vec<crate::BoundaryEvaluationTrace>,
    /// Transition manifests registered in this boundary, in admission order.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub transition_manifests: Vec<crate::PendingTransitionManifest>,
    /// Manifests settled at this, their ready boundary, in manifest-ID order.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub transition_audits: Vec<crate::TransitionAuditRecord>,
    /// Seat rebindings this boundary admitted, decided in admission order
    /// before any other ingress it admitted.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub seat_rebindings: Vec<crate::BoundarySeatRebinding>,
    pub emissions: Vec<BoundaryEmission>,
    #[serde(default)]
    /// Untagged legacy full-state hash or a `v1:` incremental state commitment.
    pub state_hash: Option<String>,
    #[serde(default)]
    pub previous_hash: String,
    #[serde(default)]
    pub hash: String,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct BoundaryReceipt {
    pub boundary_id: BoundaryId,
    pub settled_at: SimTime,
    pub emitted_events: Vec<EventId>,
    pub generated_ingress: Vec<IngressId>,
    pub random_draws: Vec<RandomDrawId>,
    pub boundary_hash: String,
    pub change_count: usize,
    pub record_change_count: usize,
    /// `PublishKnowledge` directives committed.
    pub knowledge_batch_count: usize,
    /// Knowledge record bodies stored.
    pub knowledge_record_count: usize,
    /// Holder entries added, one per holder and body.
    pub knowledge_entry_count: usize,
    pub allocations: Vec<ReservationAllocation>,
    /// Engine-allocated IDs of persons created in this boundary, keyed by
    /// producing plugin, system, and correlation.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub created_persons: Vec<CreatedPerson>,
    /// Transition manifests settled at this boundary, in manifest-ID order.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub transition_audits: Vec<crate::TransitionAuditRecord>,
    /// Seat rebindings this boundary admitted, in admission order.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub seat_rebindings: Vec<crate::BoundarySeatRebinding>,
}
