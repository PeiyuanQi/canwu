# canwu-production

`canwu-production` is Canwu's optional production-asset extension. It models
immutable process revisions, household and workshop sites, concentrated plant
facilities, site-local capacity allocations, work orders, executions, work in
progress, facility projects, damage/repair choices, and exact output
settlement.

The ownership boundary is strict:

- `canwu-production` owns production lifecycles and capacity slots.
- `canwu-resource` remains the only material balance. A production input cites
  an exact accepted allocation leg and consumption outcome; WIP is progress,
  never inventory.
- A completed execution stays `CompletedPendingOutputSettlement` until a later
  exact `ResourceOperationOutcome` credits its output. Only the acknowledgement
  releases production capacity and moves the execution to `Settled`.
- `canwu-technology` owns technique revisions, qualifications,
  implementations, and adoption. Production binds their exact record versions
  and never treats knowledge or a calendar year as capability. A new execution
  or facility project must cite the current version of each record when it is
  applied, because `seal_evidence` can remove an earlier version's body that
  exact replay still reads.
- Roads, routes, transport bookings, general construction, markets, money,
  labor population, and military readiness remain outside this crate.

## Lifecycle

```text
work order: Proposed -> Authorized -> Ready -> Running
          -> CompletedPendingOutputSettlement -> Settled
          | Cancelled | Failed

facility: Planned -> Authorized -> Reserving -> InProgress -> Commissioning
       -> Operational -> Degraded/Damaged -> Repairing -> Retired
```

`ProductionState::validate` deterministically checks record closure, exact
process/resource/technology bindings, WIP totals, half-open capacity intervals,
facility generations, completion state, bounded collection sizes, and the
256 MiB authoritative-state cap. Overlapping active allocations are sorted by
facility, capability, interval, and allocation ID before validation. While
any of the allocations that overlap at a time is still `Reserved`, their sum
may not exceed the facility's condition-adjusted integer capacity
(`FacilityAsset::usable_capacity`: capacity × condition ‰ for a standing
facility, 0 for one stopped for repair). Once all of them are `Consumed`,
the bound is the facility's nominal capacity. `StartExecution` turns its
allocations `Consumed` before the state is validated, so an execution whose
allocations overlap no reserved one starts within the nominal capacity
whatever the facility's condition or lifecycle. A host that wants a worn
facility to take less work sizes its allocations by `usable_capacity`.

Commands use tracked Canwu ingress through `ProductionPlugin`. Expected domain
rejections become stable `ProductionOperationOutcome` data instead of repeated
boundary failures. Phase 7 owns lifecycle writes, Phase 8 revalidates the
candidate, Phase 10 evaluates and stages operation-keyed incident bundles from
the plugin-declared `facility-incident` random stream, and Phase 11 atomically
commits or rejects the complete transition bundle before the package audits the
committed state. Incident
receipts retain the exact operation address, source production version, random
samples, and boundary so restore and replay reject changed draws or bodies.

Starting an execution requires an activated completion lease certificate plus
exact package and resource capacity grants. The certificate locks the output
account, every consumed allocation leg, and the production runtime version.
That locked version predates the execution, and every later production
transition, including a live `CompleteExecution`, advances the runtime record.
The output credit therefore cites the exact version the output dispatch pinned
on the execution as `output_source`, which proves the completion; the resource
plugin accepts that source as the locked record at or after its locked version
and requires it to equal the pinned source. The credit settles at the dispatch
boundary's time, at or after the execution's start.
Production consumes its package grant when work starts and completes it only
after cancellation or the terminal resource output acknowledgement; there is no
caller-authored completion flag. Callers submit capacity allocations as
`Reserved`; the Phase 7 lifecycle writer alone transitions them to `Consumed`
when the execution starts.

Cancelling a work order whose execution runs (`CancelWorkOrder`, alone or in a
batch) ends the resource side of the completion lease too, since 0.35.0:

- Production schedules `CompleteExternalParticipant`. It frees the holder's
  open lease, its units, its locks, and its report reservation. The
  acknowledgement that comes back releases the production lease, and only
  then does the execution join the archive list (`archive_due_index`).
