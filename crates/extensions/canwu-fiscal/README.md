# canwu-fiscal

`canwu-fiscal` is the generic fiscal-procedure extension for Canwu. It models
versioned fiscal rules, regional adoption, assessments, remissions, execution
authorizations, evidence-backed receipts, audits, reform candidates, per-cycle
totals, and holder-relative estimated reports published as knowledge, for
worlds of up to about a million scope bindings: the state is partitioned into
records, so a boundary reads and writes only the records its packets touch.

It deliberately does not own money, grain, inventory, market quotes, transport,
or physical transfer truth. A resource or logistics adapter performs the real
operation, then submits `FiscalExecutionReceiptPacket`s citing exact external
domain-record versions through `enqueue_execution_receipts`, up to
`MAX_FISCAL_RECEIPTS_PER_PACKET` (4,096) in one packet; each receipt and the
evidence envelope (`FiscalExecutionEvidence`) name the scope
(`scope_binding_id`) whose request they settle, or the envelope lists one
part per scope (aggregated evidence, below). At the live settlement
boundary the extension requires each cited version to be the current version
of its record, decodes the generic execution-evidence envelope, validates
every field against the authorization, and derives the receipt quantity and
disposition from the evidence.

No receipt or historical-context change fails its boundary. One that
settlement cannot accept changes nothing and is refused with one
`canwu.fiscal.ingress_rejected.v1` event, whose summary names the ingress and
the packet and ends with a stable reason, and the packets after it settle in
the same boundary. Each receipt of a packet settles or is refused on its own:

| Reason | Constant | When |
| --- | --- | --- |
| `malformed_payload` | `FISCAL_INGRESS_MALFORMED_REJECTION` | the payload does not decode |
| `request_unknown` | `FISCAL_RECEIPT_REQUEST_UNKNOWN` | the scope holds no request with the receipt's request ID, in a hot book or in a settled bucket (it never had one, or the request's book was archived) |
| `cycle_closed` | `FISCAL_RECEIPT_CYCLE_CLOSED` | the request's book is closed (for a settled request too) |
| `evidence_count_invalid` | `FISCAL_RECEIPT_EVIDENCE_COUNT` | no evidence, or more than 32 versions |
| `evidence_kind_unapproved` | `FISCAL_RECEIPT_EVIDENCE_KIND_UNAPPROVED` | a kind the state does not approve |
| `evidence_not_current` | `FISCAL_RECEIPT_EVIDENCE_NOT_CURRENT` | a cited version is not its record's current version |
| `claim_mismatch` | `FISCAL_RECEIPT_CLAIM_MISMATCH` | a claim differs from the scope, the request, or the other claims, or predates the request; aggregated evidence names no part for the scope or breaks its rules |
| `quantity_exceeded` | `FISCAL_RECEIPT_QUANTITY_EXCEEDED` | the receipts would fulfil more than the request authorizes (a settled request takes only `Rejected` or `Excused` receipts) |
| `operation_reused`, `evidence_reused` | `FISCAL_RECEIPT_OPERATION_REUSED`, `FISCAL_RECEIPT_EVIDENCE_REUSED` | already settled by a receipt of the scope that is not archived: in a hot book or a settled bucket |
| `receipt_id_conflict` | `FISCAL_RECEIPT_ID_CONFLICT` | a receipt of the scope that is not archived (in a hot book or a settled bucket) has the ID with other content |
| `context_outside_pack` | `FISCAL_CONTEXT_OUTSIDE_PACK` | a context year outside the pack |
| `state_budget_exhausted` | `FISCAL_INGRESS_BUDGET_REJECTION` | the result would not fit its record's byte budget, the scope ledger's or, for a receipt, its settled bucket's (see [Records and byte budgets](#records-and-byte-budgets)) |
| `boundary_limit` | `FISCAL_RECEIPT_BOUNDARY_LIMIT` | the boundary already wrote `MAX_FISCAL_LEDGER_WRITES_PER_BOUNDARY` (65,536) ledgers; send it again |
| `invalid_packet` | `FISCAL_INGRESS_INVALID_REJECTION` | anything else that leaves the state invalid, after the message that says why |

A refused receipt consumes nothing, so a corrected one can settle later; if a
cited record changes before the receipt settles, cite its new version. A
configured evidence-kind allowlist and the host integration's redundant
semantic validator keep arbitrary world records from proving execution. An
exact evidence version settles at most one receipt in each scope it names:
its claim names the scope and request it settles, and a request's receipts
stay together, in its book or in its settled bucket, while its book is hot.
An `(evidence kind, external_operation_id)` pair settles at most one receipt
among the receipts of one scope that are not archived (its hot books and
its settled buckets); across scopes (where one
aggregated record settles a receipt in each scope it names), and after a
book is archived, unique operation keys are the evidence domain's
guarantee, as the resource extension's are. Evidence must not
predate its request, by simulated time; a request ID used again in a later
book of the same scope, at the same simulated time as the evidence of an
archived request of that ID, could take that evidence again, so use each
request ID once per scope for the life of a run.

**Aggregated evidence.** One operation that serves several scopes, such as
an office's collection day across its scopes, can be one evidence record.
It leaves `scope_binding_id` and `request_id` empty and lists `parts`: up to
`MAX_FISCAL_EVIDENCE_PARTS` (4,096) `FiscalExecutionEvidencePart`s, at most
one per scope, each naming the request it settles and its quantity, which
sum to the record's `quantity`; every other field holds for every part. The
host sends one receipt per part, each of its own scope and request and
citing the one exact version, in one packet; each settles the part naming
its scope, at the part's quantity, and is refused on its own as above: a
part naming a scope or request with no request with `request_unknown`,
a receipt of a scope the record has no part for, or whose part names
another request, with `claim_mismatch`, and a part asking more than its
request still authorizes with `quantity_exceeded`. A record with a top-level
scope or request beside its parts, two parts for one scope, too many parts,
or parts that do not sum to its quantity settles no receipt
(`claim_mismatch`). Settlement reads and decodes an aggregated version once
per boundary. The books such a record leaves are those per-scope records of
the same operation leave, except that every receipt cites the one version.

