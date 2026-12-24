# canwu-resource

`canwu-resource` is Canwu's optional, generic owner of conserved physical
resource truth. It provides revision-bound definitions and units, accounts,
demands, reservations, deterministic allocation, transfer escrow,
consumption/loss/fulfillment evidence, immutable operation acknowledgements,
completion-capacity leases, and holder-relative reports.

The crate deliberately does not own recipes, prices, markets, transport reach,
military readiness, or historical capability content. Those domains cite its
exact public versions and submit adapter operations; only `ResourceState`
changes a physical balance.

## Contract

Each account has one authoritative `balance`. Available, reserved, and
protected quantities are derived with `ResourceState::account_quantities`.
Active transfer escrow remains conserved outside account balances. Every
accepted transition preserves:

```text
balances + active transfer escrow
  = opening balances + opening escrow + admitted credits/inflow
  - admitted consumption - admitted loss - external outflow
```

Definitions, units, accounts, demands, allocation legs, transfers,
consumptions, fulfillments, and outcomes carry exact typed identities and
revisions. Implicit unit conversion is forbidden. Every operation has a stable
`ResourceOperationKey`; replaying the same request returns the original
terminal `ResourceOperationOutcome`, while reusing the key with different
content fails. A tracked command that does so is refused at admission; a
packet that reaches settlement with such a key, on any ingress, settles
nothing and is named by a skip event (see "Skipped packets"). Keys under
`resource:completion:` are reserved for completion operations.

Allocation is deterministic by descending priority, due time, domain-provided
tie-break key, admitted sequence, and demand ID. Protected floors, minimum
useful quantity, partial-fulfillment policy, expiry, and rejection remainder
remain explicit.

## Integration

Add the extension as an optional dependency when the host feature-gates
resource simulation:

```toml
[dependencies]
canwu-resource = { version = "=0.35.0", optional = true }

[features]
resource = ["dep:canwu-resource"]
```

Create scenario state with `ResourceState::empty`, install immutable
definitions/units and opening accounts, then use `ResourceState::into_records`
to obtain the records that persist the authoritative root: its live root
`resource:runtime:v1`, one record per live bucket that holds accounts, access
grants, definitions, unit revisions, custodian indexes, or run budget
partitions, and one record per hot terminal bucket when the root already holds
terminal records. `ResourceState::into_record` returns the live root of a root
that holds none of these, and refuses any other root. Activate
`ResourcePlugin::new(adapter_evidence_kinds)` with the exact external record
kinds allowed to prove adapter consumption, external-inflow credit, loss, or
outflow, and those a completion lease, an account rescope, an account
capacity change, or a run budget revision cites. Production output credits do not use adapter ingress;
they settle through the production output batch ingress.

Player and institution decisions use tracked command ingress:

- `resource_command(&ResourceCommandV1)` constructs the plugin command.
- `RESOURCE_COMMAND`, `RESOURCE_COMMAND_INGRESS`,
  `RESOURCE_ADAPTER_INGRESS`, and `RESOURCE_ALLOCATION_INGRESS` are the
  persisted protocol names.
- `resource_adapter_ingress` creates an internal exact-evidence packet.
- `enqueue_resource_adapter_operation` additionally verifies that the cited
  source version is present before enqueueing it.
- `enqueue_resource_allocation` creates the canonical provider packet for one
  exact requester. Its request must carry the current `ResourceState` revision;
  settlement only scans that requester's due/dirty demands, so a caller cannot
  allocate another holder's demand or relabel the allocation owner.
- `enqueue_resource_account_rescope` queues the host application's move of an
  account to another place scope on `RESOURCE_ACCOUNT_RESCOPE_INGRESS` (see
  "Moving an account to another place").
- `enqueue_resource_account_capacity` queues the host application's change of
  an open account's capacity on `RESOURCE_ACCOUNT_CAPACITY_INGRESS` (see
  "Changing an account's capacity").
- `enqueue_resource_run_budget_revision` queues the host application's
  revision of the run budget on `RESOURCE_RUN_BUDGET_REVISION_INGRESS` (see
  "Revising the run budget").

The plugin has one Phase 7 lifecycle writer, Phase 8 conservation/exact-version
validation, bounded Phase 12 summary validation, and Phase 13 holder-relative
knowledge publication.

### Independent consumers

Production, force supply, and other consumers should retain these exact DTOs:

- `ResourceAllocationLegVersionV1` for accepted input allocation;
- `ResourceConsumptionRequestV1` to consume that allocation once;
- `ResourceConsumptionVersionV1` and `ResourceFulfillmentVersionV1` as exact
  consumption/fulfillment evidence;
- `ResourceCreditRequestV1` with
  `ResourceCreditSourceV1::Production(DomainRecordVersionRef)` for output
  credit;
- `ResourceOperationOutcomeVersionV1` as the immutable ACK, including status,
  accepted quantity, remainder, result reference, and semantic digest.

Use `resource_allocation_leg`/`exact_resource_allocation_leg` and
`resource_consumption`/`exact_resource_consumption` to validate input evidence.
Use `resource_operation_outcome`, `resource_operation_outcome_by_id`, and
`exact_resource_operation_outcome` to validate an ACK against live state. Use
`latest_resource_fulfillment` and `exact_resource_fulfillment` for downstream
fulfillment evidence. A rejected operation is still a durable terminal outcome
and never changes conservation totals.

Adapter packets bind `provider_plugin`, an exact
`DomainRecordVersionRef`, and the operation request. The resource plugin checks
the cited record body, owner, configured evidence kind, and request-specific
source field before settlement.

### Host reads

A trusted host reads a few records of the resource root with
`ResourceRootReader::load_run(&run)` plus `attach`, `attach_live`, and
`attach_custodian_accounts`, or the whole root with `attach_all`; `keep` and
`reattach` read again after a step and decode only the buckets whose records
the run no longer shares. `resource_state` and the eleven query helpers listed
in the 0.22.0 entry of `docs/versioning.md` (`resource_consumption` and
`resource_operation_outcome` among them) read only the records they name.
The optional `verify-targeted-reads` feature is for Canwu's own tests: it
makes each helper also read the whole root and panic on a different answer.
Leave it off in an application.

## Account loss, exchange, and local acceptance

- `ResourceOperationRequestV1::RecordLoss(ResourceAccountLossRequestV1)`
  debits one account in place and settles a `ResourceLoss` with
  `account: Some(..)` and `transfer: None`. It counts as admitted loss in
  `ConservationTotalsV1`, never touches reserved stock, respects the protected
  floor unless `allow_protected` is set, requires the exact account revision,
  and uses the `Loss` operation kind. The completion certificate locks the
  account revision and, for a domain-record cause, that record version. A
  tracked command must come from the account custodian; canonical adapter
  ingress may cite the cause record as its provider source.