- No output is credited. The holder's reserved report is published as after a
  finished execution, from an observation head at or after the completion. It
  contains what the holder's report grant allows and does not say that the
  work was cancelled. A grant without a head gives the report up.
- The host application sends nothing. A `CompleteExternalParticipant` it still
  sends after the cancel changes nothing: the lease closes once.
- Production must have been told of the consumption
  (`AcknowledgeParticipantConsumed`) by the boundary in which the participant
  completes. Otherwise it refuses the completion with an event: the resource
  side is free, but the production lease stays `Activated`, and the execution
  can't be archived.
- Only the resource root's byte cap can hold the completion back. It is tried
  again for up to 2,047 minutes and then skipped with a
  `RESOURCE_INGRESS_SKIPPED_EVENT` (`root_limit`). The lease then stays open
  until the host application sends one `CompleteExternalParticipant` with the
  lease's acquisition and operation key, once the root has room. A packet the
  host sends isn't tried again: if there is still no room, it is skipped with
  the same event and must be sent once more.
- A production root carried into a new run (`into_initial_record`) lists only
  ended executions whose lease is released. For any other, the host
  application sends one `CompleteExternalParticipant` while the carried
  resource participant is `Consumed`, or, if it is already `Completed`, one
  `AcknowledgeParticipantCompleted` through
  `enqueue_production_completion_operation`. A record carried without
  `into_initial_record` isn't supported.

A host application never sends `CompleteExternalParticipant` for work that has
not ended:

- Before the participant is consumed, it is recorded as rejected and uses up
  the one operation key of that step. The completion production sends later
  then settles nothing, and the participant stays open for the rest of the run.
- While an execution or facility project still runs, a save taken before that
  work ends can't be restored, not even later. When the work ends without a
  cancel, the production lease stays open until the host sends one
  `AcknowledgeParticipantCompleted`.

When the root already lists as many ended records for the archive as
`max_archive_due` allows, a cancel still applies, but production refuses the
acknowledgement with an event and the production lease stays open. After an
archive commit has made room, the host application sends one
`AcknowledgeParticipantCompleted`. The same holds for an execution that ends
without a cancel.

`CompleteExecution` may record a realized output ratio in thousandths of the
nominal output. Phase 7 floor-scales every output settlement quantity by
`realized_output_per_mille` and stores the ratio and its exact
`realization_evidence` record version on the execution; `None` is the nominal
1,000, and evidence is rejected for a nominal ratio. Any other ratio must be
positive (record a total loss by cancelling the work order), must not scale an
output leg to zero, may not exceed the process revision's
`max_realized_per_mille` (default 1,000; a higher bound admits evidenced yields
above nominal), and requires evidence of a kind listed in the process
revision's `realization_evidence_kinds` (default empty, so nominal only). The
holder, lifecycle, ratio, and kind rules run before the evidence is resolved,
so a rejection does not reveal whether other records exist. The evidence must
then be the current exact version of its record, which a sealed run and its
exact replay resolve alike; an earlier version is rejected even while it is
retained.
The resource credit and output acknowledgement settle exactly the scaled
quantities, so production and resource balances stay conserved.

Facility construction, repair, and expansion use the same authoritative
completion path. A project names an existing facility generation, exact
consumed resource inputs, exact provider and technology evidence, one
activated certificate, and matching production/resource grants at its
certified eligibility time. Its kind (`FacilityProjectKind`) says which
facility it may name:

- `Construction` builds a `Planned` or `Authorized` facility. It is refused
  on an `Operational` one.
- `Repair` restores a `Repairing`, `Degraded`, or `Damaged` facility (since
  0.24.0; before, only a `Repairing` one), so a damaged facility needs no
  `StopForRepair` choice first. A worn facility that is still `Operational`
  records `Degraded` first (see "Recording a fall in condition").
- `Expand { capacity_after }` (since 0.24.0) raises an `Operational`
  facility's capacity. `capacity_after` is the whole capacity map of the
  completed facility: every capability the facility has, at no less than its
  current figure (none dropped, none lowered), every figure positive, every
  name non-empty without leading or trailing whitespace and at most
  `MAX_PRODUCTION_IDENTIFIER_BYTES` (160) long, at most
  `MAX_FACILITY_CAPACITY_ENTRIES` (64) entries, and different from the
  current capacity by a higher figure or a new capability
  (`is_facility_capacity_expansion`).