A `FiscalAuthorityBinding` names its standing `authorized_actor` and may also
name an `acting_actor` together with an exact `authority_basis` record version,
such as a host grant record whose kind is declared with
`FiscalPlugin::with_authority_basis_kinds` (activation rejects a kind the
plugin was not configured to read). Actions from the acting actor, directly or
as a decision-ticket origin, are admitted only while that basis is the current
version of its record, and settlement re-checks it against the state the
settling boundary began with. Once the basis record advances or
retires, the acting actor is rejected with `FISCAL_ACTING_BASIS_NOT_CURRENT`
while the authorized actor is still admitted.

`FiscalAction::RebindAuthority` replaces a binding's authorized actor, acting
actor, and authority basis in one commit, so a renewed grant or a new office
holder does not strand the binding. It is issued under the binding it replaces,
by the authorized actor or by the institution deciding as a body: a decision
controller whose decision origin is the binding's institution with no
responsible actor. An acting actor cannot rebind, directly or as the
responsible actor of an institution decision, and neither can any other
person. Every person a rebind names must exist. The new basis must be the
current version of its record when the command is admitted and again in the
state the settling boundary began with; a record that advances inside the
settling boundary is not seen, and the acting actor it names is rejected at
the next admission. An action of the previous actor that settles after the
rebind is rejected (`FISCAL_ISSUER_NOT_BOUND`, or
`FISCAL_ACTING_BASIS_NOT_CURRENT` for an acting actor), and the binding
records the action and its issuer in `rebound_by`.

The institution role is the power to appoint. A controller that decides for
an institution with no responsible actor can rebind a binding to any actors,
or to none, and on a binding that names no authorized actor it acts as
principal itself. Register a controller of that shape only for the body that
appoints the binding's actors.

A batch set (below) also admits a **decision in one's own name**: a
validated decision whose origin is `DecisionOrigin::Actor { actor }` and
whose command subject is `EntityRef::Person(actor)`. Admission resolves it,
under every batch's binding, as that actor issuing directly: the principal
or acting role he holds (an acting role still needs its current basis and
cannot rebind or appoint), or for an audit binding or an appointment policy
the auditor or listed person he is; never the institution role. The batch
command keeps requiring the binding's institution as the decision's
subject. A controller of that shape holds the person's fiscal roles in any
set command a ticket offers it, so register one only where that is meant.

A `FiscalAuditBinding` lets an auditor from outside an institution record
audit findings on it. It admits `RecordAudit` on targets whose scope the
audited institution owns, and nothing else, only while its own
`authority_basis` is current (`FISCAL_AUTHORITY_BASIS_NOT_CURRENT` otherwise).
Audit bindings live beside the authority bindings, not inside them, so no
check of who may act for an institution ever consults an auditor. Every
settled `FiscalAuditFinding` names who entered it, under which binding and
role, in `entered_by`. Audit binding IDs are one namespace across
institutions.

Who appoints and removes an institution's auditors is the institution's
`FiscalAppointmentPolicy`, declared with the state through
`FiscalState::add_appointment_policy` and kept in the audited institution's
office, at most one per audited institution:

- **Appointer.** The institution whose decision appoints and removes them. It
  decides with `FiscalAction::DecideAuditAppointment` under one of its own
  authority bindings, as that binding's principal or as a body; an acting
  actor never decides. A decision appoints the candidate of a pending
  nomination (`AcceptNomination`), appoints directly (`Appoint`), removes the
  auditor a pending petition names (`AcceptPetition`), removes directly
  (`Remove`), or dismisses a pending nomination or petition (`Dismiss`).
- **Nominators and petitioners.** Institutions, acting under one of their
  authority bindings, or persons the policy lists by name, acting under the
  policy's own ID (`FiscalIssuerRole::ListedActor`). A nominator proposes a
  candidate and an authority basis with `NominateAuditor`; a petitioner asks
  for the removal of a binding's auditor on evidence grounds with
  `PetitionAuditorRemoval`.
- **Unprompted decisions.** `appoints_without_nomination` and
  `removes_without_petition` say whether the appointer may act without one
  (`FISCAL_NOMINATION_REQUIRED`, `FISCAL_PETITION_REQUIRED` otherwise).
- **Tenure.** Replacing a seated auditor by another is a removal as well as
  an appointment, so it needs `removes_without_petition`; where the policy
  protects him, the appointer accepts a petition against him first and then
  fills the vacancy. Appointing into a vacancy, or the seated auditor again,
  removes nobody.

Each nomination and petition is a `FiscalAuditProposal` in the audited
institution's office (`FiscalState::audit_proposals` lists them all), recorded
with its party and the action and
issuer that made it, and pending until it is resolved once: accepted or
dismissed by the appointer, or superseded. A party's new proposal of the same
kind on the same binding replaces its pending one, which is dropped; an
appointment supersedes every other nomination pending on the binding, and the
petitions only when it replaces the auditor they name; a removal supersedes
every other petition (nominations stay pending for the vacancy). Only the
audited institution's proposals are touched. Each party has room for
`MAX_FISCAL_PENDING_PROPOSALS_PER_PARTY` (4) pending proposals under a
policy, so no party can take another's; admission refuses a further one as
`ValueOutOfRange`. Each policy keeps its latest
`MAX_FISCAL_RESOLVED_PROPOSALS_PER_POLICY` (64) resolved proposals and drops
older ones; a dropped proposal is not archived, and who made and decided it
stays in the settled events of the actions that did. Authority and what a decision cites are
checked when the command is admitted and again when the action settles, and
every refusal is recorded: a rejected command at admission, a rejected
outcome at settlement. The binding names the decision in `rebound_by` and the
nomination it accepted, with its nominator, in `nomination`; a finding keeps
both as its auditor's binding held them (`appointed_by`, `nomination`); a
petition keeps who petitioned and, in its resolution, who decided.