- `ResourceOperationRequestV1::BeginExchange(ResourceExchangeStartRequestV1)`
  starts two `ResourceTransferStartRequestV1` legs atomically: both transfers
  are created or neither is, and the single `BeginExchange` outcome cites both
  transfer IDs in `cited_transfers`, whether applied or rejected. The parties
  first agree on `ResourceExchangeTermsV1` (exchange key plus each leg's
  transfer ID, exact allocation, and destination);
  `ResourceExchangeTermsV1::leg_operation_keys` derives each leg's operation
  key from the terms digest. Each leg carries its own completion certificate
  for that derived key, held by the leg's source custodian, so each lease
  consents to the whole exchange and cannot be reused for other terms. Leg
  keys become the transfers' operation identities; only the exchange key
  receives an outcome. A tracked command must come from the `leg_a` source
  custodian (or its grantee for a granted leg, which must be certified at the
  exchange's settlement time; see "Delegated access grants"). Terminal
  dispositions of the two transfers stay independent.
- `ResourceTransferDispositionV1::AcceptLocal` settles a transfer without a
  transport execution when the transfer is still `PendingDispatch` with no
  transport link and both accounts declare the same `ResourceAccount::place_scope`.
  The scope is host-declared when an opening account is installed (tracked
  `CreateAccount` commands cannot set it), is changed only by the host
  application (see "Moving an account to another place"), and defaults to
  `None`, which makes local acceptance unavailable. The exact handover record
  is locked by the terminal certificate and kept as evidence. A tracked
  command must come from the destination custodian; canonical adapter ingress
  may cite the handover record as its provider source.
- Both legs of an exchange may be accepted locally against one handover
  record, but not in one boundary: the terminal certificate of the first leg
  locks the record's exact version from its activation until its completion,
  so the second leg's lease cannot lock it meanwhile. Two ways around it:
  settle the second leg in a further boundary at the same simulated instant,
  since a host application may settle several boundaries at one instant (take
  the second leg's lease once the first acceptance has settled, as each
  holder's lease cooldown allows), or give each leg its own handover record,
  since the lock is keyed by the exact record version.

Holder observation heads, reports, and witnesses carry optional
`ResourceLossObservationV1` entries, gated like transfer details. New fields
are omitted from canonical JSON while empty, so existing digests are unchanged.

### Partial transfer loss

`ResourceOperationRequestV1::RecordTransferLoss(ResourceTransferLossRequestV1)`
takes part of an open transfer's escrow: the transfer keeps its state and the
rest of its escrow, `quantity` moves from `escrow` to `lost`, the transfer
revision advances, and a `ResourceLoss` with `transfer: Some(..)` counts as
admitted loss. It is allowed in every state that is not terminal, any number
of times. The quantity must be above zero and below the escrow: a loss of the
whole escrow ends the transfer and still settles as `CompleteTransfer` with
`Lose`, which loses whatever partial losses left. Both are recorded
rejections otherwise (`invalid_definition` for zero, `invalid_lifecycle` for
the whole escrow or more).

Its completion certificate locks the transfer at the expected revision and,
for a domain-record cause, that record version. The loss completes that
lease only; the lease the transfer was started under stays until the
transfer's terminal disposition completes it. A tracked command must come
from the transfer's controller, as for `Lose`: the source custodian, or the
grantee of a transfer started under an access grant. Canonical adapter
ingress may cite the cause record as its provider source.

The demand of the transfer's allocation is credited with what is accepted,
not with the allocation: a transfer of 100 that lost 30 and is accepted
records a fulfillment of 70, so the demand keeps 30 of remainder. A transfer
that is lost whole, returned, or let out credits its demand nothing.

An allocation pass counts what open transfers carry toward a demand as drawn,
beside its active reservations: their escrow neither is allocated again nor
counts against the demand's minimum useful quantity, so a pass never rejects
a demand for its minimum while a transfer for it is in flight. A loss gives
back exactly what it takes from the escrow, and the next pass may supply that
much; a returning transfer (`ReturnPending`) is never accepted, so its whole
escrow is needed again as soon as it turns back. A demand that ends while a
transfer for it is in flight (cancelled, expired, or rejected for its
minimum) keeps its terminal status when the transfer is accepted: its
`fulfilled` counts what was delivered, and it rejoins no due, expiry, or
dirty index. Its closure (the demand, its reservations, and its legs) waits
in the live root until no open transfer draws on its legs, and the
transfer's terminal disposition makes it an archive candidate; a
disposition whose closure does not fit the archive candidates is skipped
for room, like any operation whose result does not fit.

A partial loss advances the transfer revision, so an advance or cancellation
that expects the earlier revision is a recorded `version_conflict`
rejection. A lease that locks the transfer's current revision for a terminal
disposition keeps the loss's own lease from locking it: the host application
releases that lease and takes a new one for the revision the loss leaves.
The transfer does not list its losses; each loss names the transfer, and
`lost` totals them. A loss identity is used once for the run: an account
loss, a partial loss, or a `Lose` disposition that names the identity of a
loss already archived is a recorded `idempotency_conflict` rejection, found
by an archive lookup as for a lease identity.

### Transfer progress and link history

`AdvanceTransfer` moves a transfer from `PendingDispatch` to `InTransit`
(its dispatch), from `InTransit` to `InTransit` (an intermediate leg or
handoff of a multi-leg execution), from `InTransit` to `ArrivalPending`, and
from `PendingDispatch`, `InTransit`, or `ArrivalPending` to `ReturnPending`.
An intermediate advance names the execution of the current link and either
a new leg, not lower than the current one, or a handoff the transfer has not
recorded; anything else is a recorded `invalid_lifecycle` rejection. The
engine checks no other leg order.

Each advance appends its link and the transport evidence it cites to
`ResourceTransfer::link_history`, in order. The history is kept through
completion and into the archive, so a terminal or archived transfer names
every link it travelled. While the transfer is open the history is the only
copy of its transport evidence, which the root declares as payload-required
evidence, and `exact_evidence` is empty; a terminal disposition writes the
evidence it cites to `exact_evidence`. It holds at most `MAX_RESOURCE_TRANSFER_LINKS` (16)
entries, two of them kept for the arrival and the return: a transfer records
its dispatch and at most thirteen intermediate links, an intermediate advance
past that is a recorded `limit_exceeded` rejection, and an arrival, a
return, and a terminal disposition are always admitted. A cancellation moves
the transfer to `ReturnPending` without a link. A restored or archived
transfer must carry a history its advances could have recorded, ending in
the state it is in (or before a cancellation); an accepted one was accepted
after an arrival, or locally before any link.

### Moving an account to another place

An account's place scope changes only when the host application says so:
`enqueue_resource_account_rescope` queues
`ResourceOperationRequestV1::RescopeAccount(ResourceRescopeAccountRequestV1)`
with the expected account revision, the new `place_scope` (or `None`), and
the evidence of the move, an exact record version such as the carriage that
took the stock to its new place. The operation needs no completion lease,
advances the account revision, and leaves one `RescopeAccount` outcome that
keeps the evidence. No holder sets a place scope: a tracked command that
carries the operation is refused at admission, as is one that creates an
account with a scope; adapter ingress refuses it; and a packet another
plugin's boundary system schedules on the rescope ingress settles nothing,
with a `failed_settlement_checks` skip event.

The evidence must be its record's current version, of one of the adapter
evidence kinds the plugin was configured with: the lifecycle system also
reads the resource plugin's own records and the production runtime, and
neither proves a move. The call checks it when the host queues the
operation and settlement checks it again, reading the current-version index
rather than retained evidence, so a sealed run and its exact replay decide
alike. A stale account revision, a transfer that is not terminal with the
account as its source or destination, a completion lease (local or external
participant) locking the account's current revision, and evidence that is no
longer current or not of an adapter evidence kind are each a recorded
rejection. Reservations, demands, and access grants that name the account
carry over; an operation whose lease locked the earlier account revision is
a `version_conflict` rejection, as after any account change.

### Changing an account's capacity

`ResourceAccount::capacity` is the most an account may hold (`None` for no
bound), and a credit above it is refused. It is set when the account is
created. Afterwards only the host application changes it (since 0.24.0):
`enqueue_resource_account_capacity` queues
`ResourceOperationRequestV1::SetAccountCapacity(ResourceSetAccountCapacityRequestV1)`
with the expected account revision, `capacity_after` (or `None` to remove
the bound), and the evidence of the change, an exact record version such as
the completed works that enlarged a granary. Like a rescope, the operation
needs no completion lease, advances the account revision, and leaves one
`SetAccountCapacity` outcome that keeps the evidence. No holder sets a
capacity after creation: a tracked command that carries the operation is
rejected at admission with `InvalidAuthority`, `resource_adapter_ingress`
refuses it with `InvalidAuthority`, an adapter packet that carries it is
skipped with `failed_settlement_checks`, and a packet another plugin's
boundary system schedules on the capacity ingress settles nothing, with a
`failed_settlement_checks` skip event.

What the new capacity must hold depends on its direction:

- **A rise, or the same figure,** must hold the account's balance. Reserved
  stock and the stock a protected floor keeps are part of the balance, so
  they always fit.
- **A lowering** (a capacity below the current one, or any capacity on an
  account that had none) must also leave room for the escrow of every open
  transfer that names the account as its source or destination. The rule is
  there so that stock in flight that an acceptance or a return could still
  credit keeps its room, but it counts every such transfer, also one on its
  way back to another account, so it can refuse a capacity the stock would
  in fact fit. Another credit may still fill that room first, as before.

A capacity below what it must hold is the recorded rejection
`capacity_exceeded`. A stale account revision (`version_conflict`), a closed
account (`invalid_lifecycle`; a rescope accepts a closed account, a capacity
change does not), and a completion lease, local or an external
participant's, that locks the account's current revision
(`invalid_lifecycle`) are recorded rejections too. So send the change while
no lease is open on the account, and take the next lease at the new
revision: an account that receives a production execution's output stays
locked for that execution's whole run. Unlike a rescope, a capacity change
is admitted while a transfer that is not terminal names the account.

The evidence follows the rescope's rule: its record's current version, of
one of the adapter evidence kinds the plugin was configured with, checked
when the host queues the operation (`EvidenceUnavailable` from the call) and
again at settlement from the current-version index (`version_conflict`, or
`invalid_authority` for a kind that proves nothing). The engine checks that
the evidence is current and of an allowed kind, not what the record says.
Reservations, demands, access grants, and the protected floor carry over;
an operation whose lease locked the earlier account revision is a
`version_conflict` rejection, as after any account change.

### External inflow credit

`Credit` with `ResourceCreditSourceV1::ExternalInflow(DomainRecordVersionRef)`
books value from outside the modelled accounts, the counterpart of
`ExternalOutflow`, and counts in `ConservationTotalsV1::external_inflow`. A
tracked command from the account's custodian carries it under a completion
lease that locks the account revision and the inflow's evidence, the single
step the host application queues with `enqueue_resource_completion_operation`,
as for an outflow; canonical adapter ingress may carry it with the evidence
as its provider source and the provider's participant grant. Its applied
outcome keeps the evidence, on either path, as a production credit keeps its
source and an outflow its authority. A production credit stays refused as a
tracked command and on adapter ingress.

The engine sets no cap on inflow. What bounds a holder's inflow is the lease
the host application issues for it: a tracked inflow `Credit` is refused at
admission unless its lease is bound to exactly that credit (see "Lease
bindings"), so a custodian books only the quantity the host bound, once. An adapter inflow needs no binding; its lease, when bound,
is checked as any other.

### Lease bindings

A completion lease's targets say what its operation may touch, not which
operation it is: an outflow, an inflow, and an account loss with a record
cause all lock an account revision and one record version. The application
that issues a lease can bind it to one operation:
`EligibilityEnvelopeV1::bound_to` sets `operation_binding`
(`CompletionOperationBindingV1::new(kind, quantity)`, and for a
`CompleteTransfer` lease optionally `with_disposition`) on the lease's
eligibility envelope, whose digest the acquisition stores and the activation
certificate carries, so the binding cannot be changed after the lease is
requested; a restored lease book whose certificate carries another envelope
digest than its acquisition is refused. An unbound envelope encodes and
digests as before. Only the issuer writes a binding: a holder's tracked
`Acquire` whose envelope carries one is a recorded `invalid_authority`
rejection.

Redeeming a bound lease for another kind, another disposition (when the
binding names one), or another quantity is refused. The bound quantity is
the credit, outflow, or loss quantity; the allocation leg's quantity for a
consumption or a transfer start (each leg's own for an exchange); the items'
legs together for a consumption batch; and the escrow a terminal transfer
disposition settles.

A tracked command is refused at admission, so it settles nothing and takes
no operation key, when it redeems a lease whose expected participants or
grants name another plugin (such a lease authorizes that plugin's
operation, which reaches the root through its adapter ingress), when its
lease's binding does not admit it as far as the request shows, and when it
is an inflow `Credit` whose lease is unbound. The operation the lease was
issued for then settles under its key. Settlement checks the same again: a
lease of another plugin that appeared since admission is a
`failed_settlement_checks` skip, which takes no key; a lease whose binding
changed, a disposition whose escrow differs from its binding, and an adapter
redemption the binding does not admit are recorded `invalid_authority`
rejections, which take their key. A command that names a key before any
lease carries it is refused when it settles and takes the key, so an issuer
that expects front-runs takes the lease before it announces the key.

## Completion capacity

`CompletionLeaseBookV1` and `RunBudgetRevisionV1` are public coordinator
contracts for consumers that must reserve bounded terminal receipts, mutations,
reports, and bytes before a first debit. The acquisition/grant/prepare/activate/
consume/abort lifecycle uses exact revisions and digest-bound eligibility
envelopes. `CompletionLeaseStatusDtoV1` is holder-bound. Guaranteed work sorts
ahead of shared burst work, and the public cap/refill/cooldown constants make
fairness and replay behavior independently testable.

All irreversible requests (`ResourceConsumptionRequestV1`,
`ResourceTransferStartRequestV1`, `ResourceTransferDispositionRequestV1`,
`ResourceCreditRequestV1`, `ResourceExternalOutflowRequestV1`,
`ResourceAccountLossRequestV1`, and `ResourceTransferLossRequestV1`) require a
non-optional `CompletionLeaseActivationCertificateV1` plus exact locked target
revisions. The persisted lease book verifies that certificate before any debit,
escrow move, loss, outflow, or credit. Use `resource_completion_certificate`,
`resource_completion_grant`, `resource_completion_status`, and
`exact_resource_completion_certificate` for detached exact queries. Canonical
lease transitions enter through `enqueue_resource_completion_operation` and
`RESOURCE_COMPLETION_INGRESS`. An expiry is the exception: `Expire` and
`ExpireExternalParticipants` name the boundary that settles them, which a host
application cannot know when it queues a packet, so
`enqueue_resource_completion_operation` refuses them and the host queues
`enqueue_resource_completion_expiry_tick`, whose boundary derives the expiry.
An expiry another plugin schedules that names another boundary than the one
settling it is skipped with `failed_settlement_checks` and expires nothing.

An acquisition persisted in `ResourceState` reserves terminal slots: a lease
of one operation reserves `MAX_COMPLETION_RECEIPTS_PER_LIFECYCLE` (16); a batch
lease (`EligibilityEnvelopeV1::operation_batch`) reserves its members' terminal
records (each member's by kind, plus its declared closure reservations and
intermediate links) plus 2 for a closing `Release`, at most
`MAX_BATCH_COMPLETION_RECEIPTS` (64), as `batch_lease_can_fit` computes.
That is what a batch lease reserves when it is taken. As its members settle,
it reserves only what is left to write: the full share of each member still
to be redeemed, the share of a member whose cart is on the road less the
start's outcome, nothing for a member that settled or was released, and the
2 for the `Release` until the lease ends. So a day's lease whose credits and
starts settled holds only its carts' remaining records while they travel,
and the rest of the room is free for other work and the demand expiry sweep.
Admission includes all
active reservations in archive backpressure, while grant/prepare/activate and
already-certified debit or terminal settlement consume those reserved slots.
Consequently a full hot archive skips the next lifecycle before player cost
(see "Skipped packets") but keeps the room an accepted transfer or certified
consumption reserved.

### Run budget partitions

`RunBudgetRevisionV1` holds the global totals (`total_completion_units`,
`shared_pending_slots`) and one `CompletionCapacityPartitionV1` per authority
and operation namespace, identified by its `CompletionPartitionKeyV1`
(`CompletionCapacityPartitionV1::key`). The partitions are in strictly
ascending key order: `RunBudgetRevisionV1::seal` and
`ResourceState::install_run_budget` sort them, and `validate` refuses any
other order. A budget holds at most `MAX_RUN_BUDGET_PARTITIONS` (1,024)
partitions, and a partition's operation namespace at most
`MAX_COMPLETION_OPERATION_NAMESPACE_BYTES` (160). Since 0.26.0 the budget's
`semantic_digest` covers its header only (revision, totals, and shared slots,
domain `canwu.resource.run-budget.v2`), so a partial budget can be checked.

Since 0.26.0 each partition persists with its admission epoch (the
authority's token bucket, cooldown, and last admission instant, `None` until
its first lease) as one live record, `ResourceLiveRecordKeyV1::Partition`,
whose payload is a `ResourceRunBudgetPartitionEntryV1`. The live root keeps
the budget's header, and its `ResourceLiveLedgerV1` counts the partitions and
epochs not attached and totals their reserved slots and guaranteed units. A
lease admission (`Acquire`, `SingleStepLease`) reads and writes its own
partition's entry, and an external participant grant reads it; no other step
reads a partition, so a lease writes one live bucket whatever the number of
authorities. The resource plugin attaches the partitions a packet names
(`ResourceOperationRequestV1::partition_keys`) before it settles it, and a
boundary that would read a partition it attached neither as present nor as
absent fails with `invalid_boundary` before it writes.

A whole state (`resource_state`, `ResourceRootReader::attach_all`) holds every
partition and epoch in `run_budget.partitions` and `completion_leases.epochs`.
A partial state holds only the attached ones there, so read a partition
through `ResourceState::partition`, `holds_partition`, `admission_epoch`, and
`partition_count`, which answer for the whole root and return an error for a
partition that was never attached. A host reads one authority's partition
with `ResourceRootReader::attach_live([ResourceLiveRecordKeyV1::Partition(key)])`.

### Revising the run budget

Before the run the host installs the budget with `install_run_budget`, which
refuses once the lease book holds an acquisition or a live external grant
(held, prepared, or consumed; an ended one has left `grants`).
Since 0.26.0 the host revises the budget of a running root:
`enqueue_resource_run_budget_revision` queues
`ResourceOperationRequestV1::ReviseRunBudget(ResourceReviseRunBudgetRequestV1)`
with the expected budget revision, the totals after the revision (send the
current ones to keep them), the keys to `retire`, the partitions to `add` (in
ascending key order), and the evidence of the change, an exact record
version such as the record of the government that ended or the office that
began. Like a capacity change, it needs no completion lease and leaves one
`ReviseRunBudget` outcome that keeps the evidence, with the number of keys
retired and added as its quantity. It settles all or nothing: retired keys
leave with their epochs, added partitions enter with none (a key retired and
added again starts with a fresh epoch), the totals change, the budget
revision advances by one, and its digest is recomputed. A grant admitted
under an earlier budget revision stays valid.

Its recorded rejections leave the budget as it was: a stale budget revision
(`version_conflict`); more than `MAX_RUN_BUDGET_REVISION_CHANGES` (256) keys,
an added partition outside its V1 bounds, a total of 0, or more than 1,024
shared slots (`limit_exceeded`); nothing to
change, or `add` out of key order (`invalid_definition`); a retired key the
budget does not hold (`not_found`); a retired key in use (`invalid_lifecycle`):
an acquisition of that authority and namespace in the lease book, an
external participant grant of it that is held, prepared, or consumed, or a
completion report reservation of an acquisition or participant of it; an
added key the budget holds and the request does not retire
(`idempotency_conflict`); after the change, more than 1,024 pending slots or
partitions, guaranteed units above the total, or a total below the units the
lease book holds or below the units the external participant book holds,
each book on its own (`limit_exceeded`); and evidence that is not current or
not of an adapter evidence kind. The enqueue function itself refuses
(`InvalidPayload`) a request with more than 256 keys or an `add` out of key
order. No holder revises the budget: a tracked command or adapter packet
that carries the operation is refused with `InvalidAuthority`, and a packet
another plugin schedules on the ingress settles nothing. A revision marks no
report grant dirty.

A retired authority's later lease or external participant request is
refused as one that never had a partition (`invalid_authority`), and so is an
`Acquire` queued before the revision that settles after it. A coordinating
plugin's own acquisition does not hold the resource partition until it asks
for its resource participant, so retire an authority only once no plugin
still coordinates its work.

A retirement refused `invalid_lifecycle` succeeds once the authority's
lease or participant has finished and its report has published, so send it
again then. Send additions in a revision of their own when one busy key
should not hold them back. Lowering `total_completion_units` can make the
later grant of an acquisition that is requested but not yet granted fail
`limit_exceeded`.

### Single-step lease

A lease whose only participant is the resource plugin takes one operation:
`ResourceCompletionOperationV1::SingleStepLease(SingleStepCompletionLeaseV1)`
carries the acquisition (`RequestCompletionLeaseV1`), the id of its one grant,
the exact targets, and the boundary, and it acquires, grants, prepares, and
activates together or not at all. "Only participant" means exactly that
`expected_participants` is `{"canwu-resource"}`: the one grant is owned by the
resource plugin and locks every target. The plugin does not derive
participants from the targets, so a resource grant may lock a record version
another plugin owns, on this path as on the four-step path; whether that
plugin should hold a grant of its own is the host application's decision. The
single step is the lease of a tracked `BeginTransfer`, exchange leg,
`CompleteTransfer` (`AcceptLocal`, `Lose`, `Return`), `ExternalOutflow`,
external-inflow `Credit`, `RecordLoss`, or `RecordTransferLoss`. A lease that needs a grant owned by another plugin (an adapter
operation, whose provider holds its own participant grant) or that another
plugin coordinates (production, force supply) is refused with
`invalid_lifecycle` and keeps the four operations.

The single step applies the checks of the four steps: the holder's run-budget
partition, pending slots, request tokens, cooldown and same-time cap, the full
receipt reservation, the deterministic fairness order, exact current targets,
no conflicting target lock, and the activation guard. Its certificate equals
the one the four steps produce for the same acquisition, grant, and targets
when their activation runs at the same boundary, so the operation it
authorizes is unchanged. It leaves one `CompletionLease` outcome, keyed
`resource:completion:lease:{acquisition}`, and one `Activated` receipt, where
the four steps leave four of each; completion still adds its one receipt.
An acquisition identity is used once for the run: an `Acquire` whose
identity a single step took, or a single step whose identity an `Acquire`
took, is refused as `idempotency_conflict` by the applied outcome under the
other key (`resource:completion:acquire:{acquisition}` or
`resource:completion:lease:{acquisition}`), hot or archived, which each lease
start looks up. A same-place transfer therefore leaves 15 terminal records
and makes 11 archive lookups instead of 27 and 17.

A tracked command cannot carry the single step. The host application queues
it with `enqueue_resource_completion_operation`, as it queues the grant,
prepare, and activate steps. A plugin whose boundary system declares the
resource completion ingress among its `plugin_ingress_targets`, as
`canwu-production` does, can schedule it too; the resource plugin trusts such
a packet as it trusts the host application's, which is the trust the
four-step operations already have.

A domain refusal is the operation's recorded rejection and leaves no
acquisition, grant, lock, or spent request token behind. That includes what
the plugin finds against the simulation view, which skips the packet on the
four-step path: an eligibility time that is not the boundary time, an
external record version that is not current, or a record kind the plugin was
not configured to read. A single step never resumes an acquisition or grant
that exists, and the four-step `Acquire` never resumes one either: both are
`idempotency_conflict`. Identities that do not form the operation key of the
step, or of the `Release` that may have to give the lease up, are
`invalid_identifier`. A resend of the same request returns its outcome,
before and after that outcome is archived, and is not a second lease. A
single step whose key belongs to a different request settles nothing, as
described under operation keys below. A refused request has used its
operation key, so a retry names a new acquisition id. An archive commit in
the same boundary settles first, so the commit applies to the root it was
prepared from and the lease is taken on the root the commit left.

Room is measured on the result, as for every resource operation. A refused
single step needs room for its outcome only. An applied one needs `2 + 16`
archive candidate slots (its outcome, its receipt, and the reserved terminal
path) and `1 + 16` hot outcome slots, beside the room reserved for terminal
records not yet made: as many archive candidate slots and hot outcome slots
as its recipe's receipts (at most 16) for every active lease. Nothing else
reserves room. An external participant reserves no candidate slot and no hot
outcome slot, live or ended, and neither does a completed participant whose
reports have not yet settled: its record joins the archive queue when they
settle. A single step fits while `hot terminal records + 16 x active leases +
18 <= max_archive_candidates`, so with the canonical 256 and no backlog the
fifteenth concurrently active lease is the last. One that does not fit is
skipped, not failed: `archive_backlog` when an archive commit would make room,
`reserved_capacity` when the room is held by those reservations, which only
the lease's completion, release, or expiry frees. Work an admitted local
lease certifies draws on its own lease's reservation and needs only to fit
the budgets.

#### The archive queue

**For hosts:**
- Commit archives while `ResourceState::terminal_archive_waiting` is not empty, as well as when the hot terminal records reach your own threshold. A host that commits only on a hot-record threshold can leave records waiting with few hot records, and then new participant grants stay skipped as `archive_backlog`.
- Once a participant's record is archived, `ExternalCompletionParticipantBookV1::participant` no longer finds it. To learn whether an acquisition already had a participant, read through `external_completion_participant_in_view` (plugins) or `resource_external_completion_participant` (hosts), which go on to the archive. Granting the acquisition again is refused for its spent key.

Back-pressure applies at entry only. A new external participant's grant is
the one participant step measured for room (see below); once a participant
is granted, none of its steps waits for archive candidate or hot outcome
room. Its prepare, `ConsumeExternalParticipant`, completion, release, expiry,
or rejected prepare settles when it is sent or due, and so does a late or
no-op step after it ended, while its record is still in the live root
(awaiting its reports, or waiting in the queue). The step's outcome
and the record of a participant it ends join the archive queue,
`ResourceState::terminal_archive_waiting`, under the sequence each took when
it settled. A completed participant whose reports wait joins the queue when
the last report settles, so its record follows its completion's outcome; a
released, expired, or rejected participant's record precedes the outcome of
the step that ended it. A waiting record stays in the live root, where every
reader finds it as it finds a hot one; it is not a hot terminal record and
does not count against the candidate budget. It becomes a hot archive
candidate under the same sequence, oldest first, while one fits beside the
room local leases reserve: after each applied operation, a participant step
of any outcome, and a production output batch, after report settlement, at
the end of an expiry tick, and after an applied archive commit. Promotion
stops at the first record that does not fit, so the order never changes.
Prepare and `ConsumeExternalParticipant` add no other record: the
participant's certificate lives in its record in the participant book. Only
the live root's byte cap can still hold a participant step back
(`root_limit`).

Once a participant's record is a hot archive candidate, a late step on it is
ordinary work: it is measured for room, and skipped (or, when a plugin
scheduled it, deferred) while records wait. Such a step is an applied no-op
or a refusal, so waiting loses nothing. A `CompleteExternalParticipant` sent
after a resource `Consume` already completed the participant under the same
operation key is such a no-op: applied, idempotent, and it adds no second
record of the participant.

A resource `Consume` that completes a participant is not such a step: it
also records a consumption, a fulfillment, and possibly a demand closure,
which only room can hold, so it is measured as ordinary work. A coordinator
whose recipes reserve no reports (third-party coordinators may; production
never does) and that completes its participant through that `Consume` takes
this path. So does other work a participant's certificate covers, such as a
production output batch's credits.

Because promotion fills every slot that frees, **while records wait, all
work that needs a free slot is skipped as `archive_backlog` until the queue
drains**: accounts, demands, allocations, new local leases, transfers,
observation heads, `ConsumeBatch`, credits, and new participant grants. Only
participant steps, and work an admitted local lease certifies, still settle.
Late steps of participants whose records are hot candidates are ordinary
work too. The host should archive until `terminal_archive_waiting` is empty. For
example, one expiry tick that ends 1,000 participants queues 1,001 records;
at the canonical 256 candidates, one archive commit promotes at most 255 of
them beside its receipt and the reservations, so clearing the queue takes
about four to five commits.

Reports are not held back for good. A completed participant awaiting a
report reserves nothing, so it never keeps a head out. A reserved report
settles from an observation head at or after the completion's revision, and
recording a head (`RecordObservation`) is ordinary work, skipped while
records wait; the queue drains as the host archives, since new participants
stop at the bounds below and the ones already granted end only once. A head
skipped this way is not deferred, whether a plugin's adapter or the host sent
it: as for any host packet, its provider sends it again once the queue has
drained, and that head then fits and the reports settle. Until then the
reports wait, and their completed participants keep their places in the
participant bound. A reserved report has no deadline: it
waits for that head however long it takes, or is given up as described
below, and its participant's record joins the queue either way.

Back-pressure bounds the queue with two rules, each counting the new
participant:

- participants: live participants, completed ones awaiting a report, and
  waiting participant records stay within the 1,024 participant bound
  (`MAX_PENDING_LEASE_ACQUISITIONS_GLOBAL`);
- outcomes: every waiting outcome belongs to a granted participant's step,
  and one participant can queue at most
  `MAX_QUEUED_OUTCOMES_PER_EXTERNAL_PARTICIPANT` (5) outcomes over its life,
  one each for its prepare, consume, completion, and release, whose keys its
  acquisition alone derives, and one for the expiry that ends it. The
  waiting outcomes plus 5 for each participant whose steps still queue
  (live, completed and awaiting a report, or waiting in the queue: what the
  live root holds) stay within `MAX_WAITING_RESOURCE_OUTCOMES`
  (5 x 1,024 = 5,120). A participant whose record is a hot candidate is not
  counted, since its late steps are ordinary work and queue nothing. A grant
  fits only when nothing waits, so from each grant on the waiting outcomes
  come from at most the participants counted then, and never pass the bound.

A new participant grant that would break either rule is skipped:
`archive_backlog` when archive commits alone make room (they archive the
ended participants and drain the queue), `reserved_capacity` when completed
participants' reports fill the participant bound, or when local leases
reserve so much of the candidate budget (`max_archive_candidates - 1` or
more) that a commit can promote nothing, in which case the queue drains only
as those leases end, since no new lease starts while records wait. A host
that keeps local leases reserving that much stops promotion until they end;
they end by their own reserved work, so the queue still drains. The skip
detail says which. A host that never archives stops getting new
participants; no step of a granted one stalls. A root that breaks a bound
does not validate: it fails its boundary as an invalid definition, which a
valid run never reaches.

The queue's cost is bounded in bytes too. The participant bound caps the
participant bodies the live root holds at 1,024, some 1.5 MB, the same worst
case as 1,024 live participants before the queue. The only new live-root
bytes are the waiting outcomes, at most 5,120 of some 0.7 to 0.9 KB each
plus their map entries: under 5 MB, against the 256 MiB state byte cap.
Promotion moves a body from the live root to a hot bucket, so it costs no
bytes. A participant step can still be skipped as `root_limit` when the
live root's byte cap would be passed; the expiry tick then resumes at the
next applied archive commit, which frees candidate bytes. An archive lookup
that fails (a missing, forged, or unreadable archive object, never a miss)
still fails the boundary.

A lease leaves the root as soon as it finishes: once its operation completes
it, or a `Release`, an expiry, or an abort ends it, and any report it reserved
has published or been given up, the acquisition, its grants, and its
certificate are removed. An expiry ends the whole lease: when one grant of a
lease with several participants falls due, every other grant the lease still
holds or has prepared expires with it and gives its reserved units back, so a
lease's deadline is its earliest grant's. A reserved report waits for an observation head at or
after the completion's revision; every lease of one holder that reserved the
same grant is served by the one report. When its grant has no observation head
at all, or its holder is one the engine would refuse knowledge
(`SimulationView::knowledge_holder_accepts_publication`), the report is given
up at the boundary the completion makes it due, and the completed participant
joins the archive queue without it; the report system does not wake
itself for it. An acquisition, a single-step lease, or an external participant
grant that reserves reports for a holder the engine refuses now is the
operation's recorded `invalid_authority` rejection, and `install_report_grant`
refuses a holder of a kind that can never hold knowledge
(`holder_kind_can_hold_knowledge`: a core organization, resource, route, or
territory, or a person given as an entity). Its receipts stay hot terminal
records until an archive commit takes them, and the outcomes under its keys
answer a resend. A later request naming a finished lease under a key it has
not used is refused as `not_found`, and an `Acquire` or a single step of its
identity as `idempotency_conflict`: an identity starts one lease for the run.

What a host application has to watch:

- An active lease does not expire, and a single-step lease is active at once.
  If its operation is never issued, or is rejected, the lease holds its
  target locks, its completion units, and its 16 reserved slots until the
  host application sends `Release`.
- A holder may still send a tracked `Acquire`. While that acquisition waits
  for its first grant, every single step that sorts after it in the fairness
  order is refused with `invalid_lifecycle`, until the acquisition is granted
  or aborted. A host application that uses only single steps watches for
  stray `Requested` acquisitions and removes them: it sends `Abort`, and if
  the holder's own rejected abort has already taken the abort key, so that
  the packet settles nothing, it grants the stray acquisition and releases
  that grant.
- An acquisition id is unique among the acquisitions in the root, not for
  the run. After a lease has left the root with its archived records, the
  other path's first step with the same id creates a new acquisition, because
  the two paths derive different operation keys. A host application that
  needs ids unique for the run keeps them unique itself.

### Operation keys of completion operations

Every completion operation derives its key from the identities it names, as
`resource:completion:{step}:{identities}`. A key under `resource:completion:`
(`RESOURCE_COMPLETION_OPERATION_KEY_PREFIX`) is reserved for them: a tracked
command that names one on any other request is refused at admission,
`resource_adapter_ingress` and `enqueue_resource_allocation` refuse to queue
one, a packet queued around them settles nothing, and
`ResourceState::apply_operation` returns an error without recording an
outcome. A holder can therefore take a completion key only with a completion
operation it may send as a tracked command:

- A holder cannot take the key of a single step (`lease`), nor of a `grant`,
  `prepare`, `activate`, `release`, `expire`, or `participant-*` step.
- A holder can take `acquire:{id}` for any id, by acquiring a lease under it.
  The host application's `Acquire` with that id then settles nothing, and a
  single step with that id is refused with `idempotency_conflict` while the
  holder's acquisition is in the root. The host application uses another id.
- A holder can take `abort:{id}` of a lease it holds, since its own `Abort`
  leaves an outcome under that key whether applied or rejected. It cannot
  take the abort key of another holder's lease or of an id the root does not
  hold: admission resolves the holder of a tracked `Abort` from the
  acquisition in the root and refuses anyone else.

A packet whose key belongs to a different request, in the root or the
archive, settles nothing on any ingress, and its boundary commits. That
includes a tracked command admitted before the request that takes its key had
settled; the command stays `Accepted`. The skip event names the packet with
the reason `operation_key_taken`, and the outcome under the key is the other
request's.

Identities that are valid by themselves may still be too long for the key of
a step (`has_canonical_operation_key`). For a single step that includes the
key of the `Release` that may have to give the lease up, which names the
acquisition and the grant. Such an operation is refused at admission or at
`enqueue_resource_completion_operation`, and one that reaches settlement is a
recorded `invalid_identifier` rejection.

`canwu-production` refuses, when an execution starts, an output request whose
operation key lies under the reserved prefix or is already used, more outputs
than `MAX_PRODUCTION_OUTPUT_BATCH_CREDITS` (64, the most one batch carries),
and an output set that `ResourceState::production_output_batch_can_fit` says
the root can never hold under its limits. A key that a host-queued operation
takes between the start and the dispatch is not caught: the output batch is
skipped with `operation_key_taken`, nothing is credited, and the execution
never receives its acknowledgement; its resource participant grant stays
`Consumed`, holding its completion units, target locks, and 16 reserved
outcome slots.

## Protected floors

An account's protected floor is the `ProtectedFloorPolicyRevision` its
`protected_floor_policy` names. `account_quantities` derives the protected and
available quantities from it, allocation never reserves protected stock for a
demand outside the revision's `override_classes`, and `RecordLoss` and
`ExternalOutflow` take protected stock only with `allow_protected`.

A revision is immutable and is one of two kinds:

- **Authored.** `ResourceState::install_protected_floor_policy` installs a
  revision with an identity and digest of the author's choosing while the
  scenario is built. It stays in the root whether or not an account points at
  it, and an account is pointed at it by id.
- **Content-addressed.**
  `ProtectedFloorPolicyRevision::content_addressed(revision, floor,
  override_classes)` derives the digest from the content and the id from the
  digest (`resource:protected-floor:{digest}`), so one id names one content
  for the whole run. Only this kind is installed at runtime, and the root
  keeps it only while something refers to it, whoever installed it: a
  scenario that installs one no account points at loses it at the first
  applied `SetProtectedFloor`. An identity under the prefix must be the one
  its content derives.

`ResourceOperationRequestV1::SetProtectedFloor(ResourceProtectedFloorRequestV1)`
points an account at a revision, or at none. To set a floor of any quantity,
the custodian sends the content-addressed revision in `install` and its id in
`policy`: the operation installs the revision if the root does not hold it and
points the account at it, together or not at all. A content-addressed
revision is always named with its body; its id alone is refused with
`invalid_definition` whether or not the root holds it, so the answer tells a
custodian nothing about what other accounts protect. The operation is
token-only: it needs no completion lease, leaves one `SetProtectedFloor`
outcome, and advances the account revision. A tracked command must come from
the account's custodian. An access grant is consent to draw on stock, not
custody, so a grantee cannot set the grantor's floor; adapter ingress cannot
either.

A root holds at most `MAX_PROTECTED_FLOOR_POLICY_REVISIONS` (4,096) revisions
of both kinds. A scenario install past the bound is refused, and a runtime
install past it settles as a recorded `limit_exceeded` rejection. The bound is
one quota shared by every custodian and is below the canonical `max_accounts`
(8,192): floors of different content on more than 4,096 accounts cannot
coexist, and a custodian whose demands cite many different floors can fill
the quota, after which every other custodian's install is refused until
revisions are retired. A host application that lets holders set floors limits
how many distinct floors each may hold.

Every applied `SetProtectedFloor` retires the content-addressed revisions
that no account and no demand in the root refers to, before the bound is
checked, so a floor that changes every day keeps one revision in the root. A
demand keeps the revision it cites until the demand is archived; the next
floor change then retires it, which may be a change in the boundary of the
archive commit itself, because commits settle first. Accounts that set equal
content share one revision. A retired revision is installed again by sending
its body. Retirement removes the only copy of the body the engine holds: an
archived demand keeps the id of the floor it was admitted under and nothing
else, so a host application that needs that floor's quantity and override
classes later keeps the body itself.

A floor change advances the account revision like any other account change.
A reservation made before it stays reserved and is debited under a lease that
locks the new revision. An open demand cites the floor it was admitted under,
so its allocation pass settles as a `version_conflict` rejection until the
demand is amended to the floor in force; a granted demand in that position is
supplied nothing instead. An operation whose lease locked the earlier account
revision settles as a `version_conflict` rejection. A `SubmitDemand` that was
admitted citing a floor and settles after that floor was replaced depends on
the kind of revision: an authored one is still in the root, so the demand is
applied and then stale; a content-addressed one that the change retired is
gone, so the demand is a recorded `invalid_definition` rejection, unless
another account or demand still refers to it.

A refusal of `SetProtectedFloor` is recorded: as the operation's rejected
outcome, or on the command when authority or the operation key refuses it at
admission. A command admitted before the request that takes its key has
settled, or whose result does not fit the root, settles nothing and is named
by a skip event; the command stays `Accepted`. This holds for every tracked
resource command. An archive lookup that fails still fails the boundary.

## Skipped packets

No packet a host application or a holder can send fails a resource boundary.
A packet that cannot settle for an expected reason changes nothing, its
boundary commits, and the plugin emits one `RESOURCE_INGRESS_SKIPPED_EVENT`
(`canwu.resource.ingress_skipped.v1`) naming its ingress id, the operation key
it carried, and a reason; `ResourceIngressSkipV1::from_event` reads it back.
An event naming an entity the run does not hold would fail the boundary, so
the event names as its affected entity only a holder the run admitted, the
holder of a tracked command or the requester of an allocation pass, and only
when it is a registry entity rather than the entity of a domain record, which
may be gone when the packet settles. The holder of the external participant a
production output batch or an external participant step belongs to was never
checked against the run's entities, so the event names it in its detail only
(`the work belongs to holder {holder}`). For the same reason the settlement
event names only admitted, registered holders, and
`enqueue_resource_allocation` refuses a requester that is not an entity of
the run. The reasons (`ResourceIngressSkipReasonV1`):

- `operation_key_taken`: a different request holds the key;
- `reserved_operation_key`: a request that is not a completion operation
  names a key under `resource:completion:`;
- `failed_settlement_checks`: the packet does not decode or fails the checks
  its ingress makes at settlement (its tracked command, provider binding,
  certificate, boundary time, current evidence, or a refused credit of a
  production output batch), or it is an account rescope or capacity change
  another plugin scheduled. A late prepare, release, or consume of an
  external completion participant that has ended and been archived is one:
  the root no longer holds the participant, so the authorization check
  fails and its message is the skip's detail; no outcome is recorded and the
  operation key stays free. While the ended participant is still in the root
  (hot, or waiting in the archive queue), the same late step settles as it
  did while ended participants stayed in `grants` (a release whose coordinator
  authorizes it is an applied no-op; a prepare or consume that reaches the
  participant book is a recorded `version_conflict`, a prepare whether or
  not its targets still attach). While the record awaits its reports or
  waits in the archive queue, such a late step needs no room: its outcome
  joins the queue, so it settles while records wait too. Once the record is
  a hot candidate, the late step is ordinary work and is skipped for room
  while records wait;
- `archive_backlog`, `reserved_capacity`, `root_limit`: its result does not
  fit the root; the same request settles once room returns. The detail of a
  `reserved_capacity` skip says when no archive commit or lease release can
  ever make room: work that would not fit even with an empty backlog and
  every reservation free. Only local leases reserve room. An external
  participant reserves none, and once it is granted none of its steps is
  skipped for archive candidate or hot outcome room while its record is in
  the live root: their records wait in the archive queue instead. While records wait, every other operation that
  needs a free slot is skipped as `archive_backlog` until the queue drains. A
  new participant grant is skipped as `archive_backlog` while the
  participant or outcome bound is full and archive commits alone make room,
  and as `reserved_capacity` when reports or local leases must settle or end
  first; its detail names the participant bound. A production
  output batch settles every credit or none, and its room is measured for the
  whole batch. Operations may fill the state byte cap only up to
  `ResourceLimitsV1::operation_state_bytes`, which leaves
  `MAINTENANCE_STATE_BYTE_RESERVE` (64 KiB, or a quarter of a smaller cap)
  for the root's maintenance writes.

Demands the expiry sweep leaves open past their instant for want of room are
not packets and never appear in a skip event. Each boundary that leaves them
due emits one `RESOURCE_DEMAND_EXPIRY_DEFERRED_EVENT`
(`canwu.resource.demand_expiry_deferred.v1`) with its time, the number still
due, the shortage, and the sweep budget, naming no packet;
`ResourceDemandExpiryDeferredV1::from_event` reads it back. Nothing is to be
sent again: the boundary of the write that frees room expires them.

Work another plugin scheduled is never handed to the host application. A
production output batch, or a completion step a plugin scheduled that can
settle later as the same step (`Prepare`, `Abort`, `Release`, and the
external participant's prepare, complete, and release), that does not fit the
root is deferred while waiting can make room: the plugin queues it to itself
as a `RESOURCE_DEFERRED_INGRESS` packet, an internal ingress no host can
queue, due one minute later, the delay doubling with each further deferral
up to 1,024 minutes, retimes a batch's credits to that instant, and emits the
event with `deferred_until` set and the participant's holder named in its
detail. Work waiting on an archive backlog or on room
local leases reserve is retried until the commit or release that makes room;
a participant step waits only on the byte cap, since it needs no other room
(a late step of a participant whose record is a hot candidate waits like
other work); work waiting on the byte cap is skipped after the 1,024-minute retry; work no
commit or release can make room for, and steps bound to their boundary time
(an acquisition, a grant, an activation, a consumption, an expiry, a single
step), are skipped at once. While a deferral waits the queue is not empty, so
the run cannot seal. Adapter packets a plugin scheduled are skipped, because
their sender (the force-supply reference) dispatches again every consumption
without an outcome. The same holds for an adapter's observation head skipped
while records wait: it is skipped, not deferred, and its provider sends it
again when room returns, as for any host packet. A batch skipped for room, or a deferred batch whose
output account changed revision while it waited or whose output key another
request took, leaves its execution pending. The acknowledgement the plugin
schedules to the production plugin once a batch settles carries `settled_at`,
the instant the credits settled.

A resend whose outcome is already recorded settles nothing and leaves no
event. What a completion step sets in motion (the production plugin's
acknowledgement, an expiry tick) follows only an applied outcome. A local
lease expiry skipped for room leaves the plugin's expiry ticks running for
external participants only: a successor at the same instant whose payload
carries `"external_only": true` expires participants and cleans up aborting
leases, and never retries the local expiry, which would meet the same root
and skip again at every boundary. An external participant expiry skipped as
`root_limit` stops the ticks, for the same reason. The next applied archive
commit schedules a tick of every kind while an expiry is due, and
`enqueue_resource_completion_expiry_tick` queues one for a host application.
The tick is a public ingress, so any sender may queue the `external_only`
payload; it asks for a subset of the tick's work, which is harmless. A local
expiry due later than a skipped one, or one a release has since unblocked,
also waits for that commit, a grant, or a host tick.

What still fails a resource boundary is an invalid record or an engine
invariant: an archive object that is missing, forged, or unreadable during a
key lookup; a forged archive commit or retention acknowledgement; a root that
does not validate after settlement for a reason other than a limit;
maintenance writes (stale commits' receipts and handles, the report system's
scheduling state) that pass the byte reserve in one boundary; and arithmetic
or encoding failure. See `docs/proposals/resource-refusals-without-stalls.md`.

A tracked `Acquire` must be eligible at the instant it is admitted and cite
the current version of its evidence; settlement checks it again as the
completion ingress does.

### Many operations in one boundary

Since 0.33.0 the lifecycle settles one boundary on a fast path, and the time
for refused passes grows in step with their number. Since 0.34.0 an accepted
pass no longer copies or encodes the live root for each operation, nor walks
every reservation and demand for each allocation (the last two items below).
The plugin first tries the fast path:

- after each packet that is not archive maintenance, the hot terminal records
  it left as archive candidates move aside, out of the working root, and a
  later packet that reads one takes it back as it would a record settled in
  an earlier boundary;
- each operation checks the limits only (record counts, budgets, the lease
  and participant books, and the byte cap), each decided exactly as before;
- the whole validation of the root runs once, at the end of the boundary,
  after every record moved aside has been taken back;
- an allocation pass reads its requester's demands from an index built for
  the boundary and never persisted;
- since 0.34.0, each operation keeps an undo log in place of a copy of the
  live root (the prior value of each key it writes in the record maps, the
  indexes, and the candidate queues, and a copy of the other, small fields
  taken at its start), and the byte cap is checked against a running byte
  count in place of an encoding of the root. A take-back restores what the
  log noted. The log and count do not affect persistence, hashing or root equality,
  and a clone, a fork, and a restored root have none;
- since 0.34.0, an allocation pass sums its requester's open-demand remainder
  over that index, and reads what the active reservations hold on each
  account, and how many are active, from a reservation tally kept for the
  boundary, in place of a walk of every demand and every reservation. The
  tally is never persisted either.

Recorded results, state, formats, and `RESOURCE_SEMANTIC_HASH` are unchanged.
If the fast attempt fails in any way, the plugin settles the boundary again
from its start state on the per-operation path: the whole validation after
every operation, nothing moved aside, and, since 0.35.0, no requester index,
so that a fault of the index cannot reach it. That result is the boundary's, and a
failure names the operation that broke an invariant ("resource operation
`<key>` broke a resource invariant: …"). The per-operation path is production
code. Valid input never reaches it.

A fallback is never silent. Each one leaves the run's host the plugin host
diagnostic `RESOURCE_SETTLE_FALLBACK_DIAGNOSTIC`
(`canwu.resource.settle_fallback.v1`), whose detail is a
`ResourceSettleFallback`:

```rust
let diagnostics = run.plugin_host_diagnostics();
assert_eq!(canwu_resource::resource_settle_fallback_count(diagnostics), 0);
assert_eq!(diagnostics.uncounted(), 0);
for fallback in canwu_resource::resource_settle_fallbacks(diagnostics) {
    // boundary_id, at, fast_attempt, failure
}
```

- The count is exact while `uncounted()` is 0, so a host that requires no
  fallback requires both to be 0. A fallback count above 0 is an engine fault
  to report. `uncounted()` above 0 means some plugin recorded past a cap; if
  none of the host's own plugins records diagnostics, that is an engine fault
  too. `failure: None` means the fallback settled the boundary, which is a
  bug in the fast path; a debug build panics on it.
- The diagnostics are the run's own and are never saved. A restored run and a
  fork start with none, so a host that checks a whole session reads a run's
  count before it drops or replaces the run, reads each fork's, and adds
  them up.
- `fast_attempt` differs between a debug and a release build: a debug build
  ends the fast attempt at the first operation whose whole validation fails,
  and a release build reports the end-of-boundary validation.
- Since 0.34.0 every build checks the running byte count before discarding
  it during settlement and checks any retained count after validation.
  The reference size comes from encoding a copy of the root. A difference
  ends the fast attempt like any other failure, and `fast_attempt` then reads
  "the running byte count (…) differs from the encoded root's (…)". Since
  0.35.0 the count is also checked when the boundary changes nothing, and when
  the attempt fails for another reason before that check: the difference then
  follows that reason in `fast_attempt`, after "; ". The fallback keeps the whole-root copy and the
  copy-based count, as does the public `ResourceState::apply_operation`.

Since 0.34.0 one cause of a fallback is also counted by itself. Every build
checks any retained tally against all reservations after validation and
before discarding it during settlement. When they
differ, the fast attempt leaves a second plugin host diagnostic,
`RESOURCE_SETTLE_TALLY_MISMATCH_DIAGNOSTIC`
(`canwu.resource.settle_tally_mismatch.v1`, a JSON object of the boundary id,
its time, and the difference), beside the fallback it then takes:

```rust
let mismatches = diagnostics.count(
    canwu_resource::PLUGIN_NAME,
    canwu_resource::RESOURCE_SETTLE_TALLY_MISMATCH_DIAGNOSTIC,
);
assert_eq!(mismatches, 0);
```

A quiet run has none, and any one is a stop for review: report it as an
engine fault. Like the fallback count it is the run's own, is never saved,
and is exact while `uncounted()` is 0, so add it up across forks and replaced
runs. The constant's rustdoc says exactly which differences are counted.

Since 0.35.0 the requester index is checked the same way. The fast path
chooses an allocation's candidates from it, so every build compares it with
the demands once per boundary, after the boundary's last read of it or just
before the fallback. A difference falls back and leaves
`RESOURCE_SETTLE_INDEX_MISMATCH_DIAGNOSTIC`
(`canwu.resource.settle_index_mismatch.v1`, the same JSON object), which a
host counts and treats as the tally's. A difference that is gone before the
compare isn't caught, even when a pass read the index in between: a later
write corrected it, or the demand it concerned left the root. A debug build,
which compares at every read, catches it.

Known limits. In a release build only, a broken invariant that a later
operation of the same boundary repairs commits if no operation in between
fails its limit check, with nothing recording the break; a debug build fails
the boundary. Such a break is an engine bug, not input a host can send. The
comparisons of the running byte count and of the tally catch, in the
proposal's words, "a drift that lasts until the count (or the tally, below)
is dropped or the boundary ends"; a drift that a later write to the same key
corrects within the boundary is caught only by a debug build, which compares
after every operation. A debug build also checks every take-back and every
settled operation against a copy of the root, so it may settle a boundary
with many operations more slowly than a 0.33.0 debug build. A production
output batch still copies the root once for the batch, and the demand-expiry
sweep once for the sweep. See
`docs/proposals/resource-lifecycle-settle-linear.md` and
`docs/proposals/resource-operation-undo-log.md`.

## Reports and restore

`ResourceReportGrantV1` is an explicit allowlist. `ResourceReportDtoV1` and
`ResourceObservationWitnessV1` are detached, holder-bound observations; neither
can authorize a balance mutation. Reports do not fall back to trusted-client
ground truth. Each stock observation carries the authoritative
`ResourceScopeId` derived from the account's exact resource-definition revision;
consumers must preserve it and cannot rewrite distant stock as local. The
persisted observation head is the only report source, so materialization never
backdates current balances into an older observation cut. Since 0.20.0 every
source version a provider's `RecordObservation` head cites must be its
record's current version, and of a kind the resource plugin reads, when the
head is recorded; otherwise the operation is a recorded rejection. The root
declares a head's sources for as long as the head stands.

Terminal resource records are moved through the bounded package-owned archive:
`prepare_resource_archive(candidate_limit, store)` selects only hot terminal
candidates within the configured budget,
`PreparedResourceArchiveBatchV1::store_and_verify` verifies content-addressed
objects, exact membership/temporal closure, and retention.
`enqueue_resource_archive` additionally requires the batch to equal the exact
current terminal candidates before committing the authenticated directory
through the plugin's permitted internal ingress.
`finalize_resource_archive_retention` acknowledges store-side retention after
restart or stale-source rejection. Archive roots, retention handles, receipts,
and candidate indexes are persisted in `ResourceState`. The maintenance
receipt of an applied commit becomes a terminal candidate and can itself move
cold; ordinary lifecycle work does not scan cold history.

The root persists in parts. Its live root, the domain record
`resource:runtime:v1` (`ResourceLiveRootV1`), holds open demands, their
reservations and allocation legs, active transfers, leases, report grants, and
observation heads. It does not hold the hot terminal records, the root's
archive candidates, which it counts in a `ResourceHotTerminalLedgerV1`, nor the
accounts, access grants, definitions, unit revisions, custodian indexes, and
run budget partitions with their admission epochs, which it counts and totals
in a `ResourceLiveLedgerV1`. Each hot terminal
record lies in a bucket record `resource:hot-terminal:{bucket}`
(`ResourceHotTerminalBucketV1`), chosen by a hash of its identity
(`resource_hot_terminal_bucket`) among the candidate budget divided by two,
rounded up to a power of two. Each live record lies in a live bucket
`resource:live:{bucket}` (`ResourceLiveBucketV1`, `resource_live_bucket`).
Both are records of one kind, `canwu.resource` `bucket`.

The root's evidence survives a seal and a continuation checkpoint for as long
as a hot record cites it. The live root's payload-required continuation
declares the evidence of open transfers and unreleased acquisitions, whose
bodies the plugin reads. Since 0.20.0 the root also declares identity-only
evidence dependencies (`canwu_identity_evidence_dependencies`): each hot
terminal bucket the exact evidence of its records
(`ResourceTerminalArchivePayloadV1::exact_evidence`: an outcome's exact
evidence, a consumption's consumer evidence, a loss's record cause, a terminal
transfer's exact evidence, an external participant's coordinator source) until
the record leaves for the archive, and the live root the external record
versions its lease grants and open external participant grants lock, each
such participant's coordinator source, and the source
versions of every observation head
(`ResourceState::computed_identity_evidence`). A live bucket declares none.
So a version that the record citing it outlives, such as a coordinator's
scope root superseded within the instant, stays provably existing, and
`validate_resource_runtime` gives the same answer for a run, its sealed twin,
and a run restored from its continuation checkpoint. `max_state_bytes` bounds
the live root, its declaration included, and every hot terminal and live
entry; a bucket's declaration, which repeats evidence its entries carry, is
not counted.

A boundary reads and writes the live root and the buckets of the records it
touches: the resource plugin attaches every record a packet names, and every
record those name (a leg's account, a demand's source accounts and grant, an
account's definition and unit), before it settles the packet, and every rule
that counts or totals bucketed records reads a ledger. An allocation pass
attaches the source accounts of the requester's due demands; a pooled demand
attaches every account. A boundary with nothing for the resource plugin reads
nothing of the root. `resource_state` reads the whole root, every bucket
included. A boundary system or command handler of another plugin reads it
with `resource_root_in_view` or `ResourceRootReader`, which attach the hot
terminal records it names with their closures, accounts included;
`ResourceRootReader::attach_live` attaches accounts, grants, definitions,
units, and run budget partitions by identity, and `attach_custodian_accounts` every account of one
holder through its index. A holder's index is one entry that lists every
account it holds, so a holder with many accounts rewrites a large entry when
it gains one (some 250 KB for 10,000 accounts). It declares the read of
`resource_hot_terminal_state_key()` beside the live root's;
`whole_resource_root_in_view` reads every bucket. A consumption names the
fulfillment it recorded (`ResourceConsumption::fulfillment`), so a reader
attaches both by naming the consumption.

An external completion participant leaves
`ExternalCompletionParticipantBookV1::grants`, the live participants, in the
operation that ends it (completed, released, expired, or rejected): it moves
to `terminal_grants`, joins the archive queue
(`ResourceState::terminal_archive_waiting`; a completed one once its reports
settle), becomes a hot archive candidate when room allows, and leaves the
root at a later archive commit. Each `terminal_grants` entry is exactly one of
awaiting its report, a hot candidate, or waiting. `grants` therefore holds
held, prepared, and consumed participants only, and a state with an ended
participant in `grants` does not validate. The
`MAX_PENDING_LEASE_ACQUISITIONS_GLOBAL` bound (1,024) caps live participants;
live participants, completed ones awaiting a report, and waiting participant
records stay within it together, and waiting outcomes within
`MAX_WAITING_RESOURCE_OUTCOMES` (see the archive queue above). `ExternalCompletionParticipantBookV1::participant` reads live,
then terminal (hot or waiting) participants, and `ended_without_completion` an ended
one that did not complete. A coordinating plugin reads its participant with
`external_completion_participant_in_view` (view, acquisition): the live root,
then the participant's hot terminal bucket, then the archive through the
view's plugin archive provider. Its system or command declares the live
root's read and `resource_hot_terminal_state_key()`; the archive objects
need no declaration. An `Err` means the root or the archive could not be
read (`invalid_archive` for an archive object that is missing, forged, or
malformed), so the caller fails its boundary, never records a rejection. A
host reads the same participant with
`resource_external_completion_participant` (the run, its resource archive
store, the acquisition).

An archive commit never fails for capacity. A commit that went stale because
another commit or an operation settled first is a terminal no-op: its receipt
is not a candidate, stays in the root outside the budgets until
`finalize_resource_archive_retention` acknowledges it, and is then removed.
A commit queued beside it against a full root still applies. An
acknowledgement retires the retention handle it names and every stale receipt
recorded under that handle, so the same batch queued twice leaves no stale
receipt behind. Finalizing reads how the commit settled from the state-side
retention handle, which stays until its acknowledgement settles, so a commit
can also be finalized after a later commit archived its receipt. Within one
boundary, archive
commits and retention acknowledgements settle before every other packet of
the resource plugin, so a commit prepared from the root the boundary started
from applies even when an operation was admitted ahead of it. Releasing a
retention handle removes its protection and never deletes an object: two
batches prepared from one root share their leading blobs, pages, and lookup
pages, so an object named by a rejected or abandoned handle may belong to an
applied commit. Deletion is by reachability only.

One commit carries up to `MAX_RESOURCE_ARCHIVE_COMMIT_RECORDS` (16,384)
records as blobs of at most 256, each with its own membership and temporal
page, and a run may make any number of commits. `max_archive_candidates`
defaults to 256 and may be raised to `ResourceLimitsV1::MAX_ARCHIVE_CANDIDATES`
(16,384); `max_archive_maintenance_receipts` must be at least as large, and
`max_operation_outcomes` may be raised to
`ResourceLimitsV1::MAX_OPERATION_OUTCOMES` (16,384). A boundary that settles
operations costs the same whatever the hot terminal backlog: in the recorded
baseline one operation boundary takes about 0.2 ms and 8 KB of journal at
every backlog up to 4,000 records
(`benchmarks/baselines/2026-10-15-resource-root-*.json`), and it costs the
same whatever the number of accounts unless a pooled demand is due (its
allocation pass reads every account). The backlog is paid for by the archive
commit that clears it, which rewrites each hot bucket it empties once (about
one write per two archived records) and takes records it has not read out of
their buckets without decoding them, by preparing the commit, which reads every
hot record, and by a restore, which validates them all. A commit's boundary
costs in proportion to the records it archives, so a host with a large budget
commits in chunks of about 2,048 records or fewer
(`prepare_resource_archive(candidate_limit)`) rather than the whole backlog at
once. Room is measured on what an operation leaves: a
refused operation needs one slot for its outcome, an applied one a slot for
every terminal record it adds, beside the slots reserved for admitted
completion lifecycles. An operation that does not fit settles nothing and is
named by a skip event with `archive_backlog` (an archive commit makes room) or
`reserved_capacity` (it does not); it is not a recorded rejection, and its
key stays free. Send it again once room returns. With `archive_backlog`, queue
one commit that selects every candidate, in the same boundary if you like,
because archive commits settle first. A commit queued behind another that was
prepared from the same root goes stale once the first applies, and an applied
commit leaves its own maintenance receipt as a candidate, so one commit makes
room for the budget minus one record. Operations beyond that are skipped
again and settle behind the next commit. Nothing is queued for a skipped
operation, so a long shortage costs events and resends, never a stopped run.

Every operation asks the archive whether its operation key was used before.
Each commit directory commits to a cumulative lookup index
(`ResourceArchiveLookupPageV1`, a 16-way trie over key digests), and
`archived_resource_terminal_record` reads the head directory and one lookup
page per index level, each authenticated by its content id: the cost follows
the logarithm of the archived records and does not depend on the number of
commits. A hit also reads and authenticates the one blob that holds the
record. `prepare_resource_archive` reads the lookup pages on the paths of the
new keys from the store and prepares their replacements. A lookup trusts the
head directory to name a faithful index: `enqueue_resource_archive` and the
checked restore wrappers establish that, and a root assembled by hand is not
checked. The index functions themselves take key digests, not resource keys
(`prepare_resource_archive_lookup_entries`, `find_resource_archive_lookup_entry`,
`verify_resource_archive_lookup_entries`, `collect_resource_archive_lookup_pages`,
`audit_resource_archive_lookup_index`), so another archive can keep its own
index in this format: the production archive does, under its own namespace.

A restore, an exact replay, or a fork reads the index of every head it passes
through, so the store must keep the lookup pages those heads reach. The
archive reachability participant marks every lookup page reachable from a
chain, queued, or unacknowledged directory; the index of the head and of each
queued commit must be complete, and any other is marked as far as the store
still holds it.

`superseded_lookup_pages` of a prepared batch names the lookup pages of the
previous head's index that the batch's index no longer reaches. The list may
be used only after the batch's commit settled as `Applied`. A batch whose
commit was rejected as stale carries a list too, and that list names pages of
the live head. Deleting the pages of an applied commit is safe only after a
durable snapshot or checkpoint taken after that commit exists, and it gives up
every earlier point of the run that reads one of those pages: a snapshot or
checkpoint taken before the commit no longer restores, a journal no longer
replays across it, and a fork whose head precedes it no longer continues. This
reaches back as far as the commit that wrote each page, not only to the commit
before, because consecutive heads share pages. A host application that needs
any of those keeps the pages. `live_resource_archive_lookup_pages` recomputes
what a live run reads when a list was lost: the pages reachable from the head
and from each queued commit, whose directory roots the host application
passes. A commit is queued when its store-side retention handle is in
`DurableIngress` and the root holds no handle with its id. A queued commit the
host application does not name is not covered.

Use `validate_resource_runtime` after activation and the checked wrappers
`from_resource_snapshot_json`, `from_resource_checkpoint_journal`, and
`replay_resource_from_journal` for restore/replay. They reject forged semantic
digests, conservation failures, revision mismatches, and unavailable exact
evidence. Their `_with_archive_store` forms take the store as
`Arc<dyn ResourceArchiveStore + Send + Sync>` and attach it to the run: the
run and its forks share it, and a fork may move to another thread.

See `examples/resource_lifecycle.rs` and `examples/completion_lease.rs`.

### Archive horizon

A root activated with `ResourceLimitsV1::archive_horizon`
(`ResourceArchiveHorizonLimitsV1 { min_age }`) lets the archive forget old
history. The limit is fixed at activation, and without it nothing changes.
Under it each applied commit is dated in its maintenance receipt, and every
lookup entry carries its commit revision. The archive then keeps every commit
from the cut onward, every archived record that a live object of any plugin
still has read for it, and a filter that answers the duplicate checks for the
`Outcome` and `Loss` keys that left. The host may sweep the rest.

- **Line and cut.** An advance opens by drawing the refusal line at the oldest
  commit dated at or after `now − min_age`. From then on a new holding of a
  record archived behind the line is refused where it is written
  (`resource_archive_pin_admissible_in_view`). The host chooses the target cut
  when the advance opens, no further than the previous advance's line, which
  is the default; the first advance cuts nothing.
- **Pins.** The resource plugin owns the archive
  `RESOURCE_ARCHIVE_PIN_ARCHIVE` (`canwu-resource/archive`) in the kernel's
  archive pin hook. A plugin whose root holds a live object registers as a
  participant (`register_archive_pin_participant`) and pins every archived key
  read for that object, with `resource_archive_pin_key`. An advance carries
  each pinned record behind its target cut into a newer commit. A closing step
  that leaves one out settles as a stale commit with `PinNotCarried` in its
  receipt, never a failed boundary. The resource root itself names no archived
  record and pins nothing.
- **Horizon steps.** Every horizon commit is a step:
  `ResourceState::prepare_resource_archive_horizon`, then
  `enqueue_resource_archive`. A step takes, in order and each within what the
  budget has left, the previous commit's receipt, a chunk of the carry, a part
  of the filter build over the records that leave, a part of the prune of
  index entries behind the cut in force, and then hot candidates. The step
  that leaves nothing to carry or build closes the advance and moves the cut
  and the filter together; only the close changes a lookup answer. A close
  that moved the cut opens a prune pass. `resource_archive_horizon(run)` shows
  whether an advance or a pass is open, and the prepare returns `Ok(None)`
  when nothing is due. Enqueue the previous step's retention acknowledgement
  before the next step, so that one step settles in each boundary; a step that
  meets an open handle is stale (`HandleOpen`).
- **The step budget.** `ResourceArchiveStepBudgetV1` (`max_records`,
  `max_read_bytes`, `max_write_bytes`) is a host choice and never state. The
  default is 16,384 records and no byte limits; `suggested()` is 1,024
  records, 8 MiB read, and 2 MiB written. It is a target, not a bound. Each
  part's first unit is always taken, and a step sizes a unit by reading it. The
  read charge can exceed the target for that unit or for sizing a unit
  left for the next step. A prune may also read uncharged sibling pages
  when checking whether a lookup page can collapse.
- **What the byte limits cover, since 0.34.0.** `max_read_bytes` bounds the
  prepare's reads together with the enqueue's read-back: the objects
  `PreparedResourceArchiveBatchV1::store_and_verify` loads again after it
  stores them (the new directory, its blobs, membership and temporal pages,
  the carried blobs, the new lookup pages on the paths of the keys the step
  archives or carries, and every new filter page). A carry unit's read-back
  is part of the unit, so the read limit never ends a chunk inside a source
  blob; a forced first unit carries its read-back whole and can pass the
  limit by it. `max_write_bytes` is charged the encoded size of what each
  unit adds: the lookup rewrite is computed from the index pages the prepare
  read, with no constant for each key, so carry, filter, and opening steps
  are charged exactly what they write. A prune estimates writes from the pre-prune
  index and the stored leaf size plus 700 bytes per leaf. It can exceed
  the write limit. For a step with no forced unit, charged reads plus the
  read-back, less the unit turned down, stay within the read limit. A budget
  with no byte limit plans as it did in 0.33.0; with byte limits a step may
  take fewer units, so the same advance may need more steps and its step
  boundaries differ from 0.33.0's. See
  `docs/proposals/resource-archive-step-estimate.md`.
- **Lookups.** `archived_resource_terminal_record` and
  `archived_resource_operation_outcome` return `ResourceArchivedRecordV1`:
  `Found` from the cut onward, `BehindHorizon(Filtered { request_digest,
  applied })` for an `Outcome` or `Loss` key behind the cut,
  `BehindHorizon(NotInWindow { cut_revision })` for a key of another kind that
  is not found once a cut has applied, and `Absent` only when that is exact.
  Every duplicate check answers as before. Payloads behind the cut are gone.
- **Page drops.** Each step lists `superseded_lookup_pages` and
  `superseded_filter_pages`, under the rule above. Pages are
  content-addressed, so a later commit can write a listed page again: a prune
  folds a page into its parent, and a later split writes the same page under
  the same id. A host that holds page drops across commits must cancel a
  pending drop when a later applied commit writes that page (`lookup_pages`,
  `filter_pages`). Pages of the filter in force that a build replaces are
  listed nowhere; the sweep after the close removes them.
  `live_resource_archive_filter_pages` recomputes the filter pages a live run
  reads.

- **Sweep and restore.** The host sweeps with
  `canwu_api::archive_sweep_keep_set` and the floor from
  `resource_archive_sweep_floor` (key `RESOURCE_ARCHIVE_FLOOR_KEY`,
  `canwu-resource/archive`), and runs `check_resource_archive_restore` on
  every load. The check refuses a save whose cut lies behind the store floor,
  or whose lookup index root or filter root left, with `ArchiveBehindHorizon`.
  A root whose horizon state is inconsistent, a prune cursor that is not a key
  digest included, is refused at restore with `InvalidDomainRecord`. Lookups
  inside a boundary walk the filter through the attached store's object cache
  (`set_archive_object_cache_bytes`, 128 MiB by default);
  `prefill_resource_archive_filter_cache` warms it after a load and fails on a
  missing or forged page. The prefill reads every live filter page up to the
  cache's cap: measured in a release build at 10^6 filter keys, about 0.44 s
  from an in-memory store and about 75 s from a store that reads each page
  from its own file.
- **Scope caches.** Since 0.33.0 a scope (one boundary, one command
  admission, or one detached view) keeps what its archive lookups read: for
  each filter root, the decoded interior filter pages its walks visited (at
  most 65,536; leaves stay on the object cache), and for each head directory,
  the directory and the authenticated lookup pages read (at most 8,192). One
  budget of 32 MiB bounds everything a scope holds; past a cap a lookup takes
  the uncached path, with the same answer. Everything held is dropped on
  every exit of the scope, a failed boundary included. Answers, state,
  formats, and hashes are unchanged, and the store is read the same or less:
  a directory once and a held page once in a scope, where 0.32.0 read them
  for every key. The object cache is left as 0.32.0 left it across
  boundaries. Count the 32 MiB for each live scope in a memory budget, on top
  of the object cache. One case differs from 0.32.0: an object the store
  loses in the middle of a boundary still answers from the scope that holds
  it, and only the next scope's read fails.

## Limits

`ResourceLimitsV1::canonical()` provides bounded authoritative collections,
allocation candidate work, query pages, and serialized state size. Completion
lease constants bound recipes, pending acquisitions, reserved slots, tokens,
same-time roots, TTL, and activation guard. Capacity pressure is reported as a
stable error or terminal rejection; it must not partially mutate physical
truth.

## Demand source policy

Since 0.11.0, every `ResourceDemand` persists a `source_policy`:

- `ResourceDemandSourcePolicyV1::Pooled` preserves allocation across all open accounts with matching resource and unit revisions, in deterministic account-ID order.
- `ExactAccounts(Vec<ResourceAccountId>)` lists 1–256 accounts in strictly increasing ID order, with no duplicates. Each must exist, be open, match both exact revisions, and have the demand requester as its custodian. Invalid lists reject the command before resources change; allocation validates them again.
- `Granted { grant_id, accounts }` lists 1–256 accounts the same way, but each must be custodied by the grantor of the named access grant, whose grantee must be the requester (see "Delegated access grants").

The allocator computes available supply, minimum useful quantity and partial fulfillment from the selected accounts only. An insufficient exact list never falls back to the pool. Existing protected floors and later transfer/consumption authority checks still apply. The exact path visits only the listed accounts, bounded by `MAX_DEMAND_SOURCE_ACCOUNTS`; pooled selection retains its existing account scan.

A demand may change its policy before its first allocation, with the expected revision. Once it has any reservation, including a consumed reservation backing in-flight transfer escrow, or any fulfillment, its policy is fixed. Cancel the demand and submit a new one for a new policy; cancellation does not cancel a separate transfer. Reservation history remains indexed until the demand is terminal and its archive closure is eligible; terminal demands cannot be amended. An amendment also cannot change the demand's lifecycle status, rejection reason, requester, fulfilled quantity, or resource and unit revisions, nor ask for less than its fulfilled, actively reserved, and in-flight quantities together; such an amendment settles as a durable `invalid_lifecycle` rejection.

`Pooled` is a selection policy, not permission to spend another custodian's stock. A host application must control who may submit pooled demands and which requester it uses. An `ExactAccounts` list proves no delegation either. Cross-custodian delegation with a cap and a window is expressed only by an access grant and a `Granted` policy; appointments, purposes and who may grant whom remain application/domain responsibilities. Transfer custody and completion-lease checks remain separate requirements.

The policy is included in request digests, runtime snapshots, exact replay and terminal demand archive payloads. Restore validates live source references and retained reservation membership; archive validation preserves the policy and its digest. Holder-relative reports retain their existing visibility contract and do not expose the authoritative source list automatically. Missing `source_policy` fields deserialize as `Pooled` in a standalone DTO, but this does not migrate old snapshots: exact engine-version and plugin-identity checks still apply. Rust struct literals must add the field; this is a 0.11.0 source break.

## Delegated access grants

`ResourceAccessGrantV1` is a grantor custodian's explicit, bounded consent that
a grantee may draw on its stock of one exact resource and unit revision:
`grant_id`, `grantor_custodian`, `grantee`, `resource_revision`,
`unit_revision`, `cap_quantity`, the half-open window `valid_from..valid_until`,
and the exact `authority_evidence` record version that justifies it (for
example an application's accepted requisition record).

- `ResourceOperationRequestV1::IssueAccessGrant(ResourceIssueAccessGrantRequestV1)`
  is admitted only as a tracked command whose subject is the grantor custodian,
  and only when the authority evidence is the exact current version of its
  record. Admission reads the current-version provenance index, not retained
  evidence, so a sealed run admits exactly what its replay admits.
  Adapter ingress cannot issue or revoke grants. The applied outcome keeps the
  authority evidence as its exact evidence.
- `RevokeAccessGrant(ResourceRevokeAccessGrantRequestV1)` also comes from the
  grantor custodian with the expected grant revision. Like a source-policy
  amendment it stops at the first reservation: a grant with reserved or
  debited quantity is fixed and settles a `invalid_lifecycle` rejection.
- A `Granted { grant_id, accounts }` demand is admitted only when the grant is
  active, its grantee is the requester, the demand's resource and unit match the
  grant, `due_at >= valid_from` and `expires_at <= valid_until`, every listed
  account is open and custodied by the grantor, and the requested quantity fits
  the grant's remaining cap.
- Allocation checks the grant before scarcity arbitration: a revoked or
  out-of-window grant supplies nothing (a demand that has drawn nothing is
  rejected with `access_grant_unavailable`), no allocation exceeds the remaining
  cap, and there is no fallback to pooled or other accounts. A listed account
  whose protected-floor policy the grantor changed after admission supplies
  nothing instead of failing the grantee's allocation pass.

Cap accounting is persisted on `ResourceAccessGrantRecordV1`:
`cap_quantity = remaining + reserved_quantity + debited_quantity`. Allocation
moves quantity from remaining to reserved; the debit of that allocation
(consumption or a transfer start, including an exchange leg) moves it from
reserved to debited, so each unit is charged exactly once. Released or expired
reservations return to remaining because the stock never left the grantor's
account; a debit stays charged even if its transfer is later returned.
`ResourceState::validate` rejects any grant whose reserved quantity differs from
the active reservations drawn under it or whose charges exceed its cap.

Completion-lease authority for delegated stock is explicit. The grantor's
consent is the grant; the debit of a granted allocation runs under the
grantee's own completion lease and only while the grant is current. An
activated lease does not expire, so the plugin settles a granted debit only in
a boundary whose time equals the debit's certified time (the request `at`,
which is the lease eligibility time), as adapter ingress already requires of
every irreversible operation, and the grant window must contain that time. A
debit certified inside the window but settled after it, or settled at any other
time than its certified one, is rejected. In a `BeginExchange` the rule applies
per leg: a granted leg must be certified in the same instant the exchange
settles, so a granted party certifying earlier than its counterparty rejects
the whole exchange, while an ordinary leg keeps the plain exchange rules. A
granted allocation pass likewise supplies nothing unless the grant is current
at both its requested time and the settling boundary. A lease
held by anyone else, including the grantor custodian, cannot debit a granted
allocation, and a tracked `BeginTransfer` or `BeginExchange` leg
on a granted allocation must come from the grantee. A transfer started this way
records `access_grant`, and its grantee (not the source custodian) controls its
cancellation, return, and loss; local acceptance still belongs to the
destination custodian.

A granted demand expires at its `expires_at` instant (and so at the end of the
grant window) whether or not an allocation pass runs: the lifecycle sweeps it in
the boundary at that instant, releasing its reservations and returning them to
the cap, once the archive room holds its closure; until then it stays open and
the boundary of the resource write that frees room expires it. An allocation
pass still expires the demands it finds past their instant. Revocation cannot
withdraw unused cap after the first reservation, so size the cap and window to
the delegation.
Validation also requires every grant's debited quantity to cover the hot
transfers and consumptions debited under it, and a grant-backed transfer to
name exactly the grant its (hot) demand drew on.

`resource_access_grant_status` is the holder-bound read of a grant and its
accounting for the grantor or grantee. Grants stay in the root for its life,
bounded by one global `MAX_RESOURCE_ACCESS_GRANTS` (16,384), in live buckets;
they are not archived, so a host should control who may issue grants, as it
does for account creation. Grants, granted demands,
and grant-backed transfers persist, hash, restore, and replay with the resource
root; states without grants keep their canonical encoding.

## Consumption batches

`ResourceConsumptionBatchRequestV1` settles up to
`MAX_RESOURCE_CONSUMPTION_BATCH_ITEMS` (256) exact allocation-leg consumptions
under one completion lease, where `ResourceConsumptionRequestV1` takes a lease
per consumption. It enters through the adapter ingress of its provider, as
`ResourceOperationRequestV1::ConsumeBatch`, and the provider authorizes every
item with a typed consumption intent whose operation key is the item's
reserved key, `resource_consumption_batch_item_key(batch key, index)`. The
lease is held by the requester of every item's demand and locks exactly
`ResourceConsumptionBatchRequestV1::locked_targets`: each item's account, leg,
and demand, and the one consumer evidence, which is the provider's source
version.

Items settle one by one. An item that fails its checks (a stale leg, account,
or demand revision, a leg no longer reserved, a consumption identity that
exists, a grant that is not current) is refused alone, with a rejected
consumption outcome under its key; the other items consume their legs and
record applied outcomes. Several items may draw on one account: an item that
expects the revision the batch found draws on the account as the batch's
earlier items left it. The batch outcome under the batch key totals the
consumed quantity, its `remainder` is the quantity of the refused items, and
the lease completes once, with one receipt; a batch whose every item is
refused is applied with quantity zero, and its lease finishes. A refusal of
the batch itself (no items, more than the per-batch bound or than
`max_batch_items_per_boundary`, a certificate that does not bind exactly its
targets) is one rejected batch outcome, with no item outcome and the lease
left active.

Room is measured on the batch's whole result: a batch whose records do not
fit the archive budgets beside the reservations of other leases records
nothing and is skipped (`archive_backlog` or `reserved_capacity`), and its
lease stays active. An item that consumes the one leg of its demand leaves
`RESOURCE_CONSUMPTION_BATCH_ITEM_RECORDS` (6) hot terminal records and the
batch `RESOURCE_CONSUMPTION_BATCH_RECORDS` (2);
`ResourceState::consumption_batch_can_fit(items)` says whether a batch of that
size can ever settle in the root, and a provider checks it before it takes the
lease. The canonical limits settle batches of
`ResourceLimitsV1::CANONICAL_BATCH_ITEMS_PER_BOUNDARY` (32) items, what the
canonical budget of 256 candidates holds; a root that settles full batches
raises `max_batch_items_per_boundary` and `max_archive_candidates` together.

A boundary settles at most `max_batch_items_per_boundary` batch items. A batch
that fits alone but not beside the batches the boundary applied is deferred,
with a `boundary_budget` event naming the instant, to the next boundary at the
same instant, which the kernel settles before any later one and which settles
it; a batch refused whole takes nothing of the budget. A batch is bound to its
instant (its `at` and its certificate), so it never waits for a later one.
One lease locks one version of the provider's record, and one holder takes
one lease per simulated minute, so batches that settle together cite records
of their own or belong to different holders.

## Production output credit

A production output credit carries the execution's completion certificate. The
resource participant grant of that lease locked the production runtime at the
version current when the lease was granted, before the execution existed, and
every later production transition, including the completion itself, advances
that record. The credit therefore cites the exact production version the
coordinator pinned on the execution when it dispatched the output; the resource
runtime accepts it when it is the locked record at or after the locked version,
and the production output batch ingress additionally requires it to equal the
execution's pinned `output_source`. Production credits settle only through that
batch ingress; `RESOURCE_ADAPTER_INGRESS` and `resource_adapter_ingress` reject
them. The participant grant was consumed at
the execution's start time, and the credit settles it at or after that time.
Completing an execution through a live command, at the start time or later,
settles its output.