A facility has one open project at a time. A repair completes if the
facility is `Repairing`, `Degraded`, or `Damaged` when the work ends, and an
expansion if it is `Operational`, `Degraded`, `Damaged`, or `Repairing`, so
a fall, an incident, or a stop for repair while the work runs strands
neither. Creation validates the provider and technology evidence;
progress rechecks only the live resource evidence, because the cited exact
bodies cannot change. The reducer consumes the production grant on first
progress, derives the commissioned next-generation operational asset and restored
condition from the authoritative base, and never accepts a caller-authored
result: every completed project yields the next generation `Operational` at
1,000 ‰, and an expansion yields it with exactly `capacity_after`. An
expansion therefore also restores the condition. Commissioning completes the
production grant and makes the terminal project archive-eligible; the
archive checks an expansion's resulting capacity
(`PRODUCTION_ARCHIVE_BLOB_FORMAT_VERSION` 4).

### Recording a fall in condition

Since 0.24.0 a facility's condition can fall without an incident draw:
`ProductionOperation::RecordFacilityCondition { facility, expected_generation, condition_after_per_mille, lifecycle_after, cause, evidence }`
records a fall for `Wear`, a `Hazard` such as a flood or a fire, or a
`Hostile` act such as a raid (`FacilityConditionCause`). It is an ordinary
production operation of the site's holder.

- **Which facility.** One that stands: `Operational`, `Degraded`, or
  `Damaged`, at the generation `expected_generation` names. A `Repairing`,
  planned, or retired facility takes no condition record.
- **Falls only.** `condition_after_per_mille` is at most the current
  condition. A rise is a project's.
- **The lifecycle follows the damage line.** At or below
  `FACILITY_DAMAGED_CONDITION_PER_MILLE` (250 ‰) `lifecycle_after` is
  `Damaged`. Above it, it is `Degraded`, or `Operational` for a facility that
  is still `Operational`; a `Damaged` facility above the line records
  `Degraded`. A record that changes neither the condition nor the lifecycle
  is refused.
- **Evidence.** These rules run first, so a rejection does not reveal
  whether a record exists. Then `evidence.version` must be the current exact
  version of its record when the operation settles (any record kind, for
  example your own flood record), and `evidence.semantic_digest` must equal
  `canonical_hash("canwu.production.provider-evidence.v1", &record)`, where
  `record` is the whole `canwu_api::DomainRecord` at the cited version, not
  its payload. Neither `evidence.capability` nor `evidence.semantic_digest`
  may be empty or only whitespace; that is checked with the first rules.
  The binding's `kind` and `available_quantity` are not checked for
  condition evidence. The outcome keeps the binding.

The generation does not change. A facility whose condition reaches 0 leaves
incident evaluation. Every refusal is the operation's recorded rejection:
`invalid_authority` for a caller who does not hold the site or names another
generation, `domain_record_not_found` for evidence that is not current, and
`invalid_domain_record` for the rest.

Degraded-facility choices are actual Canwu decision tickets. Use
`degraded_facility_decision_ticket` to build the exact three-option command
ticket. Resolution persists the Canwu ticket, trace, selected command attempt,
holder observation digest, and a package receipt; forks and replay retain the
same evidence.

## Production roots, batches, and limits

A world splits its sites into scopes chosen by the host application, such as
one scope per county. Each scope is its own production root: a whole
`ProductionState` with `scope` set, under the record
`production_scope_runtime_reference(scope)`
(`canwu.production:runtime:scope:{scope}`), beside the primary root
`canwu.production:runtime` (`scope` absent). A root holds every site,
facility, work order, execution, facility project, completion lease, outcome,
report line, incident receipt, and archive chain of its scope and nothing of
any other, so a boundary reads, validates, re-encodes, and journals only the
roots its packets name, whatever the size of the world. Roots are installed
with the scenario. Commands, completion steps, continuation witnesses,
archive commits, retention acknowledgements, and wakes name their root
(`scope` in their payload); an output acknowledgement is routed by the
production source its execution pinned, and a resource participant's
completion acknowledgement by its coordinator source. A packet naming no
installed root is refused with a trace; a command naming none is a recorded
command rejection. Identities are per root, and the resource-side keys a root
names cannot collide with another root's: a scope root's completion
acquisition ids and lease and output operation keys begin with `{scope}/` and
the primary root's hold no `/` (`production_root_names_key`); a lease or start
that breaks the rule is a recorded rejection. A root's local completion grant
may lock only that root's own record. A downstream application that names
completion leases and output keys follows the rule too: no `/` in the
primary root's keys, and the `{scope}/` prefix in a scope root's.