`FiscalAction::RebindAudit` is the appointer's direct decision where the
policy makes the audited institution its own appointer and lets it act
without a nomination or petition: that institution then installs, replaces,
and removes its own auditors as in 0.15.0 (replacing needs both permissions),
and such a binding establishes
who entered a finding, not that the auditor is independent of the
institution he audits. Anywhere else the audited institution cannot change
its auditors (`FISCAL_ISSUER_NOT_APPOINTER`), and an institution with no
policy has only the audit bindings installed with the state
(`FISCAL_APPOINTMENT_POLICY_MISSING`). The basis only has to be the current
version of an application record of a kind the plugin reads.

The record versions that `rebound_by`, an audit binding, a nomination, and a
finding's `entered_by` name are not declared as required evidence. After
`seal_evidence`, a superseded version among them may no longer be provable.

Historical content periods and host-defined accounting cycles remain separate.
Report facts retain institution, mechanism, scope, accounting cycle, unit, and
payment-form dimensions. Assessment, remission, collection, remittance,
disbursement, reserve, and return remain distinct; only remission and
collection reduce an assessment's outstanding quantity.

Historical packs compile into an immutable catalog containing their full time
range. `FiscalHistoricalContextPacket` changes the current year or replay mode;
reforms remain explicit candidates rather than automatic global date switches.
`ApplyTransition` installs its target rules and suspends superseded rules in one
settled action.

## Actions, batches, and revisions

A host issues actions with the `apply_fiscal_action_v1` command
(`fiscal_action_command`), whose payload is a `FiscalActionBatch`: one
authority binding, under which every entry is issued, and up to
`MAX_FISCAL_BATCH_ENTRIES` (4,096) entries (`MAX_FISCAL_BATCH_JSON_BYTES`,
4 MiB, in all; `FiscalActionBatch::single` makes a batch of one). Each
`FiscalActionEntry` is an ordinary action: its `action_id`, the
`expected_revision` of its target, and the `FiscalAction`. The command's
admission queues the batch as one internal packet, and the next boundary
settles its entries in order, each with its own outcome and its own
`canwu.fiscal.action_settled.v1` event.

**Batch sets.** A person who acts for several offices at one instant sends
their batches as one `FiscalActionBatchSet` with the
`apply_fiscal_action_set_v1` command (`fiscal_action_set_command`): 1 to
`MAX_FISCAL_BATCH_SET_BATCHES` (64) batches, at most
`MAX_FISCAL_BATCH_SET_JSON_BYTES` (16 MiB) and
`MAX_FISCAL_ACTIONS_PER_BOUNDARY` (65,536) entries in all, each batch within
the batch limits. Admission admits each batch as the batch command does,
under the set's one issuer, and queues one packet per batch, in order; the
next boundary settles them as it settles several batch commands admitted
together. A set is refused as a whole, for an action ID it names twice for
one target across its batches or for anything one batch's admission
refuses, with `batch N:` before the batch's message. Batches that change
different records leave the same books and outcomes as the same batches
sent one round after another, in two boundaries instead of two per batch.

