use super::{
    ActorKnowledge, Army, ArmyId, BoundaryId, BoundaryKnowledgeChange, CanwuError, CauseRef,
    CommandId, CommandRecord, CreatedPerson, DecisionAttemptRecord, DecisionControllerBinding,
    DecisionRequestId, DecisionTicket, DecisionTicketId, DomainRecord, DomainRecordChangeCursor,
    DomainRecordChangeEntry, DomainRecordChangePage, DomainRecordKind, DomainRecordKindsChanged,
    DomainRecordRef, DomainRecordType, DomainRecordVersionRef, DomainRecordVersionSource,
    EntityRef, ErrorCode, EventId, EvidenceRef, Government, GovernmentId, HashSet, IngressId,
    IngressPayload, IngressQueueKey, IngressRecord, KnowledgeHolderRef, KnowledgeQuery, Person,
    PersonAvailability, PersonId, PluginComponentKey, PluginComponentRecord, RandomOperationTarget,
    RandomStreamKey, RefCell, ReservationAllocation, ReservationRef, Route, RouteId,
    RuntimeCurrentState, RuntimeEvidence, RuntimeState, SimEvent, SimTime, StateKey, Territory,
    TerritoryId, TypedDomainRecordRef, Value, component_key, domain_record_candidates,
    live_current_domain_record_version, random, records, retained_domain_record_version,
    retained_evidence_time, validate_domain_record_page_request, validation,
};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

pub(super) enum SimulationViewState<'a> {
    Runtime(&'a RuntimeState),
    Boundary {
        current: &'a RuntimeCurrentState,
        now: SimTime,
        runtime: &'a RuntimeState,
    },
}

impl SimulationViewState<'_> {
    const fn current(&self) -> &RuntimeCurrentState {
        match self {
            Self::Runtime(state) => &state.current,
            Self::Boundary { current, .. } => current,
        }
    }

    const fn now(&self) -> SimTime {
        match self {
            Self::Runtime(state) => state.scheduler.now,
            Self::Boundary { now, .. } => *now,
        }
    }

    const fn evidence(&self) -> &RuntimeEvidence {
        match self {
            Self::Runtime(state) => &state.evidence,
            Self::Boundary { runtime, .. } => &runtime.evidence,
        }
    }

    const fn runtime(&self) -> &RuntimeState {
        match self {
            Self::Runtime(state) | Self::Boundary { runtime: state, .. } => state,
        }
    }
}

pub struct SimulationView<'a> {
    pub(super) state: SimulationViewState<'a>,
    pub(super) state_owners: &'a BTreeMap<StateKey, String>,
    /// Registered domain record schemas, for the knowledge-holder rule.
    pub(super) record_schemas: &'a records::DomainRecordSchemas,
    /// The kinds the run's record change index holds: those some registered
    /// boundary system declares a change read of.
    pub(super) record_change_kinds: &'a BTreeSet<DomainRecordKind>,
    /// A boundary system's own `record_change_reads` (sorted): the only
    /// kinds whose changes it may read. `None` for other readers, which may
    /// read the changes of any indexed kind.
    pub(super) allowed_change_reads: Option<&'a [DomainRecordKind]>,
    pub(super) reader: Option<&'a str>,
    pub(super) allowed_reads: Option<&'a [StateKey]>,
    pub(super) allowed_ingress: Option<&'a HashSet<IngressId>>,
    pub(super) ingress_plugin: Option<&'a str>,
    pub(super) component_overlay: Option<&'a BTreeMap<PluginComponentKey, PluginComponentRecord>>,
    pub(super) proposed_components: Option<&'a BTreeMap<PluginComponentKey, PluginComponentRecord>>,
    pub(super) record_overlay: Option<&'a super::records::DomainRecordOverlay>,
    pub(super) proposed_records: Option<&'a super::records::DomainRecordOverlay>,
    pub(super) boundary_id: Option<BoundaryId>,
    pub(super) proposal_evidence: Option<&'a BTreeSet<EvidenceRef>>,
    pub(super) knowledge_overlay: Option<&'a canwu_knowledge::StagedKnowledgeEntries>,
    /// The entries of `knowledge_overlay`, filed for an arrivals read.
    pub(super) knowledge_arrivals_overlay: Option<&'a canwu_knowledge::StagedKnowledgeArrivals>,
    /// Registered knowledge schemas, for the retention a query reports.
    pub(super) knowledge_schemas: &'a super::knowledge::KnowledgeSchemas,
    /// The publication budget left at this view's cut.
    pub(super) knowledge_budget: super::KnowledgePublicationBudget,
    pub(super) allocations: Option<&'a BTreeMap<ReservationRef, ReservationAllocation>>,
    pub(super) allowed_reservations: Option<&'a [ReservationRef]>,
    pub(super) random_session: Option<RefCell<random::RandomSession>>,
    /// The plugin whose system, command, event system, or callback this view
    /// is for; `None` for a view that is no plugin's. Only an archive's owner
    /// plugin may collect its pins.
    pub(super) plugin: Option<&'a str>,
    /// Archive pin owners of the active plugins (archive to plugin).
    pub(super) archive_pin_owners: &'a BTreeMap<String, String>,
    /// Archive pin participants of the active plugins.
    pub(super) archive_pin_participants: &'a super::archive_pins::ArchivePinParticipants,
    /// The run's archive provider and object cache.
    pub(super) archive_attachment: &'a super::ArchiveAttachment,
    /// The scope slot this view borrows from its boundary; `None` for a view
    /// that owns its own (`own_archive_scope_slot`).
    pub(super) archive_scope_slot: Option<&'a super::ArchiveScopeSlot>,
    /// This view's own scope slot, used when it borrows none.
    pub(super) own_archive_scope_slot: super::ArchiveScopeSlot,
    pub(super) transitions: Option<&'a super::transitions::BoundaryTransitionLedger>,
    /// Summary of the boundary being settled, for boundary-system views.
    pub(super) current_boundary: Option<&'a super::BoundarySummary>,
    /// How far back this reader may look: the boundary system's own declared
    /// horizon, or zero for views that cannot declare the read.
    pub(super) boundary_schedule_horizon: canwu_time::SimDuration,
    /// Where this view's handler leaves host diagnostics
    /// ([`Self::record_host_diagnostic`]): a boundary system's and an
    /// event-driven system's view have one, which the runtime empties into
    /// the run after the handler returns; any other view has none.
    pub(super) host_diagnostics: Option<&'a super::profile::HostDiagnosticSink>,
}