`apply_production_batch_v1` (`PRODUCTION_BATCH_COMMAND`) carries a
`ProductionBatchEnvelopeV1`: many operations of one holder against one root,
admitted as one tracked command (the issuer's authority over the holder
once, the outcome room of every item) and settled in one boundary, item by
item in order, each item recording its own `ProductionOperationOutcome`. With
`expected_runtime_revision` set, a batch whose revision is not the root's is
refused whole with a trace and records nothing, so it can be sent again; with
it absent, each item is checked only by its own rules against the root the
items before it left. A batch past the root's `max_operations_per_boundary`
is refused whole the same way. An item already settled is skipped; a batch
reusing an operation ID with other input, past `max_batch_items`, or carrying
a degraded-facility choice is refused at admission, and so is a payload that
is not its own canonical encoding. One `canwu.production.batch_settled.v1`
event reports the counts and the first refused IDs. Each item costs one copy
and one validation of its root, so roots are sized by scope.

Each root carries its `ProductionLimitsV1` (`limits`, fixed by the scenario,
default `ProductionLimitsV1::canonical()`: 16,384 sites, facilities, work
orders, executions, and allocations, 32,768 outcomes; at most
`ProductionLimitsV1::maximum()`, with `max_batch_items` at most
`max_operations_per_boundary`, so every admitted batch can settle). Every
bound is a recorded refusal: an operation past a count or the 256 MiB byte
cap is rejected with its outcome, an operation whose outcome finds no room is
refused with a trace and records nothing, a report past a report bound or
the engine's publication budget waits as due work, and an incident candidate
past the per-boundary bound waits for a later round. Production reserves no
share of the publication budget; a host can hold one for it by registering
it through `KnowledgeReservedPlugin`. `max_observation_records` and
`max_observation_records_per_holder` count across every root, as the
knowledge namespace does; every other bound is each root's own, so the
budgets add up across the roots a boundary touches.

The lifecycle system records the roots it wrote in the boundary activity
record (`ProductionBoundaryActivityV1`), with the first packet that changed
each one's production lifecycle: an applied operation or item, a settled
output acknowledgement, or an accepted completion step. Incident evaluation
runs only for such a root and cites that packet as its draw evidence; output
dispatch and report publication run for such a root and for a root whose
wake was admitted. A refused packet, a recorded rejection, a continuation
witness, and archive maintenance therefore draw nothing and publish nothing.
A root keeps the incident receipts of its latest incident boundary only and
folds earlier ones into `incident_history`.

## Holder-relative reads

`production_report` (`production_report_in_root` for a scope root) and
`production_report_from_state` require an exact
`ProductionObserverGrant`. Operators, local owners, and delayed remote owners
receive different typed facts and intervals. Unauthorized holders receive an
authority error; the query never falls back to omniscient state. Reports are
bounded to 256 facts/blockers and carry a canonical digest suitable for typed
G5 observation adapters. Each report is derived from a persisted bounded
observation head at its original observed cut. A delayed holder can only see an
eligible historical head; current production state is never read and
backdated. Same-time heads are ordered by provider revision.

## Persistence and replay

Use `validate_production_runtime_with_archives`,
`from_production_snapshot_json_with_archives`,
`from_production_checkpoint_journal_with_archives`, and
`replay_production_from_journal_with_archives` whenever production or resource
archive state is present. Validation audits the production archive (the whole
directory chain, every pending-retention object, and the head's lookup index,
rebuilt from the chain), resolves active resource consumption/outcome evidence
from either hot state or the resource archive's lookup index, resolves exact
technology bodies, and verifies output acknowledgement identity and digest
before replacing live authority. Each compacted resource record costs one
index path and one blob, however long the resource archive chain is. The
provider-free helpers reject archive-bearing candidates rather than silently
accepting an unauthenticated root. The `_with_archives` restores take each
store as `Arc<dyn ... + Send + Sync>` and attach both to the run: the run and
its forks share them, and a fork may move to another thread. Terminal production records retain exact
identity/digest receipts; this crate does not reconstruct missing material
evidence or invent a migration.