**Targets and revisions.** Every action has a target,
`FiscalActionTarget`: the ledger of the scope a scope action names, the office
of the institution a binding, proposal, or appointment action changes, the
jurisdiction (catalog region) a transition applies in, or the observer binding
an observer action changes. `fiscal_action_target` names it for a binding and
an action, and `fiscal_target_revision` reads its revision. Each target record
has a revision of its own, advanced by every outcome on it, applied or
rejected, and by every receipt on a ledger; a transition advances the revision
of every ledger whose adoptions it changes. An entry applies only when its
`expected_revision` is its target's revision at the start of the boundary
that settles it, so an action is stale only when its own target changed since
its issuer looked: activity on another scope or institution, a
historical-context change, and archive maintenance leave it current. Within a
boundary, entries settle in admission order, each validated against the
records the previous ones left; a later entry may build on what an earlier one
created, but it is rejected as stale if it would overwrite an adoption,
binding, policy, proposal, or observer an earlier action of the boundary
changed (a transition's included). Actions that only create do not conflict:
two remissions or two execution authorizations on one assessment both apply
when their sum validates. The issuer's role is checked again for every entry
at settlement, so an entry after a rebind entry that took the role away is
rejected (`FISCAL_ISSUER_NOT_BOUND`).

**Admission.** Admission reads the records an entry names and refuses the
whole command for an entry it can already refuse, with the entry's index
(`entry 3: ...`) and the reason; for more entries than a batch may carry; and
for one action ID named twice for one target. It refuses an ID with an
outcome in its target's ring (`IdempotencyConflict`), a revision above the
target's (`ValueOutOfRange`, `FISCAL_REVISION_UNKNOWN`), and one at or below
the target's floor (`ValueOutOfRange`, `FISCAL_REVISION_EXPIRED`), which is how
a re-send of an evicted outcome is refused; so a client issues an action
against the revision it read, never a later one. It rejects as
`InvalidPayload` an entry larger than `MAX_FISCAL_ACTION_JSON_BYTES` (32 KiB),
a `finding`, `reason`, or `purpose` longer than `MAX_FISCAL_ACTION_TEXT_BYTES`
(2,048 bytes), a `unit` or referenced ID longer than
`MAX_FISCAL_IDENTIFIER_BYTES` (160 bytes), and a new entry whose ID is not
canonical.

**At most once.** Action IDs are per target. Each target keeps its
`FISCAL_RECENT_OUTCOMES` (8) most recent outcomes in a ring and an outcome
floor, the revision of the newest outcome the ring has evicted. Settlement
skips, without an outcome or an event, a copy of an action whose outcome its
target's ring holds or the boundary has already settled. Every outcome is
recorded for good in its `canwu.fiscal.action_settled.v1` event
(`FISCAL_ACTION_SETTLED_EVENT`), whose summary
`FiscalSettledAction::from_summary` reads back:
`FiscalSettledAction::from_events` lists them, and `fiscal_recent_outcome`
answers for the outcomes still hot.

**Limits.** No action fails a boundary for the others. Each limit rejects the
action that would pass it as its own outcome, with a stable reason, and the
boundary commits:

| Limit | Value | Reason |
| --- | ---: | --- |
| `MAX_FISCAL_ACTIONS_PER_BOUNDARY` | 65,536 applied actions | `FISCAL_BOUNDARY_ACTION_LIMIT` |
| `MAX_FISCAL_LEDGER_WRITES_PER_BOUNDARY` | 65,536 ledgers, actions and receipts together | `FISCAL_BOUNDARY_ACTION_LIMIT` (a receipt: `boundary_limit`) |
| `MAX_FISCAL_ACTIONS_PER_RECORD_PER_BOUNDARY` | 64 applied actions on one target | `FISCAL_RECORD_ACTION_LIMIT` |
| `MAX_FISCAL_PARTITION_KEYS` | 4 partition keys (unit, payment form) per institution, mechanism, and cycle | `FISCAL_PARTITION_KEYS_EXHAUSTED` |
| `MAX_FISCAL_HOT_BOOKS_PER_LEDGER`, `MAX_FISCAL_HOT_CYCLES_PER_OFFICE` | 64 books per ledger, 64 cycles per institution | `FISCAL_HOT_BOOKS_EXHAUSTED` |
| Record byte budgets | see [Records and byte budgets](#records-and-byte-budgets) | `FISCAL_RECORD_BUDGET_EXHAUSTED` |

A stale or unauthorized action is rejected without using a limit. A client
reissues a rejected action under a new action ID.

The fiscal action packet (`fiscal_action_v1`) is internal ingress. A host
cannot enqueue one; only the command's admission queues it, and a packet
settles only when its ingress record names, as its cause, the command the
packet carries. A packet that a boundary system of another plugin schedules
into the action ingress is skipped with a `canwu.fiscal.ingress_rejected.v1`
event ending with `unauthorized_origin`, or `malformed_payload` when it does
not decode, and the boundary commits.

## Records and byte budgets

A run keeps its fiscal state as records of the kinds of `FiscalRecordKind`,
in the `canwu.fiscal` namespace. No fiscal record references another, except
the root's reference to the create-only catalog, so a write of one record
makes the engine re-validate no other:

| Kind | Identity | Holds |
| --- | --- | --- |
| `catalog` | `primary` | the compiled catalog, create-only |
| `root` | `primary` | the historical context and its revision, the approved evidence kinds, the scope count, the earliest due time of the report queue, whether a queued entry is parked, and the parked rotation's cursor |
| `archive` | `primary` | the fiscal archive head (`FiscalArchiveHeadV1`) |
| `office` | `fiscal_office_key` of the institution | revision and outcome ring, authority and audit bindings, appointment policy and proposals, per hot cycle its hot-book count, partition keys, and archived totals, the cycle watermark, the scope count, the mechanisms of its scopes, the observers that see it with each one's first row, granularity, and cadence |
| `ledger` | scope binding ID | the scope binding, its office key and rank, revision and outcome ring, adoptions, one `FiscalCycleBook` per hot accounting cycle (with per-assessment figures of the requests that settled out of it), the cycle watermark |
| `settled` | scope binding ID, `/`, and the bucket number | one settled bucket: the settled execution requests of hot books of the scope, each with all of its receipts, whose request ID's digest names the bucket (`FISCAL_SETTLED_BUCKETS`, 8, per scope) |
| `jurisdiction` | catalog region ID | revision and outcome ring, scope counts per mechanism, adoption counts per rule, transition candidates |
| `observer` | observer binding ID | the binding, revision and outcome ring, its row layout, and its report bookkeeping (cycle slots and a digest per part) |
| `directory` | `dir.` and 3 hex digits | the office of every binding, policy, and proposal ID whose digest names the bucket |
| `index` | `index.`, the owner's digest, and a page number | the scopes of one office in rank order, or of one region, 1,024 to a page; an `InstallScope` rewrites the pages from its place on, and adds a page when the last is full |
| `report-queue` | `queue.` and 3 hex digits | the report work owed to every observer whose binding ID's digest names the page |
| `report-schedule` | `primary` | each report-queue page's earliest due time and the pages that hold parked entries |

**Installing a scope at runtime.** Since 0.31.0
`FiscalAction::InstallScope { binding }` adds a scope to a running campaign.
Its target is the office of `binding.institution`, and its issuer must act
under an authority binding of that institution, as principal or acting
actor. Settlement does what `FiscalState::add_scope` does on an authored
state: it makes an empty ledger at revision 1, ranked in ID order, makes the
region's jurisdiction if the region had no scope, and updates the office and
jurisdiction counts, both scope indexes, the root's scope count, and the
rows of every observer of the office, who are owed their reports again.

- An ID already bound, at genesis or by an install, is a recorded rejection
  with `FISCAL_SCOPE_ALREADY_BOUND`. An ID is never reused.
- An action on the new scope waits for the boundary after the install. Sent
  as its own command in the install's boundary, it alone is refused at
  admission ("fiscal action scope is unavailable"). In the same batch as the
  install, the whole batch is refused.
- A refused install keeps nothing: no ledger, index page, jurisdiction, or
  observer row.
- An install rewrites the office's ledgers that sort after the new ID (each
  for its rank), the affected observers' rows, and the index pages from its
  place on. An ID that sorts last rewrites no other ledger and one index
  page, so give a new scope an ID that sorts after the office's existing
  ones.
- There is no runtime removal or transfer of a scope.

The contract is `docs/proposals/fiscal-runtime-scope-install.md`.

`FiscalState` is the logical model and the authoring model: the root, the
archive head, the offices, ledgers, jurisdictions, observers, and report
queue by key, and the report schedule. Build one with `FiscalState::new` and
the `add_*` helpers, and call `FiscalState::into_records(&catalog)`, which
brings every derived field up to date (ranks, counts, candidates, office
cycle bookkeeping, observer layouts, the report schedule's page due times
and the root's earliest due time), validates the state, and partitions it,
the directory buckets, index pages, and queue pages included.
`FiscalState::from_records` assembles the state from a set of records, and
`audit_fiscal_records` (or `audit_fiscal_record_set`) checks that a run's
records are exactly the partition of a valid state, every cross-record
invariant included. Activation runs that audit on every new scenario and
restored snapshot, so a record set that is not exactly a valid partition, a
derived field out of step included, is refused when the run is created. A
directory bucket or report-queue page left empty by an earlier partition is
accepted. `load_fiscal_state` assembles
a run's committed state for a host, at a cost proportional to the fiscal
records. Read single records with `fiscal_root_reference`,
`fiscal_office_reference`, `fiscal_ledger_reference`,
`fiscal_jurisdiction_reference`, `fiscal_observer_reference`,
`fiscal_settled_reference` (the bucket of a scope's request ID),
`fiscal_archive_reference`, and `fiscal_report_schedule_reference`. A
settled bucket emptied by an archive commit stays as an empty record and is
accepted too.

Every host helper takes either run handle, `Canwu` or a sealed
`CompactedCanwu`, through `canwu_api::CanwuRun`: `fiscal_action_target`,
`fiscal_target_revision`, `fiscal_recent_outcome`,
`enqueue_execution_receipts`, `load_fiscal_state`, `audit_fiscal_records`,
`fiscal_reports_of_holder`, `prepare_fiscal_archive`, `enqueue_fiscal_archive`,
and `finalize_fiscal_archive_retention`. They read only current records, the
current-version index, and, to prepare an archive commit, the run's sealed
cut (`CanwuRun::sealed_evidence_cursor`), so a run that sealed its evidence
reads and settles as its unsealed fork does.

A boundary decodes only the records its packets touch: a ledger or office read
when an entry names it, a directory bucket to find the office of a binding, an
index page to find a scope by rank. Every record it writes is validated on its
own before it is proposed, at a cost proportional to the record. A boundary
that admits no fiscal ingress, before the root's earliest due time and with
no queued entry parked, reads only the root.

Every record has a byte budget, held at settlement less
`FISCAL_RECORD_RING_RESERVE_BYTES` (4 KiB), which keeps room for the record's
outcome ring: a ledger or a settled bucket `MAX_FISCAL_LEDGER_RECORD_BYTES`
(256 KiB, its record's payload measured exactly, the evidence continuation
that names its citations included), an office or jurisdiction
`MAX_FISCAL_RECORD_BYTES` (1 MiB); the others are bounded by their counts. An action whose result would
not fit is rejected as its own outcome with `FISCAL_RECORD_BUDGET_EXHAUSTED`,
and its rejection fits in the reserve; a receipt or historical-context change
that would not fit, in its ledger or in its settled bucket, is refused with
`state_budget_exhausted`. A ledger with one hot annual book takes about 1 to
2.5 KiB, so a ledger reaches its budget only with years of books left
unarchived: close and archive them.

A ledger keeps only what is still open. The receipt that brings an execution
request's fulfilled quantity to its own moves the request, with all of its
receipts, out of its book into its scope's settled bucket, and the book keeps,
per assessment, the figures of what moved out (`FiscalCycleBook::settled`:
counts and fulfilled quantities by kind), which its totals, caps, and reports
read. So a receipt or an action writes a ledger whose size follows the
scope's open requests, not its settled history, and the settled bucket the
receipt writes holds about `1 / FISCAL_SETTLED_BUCKETS` of the scope's
settled requests not yet archived. That is the trade the bucket count makes:
more buckets would mean more records and smaller bucket writes, fewer would
mean fewer records and larger ones. A later `Rejected` or `Excused` receipt of
a settled request joins it in its bucket. `FiscalState::execution_requests`
and `execution_receipts` list hot and settled ones,
`FiscalState::settled_executions` and `settled_execution` the settled ones,
and `FiscalState::execution_request` finds one either way.
`FiscalScopeLedger::book_of_request` finds only a hot one. An office is held
to its bytes plus the room its hot cycles keep for what archive commits will
merge into them (each cycle's bookkeeping at its largest, with a total of the
largest amounts for every partition key it uses), so an archive commit never
puts an office past its budget. A settled run's records therefore always
restore. A run is refused when it is created with a record whose bytes
besides its outcome ring, with an office's room and 2 KiB, pass its budget.

## Accounting cycles and the archive

Each scope's ledger holds one `FiscalCycleBook` for each hot accounting
cycle, which holds the cycle's assessments, remissions, execution requests and
receipts, and audit findings; each institution's office counts its hot books
per cycle. A fulfilled execution request, with its receipts, is kept in its
scope's settled bucket while its book is hot (see "Records and byte
budgets"); it belongs to its book all the same. Objects inside a scope have
IDs unique among the scope's hot objects, settled requests and receipts
included, and every reference to one names its scope: `GrantRemission`,
`AuthorizeExecution`, and `RecordAudit` carry `scope_binding_id`. A receipt's
evidence and external operations are likewise unique among the scope's hot
and settled receipts, and an audit finding may name a settled request or
receipt. An audit's target resolves by kind as before (an assessment, then
an execution request, then a receipt), settled ones included, so an ID two
kinds share names the same object it did when everything was hot.

- `OpenAssessment` opens its book. `CloseAccountingCycle` closes one book of
  one scope; a closed book takes audit findings and nothing else
  (`FISCAL_CYCLE_CLOSED` for an assessment, remission, or authorization, and
  `cycle_closed` for a receipt). A ledger holds at most
  `MAX_FISCAL_HOT_BOOKS_PER_LEDGER` (64) books, and an institution's scopes
  hold books of at most `MAX_FISCAL_HOT_CYCLES_PER_OFFICE` (64) cycles
  (`FISCAL_HOT_BOOKS_EXHAUSTED`). A book holds at most 256 remissions, 256
  execution requests, 1,024 receipts, and 256 audit findings, settled ones
  counted, and one
  institution's books of one cycle and mechanism use at most
  `MAX_FISCAL_PARTITION_KEYS` (4) partition keys.
- An archive commit takes closed books out of their ledgers into the fiscal
  archive, each as the whole book: its settled requests and their receipts
  are merged back, so an archived book holds what it would have held hot,
  and its scope's settled buckets let go of them (an emptied bucket stays as
  a record). A book whose loaded settled entries do not add up to its
  settled figures is refused (`Mismatch` at preparation, a refused commit at
  settlement), never archived without them. Moving a settled request out of its book archives nothing and
  raises no watermark: only an archive commit does. It raises each scope's watermark to the greatest cycle it archived
  and, in the commit that archives an institution's last hot book of a cycle,
  archives that institution's totals of the cycle once and raises the office
  watermark. No book is opened at or below either watermark
  (`FISCAL_CYCLE_ARCHIVED`), so an accounting partition (scope, cycle, unit,
  payment form) is assessed at most once for the life of a run without
  reading the archive. Cycle IDs compare in byte order; name them so that
  they sort (`"1644"`, `"1644-03"`).
- The host archives. `prepare_fiscal_archive(run, book_limit, store)` selects
  closed books, in (scope, cycle) order, up to a book limit and
  `MAX_FISCAL_ARCHIVE_COMMIT_RECORDS` (4,096) records, and builds the blobs
  (`MAX_FISCAL_ARCHIVE_RECORDS_PER_BLOB`, 64, records each), membership,
  temporal, and lookup-index pages, and directory of a
  `PreparedFiscalArchiveBatchV1`. `enqueue_fiscal_archive` stores and verifies
  them in a `FiscalArchiveStore`, persists the retention handle, and queues
  the commit (`fiscal_archive_commit_v1`); `finalize_fiscal_archive_retention`
  queues its acknowledgement once the commit has settled. Prepare and enqueue
  in one gap between boundaries. All three work on either run handle (any
  `canwu_api::CanwuRun`) and read only the records a commit needs: preparing
  and enqueueing read the root, the archive head, every ledger only far
  enough to see whether it holds a closed book, and the ledgers and offices
  of the books a commit may take, with the settled buckets of a scope one of
  whose closed books has settled requests; finalizing reads the archive
  head. On a
  run that has sealed evidence (its `sealed_evidence_cursor` is `Some`), a
  book citing an evidence version established after the run's last seal
  ended is refused at preparation (`FiscalArchiveError::UnsealedCitations`)
  until a seal covers it: seal, then archive. The cut is the run's own; a
  host cannot pass a wrong one. A run that has not sealed since it was
  created, restored, or last released (a `Canwu`, a `CompactedCanwu` that
  has never sealed, one restored from a checkpoint and its journal or from
  a continuation checkpoint, or one that released its evidence with
  `release_evidence`, until its next seal) refuses nothing, and the
  versions its archived books cited reach a sealed segment only at its next
  seal. A continuation restore and a release hold no sealed segment, so
  their base is not a seal: a host that saves only by continuation
  checkpoint and releases instead of sealing archives freely in every
  session. So every archived citation is in a sealed segment only if the
  host seals before it writes a continuation checkpoint: a host that keeps
  segments seals at each save. Preparation refuses
  (`FiscalArchiveError::Backpressure`) while the archive head holds
  `MAX_FISCAL_ARCHIVE_PENDING_HANDLES` (64) unacknowledged retention handles,
  of applied or stale commits.
- A commit settles before every other fiscal packet of its boundary and is
  checked against the records it binds alone: its source root binds the
  archive head, the revision of each book it selects, and the affected cycle
  entries of their offices, and settlement rebuilds the archive records from
  those books and compares. An action, receipt, or archive commit on other
  books leaves it current. A commit prepared from older books ends as a stale
  no-op, with a receipt and a handle the host acknowledges; a copy of a commit
  whose handle the head already holds, because the same batch was queued
  again, records nothing; each is recorded in its
  `canwu.fiscal.archive_maintenance.v1` event. An acknowledgement retires its
  handle once. Neither advances any revision, so no action becomes stale.
- A stale commit past the head's room (64 unacknowledged stale handles), and
  one that does not match, is refused with the refusal event and changes
  nothing. Such a commit has no retention handle in the state, so
  `finalize_fiscal_archive_retention` returns an error for it: the host
  abandons that store copy itself (its handle stays `DurableIngress` in the
  host's store) and prepares a new commit.
- No boundary reads the archive store. Admission, settlement, idempotency, and
  partition uniqueness use the hot records only, so a run settles exactly the
  same whether or not its store can be read, and restore and exact replay
  need no store. Only the host's archive operations read a store, the one the
  host passes them: `archived_fiscal_record` looks up an archived book, an
  institution's totals of a cycle, or a maintenance receipt by
  `FiscalArchiveKeyV1`, through the cumulative lookup index whose pages the
  directory root authenticates; `audit_fiscal_archive` checks the whole
  archive against the head. Since 0.31.0 the lookup returns
  `canwu_api::ArchivedRecordV1`: `Found`, `BehindHorizon`, or `Absent`.
- Since 0.31.0 a root that sets `FiscalRoot::archive_horizon_min_age` can
  take an archive horizon. Applied commits are stamped from boundary time,
  and a horizon commit (`prepare_fiscal_archive_horizon`) moves the archive's
  base to the newest commit stamped before `now − min_age`. Its lookup index
  covers the base onward, and walks and audits stop at the base. Once a
  horizon has applied, every lookup miss is `BehindHorizon`, a key never
  archived included. The host sweeps its store with
  `canwu_api::archive_sweep_keep_set` and the floor from
  `fiscal_archive_sweep_floor`, deleting only in the namespaces of the
  registered archive plugins (fiscal's own are the five
  `FISCAL_ARCHIVE_*_NAMESPACE`s); decision blobs, decision bucket pages, state
  pages, and evidence segments in the same store are outside the sweep (the
  helper's rustdoc, step 4), and runs `check_fiscal_archive_restore` on
  every load; after a sweep only the latest save lineage restores. Without
  the limit nothing changes. The contract is
  `docs/proposals/archive-horizon.md`.
- A store reports failures as `FiscalArchiveError`; the store trait and the
  error are the fiscal crate's own, and the lookup index uses the
  `canwu-resource` lookup-page functions behind them. `()` is a store that
  holds nothing.

None of the hot caps is a lifetime cap: closing and archiving books frees
them, and a run makes as many of each object as it archives. Each closed
book's per-cycle totals are archived with it.

## Observers and reports

A `FiscalObserverBinding` names who holds its report, `knowledge_holder`: the
person of its `actor`, or, with no actor, a government, so a court or a
ministry can hold a report no one person does. `controlled_by` names the
institution that may change the binding: `RebindObserver` re-points it to
another actor and holder, and `RemoveObserver` removes it. Either is issued
under an authority binding of that institution, by its principal or by the
institution deciding as a body, never by an acting actor; a binding with no
controlling institution cannot change, and a removed one takes no further
action (`FISCAL_OBSERVER_REMOVED`). A state holds at most
`MAX_FISCAL_OBSERVERS` (65,536) bindings, each seeing at most 4,096
institutions and 16,384 rows, and an institution is seen by at most 4,096.

A binding's `granularity` says what a row of its report is, and its
`cadence` when the report is due; both default (`Scope`, `OnChange`), so a
scenario that names neither behaves as before, and neither changes with
`RebindObserver`. Set them before `FiscalState::add_observer`, which queues
the binding's first report at its first due time.

- **`FiscalReportGranularity::Scope`**: one row for each scope of the
  institutions the binding sees, in the order of its institutions and each
  institution's scopes in rank (ID) order; a row lists the facts of one
  scope's book of the cycle (one per unit and payment form).
- **`FiscalReportGranularity::Institution`**: one row for each institution
  it sees and each mechanism of the institution's scopes (the office lists
  them), whose facts are the institution's hot books of the cycle of that
  mechanism summed per unit and payment form (each amount saturating at
  `u64::MAX`, so a sum never fails a boundary), rendered at the binding's
  confidence. A court of 21 institutions of one mechanism has 21 rows, two
  parts a cycle, whatever the number of scopes. Summing reads each book of
  the institution's scopes once per boundary that publishes such a part. A
  part of institution rows, summed over up to thousands of books, cannot cite
  each ledger version within the relations a knowledge record may carry: it
  cites the current version of each office its rows belong to and counts the
  books it summed in `books_summed`, which is weaker provenance than a scope
  part's ledger citations.
- **`FiscalReportCadence::OnChange`**: the report is published in the
  boundary that changes something it shows.
- **`FiscalReportCadence::Interval { every, offset }`**: the report is due
  at `offset + k * every` minutes after `SimTime::EPOCH` (`k >= 0`), and is
  published by the first boundary at or after each due time that runs the
  report system, with what changed since its last publication; it is never
  published on change, so between due times it shows the records as of its
  `as_of` boundary. At a due time at which nothing changed, its summary alone
  is published once the report has been published at least once, so its
  `as_of` advances and silence never means "no report". Use
  `FiscalReportCadence::staggered(every, index, stride)` to spread offsets:
  thirty-day intervals with a stride of 30 put observer `i` on day
  `i % 30`. `every` is a fixed duration, so a calendar host uses `OnChange`,
  an interval close to its calendar, or rebinds.

Each hot cycle the report shows takes one of `MAX_FISCAL_REPORT_CYCLE_SLOTS`
(64) slots, and a cycle's rows are cut into parts of
`FISCAL_REPORT_ROWS_PER_PART` (16) rows; a row with no book of the cycle is
left out. Read reports with `fiscal_reports(&viewer)`, which returns one
`FiscalReport` for each observer binding whose report the viewer's holder
holds, keyed by binding ID, or, as a trusted host and for any holder, a
government included, with `fiscal_reports_of_holder`. A complete report's
`projection` is what `compute_projection` derives from the fiscal state of
the boundary that published it, at its `as_of`. A report record on its own
(`FiscalReportRecord`, version 6 of the `fiscal_report` knowledge schema) is
the summary or one part, not a report; the summary names the binding's
granularity and cadence. A part is encoded compactly: its rows' institutions
once each in an `institutions` table, each row as `[row, institution,
mechanism, scope_binding_id, facts]` (an index into the table, and an empty
scope for an institution row), and each fact as `[unit, payment_form,
assessed minimum, assessed maximum, collected minimum, collected maximum,
outstanding minimum, outstanding maximum]`; read parts as
`FiscalReportPart`, never by their JSON shape.

- Every report record is about the binding's own observer record, and its
  report line is named by roles on that record: the summary on line 0, and
  part `p` of the cycle in slot `s` on line `1 + s * 1,024 + p`. Each record
  supersedes the record before it on its line, which the report system finds
  in the committed knowledge ledger (`SimulationView::knowledge_heads`), so a
  run that sealed its evidence supersedes exactly what its replay does.
  Rebinding or removing one binding leaves every other binding's lines where
  they were. A part of scope rows cites, as evidence, the ledger versions its
  rows were read from.
- The observer record keeps, for each part of each slot, a digest of the
  rows it published, at the binding's confidence, and their fact count. A
  change of a book queues, on the report-queue page of each observer that
  sees its institution, the part of the book's row, read from the office's
  list of its observers without reading the observers; the report system
  then publishes, with the summary, only the queued parts whose digest
  changed, so nothing below an observer's precision reaches it. An
  `OnChange` observer's work is due at the time of the change; an `Interval`
  observer always has one queue entry, due at its next due time, which
  settlement adds work to without moving it, and which the report system
  queues again at the next due time once it has published what it owed,
  whether or not anything was published. No future-dated packet is
  scheduled. A boundary that changes nothing an observer can see publishes
  nothing to an `OnChange` observer, whose `as_of` is the time its report
  last changed. A report with no hot cycle is not published.
- The report schedule (`FiscalReportSchedule`, record
  `canwu.fiscal:report-schedule`) keeps each report-queue page's earliest
  due time and the pages that hold parked entries, and the root keeps the
  earliest due time of all (`FiscalRoot::earliest_due`) and whether any entry
  is parked. A boundary before that time, with nothing parked, reads only the
  root; one at or after it decodes only the pages whose earliest due time has
  come. `audit_fiscal_records` checks the chain from the pages to the root,
  and that each active `Interval` binding has its one entry at one of its due
  times.
- A cycle whose last book an observer sees is archived leaves the report: its
  parts are published empty on their lines, the summary no longer lists it,
  and its slot is free for the next cycle. A report shows at most 64 cycles;
  one past them is counted in the summary's `omitted_cycles` and takes the
  first slot that frees.
- When a binding is re-pointed to another holder, the new holder gets the
  whole report at the next publication, and the old holder's report is
  withdrawn: its summary is superseded by one marked `withdrawn`, and the
  reading functions leave the report out. For an `Interval` binding both
  happen at its next due time, so the new holder waits up to `every` for its
  first report and the old holder keeps its report until then. A removed
  binding's report is withdrawn the same way, at once, since a removed
  binding has no due times. A withdrawn holder keeps the records it was
  given; they are history, not a current report.
- The report system publishes against the engine's knowledge publication
  budget: each report record is one record body and one holder entry,
  charged the compact JSON bytes of its payload, and the system publishes at
  most fiscal's share of a boundary's budget (`FiscalReportBudget`: by
  default half of the engine's, 16,384 bodies, 16,384 entries, and 32 MiB),
  and never more than the engine has left at its cut after the systems
  before it (`SimulationView::knowledge_publication_budget`). Each holder's
  records are one `Explicit` group, superseding the line's current record,
  and the groups are packed into directives up to the engine's per-directive
  bounds, so a boundary that publishes to thousands of holders makes a few
  directives and a few `KnowledgePublished` events. With the default share
  one dirty cycle owed to every observer of a world of 4,000 observers (9,603
  records and 5.5 MB, 5,545,628 bytes, of payload in
  `benchmarks/baselines/2026-10-16-fiscal-world-world-institution-interval-0.18.0-allocations.json`;
  15.7 MB before parts were encoded compactly) is published in one boundary.
  `FiscalPlugin::with_report_budget` raises or lowers the share, between
  `FiscalReportBudget::MINIMUM` and the engine's per-boundary limits;
  registration refuses any other. The parts of a report are cut by count
  and by bytes, keeping room for its summary. What does not fit stays
  queued, and a boundary that did some of the work owed (published a part or
  a withdrawal, or finished an entry) schedules an internal
  `fiscal_report_drain_v1` packet due at once
  (`FISCAL_REPORT_DRAIN_INGRESS`), so the next boundary, at the same instant,
  publishes more of it. A boundary that could do none of it, because the
  systems before the report system spent the budget, schedules no drain, so
  the drains at one instant always end; its work waits for the next boundary
  that runs the report system. Nothing in the fiscal records changes for that but the report
  bookkeeping, so no revision advances. `advance_canonical` and
  `step_canonical` settle that boundary before they move on; `settle_boundary`
  refuses a later time until a boundary at that instant has admitted the
  packet, as it does for the packet an action command queues. A run that
  holds direct command history cannot add canonical ingress, so there no
  drain is scheduled and the owed parts wait for the next boundary that runs
  the fiscal systems. Until then the report's summary names the pending
  parts, `FiscalReport::is_complete` is false, and `FiscalReport::is_stale`
  tells a fact of a pending part, which may be older than `as_of` or missing,
  from a current one. Deferral shows an observer a little that its binding
  does not: which parts are pending depends on the reports queued before it.
- The engine publishes no knowledge to a dead person. While an observer's
  holder is a dead person, its queued work is parked, is not due, and
  nothing is published to it. Each run of the report system checks the
  holders of the next `FISCAL_PARKED_CHECKS_PER_BOUNDARY` (16) parked
  entries after the root's cursor, in order of queue page and binding
  ID, wrapping round, and publishes what a revived holder is owed, so a
  revived holder is published to within `ceil(parked / 16)` runs of the
  report system, at a fixed cost per run. With 16 or fewer parked entries
  every run checks them all and keeps no cursor; with more, every run moves
  the cursor, so it writes the root. A government holder is
  always reachable. Re-pointing or removing a parked binding unparks it.
- A scenario's report queue is part of its records: `add_observer` queues the
  binding's whole report at its first due time, which the first boundary
  that runs the report system at or after it publishes once a book it sees is
  hot.
- The report system (`materialize-fiscal-reports-v1`, phase 13) is
  event-driven: it runs in every boundary that admits an event or ingress,
  every same-instant drain boundary among them. A host whose boundaries can
  pass without any event sets `FiscalPlugin::with_report_cadence(cadence)`:
  every boundary of that cadence category with no event then reads the root
  and, when report work is due, schedules the drain packet, due at once, so
  the report system runs in the next boundary at the same instant. Parked
  entries alone wake nothing: their rotation advances in the runs of the
  report system that happen anyway, a revival being itself an event. `SystemCadence::EventDriven` is refused at registration. The
  plugin's configuration, this cadence included, is recorded in the plugin
  descriptor, so a run restores and replays only with the same configuration
  and changing it takes a new run.

A scenario whose knowledge carries a report record of schema version 1 to 4
is refused when the run is created, because those versions are no longer
registered. A state is refused at activation when it could not be reported:
when an observer binding names a person or government holder that does not
exist (the observer record references its holder, and the engine checks
references against its entity registry), or a holder that is not its actor's
person or, with no actor, a government; or when an assessment's unit or
accounting cycle, or the namespace, name, and ID of a scope's domain-record
institution together, is longer than `MAX_FISCAL_IDENTIFIER_BYTES` (160),
which bounds a row so that a part always fits one knowledge record.

Report records are retired when superseded: under the default retention,
`KnowledgeRetention::RetireWhenSuperseded`, a record leaves its holder in the
boundary that publishes the record superseding it on its line, and its body
leaves the run when no holder holds it, so a holder holds one current record
per report line and held reports stay flat however long a run is, its saves
included. What that loses: a full-history query of a holder's reports
returns only the current records, and once a cycle is archived its parts are
published empty and its figures leave the holder; a superseded record stays
in the boundary evidence that published it until a seal takes the evidence.
A host that reads earlier reports, or a closed cycle's figures after they
leave the reports, sets `FiscalPlugin::with_report_retention` to
`KnowledgeRetention::Keep`, under which every report record a holder was
given stays for the run and held knowledge grows with every publication, or
keeps its own archive of the figures.

The plugin's configuration is bound to the run: the evidence and
authority-basis kinds, the report cadence, the report budget share (in the
report system's name), and the report retention (in the registered report
schema) are recorded in the plugin descriptor every snapshot persists, so a
run restores and replays only with the same configuration, and changing any
of them takes a new run.