impl SimulationView<'_> {
    /// Loads a package-owned cold object through the host provider attached to
    /// this runtime. Package code remains responsible for authenticating the
    /// bytes against its committed archive root before using them.
    pub fn plugin_archive_object(
        &self,
        namespace: &str,
        object_id: &str,
    ) -> Result<Option<Vec<u8>>, CanwuError> {
        self.archive_attachment
            .provider()
            .load_plugin_archive_object(namespace, object_id)
    }

    /// The attached store's object cache, or `None` with no store attached.
    /// See [`super::ArchiveObjectCache`] for the contract of what may be
    /// cached; [`Self::plugin_archive_object`] never reads through it.
    #[must_use]
    pub fn archive_object_cache(&self) -> Option<&super::ArchiveObjectCache> {
        self.archive_attachment.cache()
    }

    /// This scope's slot: one per boundary (shared by every system view of
    /// the boundary and by the archive pin participants they run), one per
    /// host admission or command call, and one per detached view; never
    /// shared between scopes, and never on the shared cache.
    #[must_use]
    pub fn archive_scope_slot(&self) -> &super::ArchiveScopeSlot {
        self.archive_scope_slot
            .unwrap_or(&self.own_archive_scope_slot)
    }

    /// The view an archive pin participant runs with: this view's state,
    /// cut, overlays, and scope slot, scoped to `reads` (the participant's
    /// own states), with no random session, ingress, reservations, change
    /// reads, or pin collection of its own.
    pub(super) fn archive_pin_participant_view<'b>(
        &'b self,
        plugin: &'b str,
        reader: &'b str,
        reads: &'b [StateKey],
        slot: &'b super::ArchiveScopeSlot,
    ) -> SimulationView<'b> {
        let state = match &self.state {
            SimulationViewState::Runtime(state) => SimulationViewState::Runtime(state),
            SimulationViewState::Boundary {
                current,
                now,
                runtime,
            } => SimulationViewState::Boundary {
                current,
                now: *now,
                runtime,
            },
        };
        SimulationView {
            state,
            state_owners: self.state_owners,
            record_schemas: self.record_schemas,
            record_change_kinds: self.record_change_kinds,
            allowed_change_reads: Some(&[]),
            reader: Some(reader),
            allowed_reads: Some(reads),
            allowed_ingress: None,
            ingress_plugin: None,
            component_overlay: self.component_overlay,
            proposed_components: self.proposed_components,
            record_overlay: self.record_overlay,
            proposed_records: self.proposed_records,
            boundary_id: self.boundary_id,
            proposal_evidence: self.proposal_evidence,
            knowledge_overlay: self.knowledge_overlay,
            knowledge_arrivals_overlay: self.knowledge_arrivals_overlay,
            knowledge_schemas: self.knowledge_schemas,
            knowledge_budget: self.knowledge_budget,
            allocations: None,
            allowed_reservations: None,
            random_session: None,
            plugin: Some(plugin),
            archive_pin_owners: &super::archive_pins::NO_ARCHIVE_PIN_OWNERS,
            archive_pin_participants: self.archive_pin_participants,
            archive_attachment: self.archive_attachment,
            archive_scope_slot: Some(slot),
            own_archive_scope_slot: super::ArchiveScopeSlot::default(),
            transitions: None,
            current_boundary: self.current_boundary,
            boundary_schedule_horizon: canwu_time::SimDuration::ZERO,
            host_diagnostics: None,
        }
    }

    #[must_use]
    pub const fn time(&self) -> SimTime {
        self.state.now()
    }

    /// Leaves the run's host a diagnostic named `name` with `detail`, in the
    /// form the plugin documents for `name`: something the host should know
    /// about how this system settled, which is not simulation state. The
    /// host reads it with [`super::Simulation::plugin_host_diagnostics`],
    /// counted under this view's plugin and `name`.
    ///
    /// Returns whether the run keeps it. A boundary system's view and an
    /// event-driven system's view keep it; the runtime takes it into the run
    /// when the handler returns, whether it returns `Ok` or `Err`, so a
    /// failed boundary still keeps it. Any other view (a command handler, a
    /// callback, a query, a maintenance participant) drops it. One handler
    /// call keeps at most [`super::MAX_RETAINED_PLUGIN_HOST_DIAGNOSTICS`];
    /// the rest return `false` and count as uncounted. So does one whose
    /// plugin and name would be a key past
    /// [`super::MAX_PLUGIN_HOST_DIAGNOSTIC_KEYS`], though it returns `true`,
    /// since the run sees it only after the handler returns. A name longer
    /// than [`super::MAX_PLUGIN_HOST_DIAGNOSTIC_NAME_BYTES`] or a detail
    /// longer than [`super::MAX_PLUGIN_HOST_DIAGNOSTIC_DETAIL_BYTES`] is cut
    /// at a character boundary.
    ///
    /// No handler reads it back, and nothing about it enters the
    /// simulation, its evidence, a snapshot, or a checkpoint.
    pub fn record_host_diagnostic(
        &self,
        name: impl Into<String>,
        detail: impl Into<String>,
    ) -> bool {
        self.host_diagnostics
            .is_some_and(|sink| sink.record(name.into(), detail.into()))
    }

    /// The host calendar marks of the boundary being settled, in canonical
    /// order: which calendars' periods start at this boundary (see
    /// [`super::CalendarMark`]). Empty in a boundary without marks and in a
    /// view that is not a boundary system's.
    ///
    /// It needs no read declaration: the marks are the host's calendar input
    /// to this boundary, like its time, and name no other source's work.
    #[must_use]
    pub fn calendar_marks(&self) -> &[super::CalendarMark] {
        self.current_boundary
            .map_or(&[], |boundary| boundary.calendar_marks.as_slice())
    }

    pub fn army(&self, id: ArmyId) -> Result<Option<&Army>, CanwuError> {
        self.require_read(&StateKey::core_armies())?;
        Ok(self.state.current().armies.get(&id).map(AsRef::as_ref))
    }

    /// Returns a person's record in the `WorldSnapshot` projection.
    ///
    /// `None` means the projection holds no record for the ID. A person that
    /// exists only in the entity registry, such as one created from an
    /// unplaced [`crate::PersonDraft`], has none; bind its identity with
    /// [`Self::persons_created_by_correlation`] and read its availability
    /// with [`Self::person_availability`].
    pub fn person(&self, id: PersonId) -> Result<Option<&Person>, CanwuError> {
        self.require_read(&StateKey::core_people())?;
        Ok(self.state.current().people.get(&id).map(AsRef::as_ref))
    }

    /// Whether a boundary's knowledge publication to `holder` would be
    /// accepted at this view's state: the holder rule the engine validates a
    /// `PublishKnowledge` directive with (an existing person who is not dead,
    /// an existing army or government, or an active, undeleted domain entity
    /// whose schema allows knowledge holders; no other core entity kind).
    ///
    /// A system that publishes to holders its records name checks this first
    /// and leaves an ineligible holder unpublished instead of failing its
    /// boundary.
    ///
    /// It reads person and entity state (the entity registry, people, armies,
    /// governments, person availability, and domain records with their
    /// schemas) without a read declaration. That is safe because the answer is
    /// exactly the holder check the engine applies, against the same state, to
    /// any `PublishKnowledge` directive the system proposes: a system that may
    /// publish already depends on that state through the validation of its
    /// own output, and the read reveals one yes or no for a holder the caller
    /// names, nothing it could not learn by proposing the publication.
    pub fn knowledge_holder_accepts_publication(
        &self,
        holder: &KnowledgeHolderRef,
    ) -> Result<bool, CanwuError> {
        Ok(super::knowledge::validate_holder_for_publication(
            holder,
            self.state.current(),
            self.record_schemas,
        )
        .is_ok())
    }

    /// The knowledge publication budget left at this system's cut: the
    /// boundary's limits less what every proposal validated earlier in the
    /// boundary (systems of earlier phases, and earlier systems of this
    /// phase in the registry's dispatch order) has taken, less what other
    /// plugins' reservations ([`crate::KnowledgePublicationReservation`])
    /// still hold unspent, with the per-directive bounds a publisher splits
    /// its groups against. Outside a boundary it is the whole budget.
    ///
    /// It needs no read declaration: the answer is the check the engine
    /// applies to this system's own proposal, as
    /// [`Self::knowledge_holder_accepts_publication`] is. A proposal that
    /// publishes more record bodies, holder entries, or payload bytes (each
    /// draft charged [`crate::KnowledgeRecordDraft::payload_bytes`]) than this
    /// fails the boundary with [`ErrorCode::KnowledgeLimitExceeded`]; a
    /// publisher that reads it first and defers what does not fit never
    /// does.
    #[must_use]
    pub const fn knowledge_publication_budget(&self) -> super::KnowledgePublicationBudget {
        self.knowledge_budget
    }

    /// Returns committed core availability for a person after an explicit
    /// `canwu.core.person_availability` read. `None` means alive and free.
    pub fn person_availability(
        &self,
        id: PersonId,
    ) -> Result<Option<&PersonAvailability>, CanwuError> {
        self.require_read(&StateKey::core_person_availability())?;
        Ok(self.state.current().person_availability.get(&id))
    }

    /// Finds committed person creations produced by one plugin with an exact
    /// correlation, so the proposing system can bind engine-allocated IDs at
    /// a later boundary. The lookup reads the persisted created-person
    /// registry, so it does not depend on retained evidence.
    pub fn persons_created_by_correlation(
        &self,
        plugin: &str,
        correlation: &str,
    ) -> Result<Vec<CreatedPerson>, CanwuError> {
        self.require_read(&StateKey::core_people())?;
        Ok(self
            .state
            .current()
            .created_persons
            .iter()
            .filter(|created| created.plugin == plugin && created.correlation == correlation)
            .cloned()
            .collect())
    }

    pub fn government(&self, id: GovernmentId) -> Result<Option<&Government>, CanwuError> {
        self.require_read(&StateKey::core_governments())?;
        Ok(self.state.current().governments.get(&id))
    }

    pub fn territory(&self, id: TerritoryId) -> Result<Option<&Territory>, CanwuError> {
        self.require_read(&StateKey::core_territories())?;
        Ok(self.state.current().territories.get(&id))
    }

    pub fn route(&self, id: RouteId) -> Result<Option<&Route>, CanwuError> {
        self.require_read(&StateKey::core_routes())?;
        Ok(self.state.current().routes.get(&id))
    }

    pub fn actor_knowledge(&self, actor: PersonId) -> Result<Option<&ActorKnowledge>, CanwuError> {
        self.require_read(&StateKey::core_knowledge())?;
        Ok(self.state.current().knowledge.for_actor(actor))
    }

    /// Counts record bodies in a knowledge namespace at the current
    /// proposal-visible cut. A body shared by several holders counts once.
    ///
    /// The committed ledgers keep a count per namespace, so the read costs
    /// the records the settling boundary has staged, not the records held.
    pub fn knowledge_record_count_in_namespace(
        &self,
        namespace: &str,
    ) -> Result<usize, CanwuError> {
        self.require_read(&StateKey::core_knowledge())?;
        let settled = self
            .state
            .current()
            .knowledge
            .record_count_in_namespace(namespace);
        let proposed = self.knowledge_overlay.map_or(0, |overlay| {
            overlay
                .values()
                .flat_map(BTreeMap::values)
                .filter(|(body, _)| body.schema.kind.namespace == namespace)
                .map(|(body, _)| body.id)
                .collect::<BTreeSet<_>>()
                .len()
        });
        settled.checked_add(proposed).ok_or_else(|| {
            CanwuError::new(
                ErrorCode::ValueOutOfRange,
                "knowledge namespace record count overflowed",
            )
        })
    }

    /// Queries holder-relative records for an omniscient plugin system.
    ///
    /// This enforces the declared `canwu.core.knowledge` read and returns an
    /// owned projection, with the retention of the schemas it is about. It is
    /// not an actor-facing authorization API.
    ///
    /// A page costs its page, not the holder's history: it seeks past
    /// `learned_after` and the cursor in the holder's page index of each
    /// schema it names, reads the entries it returns plus those its subject
    /// filter skips, and derives the read cut from the holder's running
    /// projection hash without reading an entry. The records the settling
    /// boundary staged for the holder are added for the read, at their own
    /// cost.
    pub fn knowledge_records(
        &self,
        holder: KnowledgeHolderRef,
        query: &KnowledgeQuery,
    ) -> Result<canwu_knowledge::KnowledgeQueryResult, CanwuError> {
        self.require_read(&StateKey::core_knowledge())?;
        let result = if let Some(overlay) = self.knowledge_overlay {
            self.state.current().knowledge.query_with_overlay(
                holder,
                query,
                self.boundary_id,
                overlay,
            )
        } else {
            self.state
                .current()
                .knowledge
                .query_current(holder, query, self.boundary_id)
        };
        let schemas = self.knowledge_schemas;
        result
            .map(|result| {
                result.with_retention(query, |schema| {
                    schemas.get(schema).map(|(_, schema)| schema.retention)
                })
            })
            .map_err(|error| match error {
                canwu_knowledge::KnowledgeQueryError::ReadCutUnavailable => CanwuError::new(
                    ErrorCode::KnowledgeReadCutUnavailable,
                    "knowledge cursor read cut is no longer available",
                ),
                canwu_knowledge::KnowledgeQueryError::InvalidLimit => CanwuError::new(
                    ErrorCode::KnowledgeLimitExceeded,
                    "knowledge query page size is outside the supported range",
                ),
                canwu_knowledge::KnowledgeQueryError::InvalidCursor
                | canwu_knowledge::KnowledgeQueryError::InvalidLedger
                | canwu_knowledge::KnowledgeQueryError::Encoding => CanwuError::new(
                    ErrorCode::InvalidKnowledgeRecord,
                    "knowledge query, cursor, or ledger is invalid",
                ),
            })
    }

    /// Returns the global IDs of a holder's current records of one schema
    /// kind, after an explicit `canwu.core.knowledge` read, so a publishing
    /// system can name the records its next record supersedes.
    ///
    /// A record is current when no record of the holder supersedes it. Only
    /// records of `kind` are returned, and an empty `subjects` selects every
    /// one of them. A record matches when it carries every listed subject,
    /// not when its subjects equal the list. A publisher that keeps several
    /// lines of records for one holder therefore gives each line a subject
    /// the others lack: a line whose subjects are a subset of another line's
    /// cannot be selected apart from it. Subjects are committed state;
    /// producer and correlation are recorded only on boundary evidence and
    /// are not keys. A schema kind has one owner plugin, so lines need
    /// telling apart only between systems or schema versions of one plugin.
    ///
    /// The read sees what the relation rule of
    /// [`crate::BoundaryDirective::PublishKnowledge`] admits: records committed
    /// by an earlier boundary, whatever their learned time, and records the
    /// settling boundary published with `SameBoundary` visibility in an
    /// earlier phase. Every returned ID is therefore a valid `supersedes` or
    /// `contradicts` target for a record this system publishes to the same
    /// holder with the same kind, and the IDs are already in the ascending
    /// order a draft requires.
    ///
    /// The answer comes from the committed knowledge ledger and the boundary
    /// being settled, never from retained evidence, so a live run, a run that
    /// sealed its evidence, a restored run, and exact replay return the same
    /// IDs.
    ///
    /// At most [`crate::KnowledgeLimitsV1::relations_per_record`] IDs are
    /// returned, the number one record may supersede. When more records
    /// match, the newest are returned, so a publisher always sees its own
    /// latest record, and [`crate::KnowledgeHeads::truncated`] is set. That is
    /// not an error: the publisher supersedes what was returned, and the
    /// older current records drain over its later publications.
    ///
    /// The read never walks the holder's ledger. Each holder ledger keeps an
    /// index of its current records by kind and by subject (see
    /// [`crate::HolderLedger::current_records`]); the read walks, newest
    /// first, the current records of `kind` that carry the listed subject the
    /// fewest of them carry, and stops after one match more than the bound.
    /// With no subjects or one subject it visits only matches; superseded
    /// records are never visited, however many the holder keeps. The records
    /// the settling boundary published to the holder are read as well.
    ///
    /// The IDs are global ledger IDs for boundary systems. Actor-facing reads
    /// keep using holder-local IDs.
    pub fn knowledge_heads(
        &self,
        holder: &KnowledgeHolderRef,
        kind: &canwu_core::KnowledgeRecordKind,
        subjects: &[canwu_knowledge::KnowledgeSubject],
    ) -> Result<super::KnowledgeHeads, CanwuError> {
        self.require_read(&StateKey::core_knowledge())?;
        let limit = super::KnowledgeLimitsV1::CURRENT.relations_per_record;
        if subjects.len() > limit {
            return Err(CanwuError::new(
                ErrorCode::KnowledgeLimitExceeded,
                "knowledge head subject filter exceeds the record relation limit",
            ));
        }
        Ok(super::knowledge::current_heads_at_cut(
            holder,
            kind,
            subjects,
            &self.state.current().knowledge.records,
            self.knowledge_overlay,
            limit,
        ))
    }

    /// Lists, one page at a time, which holders learned a record of
    /// `schemas` strictly after `learned_after`: one
    /// [`canwu_knowledge::KnowledgeArrival`] per held entry (holder, global
    /// and holder-local record ID, schema, learned time), never a payload, a
    /// subject, or a relation. An empty `schemas` names every schema, as in a
    /// [`KnowledgeQuery`].
    ///
    /// This is an omniscient read for boundary systems: it lists every
    /// holder's arrivals, whoever the reader is, and is not an actor-facing
    /// or authorization API. Code that acts for one actor must not show it
    /// what other holders learned. It needs the declared
    /// `canwu.core.knowledge` read, the grant every knowledge read of a
    /// boundary system has, which covers every holder and every schema; a
    /// reader without it is refused with [`ErrorCode::UndeclaredStateRead`].
    ///
    /// Arrivals come in canonical holder order, then each holder's page
    /// order (learned time, then local ID), after the exclusive cursor
    /// `after`, which is the last arrival of the previous page. A page is
    /// 1 to [`canwu_knowledge::MAX_KNOWLEDGE_PAGE_SIZE`] arrivals; another
    /// size is refused with [`ErrorCode::KnowledgeLimitExceeded`].
    ///
    /// The pages are exactly the union, over every holder in holder order,
    /// of a [`canwu_knowledge::KnowledgeHistoryView::FullHistory`] page of
    /// [`Self::knowledge_records`] with the same schemas and `learned_after`
    /// at the same cut: the records the settling boundary staged with
    /// same-boundary visibility are included as that read includes them, an
    /// entry that has left its holder (retired or removed) is not, and a
    /// superseded entry still held is.
    ///
    /// # Cut rule and cursor lifetime
    ///
    /// The cut is a learned time. An entry's learned time is the time of the
    /// boundary that published it, in whole minutes, so nothing is learned
    /// strictly between two boundary times; but entries learned at a time `T` can
    /// commit after a reader at `T` ran: those published in phase 13, those with
    /// next-boundary visibility, and those of a later boundary at the same instant
    /// `T`. So a reader that cut at the time of its last read would lose them.
    ///
    /// The rule: a reader whose last read was at a boundary of time `T` reads
    /// next with `learned_after` one minute before `T`
    /// (`SimTime::from_minutes(T.as_minutes() - 1)`), so the read returns every
    /// arrival learned at `T` or later. It must remember every (holder, record)
    /// pair it has seen with a learned time of `T`, seen at any of its reads at
    /// any boundary at `T`, not only the last one, and drop those pairs from
    /// what the read returns. Pairs learned before `T` may be forgotten. A
    /// first read uses `SimTime::from_minutes(i64::MIN)` and remembers nothing.
    /// Read so, every entry held at a read is reported once, at the first read
    /// that sees it, whatever the boundary instants. An entry that leaves its
    /// holder (retired or removed) before any read sees it is never reported.
    ///
    /// A cursor is valid only within the view, and so the handler call, that
    /// returned it: it pages one read and carries no read cut. Kept across
    /// boundaries it would continue by position and skip the later arrivals of
    /// every holder before it.
    ///
    /// # Cost
    ///
    /// The read never opens a holder ledger. The committed ledgers keep an
    /// index of every held entry by schema, learned time, holder, and local
    /// ID, derived from the entries and built on the first read after a
    /// restore; the boundary keeps one of the same shape for what it
    /// staged. A page seeks, in each, once per (named schema, instant after
    /// the cut) that holds an entry and once to the page window inside that
    /// instant (past the cursor), then reads at most `limit + 2` entries of
    /// the instant; a schema with no arrival after the cut costs one seek,
    /// and no page re-reads what lies before its cursor. The cost scales
    /// with every holder's arrivals of the named schemas after the cut, not
    /// with the holders a reader cares about.
    ///
    /// The answer depends only on the committed ledgers and the boundary
    /// being settled, so a live run, a sealed run, a restored run, a fork,
    /// and exact replay read the same pages.
    pub fn knowledge_arrivals(
        &self,
        schemas: &[canwu_core::KnowledgeSchemaId],
        learned_after: SimTime,
        after: Option<&canwu_knowledge::KnowledgeArrivalCursor>,
        limit: u32,
    ) -> Result<canwu_knowledge::KnowledgeArrivalPage, CanwuError> {
        self.require_read(&StateKey::core_knowledge())?;
        self.state
            .current()
            .knowledge
            .records
            .arrivals(
                schemas,
                learned_after,
                after,
                limit,
                self.knowledge_arrivals_overlay,
            )
            .map_err(|error| match error {
                canwu_knowledge::KnowledgeQueryError::InvalidLimit => CanwuError::new(
                    ErrorCode::KnowledgeLimitExceeded,
                    "knowledge arrivals page size is outside the supported range",
                ),
                canwu_knowledge::KnowledgeQueryError::ReadCutUnavailable
                | canwu_knowledge::KnowledgeQueryError::InvalidCursor
                | canwu_knowledge::KnowledgeQueryError::InvalidLedger
                | canwu_knowledge::KnowledgeQueryError::Encoding => CanwuError::new(
                    ErrorCode::InvalidKnowledgeRecord,
                    "knowledge arrivals read is invalid",
                ),
            })
    }

    /// Resolves an exact command ID from the retained runtime journal in O(1).
    ///
    /// A sealed command remains valid identity evidence. Its payload stays
    /// readable while the continuation closure pins it (the cause of pending
    /// work, or a payload-required declaration); otherwise lookup returns
    /// [`ErrorCode::EvidenceContentUnavailable`]. `None` means no command with
    /// this ID was committed.
    pub fn command(&self, id: CommandId) -> Result<Option<&CommandRecord>, CanwuError> {
        self.require_read(&StateKey::core_commands())?;
        let retained = self.state.evidence().command_record(id);
        if retained.is_none()
            && archived_ordinal(id.get(), self.state.evidence().archived.command_count)
        {
            return Err(CanwuError::new(
                ErrorCode::EvidenceContentUnavailable,
                "command identity is archived; payload inspection requires an archive provider",
            ));
        }
        Ok(retained)
    }

    /// Resolves an exact event ID from the retained runtime journal in O(1).
    ///
    /// A sealed event remains valid identity evidence. Its payload stays
    /// readable while the continuation closure pins it (the cause of pending
    /// work, or a payload-required declaration); otherwise lookup returns
    /// [`ErrorCode::EvidenceContentUnavailable`]. `None` means no event with
    /// this ID was committed.
    pub fn event(&self, id: EventId) -> Result<Option<&SimEvent>, CanwuError> {
        self.require_read(&StateKey::core_events())?;
        let retained = self.state.evidence().event_record(id);
        if retained.is_none()
            && archived_ordinal(id.get(), self.state.evidence().archived.event_count)
        {
            return Err(CanwuError::new(
                ErrorCode::EvidenceContentUnavailable,
                "event identity is archived; payload inspection requires an archive provider",
            ));
        }
        Ok(retained)
    }

    /// Whether a boundary system may schedule ingress
    /// (`BoundaryDirective::ScheduleIngress` or `SchedulePluginIngress`) in
    /// this run. A run that holds direct command history cannot add
    /// canonical ingress, and a boundary whose system schedules some then
    /// fails with `MixedCommandIngress`; a system that can do without the
    /// packet checks this first. The answer depends only on the run's
    /// command history, so a restore, a seal, and an exact replay give the
    /// same one.
    #[must_use]
    pub fn can_schedule_ingress(&self) -> bool {
        !validation::runtime_has_unqueued_command_history(self.state.runtime())
    }

    /// Whether a dependency on this ingress record can be declared now with
    /// the same outcome in every run, sealed or not: the record is still
    /// queued, or the boundary being settled admitted it.
    ///
    /// A seal keeps every queued record, and a declared one for as long as a
    /// current record declares it, so a record declared while it is queued or
    /// just admitted stays readable to the provenance reads. Any other record
    /// may already be sealed and dropped in some run, where declaring it makes
    /// every later seal and continuation checkpoint fail with
    /// [`ErrorCode::ArchiveNotReady`]; whether this run happens to hold it
    /// does not count. A record the reader's own current declarations keep is
    /// declarable too, which the reader knows from its own state.
    pub fn ingress_is_declarable(&self, id: IngressId) -> Result<bool, CanwuError> {
        self.require_read(&StateKey::core_ingress())?;
        if self
            .allowed_ingress
            .is_some_and(|admitted| admitted.contains(&id))
        {
            return Ok(true);
        }
        Ok(self
            .state
            .evidence()
            .ingress_record(id)
            .is_some_and(|record| {
                self.state
                    .runtime()
                    .scheduler
                    .pending_ingress
                    .contains(&IngressQueueKey::from_record(record))
            }))
    }

    pub fn ingress(&self, id: IngressId) -> Result<Option<&IngressRecord>, CanwuError> {
        self.require_read(&StateKey::core_ingress())?;
        if self
            .allowed_ingress
            .is_none_or(|allowed| !allowed.contains(&id))
        {
            return Ok(None);
        }
        let record = self.state.evidence().ingress_record(id);
        if record.is_none()
            && archived_ordinal(id.get(), self.state.evidence().archived.ingress_count)
        {
            return Err(CanwuError::new(
                ErrorCode::EvidenceContentUnavailable,
                "ingress identity is archived; payload inspection requires an archive provider",
            ));
        }
        if let (Some(owner), Some(record)) = (self.ingress_plugin, record)
            && !matches!(
                &record.payload,
                IngressPayload::Plugin { plugin, .. } if plugin == owner
            )
        {
            return Ok(None);
        }
        Ok(record)
    }

    /// A retained record that is still queued, or that a terminal
    /// cancellation withdrew, was never admitted and is not durable evidence
    /// of a delivered packet.
    fn ingress_is_pending_or_cancelled(&self, record: &IngressRecord) -> bool {
        let scheduler = &self.state.runtime().scheduler;
        scheduler.cancelled_ingress.contains(&record.id)
            || scheduler
                .pending_ingress
                .contains(&IngressQueueKey::from_record(record))
    }

    /// Lists the still-pending plugin ingress that this boundary system's own
    /// plugin scheduled inside the engine and may withdraw with
    /// [`crate::BoundaryDirective::CancelPluginIngress`], in ingress-ID order.
    ///
    /// Only items due strictly after the view time are listed. Items that a
    /// boundary directive scheduled earlier in the current boundary appear
    /// from the next boundary; items generated by this plugin's commands are
    /// listed as soon as they are queued. Views that are not bound to a
    /// boundary system list nothing.
    pub fn cancellable_plugin_ingress(&self) -> Result<Vec<&IngressRecord>, CanwuError> {
        self.require_read(&StateKey::core_ingress())?;
        let Some(owner) = self.ingress_plugin else {
            return Ok(Vec::new());
        };
        let now = self.state.now();
        let evidence = self.state.evidence();
        let mut records = Vec::new();
        for key in &self.state.runtime().scheduler.pending_ingress {
            if key.due_at <= now {
                continue;
            }
            let Some(record) = evidence.ingress_record(key.id) else {
                continue;
            };
            let IngressPayload::Plugin { plugin, .. } = &record.payload else {
                continue;
            };
            let issued_by_owner = match &record.cause {
                Some(CauseRef::Command(_)) => plugin == owner,
                Some(CauseRef::Boundary(boundary)) => match evidence.retained_boundary(*boundary) {
                    Some(boundary) => boundary.generated_ingress.iter().any(|generation| {
                        generation.ingress == record.id && generation.plugin == owner
                    }),
                    None => evidence
                        .pinned
                        .generation(record.id)
                        .is_some_and(|generation| generation.issuer == owner),
                },
                Some(CauseRef::System(_) | CauseRef::Event(_)) | None => false,
            };
            if issued_by_owner {
                records.push(record);
            }
        }
        records.sort_by_key(|record| record.id);
        Ok(records)
    }

    /// Returns the boundaries of the half-open window `from..to` after an
    /// explicit `canwu.core.boundary_schedule` read: those settled in it, the
    /// boundary being settled when this view belongs to a boundary system and
    /// its time is in the window, and those still queued in it, so a system
    /// can count a period's boundaries before it carries work into one more.
    ///
    /// The settled list is replay-stable: it is the same in a live run, a
    /// sealed run, a restored run, and its exact replay. A system may look
    /// back only as far as its own
    /// [`super::BoundarySystemContract::boundary_schedule_horizon`]; the run
    /// keeps settled boundaries for the longest horizon any system declares.
    /// Queued boundaries are the distinct due times in the window in the
    /// canonical queues at or after the view time, so they are a lower bound
    /// (see [`super::BoundaryWindow`]). Work proposed by the current boundary
    /// is queued when the boundary commits and is listed from the next
    /// boundary on; ingress queued by a command handler is listed as soon as
    /// it is queued.
    ///
    /// # Errors
    ///
    /// Returns `ValueOutOfRange` when `to` precedes `from`, and
    /// `EvidenceUnavailable` when `from` lies further back from the view time
    /// than this system's declared horizon.
    ///
    /// Only phased boundary systems may declare the read. It names other
    /// plugins' queued packet types, classes, and origins, never payloads, so
    /// a system can count sources it does not own; `canwu.core.ingress`
    /// resolves only the reader's own admitted packets.
    pub fn boundaries_between(
        &self,
        from: SimTime,
        to: SimTime,
    ) -> Result<super::BoundaryWindow, CanwuError> {
        self.require_read(&StateKey::core_boundary_schedule())?;
        super::boundary_window::boundary_window(
            self.state.runtime(),
            self.boundary_schedule_horizon,
            from,
            to,
            self.state.now(),
            self.current_boundary,
        )
    }

    /// Lists the pending transition manifests that this boundary system's
    /// plugin coordinates or participates in, in manifest-ID order, after an
    /// explicit `canwu.core.transitions` read.
    ///
    /// A manifest's expected versions name other plugins' records, so the
    /// list is relative to the reading plugin; other plugins' manifests and
    /// views not bound to a boundary system list nothing. Inside a boundary,
    /// a manifest registered by an earlier phase is listed from the next phase
    /// on, and a manifest that settled at phase 11 is no longer listed. A
    /// participant stages for the manifests whose `ready_at` is the current
    /// boundary and that list its plugin.
    pub fn transition_manifests(
        &self,
    ) -> Result<Vec<&super::PendingTransitionManifest>, CanwuError> {
        self.require_read(&StateKey::core_transitions())?;
        let (Some(reader), Some(ledger)) = (self.ingress_plugin, self.transitions) else {
            return Ok(Vec::new());
        };
        Ok(ledger
            .pending()
            .filter(|manifest| manifest.involves(reader))
            .collect())
    }

    /// Returns the audits of the transition manifests that settled at phase 11
    /// of the current boundary and that this boundary system's plugin
    /// coordinates or participates in, in manifest-ID order, after an
    /// explicit `canwu.core.transitions` read.
    ///
    /// A failed audit fails the boundary instead of leaving a record, so every
    /// outcome is [`crate::TransitionAuditOutcome::Committed`] or
    /// [`crate::TransitionAuditOutcome::Expired`]. Earlier phases and views
    /// not bound to a boundary system see no audits; hosts read settled
    /// audits from [`crate::BoundaryRecord::transition_audits`] and
    /// [`crate::BoundaryReceipt::transition_audits`].
    pub fn transition_audits(&self) -> Result<Vec<&super::TransitionAuditRecord>, CanwuError> {
        self.require_read(&StateKey::core_transitions())?;
        let (Some(reader), Some(ledger)) = (self.ingress_plugin, self.transitions) else {
            return Ok(Vec::new());
        };
        Ok(ledger
            .audits()
            .iter()
            .filter(|audit| audit.involves(reader))
            .collect())
    }

    /// Matches retained, plugin-generated ingress provenance without exposing its payload.
    ///
    /// A packet matches when a boundary system of `plugin` generated it for
    /// `plugin` itself with `packet_type`, so a cross-plugin packet matches
    /// neither plugin and a packet no boundary generated never matches.
    /// Durable evidence may cite ingress admitted at an earlier boundary, but a
    /// generated record still waiting in the scheduler, or withdrawn by a
    /// cancellation, is not admissible. A sealed packet answers from the
    /// provenance fact the continuation closure keeps while the packet is
    /// pending or a current record declares it; the fact carries the packet's
    /// status. A sealed packet without one (first declared after its seal and
    /// no longer held) returns [`ErrorCode::EvidenceContentUnavailable`].
    pub fn plugin_ingress_matches(
        &self,
        id: IngressId,
        plugin: &str,
        packet_type: &str,
    ) -> Result<bool, CanwuError> {
        self.require_read(&StateKey::core_ingress())?;
        let record = self.state.evidence().retained_ingress(id);
        if record.is_none()
            && let Some(fact) = self.state.evidence().pinned.fact(id)
        {
            // A packet no boundary generated never matches; a generated one
            // matches once admitted, when the queried plugin both issued it
            // and receives it, as the retained check below requires.
            return Ok(fact.generation.as_ref().is_some_and(|generation| {
                generation.status == super::PluginIngressStatus::Admitted
                    && generation.issuer == plugin
                    && generation.target_plugin == plugin
                    && generation.packet_type == packet_type
            }));
        }
        if record.is_none()
            && archived_ordinal(id.get(), self.state.evidence().archived.ingress_count)
        {
            return Err(CanwuError::new(
                ErrorCode::EvidenceContentUnavailable,
                "ingress is archived without a kept provenance fact; declare it as an identity-only dependency to keep one",
            ));
        }
        let Some(record) = record else {
            return Ok(false);
        };
        if self.ingress_is_pending_or_cancelled(record) {
            return Ok(false);
        }
        if !matches!(
            &record.payload,
            IngressPayload::Plugin {
                plugin: actual_plugin,
                packet_type: actual_packet_type,
                ..
            } if actual_plugin == plugin && actual_packet_type == packet_type
        ) {
            return Ok(false);
        }
        let Some(CauseRef::Boundary(boundary_id)) = record.cause.as_ref() else {
            return Ok(false);
        };
        let boundary = self.state.evidence().retained_boundary(*boundary_id);
        if boundary.is_none()
            && archived_ordinal(
                boundary_id.get(),
                self.state.evidence().archived.boundary_count,
            )
        {
            return Err(CanwuError::new(
                ErrorCode::EvidenceContentUnavailable,
                "ingress producer boundary is archived; provenance inspection requires an archive provider",
            ));
        }
        Ok(boundary.is_some_and(|boundary| {
            boundary
                .generated_ingress
                .iter()
                .any(|generation| generation.ingress == id && generation.plugin == plugin)
        }))
    }

    /// Matches a retained plugin ingress to an exact provider payload and
    /// delivery time. Payload inspection is limited to records the runtime
    /// holds: retained ones, and sealed ones the continuation closure pins
    /// with their provenance fact, whose status must be admitted. A sealed
    /// packet whose fact says no boundary generated it never matches; any
    /// other sealed packet without both returns
    /// [`ErrorCode::EvidenceContentUnavailable`].
    pub fn plugin_ingress_payload_matches(
        &self,
        id: IngressId,
        plugin: &str,
        packet_type: &str,
        occurred_at: SimTime,
        expected_payload: &Value,
    ) -> Result<bool, CanwuError> {
        self.require_read(&StateKey::core_ingress())?;
        let evidence = self.state.evidence();
        let retained = evidence.retained_ingress(id);
        let fact = evidence.pinned.fact(id);
        if retained.is_none() && fact.is_some_and(|fact| fact.generation.is_none()) {
            // A kept sealed record no boundary generated never matches.
            return Ok(false);
        }
        let generation = evidence.pinned.generation(id);
        let pinned = evidence
            .pinned
            .ingress
            .get(&id)
            .filter(|_| generation.is_some())
            .map(std::sync::Arc::as_ref);
        let Some(record) = retained.or(pinned) else {
            if archived_ordinal(id.get(), evidence.archived.ingress_count) {
                return Err(CanwuError::new(
                    ErrorCode::EvidenceContentUnavailable,
                    "provider ingress payload is archived; exact legal signal binding requires retained content",
                ));
            }
            return Ok(false);
        };
        let admitted = match (retained, generation) {
            (Some(record), _) => !self.ingress_is_pending_or_cancelled(record),
            (None, Some(generation)) => generation.status == super::PluginIngressStatus::Admitted,
            (None, None) => false,
        };
        if !admitted {
            return Ok(false);
        }
        let IngressPayload::Plugin {
            plugin: actual_plugin,
            packet_type: actual_packet_type,
            payload,
            ..
        } = &record.payload
        else {
            return Ok(false);
        };
        if actual_plugin != plugin
            || actual_packet_type != packet_type
            || record.due_at != occurred_at
            || payload != expected_payload
        {
            return Ok(false);
        }
        let Some(CauseRef::Boundary(boundary_id)) = record.cause.as_ref() else {
            return Ok(false);
        };
        if retained.is_none()
            && let Some(generation) = generation
        {
            return Ok(generation.producer_boundary == *boundary_id && generation.issuer == plugin);
        }
        let boundary = self.state.evidence().retained_boundary(*boundary_id);
        if boundary.is_none()
            && archived_ordinal(
                boundary_id.get(),
                self.state.evidence().archived.boundary_count,
            )
        {
            return Err(CanwuError::new(
                ErrorCode::EvidenceContentUnavailable,
                "provider ingress producer boundary is archived; exact legal signal binding requires retained content",
            ));
        }
        Ok(boundary.is_some_and(|boundary| {
            boundary
                .generated_ingress
                .iter()
                .any(|generation| generation.ingress == id && generation.plugin == plugin)
        }))
    }

    /// Returns `canonical_hash(domain, &(due_at, payload))` of an admitted,
    /// boundary-generated plugin packet, without exposing the payload, when
    /// [`Self::plugin_ingress_matches`] matches it to `plugin` and
    /// `packet_type`; `None` when it does not or the runtime no longer holds
    /// its record (retained, or pinned by the continuation closure).
    ///
    /// A reader that will later need to recognize the packet's exact content
    /// keeps the hash in its own state and compares it with
    /// `canonical_hash(domain, &(expected_due_at, &expected_payload))`, so the
    /// later check reads no retained evidence. A reader whose decision must not
    /// depend on sealing takes the hash only of packets its boundary admits,
    /// which every run holds: retained, or pinned while they were pending.
    pub fn plugin_ingress_payload_hash(
        &self,
        id: IngressId,
        plugin: &str,
        packet_type: &str,
        domain: &str,
    ) -> Result<Option<String>, CanwuError> {
        if !self.plugin_ingress_matches(id, plugin, packet_type)? {
            return Ok(None);
        }
        let Some(record) = self.state.evidence().ingress_record(id) else {
            return Ok(None);
        };
        let IngressPayload::Plugin { payload, .. } = &record.payload else {
            return Ok(None);
        };
        super::canonical_hash(domain, &(record.due_at, payload)).map(Some)
    }

    /// Returns the retained outcome for one exact decision request.
    pub fn decision_attempt(
        &self,
        request_id: DecisionRequestId,
    ) -> Result<Option<&DecisionAttemptRecord>, CanwuError> {
        self.require_read(&StateKey::core_decisions())?;
        Ok(self.state.current().decisions.attempt(request_id))
    }

    /// Returns one current decision-controller binding after an explicit core read.
    pub fn decision_controller(
        &self,
        id: &str,
    ) -> Result<Option<&DecisionControllerBinding>, CanwuError> {
        self.require_read(&StateKey::core_decisions())?;
        Ok(self.state.current().decisions.controller(id))
    }

    /// Returns one current decision ticket after an explicit core read.
    pub fn decision_ticket(
        &self,
        id: DecisionTicketId,
    ) -> Result<Option<&DecisionTicket>, CanwuError> {
        self.require_read(&StateKey::core_decisions())?;
        Ok(self.state.current().decisions.ticket(id))
    }

    /// The tickets the current boundary's admitted decision `Open`s created,
    /// in admission order, at their current version (a ticket the same
    /// boundary also resolved or cancelled is listed in that state), after
    /// an explicit [`StateKey::core_decisions`] read.
    ///
    /// A boundary system reads the boundary it settles: the boundary admits
    /// its decision ingress before any system runs. A plugin command handler
    /// admitted in the same boundary sees the `Open`s admitted before its
    /// command; a view outside a boundary sees the latest settled boundary's.
    /// It is decision state, persisted and committed, so a sealed, restored,
    /// or replayed run gives the same answer; it costs the tickets listed.
    pub fn decision_tickets_opened(
        &self,
    ) -> Result<impl Iterator<Item = &DecisionTicket>, CanwuError> {
        self.require_read(&StateKey::core_decisions())?;
        Ok(self.state.current().decisions.tickets_opened_in_batch())
    }

    /// The open tickets whose decision maker is `decision_maker`, in
    /// ticket-ID order, after an explicit [`StateKey::core_decisions`] read.
    ///
    /// Served by an index of the open tickets that every ticket mutation
    /// keeps and a load rebuilds, so it costs one lookup plus the tickets
    /// listed, not the decision history. A boundary system sees the
    /// boundary's admitted decision ingress and expirations applied.
    pub fn open_decision_tickets_of<'s>(
        &'s self,
        decision_maker: &EntityRef,
    ) -> Result<impl Iterator<Item = &'s DecisionTicket> + use<'s>, CanwuError> {
        self.require_read(&StateKey::core_decisions())?;
        Ok(self
            .state
            .current()
            .decisions
            .open_tickets_of_decision_maker(decision_maker))
    }

    /// The open tickets assigned to the controller `controller_id`, in
    /// ticket-ID order, after an explicit [`StateKey::core_decisions`] read;
    /// indexed like [`Self::open_decision_tickets_of`].
    pub fn open_decision_tickets_of_controller<'s>(
        &'s self,
        controller_id: &str,
    ) -> Result<impl Iterator<Item = &'s DecisionTicket> + use<'s>, CanwuError> {
        self.require_read(&StateKey::core_decisions())?;
        Ok(self
            .state
            .current()
            .decisions
            .open_tickets_of_controller(controller_id))
    }

    pub fn domain_record(
        &self,
        reference: &DomainRecordRef,
    ) -> Result<Option<&DomainRecord>, CanwuError> {
        self.require_domain_record_read(reference)?;
        Ok(self
            .record_overlay
            .and_then(|overlay| overlay.get(reference).map(Arc::as_ref))
            .or_else(|| self.state.current().domain_records.get(reference)))
    }

    pub fn typed_domain_record<T: DomainRecordType>(
        &self,
        reference: &TypedDomainRecordRef<T>,
    ) -> Result<Option<&DomainRecord>, CanwuError> {
        self.domain_record(reference.as_untyped())
    }

    pub fn proposed_domain_record(
        &self,
        reference: &DomainRecordRef,
    ) -> Result<Option<&DomainRecord>, CanwuError> {
        self.require_read(&records::record_state_key(&reference.kind))?;
        Ok(self
            .proposed_records
            .and_then(|records| records.get(reference).map(Arc::as_ref)))
    }

    pub fn proposed_typed_domain_record<T: DomainRecordType>(
        &self,
        reference: &TypedDomainRecordRef<T>,
    ) -> Result<Option<&DomainRecord>, CanwuError> {
        self.proposed_domain_record(reference.as_untyped())
    }

    /// Returns the exact evidence reference assigned to a domain-record
    /// version proposed earlier in the current boundary.
    pub fn proposed_domain_record_version(
        &self,
        reference: &DomainRecordRef,
    ) -> Result<Option<DomainRecordVersionRef>, CanwuError> {
        self.require_read(&records::record_state_key(&reference.kind))?;
        Ok(self.proposed_version_evidence(reference))
    }

    /// Same-boundary proposal evidence for one record, without a read check;
    /// callers gate access before using it.
    fn proposed_version_evidence(
        &self,
        reference: &DomainRecordRef,
    ) -> Option<DomainRecordVersionRef> {
        self.proposal_evidence
            .and_then(|evidence| first_proposed_version(evidence, reference, 0))
    }

    /// Returns the exact evidence reference for the currently visible version
    /// of a domain record.  Strategic aggregation runs after atomic commit,
    /// therefore it cannot use [`Self::proposed_domain_record_version`].
    ///
    /// The current boundary overlay/proposal is preferred, followed by the
    /// runtime's verified current-record provenance index. The index is
    /// maintained at commit time and rebuilt from canonical evidence on
    /// restore, so lookup does not scan retained or archived history, and its
    /// answer does not depend on how much evidence a seal kept. Either the
    /// exact record-kind read or the administrative domain-record read grants
    /// access.
    pub fn current_domain_record_version(
        &self,
        reference: &DomainRecordRef,
    ) -> Result<Option<DomainRecordVersionRef>, CanwuError> {
        self.require_domain_record_read(reference)?;
        let Some(record) = self.domain_record(reference)? else {
            return Ok(None);
        };
        if let Some(proposed) = self.proposal_evidence.and_then(|evidence| {
            first_proposed_version(evidence, reference, record.version)
                .filter(|proposed| proposed.version == record.version)
        }) {
            return Ok(Some(proposed));
        }
        let current = super::current_domain_record_version(self.state.runtime(), reference)?;
        if current
            .as_ref()
            .is_some_and(|current| current.version != record.version)
        {
            return Err(CanwuError::new(
                ErrorCode::InvalidSnapshot,
                "visible domain-record version disagrees with the runtime provenance index",
            ));
        }
        Ok(current)
    }

    /// Returns whether an exact domain-record version reference is valid at
    /// this proposal-visible cut.
    ///
    /// This validates both the record identity/version and its establishment
    /// source. Earlier same-boundary proposals are considered before retained
    /// or archived runtime evidence. A version whose establishing boundary is
    /// sealed resolves while it is its record's current version, including
    /// for retired and deleted records, and otherwise only while the
    /// continuation closure keeps it: a version a current record declares,
    /// or one a boundary replaced since the last seal. Exact replay always
    /// finds that other version, so a rule whose outcome must match exact
    /// replay should use [`Self::replay_stable_domain_record_version`]
    /// instead. Either the exact record-kind read or the administrative
    /// domain-record read grants access.
    pub fn domain_record_version_evidence_exists(
        &self,
        reference: &DomainRecordVersionRef,
    ) -> Result<bool, CanwuError> {
        // The proposal lookup must not re-require the exact kind, or the
        // administrative read could never resolve evidence.
        self.require_domain_record_read(&reference.record)?;
        if self
            .proposed_version_evidence(&reference.record)
            .is_some_and(|proposed| proposed == *reference)
        {
            return Ok(true);
        }
        Ok(!matches!(
            validation::resolve_evidence_reference(
                &validation::RuntimeValidationContext::new(self.state.runtime()),
                &EvidenceRef::DomainRecordVersion(reference.clone()),
            ),
            validation::EvidenceAvailability::Missing
        ))
    }

    /// Checks that an exact domain-record version is both valid evidence and current.
    pub fn domain_record_version_is_current(
        &self,
        reference: &DomainRecordVersionRef,
    ) -> Result<bool, CanwuError> {
        self.require_domain_record_read(&reference.record)?;
        let current = self
            .record_overlay
            .and_then(|overlay| overlay.get(&reference.record).map(Arc::as_ref))
            .or_else(|| self.state.current().domain_records.get(&reference.record));
        Ok(
            current.is_some_and(|record| record.version == reference.version)
                && self.domain_record_version_evidence_exists(reference)?,
        )
    }

    /// Returns whether a generic evidence identity is retained or archived.
    ///
    /// Domain-record versions proposed earlier in this boundary are visible.
    /// Archived identities count as existing even when their bodies are no
    /// longer retained.
    pub fn evidence_exists(&self, reference: &EvidenceRef) -> Result<bool, CanwuError> {
        match reference {
            EvidenceRef::Command(_) | EvidenceRef::CommandAttempt(_) => {
                self.require_read(&StateKey::core_commands())?;
            }
            EvidenceRef::Event(_) => self.require_read(&StateKey::core_events())?,
            EvidenceRef::Ingress(_) => self.require_read(&StateKey::core_ingress())?,
            EvidenceRef::Boundary(_) | EvidenceRef::RandomDraw(_) => {
                self.require_read(&StateKey::core_evidence())?;
            }
            EvidenceRef::DomainRecordVersion(version) => {
                return self.domain_record_version_evidence_exists(version);
            }
        }
        Ok(!matches!(
            validation::resolve_evidence_reference(
                &validation::RuntimeValidationContext::new(self.state.runtime()),
                reference,
            ),
            validation::EvidenceAvailability::Missing
        ))
    }

    /// Returns when retained or earlier same-boundary evidence first became
    /// authoritative at this proposal-visible cut.
    ///
    /// A sealed ordinal record answers from the sealed time index, as an
    /// unsealed run answers. A record version answers with its establishing
    /// boundary's time whenever its existence is known, which for a sealed
    /// version that is not current depends on what the continuation closure
    /// keeps; a rule whose outcome must match exact replay reads an exact
    /// version's time through [`Self::replay_stable_domain_record_version`].
    pub fn evidence_time(&self, reference: &EvidenceRef) -> Result<Option<SimTime>, CanwuError> {
        if !self.evidence_exists(reference)? {
            return Ok(None);
        }
        if self
            .proposal_evidence
            .is_some_and(|evidence| evidence.contains(reference))
        {
            return Ok(Some(self.time()));
        }
        Ok(super::retained_evidence_time(
            self.state.runtime(),
            reference,
        ))
    }

    /// Resolves the retained record body for one exact domain-record version.
    ///
    /// The committed current version resolves to its live body even after its
    /// establishing boundary is sealed. A version the runtime knows exists but
    /// whose body a seal removed returns
    /// [`ErrorCode::EvidenceContentUnavailable`], because an unsealed run would
    /// return the body; `None` means the version does not exist at this cut.
    /// A rule whose outcome must match exact replay reads
    /// [`Self::replay_stable_domain_record_version`] instead.
    pub fn domain_record_version(
        &self,
        reference: &DomainRecordVersionRef,
    ) -> Result<Option<DomainRecord>, CanwuError> {
        self.require_read(&records::record_state_key(&reference.record.kind))?;
        if let Some(proposed) = self.proposed_domain_record_version(&reference.record)?
            && proposed == *reference
        {
            return Ok(self
                .proposed_records
                .and_then(|records| records.get(&reference.record))
                .or_else(|| {
                    self.record_overlay
                        .and_then(|records| records.get(&reference.record))
                })
                .map(|record| record.as_ref().clone()));
        }
        let runtime = self.state.runtime();
        if let Some(record) = retained_domain_record_version(runtime, reference) {
            return Ok(Some(record));
        }
        if validation::resolve_evidence_reference(
            &validation::RuntimeValidationContext::new(runtime),
            &EvidenceRef::DomainRecordVersion(reference.clone()),
        ) == validation::EvidenceAvailability::Missing
        {
            return Ok(None);
        }
        Err(CanwuError::new(
            ErrorCode::EvidenceContentUnavailable,
            "domain-record version is archived; its body is no longer held by the runtime",
        ))
    }

    /// Resolves an exact domain-record version whose body and establishment
    /// time do not depend on how much evidence a seal kept.
    ///
    /// Returns them for the committed current version of a record, for a
    /// version proposed earlier in this boundary and not superseded since, and
    /// for an initial-scenario version. Any other version returns `None` even
    /// while it is retained, because `seal_evidence` or `release_evidence` can
    /// remove its existence proof, body, and time while exact replay keeps
    /// them. A rule whose outcome must match exact replay relies on this
    /// instead of [`Self::domain_record_version`] and [`Self::evidence_time`].
    /// The committed current version still resolves after an earlier system
    /// in this boundary proposes a newer one. Either the exact record-kind
    /// read or the administrative domain-record read grants access.
    pub fn replay_stable_domain_record_version(
        &self,
        reference: &DomainRecordVersionRef,
    ) -> Result<Option<(DomainRecord, SimTime)>, CanwuError> {
        self.require_domain_record_read(&reference.record)?;
        // A proposal still visible in an overlay resolves from it. A change
        // this boundary has already committed is the current version below.
        if self.proposal_evidence.is_some_and(|evidence| {
            evidence.contains(&EvidenceRef::DomainRecordVersion(reference.clone()))
        }) && let Some(record) = [self.proposed_records, self.record_overlay]
            .into_iter()
            .flatten()
            .find_map(|records| {
                records
                    .get(&reference.record)
                    .filter(|record| record.version == reference.version)
            })
        {
            return Ok(Some((record.as_ref().clone(), self.time())));
        }
        let runtime = self.state.runtime();
        if !matches!(
            reference.established_by,
            DomainRecordVersionSource::InitialScenario
        ) && live_current_domain_record_version(runtime, reference).is_none()
        {
            return Ok(None);
        }
        Ok(
            retained_domain_record_version(runtime, reference).zip(retained_evidence_time(
                runtime,
                &EvidenceRef::DomainRecordVersion(reference.clone()),
            )),
        )
    }

    /// Returns a bounded, deterministic projection of records of one kind.
    ///
    /// Same-boundary overlays take precedence over current state. Records are
    /// ordered by their canonical reference, so result order is replay stable.
    pub fn domain_records_of_kind(
        &self,
        kind: &DomainRecordKind,
        limit: usize,
    ) -> Result<Vec<DomainRecord>, CanwuError> {
        self.domain_records_of_kind_after(kind, None, limit)
    }

    /// Returns one bounded deterministic page of records after a canonical
    /// record-reference cursor.
    ///
    /// The cursor is exclusive and must name the same kind. This keeps plugin
    /// scans bounded without imposing a 10,000-record lifetime ceiling on a
    /// domain kind. Same-boundary overlays retain the same precedence as
    /// [`Self::domain_records_of_kind`].
    pub fn domain_records_of_kind_after(
        &self,
        kind: &DomainRecordKind,
        after: Option<&DomainRecordRef>,
        limit: usize,
    ) -> Result<Vec<DomainRecord>, CanwuError> {
        self.require_read(&records::record_state_key(kind))?;
        validate_domain_record_page_request(kind, after, limit)?;

        let mut records =
            domain_record_candidates(&self.state.current().domain_records, kind, after, limit);
        for overlay in [self.record_overlay, self.proposed_records]
            .into_iter()
            .flatten()
        {
            for (reference, record) in domain_record_candidates(overlay, kind, after, limit) {
                records.insert(reference, record);
            }
        }
        Ok(records.into_values().take(limit).collect())
    }

    /// Returns one bounded page of the changes to records of `kind` that
    /// boundaries after `since` committed. The reader declares the kind's
    /// state-key read, as `domain_records_of_kind_after` requires. A boundary
    /// system must also declare a change read of the kind itself
    /// ([`super::BoundarySystemContract::record_change_reads`]); another
    /// reader (a plugin command, an event system) may read any kind some
    /// registered boundary system declares one of. The run indexes no other
    /// kind.
    ///
    /// Each entry names the boundary, the change's position in that
    /// boundary's `record_changes`, the record, the version the change made,
    /// and whether it created, updated, or retired the record (a deletion
    /// reads as a retirement, so a record retired and then deleted appears
    /// twice as retired; in a watermarked kind
    /// ([`super::DomainRecordIdentityReuse::Watermarked`]), a record whose
    /// entries end in `Retired` and that the store no longer holds was
    /// deleted and its marker dropped). Every change is listed, so a record
    /// changed by two boundaries appears twice; entries are in boundary and
    /// position order, the order of a scan of the boundary records. `after`,
    /// the page's `next` cursor, continues it. The page reports `through`,
    /// the latest settled boundary it covers: once `next` is `None`, the
    /// reader has every change through it, and `through` is its next
    /// `since`.
    ///
    /// The answer comes from the run's change index, not from retained
    /// evidence, so it is the same in a live, sealed, released, restored, or
    /// forked run and in a replay. A boundary system sees the boundaries
    /// settled before its own (`through` is its own boundary minus one); the
    /// changes of the boundary being settled are listed from the next
    /// boundary on. A kind with no change after `since` answers without
    /// visiting an index entry or a record.
    ///
    /// # Errors
    ///
    /// `UndeclaredStateRead` when the reader did not declare the kind's read,
    /// when the reader is a boundary system that did not declare a change
    /// read of it, or when no registered boundary system declares one;
    /// `ValueOutOfRange` when `limit` is zero or above 10,000 or `since` is
    /// after the latest settled boundary; and `RecordChangeWindowExceeded`
    /// when `since` is more than the run's
    /// [`super::RunConfiguration::record_change_window`] boundaries before
    /// the latest settled boundary (always, below the latest boundary, in a
    /// run whose window is zero), in which case nothing is listed. A plugin
    /// command that propagates either of the last two is recorded as a
    /// rejection, but a boundary system that propagates one fails its
    /// boundary: on `RecordChangeWindowExceeded`, re-read the records it
    /// waits on instead.
    pub fn domain_record_changes_of_kind(
        &self,
        kind: &DomainRecordKind,
        since: BoundaryId,
        after: Option<&DomainRecordChangeCursor>,
        limit: usize,
    ) -> Result<DomainRecordChangePage, CanwuError> {
        self.require_read(&records::record_state_key(kind))?;
        if !self.may_read_changes_of(kind) {
            return Err(CanwuError::new(
                ErrorCode::UndeclaredStateRead,
                format!(
                    "{} may not read the changes of {kind}: a boundary system declares a change read of the kind itself, and another reader needs one declared by some boundary system",
                    self.reader.unwrap_or("internal system")
                ),
            ));
        }
        validate_domain_record_page_request(kind, None, limit)?;
        let through = self.check_record_change_since(since)?;
        let mut lower = (since, u64::MAX);
        if let Some(cursor) = after {
            lower = lower.max((cursor.boundary, cursor.change_index));
        }
        let (changes, more, _) = self
            .state
            .runtime()
            .scheduler
            .record_changes
            .changes_of_kind_after(kind, lower, limit);
        let next = more
            .then(|| changes.last().map(DomainRecordChangeEntry::cursor))
            .flatten();
        Ok(DomainRecordChangePage {
            kind: kind.clone(),
            since,
            through,
            changes,
            next,
        })
    }

    /// Returns, in kind order, the record kinds that boundaries after
    /// `since` changed, among those whose changes this reader may page (see
    /// [`Self::domain_record_changes_of_kind`]: the kind's state-key read,
    /// and for a boundary system its own change read), from the run's change
    /// index. Other kinds are left out, never refused, so a boundary system
    /// that drives re-reads from this list declares a change read of every
    /// kind it waits on. `through` is the latest settled
    /// boundary the answer covers.
    ///
    /// # Errors
    ///
    /// `ValueOutOfRange` when `since` is after the latest settled boundary,
    /// and `RecordChangeWindowExceeded` when it is older than the run's
    /// record change window.
    pub fn domain_record_kinds_changed(
        &self,
        since: BoundaryId,
    ) -> Result<DomainRecordKindsChanged, CanwuError> {
        let through = self.check_record_change_since(since)?;
        let kinds = self
            .state
            .runtime()
            .scheduler
            .record_changes
            .kinds_changed_after(since)
            .filter(|kind| {
                self.may_read_changes_of(kind)
                    && self
                        .allowed_reads
                        .is_none_or(|reads| reads.contains(&records::record_state_key(kind)))
            })
            .cloned()
            .collect();
        Ok(DomainRecordKindsChanged {
            since,
            through,
            kinds,
        })
    }

    /// Whether this reader may read the changes of `kind`: a boundary system
    /// only of the kinds it declares a change read of, another reader of any
    /// indexed kind.
    fn may_read_changes_of(&self, kind: &DomainRecordKind) -> bool {
        self.record_change_kinds.contains(kind)
            && self
                .allowed_change_reads
                .is_none_or(|kinds| kinds.binary_search(kind).is_ok())
    }

    /// The latest settled boundary, when the change index answers a read
    /// since `since` whole. A boundary system's latest settled boundary is
    /// the one before its own.
    fn check_record_change_since(&self, since: BoundaryId) -> Result<BoundaryId, CanwuError> {
        let runtime = self.state.runtime();
        let latest = self.boundary_id.map_or_else(
            || runtime.counters.next_boundary_id.saturating_sub(1),
            |current| current.get().saturating_sub(1),
        );
        super::record_changes::check_since(
            since,
            latest,
            runtime.metadata.run_configuration.record_change_window(),
        )?;
        Ok(BoundaryId::new(latest))
    }

    /// The watermark of `kind`: the greatest identity of the kind this view
    /// sees, live, retired, or deleted, including the records proposed
    /// earlier in this boundary; `None` while the kind holds no record.
    ///
    /// For a kind that declares
    /// [`DomainRecordIdentityReuse::Watermarked`](super::DomainRecordIdentityReuse::Watermarked),
    /// a create is refused unless its ID is greater than the watermark, in
    /// canonical string order. A system that creates records from a host's
    /// input reads it first and records its own rejection of an ID at or
    /// below it, as it checks [`Self::domain_record`] for an existing one;
    /// the kernel's own refusal fails the boundary, as a duplicate create
    /// does. The kind's creates all sit in one write stage (registration
    /// refuses more), and no update, retirement or delete lowers the
    /// watermark, so a creator that mints from one increasing counter and
    /// checks this first never meets the kernel's refusal. It costs one
    /// ordered lookup per overlay, after a read of the kind.
    pub fn domain_record_watermark(
        &self,
        kind: &DomainRecordKind,
    ) -> Result<Option<DomainRecordRef>, CanwuError> {
        self.require_read(&records::record_state_key(kind))?;
        let committed =
            records::DomainRecordRead::last_of_kind(&self.state.current().domain_records, kind)
                .map(|(reference, _)| reference);
        Ok([self.record_overlay, self.proposed_records]
            .into_iter()
            .flatten()
            .filter_map(|overlay| records::DomainRecordRead::last_of_kind(overlay, kind))
            .map(|(reference, _)| reference)
            .chain(committed)
            .max()
            .cloned())
    }

    /// Finds committed knowledge changes produced with an exact correlation.
    ///
    /// This supports next-boundary operation finalization without granting a
    /// plugin unrestricted access to unrelated knowledge payloads.
    ///
    /// The read scans retained boundary evidence. After `seal_evidence` or
    /// `release_evidence` removes the publishing boundary it returns nothing
    /// for that boundary, while exact replay, which retains every boundary,
    /// still returns the change. It must not drive a decision that has to
    /// replay exactly once the publishing boundary may have been sealed. To find the records a
    /// new record supersedes, use [`Self::knowledge_heads`], which reads
    /// committed state.
    pub fn knowledge_changes_by_correlation(
        &self,
        plugin: &str,
        producer_correlation: &str,
    ) -> Result<Vec<BoundaryKnowledgeChange>, CanwuError> {
        self.require_read(&StateKey::core_knowledge())?;
        Ok(self
            .state
            .evidence()
            .boundaries
            .iter()
            .flat_map(|boundary| &boundary.knowledge_changes)
            .filter(|change| {
                change.plugin == plugin
                    && change.producer_correlation.as_deref() == Some(producer_correlation)
            })
            .cloned()
            .collect())
    }

    /// Finds committed knowledge changes whose producer correlation begins
    /// with a deterministic operation prefix.
    ///
    /// The prefix remains plugin-scoped. This is intended for bounded
    /// multi-holder operation finalization where every holder batch must keep
    /// a unique full correlation value.
    ///
    /// Like [`Self::knowledge_changes_by_correlation`], the read scans
    /// retained boundary evidence and returns nothing for a sealed boundary,
    /// so it must not drive a decision that has to replay exactly once the
    /// publishing boundary may have been sealed. To find the records a new
    /// record supersedes, use [`Self::knowledge_heads`].
    pub fn knowledge_changes_by_correlation_prefix(
        &self,
        plugin: &str,
        producer_correlation_prefix: &str,
    ) -> Result<Vec<BoundaryKnowledgeChange>, CanwuError> {
        self.require_read(&StateKey::core_knowledge())?;
        Ok(self
            .state
            .evidence()
            .boundaries
            .iter()
            .flat_map(|boundary| &boundary.knowledge_changes)
            .filter(|change| {
                change.plugin == plugin
                    && change
                        .producer_correlation
                        .as_deref()
                        .is_some_and(|value| value.starts_with(producer_correlation_prefix))
            })
            .cloned()
            .collect())
    }

    pub fn reservation(
        &self,
        reservation: &ReservationRef,
    ) -> Result<Option<&ReservationAllocation>, CanwuError> {
        let reader = self.reader.unwrap_or("unscoped caller");
        if self
            .allowed_reservations
            .is_none_or(|allowed| !allowed.contains(reservation))
        {
            return Err(CanwuError::new(
                ErrorCode::UndeclaredStateRead,
                format!(
                    "system {reader} did not declare reservation read {}.{}.{}",
                    reservation.plugin, reservation.system, reservation.request
                ),
            ));
        }
        Ok(self.allocations.and_then(|values| values.get(reservation)))
    }

    pub fn random_range(
        &self,
        stream: &RandomStreamKey,
        upper_exclusive: u64,
        purpose: &str,
    ) -> Result<u64, CanwuError> {
        let Some(session) = &self.random_session else {
            return Err(CanwuError::new(
                ErrorCode::UndeclaredRandomStream,
                format!(
                    "system {} has no declared random streams",
                    self.reader.unwrap_or("unscoped caller")
                ),
            ));
        };
        session.borrow_mut().range(stream, upper_exclusive, purpose)
    }

    #[allow(clippy::too_many_arguments)]
    pub fn random_range_for_operation(
        &self,
        stream: &RandomStreamKey,
        evidence: EvidenceRef,
        operation_kind: &str,
        application_operation_id: &str,
        target: RandomOperationTarget,
        draw_slot: u32,
        upper_exclusive: u64,
        purpose: &str,
    ) -> Result<u64, CanwuError> {
        self.random_sample_for_operation(
            stream,
            evidence,
            operation_kind,
            application_operation_id,
            target,
            draw_slot,
            upper_exclusive,
            purpose,
        )
        .map(|sample| sample.value)
    }

    /// Makes an operation-keyed random draw and returns its sample. Use
    /// [`Self::random_draw_for_operation`] when the caller also needs the
    /// ID of the draw's evidence.
    #[allow(clippy::too_many_arguments)]
    pub fn random_sample_for_operation(
        &self,
        stream: &RandomStreamKey,
        evidence: EvidenceRef,
        operation_kind: &str,
        application_operation_id: &str,
        target: RandomOperationTarget,
        draw_slot: u32,
        upper_exclusive: u64,
        purpose: &str,
    ) -> Result<super::RandomSample, CanwuError> {
        self.random_draw_for_operation(
            stream,
            evidence,
            operation_kind,
            application_operation_id,
            target,
            draw_slot,
            upper_exclusive,
            purpose,
        )
        .map(|draw| draw.sample)
    }

    /// Makes an operation-keyed random draw and returns its sample with the
    /// ID of its draw evidence, so a record the system writes can cite
    /// the draw it was computed from.
    ///
    /// The draw is addressed by the system's plugin, `operation_kind`,
    /// `application_operation_id`, `target`, and `draw_slot` on `stream`.
    ///
    /// An address the run has already drawn returns the recorded value and
    /// the ID of that draw without drawing again, when `evidence`,
    /// `upper_exclusive`, and `purpose` are the ones it was drawn with. Only
    /// the evidence reference has to be the same: the answer does not depend
    /// on whether the draw's record or its evidence is still retained, so a
    /// run whose evidence was sealed answers as its unsealed replay does.
    ///
    /// A draw of a stream with a keyed-draw retirement
    /// ([`super::KeyedDrawRetirement`]) is answered only until it retires.
    /// From the first boundary at or after its retirement time the address
    /// counts as not drawn: a request draws afresh under a new draw ID, with
    /// the same value when the bound and purpose are the retired draw's, its
    /// evidence is checked as a fresh draw's, and a request with other
    /// evidence, bound, or purpose is no longer a conflict. So a retry that
    /// cites a superseded record version is answered before the retirement
    /// and refused with `InvalidRandomOperationEvidence` after it.
    ///
    /// An address that has not been drawn is drawn now, and returns the ID
    /// its record has once the boundary being settled commits; see
    /// [`super::RandomOperationDraw::draw_id`]. A fresh draw cites operation
    /// evidence whose existence no seal can change: evidence produced earlier
    /// in this boundary, a committed event, command, command attempt,
    /// ingress, boundary, or random draw (sealed or not), or a domain-record
    /// version that is its record's committed current version or an
    /// initial-scenario version. A version that is no longer current is
    /// refused in every run, sealed or not, because whether a sealed run still
    /// knows it depends on what its seals kept. The boundary being settled is
    /// not evidence yet. A run that sealed, a run that did not, a run restored
    /// from sealed segments, and exact replay therefore accept and refuse the
    /// same fresh draws.
    ///
    /// # Errors
    ///
    /// In a view with a random session, which a boundary system's view has,
    /// the errors are checked in this order: `UndeclaredRandomStream` when
    /// the system did not declare `stream`; `InvalidRandomDraw` for a
    /// malformed address, bound, or purpose; `RandomOperationConflict` when
    /// the address was already drawn with different evidence, bound, or
    /// purpose; `InvalidRandomOperationEvidence` when the address has not
    /// been drawn and `evidence` is none of the evidence a fresh draw may
    /// cite; and `IdentifierExhausted` when the run has no draw ID left for a
    /// fresh draw.
    ///
    /// A view without a random session, such as a command handler's, never
    /// draws. There the evidence is still checked first: the call returns
    /// `InvalidRandomOperationEvidence` when a fresh draw could not cite
    /// `evidence`, and `UndeclaredRandomStream` otherwise.
    #[allow(clippy::too_many_arguments)]
    pub fn random_draw_for_operation(
        &self,
        stream: &RandomStreamKey,
        evidence: EvidenceRef,
        operation_kind: &str,
        application_operation_id: &str,
        target: RandomOperationTarget,
        draw_slot: u32,
        upper_exclusive: u64,
        purpose: &str,
    ) -> Result<super::RandomOperationDraw, CanwuError> {
        // Evidence a new draw may cite, answered alike whatever the run has
        // sealed: evidence produced earlier in this boundary, a committed
        // ordinal ID, or a record version that is current or initial.
        let runtime = self.state.runtime();
        let available = |evidence: &EvidenceRef| {
            if self
                .proposal_evidence
                .is_some_and(|values| values.contains(evidence))
            {
                return true;
            }
            match evidence {
                EvidenceRef::DomainRecordVersion(version) => match version.established_by {
                    DomainRecordVersionSource::InitialScenario => {
                        retained_domain_record_version(runtime, version).is_some()
                    }
                    DomainRecordVersionSource::BoundaryChange { .. } => {
                        live_current_domain_record_version(runtime, version).is_some()
                    }
                },
                _ => {
                    validation::resolve_evidence_reference(
                        &validation::RuntimeValidationContext::new(runtime),
                        evidence,
                    ) != validation::EvidenceAvailability::Missing
                }
            }
        };
        let Some(session) = &self.random_session else {
            if !available(&evidence) {
                return Err(CanwuError::new(
                    ErrorCode::InvalidRandomOperationEvidence,
                    "operation-keyed random draw references unavailable evidence",
                ));
            }
            return Err(CanwuError::new(
                ErrorCode::UndeclaredRandomStream,
                format!(
                    "system {} has no declared random streams",
                    self.reader.unwrap_or("unscoped caller")
                ),
            ));
        };
        session.borrow_mut().draw_for_operation(
            stream,
            evidence,
            operation_kind,
            application_operation_id,
            target,
            draw_slot,
            upper_exclusive,
            purpose,
            &available,
        )
    }

    pub fn component(
        &self,
        state: &StateKey,
        entity: &EntityRef,
        component: &str,
    ) -> Result<Option<&Value>, CanwuError> {
        self.require_read(state)?;
        let Some(owner) = self.state_owners.get(state) else {
            return Err(CanwuError::new(
                ErrorCode::UndeclaredStateRead,
                format!(
                    "state {}.{} has no registered owner",
                    state.namespace, state.name
                ),
            ));
        };
        let key = component_key(owner, state, entity, component);
        Ok(self
            .component_overlay
            .and_then(|overlay| overlay.get(&key))
            .or_else(|| {
                self.state
                    .current()
                    .plugin_components
                    .get(&key)
                    .map(AsRef::as_ref)
            })
            .map(|record| &record.value))
    }

    pub fn proposed_component(
        &self,
        state: &StateKey,
        entity: &EntityRef,
        component: &str,
    ) -> Result<Option<&Value>, CanwuError> {
        self.require_read(state)?;
        let Some(owner) = self.state_owners.get(state) else {
            return Err(CanwuError::new(
                ErrorCode::UndeclaredStateRead,
                format!(
                    "state {}.{} has no registered owner",
                    state.namespace, state.name
                ),
            ));
        };
        let key = component_key(owner, state, entity, component);
        Ok(self
            .proposed_components
            .and_then(|proposals| proposals.get(&key))
            .map(|record| &record.value))
    }

    fn require_read(&self, state: &StateKey) -> Result<(), CanwuError> {
        if self
            .allowed_reads
            .is_some_and(|reads| !reads.contains(state))
        {
            return Err(CanwuError::new(
                ErrorCode::UndeclaredStateRead,
                format!(
                    "{} did not declare read access to {}.{}",
                    self.reader.unwrap_or("internal system"),
                    state.namespace,
                    state.name
                ),
            ));
        }
        Ok(())
    }

    fn require_domain_record_read(&self, reference: &DomainRecordRef) -> Result<(), CanwuError> {
        let exact = records::record_state_key(&reference.kind);
        if self.allowed_reads.is_some_and(|reads| {
            !reads.contains(&exact) && !reads.contains(&StateKey::core_domain_records())
        }) {
            return Err(CanwuError::new(
                ErrorCode::UndeclaredStateRead,
                format!(
                    "{} did not declare read access to {}.{}",
                    self.reader.unwrap_or("internal system"),
                    exact.namespace,
                    exact.name
                ),
            ));
        }
        Ok(())
    }

    pub(super) fn finish_random_session(self) -> Option<random::RandomExecution> {
        self.random_session
            .map(RefCell::into_inner)
            .map(random::RandomSession::finish)
    }
}