Since 0.33.0 `validate_production_runtime` and
`validate_production_runtime_with_archives` take either run handle (any
`canwu_api::CanwuRun`: `&Canwu`, `&CompactedCanwu`, or `&dyn CanwuRun`), and
a save gets the same answer on the live run and on the compact run restored
from its continuation checkpoint:

- A decision receipt's command attempt is checked to exist through the run's
  counters (`evidence_exists`), so an attempt behind a seal or a continuation
  base passes and an ID never issued is refused on either handle.
- An incident receipt evaluated after the handle's history cut (its last
  seal, else its continuation base) is checked in full against the draw
  journal and the boundary that wrote its source version. One at or behind
  the cut is not re-read: after a continuation restore the continuation hash
  covers it, and only
  `CompactedCanwu::from_continuation_checkpoint_verified` (or its JSON form)
  compares that hash.
- Activation refuses, with `InvalidDomainRecord`, an incident receipt that
  no committed boundary evaluated (so an initial scenario cannot seed one),
  and, when the receipt's evaluation boundary is retained (a snapshot or a
  checkpoint-and-journal restore), one whose source version that boundary did
  not write or whose draws it did not make. Validate a full-history restore
  before its first seal.

A plugin that wraps `ProductionPlugin` must forward
`SimulationPlugin::validate_activation_in`, or these refusals are dropped
without an error. `validate_production_observation_witness` still takes
`&Canwu`. The contract is `docs/proposals/production-validators-any-run.md`.

Terminal executions and commissioned facility projects move through the
package-owned archive protocol:
`prepare_production_archive(candidate_limit, store)`,
`PreparedProductionArchiveBatchV1::store_and_verify`,
`enqueue_production_archive`, and `finalize_production_archive_retention`.

- One commit carries up to `MAX_ARCHIVE_PREPARE_CANDIDATES` (1,024) records
  as up to `MAX_ARCHIVE_COMMIT_PAGES` (16) blobs of up to
  `MAX_ARCHIVE_PAGE_ENTRIES` (64), each with its own membership and temporal
  page, within the object and byte budgets of one batch.
- Each commit directory names the root of a cumulative lookup index over every
  archived record (`lookup_root`), in the page format of the resource
  archive's index and stored under `PRODUCTION_ARCHIVE_LOOKUP_PAGE_NAMESPACE`.
  `archived_production_terminal_record` reads the head directory, one page per
  index level, and on a hit one blob, whatever the number of commits. Since
  0.31.0 it returns `canwu_api::ArchivedRecordV1`: `Found`, `BehindHorizon`,
  or `Absent`.