impl super::PluginArchiveObjectProvider for SimulationView<'_> {
    fn load_plugin_archive_object(
        &self,
        namespace: &str,
        object_id: &str,
    ) -> Result<Option<Vec<u8>>, CanwuError> {
        self.plugin_archive_object(namespace, object_id)
    }
}

/// Whether an ordinal evidence ID lies in the sealed part of its journal. Such
/// an ID was committed and exists; only its payload is gone.
const fn archived_ordinal(id: u64, archived_count: u64) -> bool {
    id != 0 && id <= archived_count
}

/// The first domain-record version evidence of `reference` in `evidence`, at
/// `version` or above, in evidence order. The evidence of one record is
/// contiguous and ordered by version, and `InitialScenario` orders first, so
/// a range from that key finds it in logarithmic time where a scan of a
/// boundary's whole evidence would take time proportional to the boundary's
/// changes.
fn first_proposed_version(
    evidence: &BTreeSet<EvidenceRef>,
    reference: &DomainRecordRef,
    version: u64,
) -> Option<DomainRecordVersionRef> {
    let from = EvidenceRef::DomainRecordVersion(DomainRecordVersionRef {
        record: reference.clone(),
        version,
        established_by: DomainRecordVersionSource::InitialScenario,
    });
    match evidence.range(from..).next() {
        Some(EvidenceRef::DomainRecordVersion(found)) if found.record == *reference => {
            Some(found.clone())
        }
        _ => None,
    }
}