- Since 0.31.0 a root whose limits set `archive_horizon_min_age` can take an
  archive horizon. Applied commits are stamped from boundary time, and a
  horizon commit (`prepare_production_archive_horizon`) moves the archive's
  base to the newest commit stamped before `now − min_age`. Its lookup index
  covers the base onward, and walks and audits stop at the base. Once a
  horizon has applied, every lookup miss is `BehindHorizon`, a key never
  archived included. The host sweeps its store with
  `canwu_api::archive_sweep_keep_set` and the floor from
  `production_archive_sweep_floor`, deleting only in the namespaces of the
  registered archive plugins (production's own are the five
  `PRODUCTION_ARCHIVE_*_NAMESPACE`s); decision blobs, decision bucket pages,
  state pages, and evidence segments in the same store are outside the sweep
  (the helper's rustdoc, step 4), and runs
  `check_production_archive_restore` on every load; after a sweep only the
  latest save lineage restores. Without the limit nothing changes. The
  contract is `docs/proposals/archive-horizon.md`.
- Since 0.32.0, under the resource archive horizon
  (`ResourceLimitsV1::archive_horizon`), production is an archive pin
  participant of `canwu-resource/archive`. For
  every execution and facility project a production root holds, in any
  lifecycle state, it pins each input's `Consumption`, `Outcome`, and
  `AllocationLeg`, each output request's `Outcome`, and the completion
  certificate's `ExternalCompletionParticipant`, so a horizon advance carries
  them past every cut. An output key behind the cut counts as held, a restore
  refuses an exact resource record behind the cut with `ArchiveBehindHorizon`,
  and a continuation witness behind the cut is accepted by its record count. A
  run without the resource plugin registers the participant and never calls
  it. The contract is `docs/proposals/resource-archive-horizon.md`.
- The maintenance receipt of an applied commit is an archive candidate, and
  the next commit archives it first, so the root holds at most one and a run
  can make any number of commits. The receipt of a stale commit is not a
  candidate; the acknowledgement of its retention handle retires it, and a
  repeated acknowledgement settles as a no-op.
- `enqueue_production_archive` requires the batch to equal what the current
  root and the store derive. The boundary reads no archive object: it settles
  archive commits before the plugin's other packets, applies a commit whose
  source root still matches after rebuilding its blobs and directory from the
  root's records, and records any other as stale without failing.
- The host application acknowledges each settled commit;
  `prepare_production_archive` refuses as `archive_backpressure` while 64
  retention handles wait for it. The head commit's receipt is always a
  candidate, so a host application commits when `archive_due_index`,
  `project_archive_due_index`, or `residue_archive_candidates()` holds
  records; a batch that selects nothing else archives only that receipt.
- An execution or project archives the outcomes of its own operations and of
  the completion lease it bound, and the decision receipts they cite. An
  outcome recorded after its end belongs to it too (since 0.35.0): a rejected
  cancel in a batch, say, or an abort of its released lease. The record's
  `terminal_at` stays the end of the work, so such an outcome's `settled_at`
  may be later.
  Everything else leaves as a residue (`ProductionResidueArchiveRecordV1`)
  once the records it names are gone: a work order that ended without an
  execution, a completion lease released or expired without binding one once
  its participant grants ended, and any other outcome. Nothing a root settles
  stays in it for life. An expired lease leaves only once the host passes
  the resource participant's end back (`AcknowledgeParticipantReleased`
  carrying the expired, released, or rejected grant), since its participant
  grant must have ended. The resource plugin moves an ended participant out
  of its live participants (`ExternalCompletionParticipantBookV1::grants`)
  in the operation that ends it, to the resource archive queue (when the
  candidate room is full), a hot terminal record, and then the resource
  archive, so the host reads the grant with
  `canwu_resource::resource_external_completion_participant` (the run, the
  resource archive store, the acquisition), not from `grants`; the
  acknowledgement applies from the queued or hot record or the archive
  alike. The resource step that completes a participant (like every step of a
  granted participant) never waits for archive room, so it is deferred only
  for the live root's byte cap (`root_limit`); output batches that credit through
  a participant's certificate are ordinary work, deferred while resource
  records wait for the archive. A
  rejected resource participant (its prepare found an exact resource target
  moved) is acknowledged from `Held` like a released one.
  A re-sent operation whose outcome was archived is applied again: once a
  cancelled order's residue is archived, a re-sent `CreateWorkOrder`
  recreates the order.
- Preparing, enqueueing, and settling a commit group the root's outcomes and
  lease receipts by the records that claim them once per commit, so a commit
  costs its selected records and their claims plus one pass over the hot
  outcomes. A stale commit under a handle that already has a stale receipt
  counts on that receipt (`duplicate_settlements`).

Every hot execution and facility project, terminal ones included, declares in
its payload-required evidence continuation the record versions restore
validation reads for it, until the archive removes it, so a seal never drops
them first. An ended execution or project no longer declares its inputs'
consumer evidence, which restore compares by reference only. A settled
output's pinned production source is not read back: the acknowledgement must
name exactly the source the dispatch pinned, and the exact resource outcome
cites it. The pinned source is an earlier version of the root, which the
dispatch supersedes, so until the execution has its output outcomes the root
also declares it identity-only (`canwu_identity_evidence_dependencies`): a
seal between the dispatch and the credit keeps proof that it exists, and the
resource root declares it once the credit settles. Production reads the
technology `AssetBinding` and `ApplicationSpec` records an evidence binding or
an adoption names, and declares both reads; a citation of any other kind is
refused before it is read. A site report to a holder the
engine would refuse knowledge is skipped. Restore rebuilds a hot settled
execution's request digests and acknowledgement digest at
`output_settled_at`, as the archive does.

The host application can queue the public packet types, the operation packet
and the output acknowledgement among them, and any completion coordinator
step through `enqueue_production_completion_operation`; another plugin can
schedule any production packet type. A packet that does not decode settles
nothing and emits `canwu.production.ingress_refused.v1`
(`canwu.production.output_ack_refused.v1` for an acknowledgement); its
boundary settles. An operation packet settles only when the admission of a
tracked production command queued it, which checked the issuer's authority,
the run policy, the outcome capacity, and any degraded-facility decision (a
choice without its persisted decision is a recorded command rejection): its
cause must be that command and the command's payload its envelope. Any other
operation packet is refused the same way, and so is a completion step or a
continuation witness that production's checks refuse with an expected domain
rejection.

A completion step, a continuation witness, an archive commit, or a
retention acknowledgement that production's checks refuse, whoever queued or
scheduled it, is refused with a trace too. A production boundary can still
fail on a failed read of the evidence or archive stores, which settles once
the store serves the object, on an engine invariant, on counter overflow in
a system's own write, and on a root at its 256 MiB byte cap that an
incident, a report, or an output dispatch would take past it.

The resource plugin may defer an output batch that finds no room and settle
it later. The acknowledgement carries `settled_at`, the instant the credits
settled; every outcome's request digest must commit to it, and the execution
records it as `output_settled_at`, from which the archive rebuilds those
digests. An acknowledgement that does not settle its execution exactly is
refused with a `canwu.production.output_ack_refused.v1` event and changes
nothing; it never fails the boundary.

`StartExecution` refuses, as a recorded rejection, an output whose operation
key the resource plugin would never credit: a key under the prefix
`canwu-resource` reserves for its completion operations (`invalid_payload`), a
key another running or output-pending execution names, or a key a resource
outcome already holds in the resource root or its archive
(`idempotency_conflict`). A production completion lease refuses a reserved key
too, because its key is its execution's first output key. The resource
plugin settles all of an execution's outputs in one batch, so a process may
declare at most `canwu_resource::MAX_PRODUCTION_OUTPUT_BATCH_CREDITS` (64)
outputs, `StartExecution` refuses more output requests (`invalid_payload`),
and it refuses an output set the resource root can never hold under its
limits (`invalid_payload`). A resource operation that the host application
queues under an output key after the execution started is not caught, nor is
a credit the resource root rejects or a batch that meets its byte cap after
the longest deferral: the resource plugin then skips the batch, and the
execution waits.

The `g3_contract` tests demonstrate:

- the same schema expressing household hand work and a machine/fuel process;
- exact fuel, maintenance, access, and organization blockers;
- rejection of overlapping capacity;
- WIP completion followed by later resource-owned output settlement, and
  an output batch the resource plugin deferred that settles later and whose
  execution archives;
- evidence-bounded realized output that floor-scales output settlement;
- real persisted/forked/replayed degraded-facility decision branches;
- operation-keyed incident draws with snapshot/replay/tamper checks;
- a recorded condition fall on provider evidence and a repair straight on a
  degraded facility
  (`gap_g99_facility_condition_falls_on_provider_evidence_and_repair_restores_degraded`);
- an expansion project that raises an operational facility's capacity
  (`gap_g110_expansion_raises_an_operational_assets_capacity`);
- distinct operator and delayed remote-owner observation cuts; and
- archive restart, retention acknowledgement, damage/waste/output evidence,
  and archive-object tamper rejection.

The `production_archive_volume` tests show a commit of several pages whose
every record resolves through the lookup index, a chain of commits that keeps
one receipt and one handle in the root, stale commits that settle as no-ops
against a full handle budget or, counted on one receipt, as duplicates of the
same batch, and a commit that applies although an operation was admitted
before it. The `production_scope_roots` tests show scope roots that settle a
batch alone and archive their residues, refused packets that draw no incident
and publish no report, and a forged commit another plugin schedules refused
with a trace.
`production-archive-profile` in the performance harness runs the chain past
8,192 commits. The `production_output_key_admission` tests show the refused
output keys and output sets.
