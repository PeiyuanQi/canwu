# End-State Design

This document is the source of truth for architectural direction beyond the
initial movement vertical slice.

The concrete reusable-engine acceptance target is defined in
[`engine-conformance.md`](engine-conformance.md). Its requirements are part of
the Canwu end state; period- and application-specific mechanics remain external
domain packages.

## Product surfaces

Canwu should support in-process Rust, stable serialized request/response types,
and later C, Python, TypeScript, and network bindings without redesigning the
command model. Binding-friendly APIs should prefer owned serializable values,
typed IDs, explicit errors, and batch operations.

## Historical state

The runtime should distinguish four related records:

1. World state: the simulation's ground truth.
2. Knowledge state: information delivered to an actor.
3. Belief state: an actor's inference from knowledge; a later plugin concern.
4. Recorded state: chronicles, archives, or research observations that can be
   wrong or incomplete.

No semantic-agent operation may silently fall back to world state when actor
knowledge is absent.

## Model ownership

Generic engine crates own deterministic simulation contracts, not a mandatory
historical world. Concrete people, governments, territories, armies, letters,
map coordinates, and the events that describe their domain behavior belong in
replaceable reference integrations or host applications. Detached reads remain
a supported public pattern, but each integration owns the shape of its world
projection.

The engine retains generic event-journal semantics: stable identity, simulation
time, causal provenance, correlation, affected references, player-facing
visibility, validation, persistence, and replay. Concrete domain event payloads
must not become permanent kernel vocabulary. The accepted migration direction
and compatibility gates are defined in the
[world and event ownership audit](proposals/world-event-ownership-audit.md).

## Persons and admission

Whether a person can still act is generic engine truth, because admission,
decision authority, and knowledge publication depend on it. Since 0.12.0 the
kernel keeps person availability as a separate ordered map keyed by
`PersonId`, not as a field of the legacy person projection, so it survives the
planned world-model move. `PersonAvailability` pairs a life state (`Alive`,
`Dead`, `Missing`) with a custody state (`Free`, `Detained`, `Hostage`,
`Captive`, `Hiding`, `Exile`) and an optional custodian. Only a declared
phase-7 or phase-10 boundary system changes it, through
`SetPersonAvailability`; two writes for one person in one boundary fail that
boundary. A person who is not alive, or who is detained or captive, cannot
issue commands, make decisions, or act as a decision controller's authority
person, and knowledge cannot be published to a dead person's ledger. Hostage,
hiding, and exile remain admissible by default. Stricter rules, and the choice
of when a person dies, is captured, or is released, stay with the
application's own boundary systems.

Open decision tickets are not left waiting on a person who can no longer act.
At the end of the boundary that makes a person unavailable, the kernel cancels
every open ticket whose decision maker is that person and every remaining open
ticket whose assigned controller acts for that person, with stable reasons
recorded on the boundary evidence. The host may move an open ticket to another
available controller with `Reassign` before that happens; once the kernel has
cancelled it, when only the controller's authority person became unavailable,
the decision continues as a new ticket for an available controller whose
`parent_ticket` names the cancelled one. When the decision maker is
unavailable, no ordinary ticket can be opened for that decision maker; a
successor's decision is a new ticket of the successor, which may name the
cancelled one as its parent when the successor's controller is bound to the
same seat.

One exception is deliberate. Since 0.24.0 a host may put a question to a
person in custody as a custody-addressed ticket: at `Open` it marks the
ticket with the custodian who holds the decision maker
(`DecisionTicketDraft::custody_addressed`). While the person stays alive and
`Captive` or `Detained` by that custodian, the ticket is exempt from the
rules above as they apply to the captive, so the captive answers through
their own controller; a controller that acts for another unavailable person
is still refused, and the ticket cancelled. Its options carry no command,
because command admission still refuses the captive; the host applies the
answer. When that custody ends, the kernel cancels the ticket at the end of
the same boundary with a reason of its own: `decision_maker_dead` when the
captive dies, `custody_ended` when the person is available again, and
`custody_transferred` when another custodian, or none, now holds the person;
a new question then needs a new ticket that names the new custodian. A
captive who goes missing has the ticket cancelled with
`decision_maker_unavailable`, as an ordinary ticket is. An unmarked ticket
for the same person is refused and cancelled as before.

Persons can also enter the world at runtime. A phase-7 `CreatePerson`
directive supplies an application draft and provenance, with or without a
placement in the `WorldSnapshot` projection; the kernel allocates
the `PersonId` from a persisted counter, commits the person at the end of the
boundary, and returns the ID in a receipt keyed by the proposing plugin,
system, and correlation. The person is visible from the next boundary, and
exact replay reproduces the same identities. A person created without a
placement is an identity with availability and a creation receipt and has no
projection record, so an application that keeps governments and places in its
own domain records needs none in the projection.

Queued input is likewise not a promise to settle. Before a plugin ingress item
is due, its issuer (the host, the owning plugin's registration permit, or a
boundary system of the plugin that scheduled it) can withdraw it. The
withdrawal is a terminal journal record rather than a rollback, and the
withdrawn item is never admitted.

## Multi-owner transitions

A historical transition often needs several owners to write together: a
central order that a treasury and a county must both execute, or a succession
that several institutions must record. Each owner still writes only its own
state. Since 0.13.0 the kernel lets a coordinating plugin declare such a
transition as a transition manifest: the participant plugins, the exact record
versions each expects before and after, and the single ready boundary in which
all of them stage their writes in phase 10. Before phase 11 commits, the kernel
audits every ready manifest. A manifest that only some participants staged, or
whose expected versions do not hold, fails the whole boundary closed; a
manifest that no participant staged expires. The committed or expired audit is
read-only boundary evidence for phase-12 systems, and pending manifests persist
and replay with the run. Which transitions need a manifest, who participates,
and what the transition means remain application content.

## Information flow

The reusable kernel should preserve facts about who holds which record, when it
was learned, which registered schema gives it meaning, and which evidence or
prior records it cites. It should support people and eligible institutions as
holders, bounded deterministic queries, current and historical views,
contradiction and supersession links, atomic publication, exact persistence,
and replay. Those contracts must remain usable for correspondence, reports,
telecommunication, intelligence, diplomacy, military coordination, public
notices, and later media systems without embedding any one period's vocabulary
or assumptions.

The kernel should not decide routes, couriers, interception, encryption,
recipient expansion, partial delivery, organizational interpretation, belief
change, reputation effects, or public presentation. Extensions own those
processes and publish their results through the common holder-ledger contract.
A transport or audience extension may maintain derived routing and membership
indexes for scale, but every such index is rebuildable from canonical extension
state and excluded from authoritative commitments unless deliberately promoted
through a separately versioned kernel contract.

The supported query surface should remain bounded and cursor-safe at large
holder histories. A record body is stored once and each holder holds its own
entry, so a boundary has one publication budget of bodies, entries, and
payload bytes that every publisher reads before it publishes, and a schema
declares whether a superseded entry is kept or cleared at publication;
held knowledge therefore stays bounded by what is current, not by the length
of the run. A holder page seeks into its holder's page index and reads what
it returns plus what its subject filter skips, and its read cut comes from a
running hash, so a page costs the page whatever the holder's history; an
entry that leaves its holder costs the commit a re-hash of the holder's
views from the checkpoint before it. Performance evidence must distinguish
publication cost, snapshot growth, query cost, load/index-rebuild cost,
replay throughput, and compact-archive cost. Recorded baselines are engineering evidence, not a
machine-independent service-level objective.

The first authoritative implementation was the
`canwu-information` extension for the 0.5 line; it is now a published crate.
Publishing it makes the record vocabulary, lifecycle
helpers, and high-fan-out continuation ergonomics available to independent
consumers while keeping the extension optional.
The kernel holder-ledger, evidence, archive, and keyed-random contracts are the
stable reusable boundary; each extension remains a separately reviewed
compatibility decision.

The published `canwu-correspondence` domain extension composes this neutral
ledger with actor-relative route knowledge and transport execution. It owns
communication opportunities, admitted sender/recipient intent, address
resolution, accepted route evidence, incident policy, and cross-extension
orchestration. Application and channel adapters still prepare content and
dispatch records, supply period-specific network/address knowledge, and admit
scarce capacity. The information ledger does not acquire route search, and the
router does not acquire dispatch or retry lifecycle state. Planning reads the
carrier holder's ledger; since 0.13.0 a carrier other than the sender must
accept the carrying through its own delegation command, whose claim covers
each dispatch, and the engine publishes none of the carrier's knowledge to the
sender. A seized carrier ends the delivery attempt and only the carrier holder
is told. Since 0.12.0 the same
holder-relative planning rule is public:
`planning_snapshot_from_holder_knowledge` builds a routing snapshot only from
the endpoints and connections one holder's ledger asserts at the read cut and
returns a read-set digest as evidence, so other domains can plan from what a
holder knows without reading route truth.

Interpretation can also judge provenance. Since 0.13.0 an interpreting holder
may attach an authenticity finding to an interpretation: whether the claimed
source of one exact interpreted representation is accepted, with a basis and a
confidence. The finding is bound to that representation's exact version.
Whether a forgery is detected, and with what probability, stays an application
draw.

## Causality and explanation

Events carry command, parent-event, boundary, or typed system causes and
correlation IDs. Boundary records preserve exact plugin/system emission sources
and committed component-change evidence. Future field provenance should add
compact `(entity, component, field) -> event` indexes rather than replacing the
event model. Explanation can then grow from event chains to domain-specific
causal narratives.

Since 0.13.0, explaining a rule result has a generic contract. A phase-7 or
phase-12 boundary system may record a rule-evaluation trace: the rule ID and
version, the subject, the named integer terms with the evidence each read, and
the result. Traces are bounded per boundary by the run configuration, fail the
boundary deterministically when they exceed the bound rather than being
sampled, and are boundary evidence that no system reads back. A player or agent
sees a trace only through the actor-relative viewer: traces about its own
entity, and traces about another subject evaluated after its ledger learned of
that subject. Rule IDs, terms, and their meaning remain application content.

## Decisions and controllers

Decision tickets are a first-party engine primitive rather than a
period-specific AI subsystem. The long-term ownership boundary is:

| Layer | Responsibility |
| --- | --- |
| `canwu-core` | Stable decision request, ticket, and trace IDs only. It does not own policy or domain semantics. |
| `canwu-decision` | Domain-neutral ticket/controller contracts, versioned options, ticket lineage, accepted/rejected attempt records, traces, deterministic utility evaluation, Utility/Rule/Random/Human/External/LLM policy interfaces, and the guarded utility composite policy. |
| `canwu-sim` | Authoritative decision state, canonical ingress, operation-keyed random resolution, non-poisoning rejection admission, deadlines, authority derivation, transactional command admission, commitments, persistence validation, and exact replay. |
| `canwu-api` | The supported public API for creating, refreshing, evaluating, inspecting, saving, and replaying decisions. |
| Domain packages | Decision triggers, actor-relative fact projection, option and blocker generation, utility factors and weights, per-ticket option biases, rules, personality or doctrine, and the command represented by each option. |

A controller is a durable binding between a ticket, a policy identity, and the
authority context under which a selected option may act. It is not an
application-specific AI brain and it does not grant a policy mutable state
access. Policies receive an explicit ticket projection, may return pending or
deferred outcomes, and may select only an option already supplied by the
domain. The controller derives issuer, decision origin, seat, permission
profile, and command subject; ordinary command admission remains the sole path
to authoritative domain mutation.

Dynamic options are explicit, versioned state transitions. Replacing a
ticket's context or options increments its version, preserving a deterministic
cut of what was available at each decision attempt. Human, External, and LLM
responses must name that version, so delayed answers cannot silently act on a
new option set. External and LLM request DTOs expose context and available
option descriptors but not authoritative command actions. Networking,
authentication, retries, model invocation, and operator UI remain host-adapter
responsibilities rather than hidden kernel services.

The generic utility evaluator uses deterministic integer inputs and records a
factor-by-factor score breakdown, with an option's bias (the policy's own for
the option plus the ticket's per-option bias) recorded apart from the factors. Factor names, weights, normalization,
personality, doctrine, uncertainty, and historical interpretation remain
domain or policy data. Rule policies, human control, external services, and LLM
adapters converge on the same constrained option-selection contract instead of
creating parallel mutation paths. Random policy uses that same bounded option
set, but its operation-keyed draw occurs in a declared boundary system and
produces canonical decision ingress plus cross-linked draw evidence. It does
not execute a hidden RNG inside an out-of-transaction policy object.

Since 0.12.0 these selectors can be composed. `GuardedUtilityPolicy` runs
ordered guard rules that may select, defer, or exclude an option with a
recorded reason, scores the remaining options with weighted utility, and, only
for a controller that opted in, returns the near-equivalent top-scored options
for a bounded random tie-break. The same boundary random resolution then draws
uniformly over those candidates only. Traces record the stage that decided and
the guards that fired, and the policy's semantic hash binds its configuration
to the controller, so a reconfigured policy under an unchanged identity is
rejected. Only a boundary resolution may carry draw evidence; host-authored
decision ingress cannot.

A ticket may name a `parent_ticket`: a terminal ticket in hot decision history
with the exact same decision maker, or, since 0.13.0, one whose controller is
bound to the same seat as the new ticket's controller (a seat succession). The
link is copied onto the trace, so a follow-up decision, such as one reopened
after its controller's authority person became unavailable or continued by a
successor in the same seat, keeps its lineage without a second mechanism.

This decision selector is distinct from stochastic world incidents. A disease
exposure, equipment failure, or weather event remains a boundary-system
mechanic owned by its domain. Missing or contested knowledge remains explicit
unknown state. Large-population belief or affiliation movement is normally
settled with integer rates and persisted remainders; randomness is reserved for
authored discrete incidents or bounded choices where probability is part of the
model.

Decision attempts are authoritative admission evidence. Every admitted request
is recorded as accepted or as an expected rejection; stale revisions, stale
ticket versions, closed tickets, and conflicting mutations cannot leave a
permanently failing item at the head of canonical ingress. Decision traces then
explain successful resolution outcomes. Exact replay consumes recorded decision
ingress, attempts, policy identity, selected option, score/evidence trace, and
resulting command attempt; it does not rerun a human, service, or model. Random
policy replays the recorded draw and generated ingress rather than drawing again.
Counterfactual branches may deliberately rerun or replace a policy, but must
then produce new decision ingress and lineage rather than claiming exact replay.

Further multi-stage deliberation, delegation, coalition voting, negotiation,
belief formation, and deliberation memory should compose through tickets,
controller bindings, and domain/plugin state. They should not add
policy-specific hidden mutable state or network clients to the simulation
kernel.

## Persistence and counterfactuals

Snapshots contain deterministic state, clock, RNG state, scheduler sequence,
pending serializable work, knowledge, person availability and the
created-person registry, pending transition manifests, decision
tickets/controllers/attempts/traces,
event history, and command records. A
snapshot also retains plugin descriptors and blocks continuation until matching
stateless executable handlers are rehydrated. It can be forked into independent
simulations. Current-state checkpoints and contiguous evidence-journal segments
provide incremental persistence without changing the canonical snapshot view.
Format 8 additionally exposes content-addressed state-page deltas and typed
decision-history locations so a host can keep only bounded hot state while
retaining exact archive receipts. The opt-in compact runtime can seal settled
live tails into caller-owned segments, with work still in flight, while
preserving continuation, exact idempotency, commitments, and reconstruction
through that same contract. Since 0.18.0 a tracked command request's exact
outcome is kept for the run's request outcome retention and then retired,
its ID still used for the run, so a continuation checkpoint holds one
window of outcomes instead of every outcome ever settled. Since 0.16.0 a continuation checkpoint is the save
from which a run continues without its evidence history: it carries the
current state, the journal frontiers, the pinned evidence the run still
needs, and every keyed draw under one hash, restores to a runtime that settles,
seals, and forks as the uninterrupted run does, and is the host's ground
truth; only a full snapshot, replay journal, or checkpoint journal needs the
history. Since 0.26.0 a host that saves only continuation checkpoints
releases its evidence (`release_evidence`) instead of sealing it, which
frees the same memory without building a segment or its archive index and
ends the run's history at the release's cut.
Post-Format-8 work may add richer historical research adapters, branch metadata
and lineage, world/outcome comparison across branches, and external dataset
provenance. Provider-backed exact legal and decision hydration, typed
availability failure, self-contained replay journals, and bounded temporal
candidate indexes are part of Format 8 rather than deferred roadmap items.

## Geography

The initial point-and-route graph should evolve through additive traits and data:
polygons, administrative containment, terrain, river and road networks, spatial
indexes, travel modes, and time-dependent costs. Geometry remains data for
clients; it never becomes a rendering subsystem.

The reusable routing/transport boundary now separates planning from execution.
`canwu-routing` plans against an observer-relative, versioned `PlanningSnapshot`
and returns an immutable route estimate. `canwu-transport` records itinerary
revisions, leg execution, custody handoffs, capacity bookings, and an
arrival-pending completion saga. It does not own the information ledger or the
simulation scheduler. A route estimate is never the same thing as an
information deadline: `DeliveryAttempt.due_at` remains the logical completion
deadline, while ETA can change after a disaster and trigger a reroute. Since
0.18.0 a timetable can be a recurring departure pattern instead of a slot
per sailing, a host applies edge conditions (closures and adjustments by
departure instant) without rebuilding the network, and a compiled routing
index plans a query in about a hundredth of the earlier time.

Since 0.12.0 the transport records also cover a group of people moving as one
subject (`PersonsGroup`, counted by head count), custody taken by someone
outside the itinerary (a seizure handoff that names the seizing identity), and
a reroute caused by an application-owned condition record cited at an exact
version (`ExternalCondition`). Incidents, hostility, hazards, and their
authority remain application systems. `canwu-transport` remains a record
library; the `canwu-movement` extension owns the lifecycle of its records,
including capacity pools and holder-relative movement reports.

Since 0.13.0, `canwu-movement` admits movement orders through one tracked
command, keeps every order and execution in one runtime record, settles each
leg at its due time, and publishes reports to the owner, the operator, and
delayed remote observers. Moving anyone but the owner requires a current
authority-basis record that names the owner and every subject. Seizures,
failures caused by hazards, and delivery reconciliation arrive only as
application incidents that cite the current version of an evidence record; the
plugin never draws randomness. Since 0.19.0 an owner, operator, or incident can
hold a departed leg (`DelayLeg`). Since 0.20.0 a hold can also keep a leg that
has not departed at its stop without spending an itinerary revision, and with
`retime_later_legs` it moves the later legs' departures and booking windows by
the part of the hold that elapsed. A pool's custodian, or an application
incident, can revoke a confirmed booking, and the owner replaces it with a new
request that names it. Since 0.21.0 an execution keeps only the bookings
that still bear on its legs, so a leg books many lots at once and re-books a
lost one in place as often as it is lost. Capacity pools offer windowed transport
capacity, and one deterministic, all-or-nothing allocation pass per pool orders
requests by priority, window start, tie-break key, admission sequence, and
booking identity without preempting confirmed capacity. After a terminal
seizure a transport execution can only be closed by its owner. Closed
executions retire from hot state once their final reports are out, and within a
bounded time.

Movement commands follow the same boundary. The canonical intent is
`OrderMovement`, with subject-specific transit and custody state. A voluntary
person trip is an actor-bound self-move; an army order, cargo dispatch, forced
relocation, and custody transfer use different capability policies.
`EntityRef` identifies a subject but does not make it movable, so unsupported
subjects fail closed. See the [movement order proposal](proposals/movement-order-mechanism.md)
for the capability matrix and migration requirements.

This supports ancient relay stations, modern roads, 1900 or 1940 railways,
air routes, and telegraph/signal systems through data-driven modes and
traversal models. Disaster handling is explicit: a domain system records the
failed leg, transport enters `ReplanPending`, and a new immutable itinerary
revision is installed. A reroute does not create a new attempt; a retry does.
Derived route caches are rebuildable and never authoritative state. See the
[routing and transport proposal](proposals/routing-transport-mechanism.md) for
the complete ownership and milestone boundary.

The first complete correspondence vertical slice is specified in the
[correspondence proposal](proposals/correspondence-mechanism.md). Rerouting
keeps the same delivery attempt and creates a successor itinerary revision;
only a true retry creates a successor attempt. A failed attempt leaves the
dispatch active until explicit sender-authorized retry or finalization. Replan
of the same attempt applies only before terminal failure, while it is waiting
for a route and transport is `ReplanPending`.
Interception records access and does not imply delivery termination; a carrier
seizure does end the attempt. Capacity allocation remains separate from pure
route search. Movement executions can draw on `canwu-movement` capacity pools,
but the current correspondence request is still explicitly `Unconstrained`;
constrained correspondence needs a future admission contract carrying exact
booking or reservation evidence.

## Resources, production, and local economy

Conserved physical quantities are implemented by the optional
`canwu-resource` extension, not by the simulation core. It owns exact resource
and unit revisions, accounts, protected floors, demands, reservations,
allocation legs, custody-aware transfer, accepted delivery, consumption,
losses, fulfillment, and deterministic receipts. Geography influences supply
through effective-dated content capabilities and route access rather than a
single timeless deposit flag.

Since 0.11.0, demand source policy is explicit: `Pooled` preserves the shared
account pool, while `ExactAccounts` bounds supply to 1–256 sorted unique accounts
custodied by the requester with matching resource/unit revisions. Source checks
precede scarcity arbitration and never fall back to pooled accounts. Policy
amendments stop at the first reservation or fulfillment, including consumed
reservations backing in-flight escrow. Cancellation and a new demand are needed
for a different policy. Persistence, replay and terminal archives retain the
policy; strict old-snapshot loading remains unsupported. Permission to submit
pooled demands stays with the host/domain; cross-custodian delegation is
expressed only by an explicit access grant and a `Granted` source policy, while
who may grant whom stays application authority.

Since 0.12.0, three more movements of stock are explicit. An account-level loss
debits one account in place, cites its cause, and is conserved as admitted loss
without inventing a transfer. An atomic exchange starts two transfers together
or not at all: each leg's completion lease is held by that leg's source
custodian and bound to the digest of the agreed terms, so each side consents to
the whole exchange, and the two transfers then settle independently. Local
acceptance settles an undispatched transfer without a transport execution when
both accounts carry the same host-declared place scope, which the scenario sets
at installation, only the host application changes, citing the record of the
move, and the engine never infers. None of these grants delegated access to
another custodian's stock; since 0.13.0 only an explicit access grant does.
Since 0.19.0 a transfer may lose part of its escrow and stay open, a
multi-leg carriage leaves every leg and handoff on the transfer it carries, in
order and into the archive, and value from outside the modelled accounts
enters as a custodian's evidence-backed inflow, the counterpart of an outflow.

An access grant is a grantor custodian's recorded consent, citing exact
authority evidence, that a grantee may draw on its stock of one exact resource
and unit revision up to a cap within a window. The grantee's demand names the
grant and the grantor's accounts; allocation checks the grant before scarcity
arbitration and never falls back to other accounts; each unit is charged once;
and the grantee's own completion lease authorizes each debit, which settles
only at its certified time inside the grant window. Revocation stops at the first
reservation. Who may grant whom, and the record that justifies it, stay
application authority. Version 0.13.0 also makes live production completions
settle their output, which the completion lease's early version lock had
prevented in 0.11 and 0.12.

Since 0.10.1, other consumers can use the existing sealed
`ResourceConsumptionIntentV1` map contract through canonical adapter ingress.
Authorization is bound to an active exact current provider record, the full
allocation leg and its completion lease; the map is bounded by
`max_operation_outcomes`. Provider intent lifecycle remains outside the resource
balance owner. The force-supply reference retains its specialized adapter.
See `docs/architecture.md` and the production/resource developer guide for the
source, registration and version requirements.

Since 0.15.0, a completion lease whose only participant is the resource plugin
is taken in one operation with the checks and certificate of the four-step
path, and an account's custodian can set a protected floor of any quantity at
runtime as a content-addressed policy revision. Terminal records leave the
resource root in archive commits of up to 16,384 records, and a cumulative
lookup index keeps the per-operation check for an archived operation key
independent of the number of commits. Since 0.16.0 the root persists as a
live root and one record per hot terminal bucket, so a boundary reads and
writes only the live root and the buckets of the records it touches, costs
the same at every backlog, and reads only the expiry index of the live root
when it has nothing for the resource plugin. Since 0.31.0 a demand expires
at its `expires_at` instant without an allocation pass: the lifecycle
sweeps due demands in every boundary it runs in, before and after the
boundary's operations, and wakes itself at the earliest expiry instant;
while the archive room cannot hold a due demand's closure, the demand stays
open and the boundary of the resource write that frees room expires it.
Since 0.32.0 a root activated with an archive horizon limit bounds its
archive as well:
host-driven, budgeted horizon steps carry the archived records that live
objects still read past a cut, keep the duplicate checks of what left in a
filter, and let the host sweep the rest.
Since 0.16.0 no packet a host or a
holder can send fails a resource boundary: a packet whose result has no room,
whose operation key another request holds, or that fails its settlement
checks is skipped with a named reason and sent again, scheduled work another
plugin cannot resend is deferred to the plugin itself, and room is measured on
the packet's result, so a refusal needs room for its outcome only. Since
0.18.0 accounts, access grants, definitions, and unit revisions persist in
live buckets with a custodian index per holder, so a boundary pays nothing
per account it does not name; a provider settles up to 256 consumptions
under one lease as a consumption batch; a finished lease leaves the root; and
a host expires grants only through the expiry tick. Since 0.24.0 the host
application may change an open account's capacity, citing the current record
of what changed the store: a capacity must hold the balance, and a lowering
must also leave room for the stock of open transfers that name the account.
Since 0.26.0 each run budget partition persists with its admission epoch in a
live bucket, so a lease admission writes one bucket whatever the number of
authorities, and the host application revises the run budget of a running
root, retiring and adding partitions and changing its totals, citing the
current record of the change; a partition still in use is not retired.
The production archive keeps the same lookup index, its receipts leave the
root, and a production output batch the resource plugin deferred still
settles.
Since 0.18.0 production scales by scope roots (one root per host-chosen
scope, each with its own limits, read and written only when its packets
name it), settles a holder's monthly operations as one batch command, and
keeps nothing for life: residues archive, incident receipts fold, and
rolled-out observation heads are pruned.

`canwu-production` consumes that public resource boundary and exact
`canwu-technology` evidence. It owns process, site, facility, capacity, work
order, work-in-progress, execution, project, and output-settlement lifecycles.
Household supplementary work, distributed workshops, government workshops,
concentrated plants, and multi-site enterprises are data profiles. Knowledge of
a technique, the calendar year, or a generic building level never grants
productive capacity by itself. Since 0.12.0, a completion may record realized
output as a per-mille share of the nominal output, floor-scaling every output
settlement; any non-nominal share must cite an exact evidence record of a kind
the process revision declares and stay within its bound, so a shortfall or an
unusually high yield remains cited evidence rather than a hidden multiplier.
Since 0.24.0 a facility's condition can fall outside an incident: its site's
holder records a fall because of wear, a hazard, or a hostile act, citing
the current version of a provider record, and the engine's 250 ‰ line sets
whether the facility is then damaged, degraded, or (above the line, if it
still is) operational; a rise remains a project's. A repair project starts
on a degraded or damaged facility as well as on one stopped for repair, and
an expansion project raises an operational facility's capacity under the
project's own evidence.

Since 0.20.0 the military extension is an engagement engine whose every
deciding number is a host rulebook parameter; it writes no occupation or
control. Since 0.24.0 one side's command groups can each fight the same
enemy forces in an engagement of their own, the enemy's losses and cohesion
counted once; a garrison can surrender, which ends the siege and frees its
forces undispersed for the host to take; and a source of order confusion
costs a fixed cohesion per day of fighting, whatever the step length.

Military logistics remains an independent consumer. The replaceable
`canwu-force-supply-reference` integration submits recurring demands and typed
consumption intents, then owns readiness and shortage consequences after exact
resource outcomes exist. Requisition externalities cross to the civilian
economy through an idempotent typed saga; force code cannot directly mutate
population welfare, cooperation, harvest inputs, or property.

The runnable `canwu-economy-reference` vertical slice connects seasonal
harvest, protected seed stock, civilian relief, force supply, route closure,
transport custody, consumption, requisition, and next-season effects. Its first
balance profile is explicitly synthetic. Historical Ming production and the
Hanyang-Daye-Pingxiang industrial chain are source-cited model cards in
`canwu-economy-reference-content`, so games can replace assumptions without
changing engine code.

Local scarcity is a detached, holder-relative projection over bounded evidence.
Price pressure is produced only when the same scope and interval has qualifying
executed, quoted, administered, or contracted price evidence. Neither
projection creates money, transfers ownership, settles trade, or claims a full
market simulation.

## Systems and plugins

Population, agriculture, trade, taxation, bureaucracy, military logistics,
diplomacy, migration, disease, and climate should remain separately testable
plugins. The core may standardize broadly shared primitives only after at least
two concrete systems need them.

The first generic technology implementation is the published
`canwu-technology` domain extension. It demonstrates that invention and
diffusion can be represented without a universal unlock tree: immutable
technique revisions are tested through evidence-bearing attempts, qualified
for particular operations at particular sites, installed, evaluated for a
specific use, and adopted by an authorized holder. Claims, observations,
capability, implementation, adoption, and transmission remain orthogonal.
Papermaking, woodblock printing, movable type, gunpowder, and steam engines are
cross-validation data profiles, never solver branches. Since 0.13.0, a
practice transmission may cite an external source, an initial-scenario content
record with a declared reliability, for a teacher who exists outside the
simulated world; the destination then opens the opportunity.

Detailed historical interpretation remains optional. The three
`canwu-history-research` plugins record bounded assessments of sources,
practice, and production archaeology without changing base simulation truth.
Games can omit all three, select one, or enable the suite. Promotion of any
technology or research concept into the kernel still requires a second
independent domain consumer and a separate compatibility decision.

The current home-computer envelope is deliberately paced. Recorded component
evidence at 100 sites supports turn-based play, while the 500-site pressure
profile is suitable for campaign turns or offline analysis, not immediate
interaction. The measurement used an 8-core, 32-GiB machine and is not a
whole-game 4-core/8-GiB certification. Future delta transactions and
incremental validation may raise that ceiling, but historical fidelity plugins
are not a substitute for those kernel improvements.

The first reference implementation of population-scale social diffusion is the
published `canwu-society` **social diffusion simulation module**.
Architecturally, it is a **domain extension** built on Canwu's
public engine contracts. It keeps cohort distributions, influence
edges, organization topology, institutional alignment, policy pressure,
transition remainders, mobilization candidates, and actor estimates outside the
kernel. Historical labels and meanings remain downstream data. It is evidence
for the plugin/domain-record/decision/knowledge contracts, not a declaration
that its current types are stable public Canwu primitives. Since 0.13.0 a
policy pressure can record its issuer and decision version, and a cohort can be
rebased to a cited external stock record, such as a population owned by
another domain, with deterministic integer re-proportioning. Rebase and
lifecycle-delta packets are queued at admission and applied at the next
society settlement, so the society plugin stays the only writer of its state.
Since 0.15.0 the host chooses the cadence category on which society settles
(`Daily` by default), a settlement that changes nothing writes nothing, and an
institution can revise, within its alignment's cohorts, the policy pressure it
issued and the activity and reach of influence edges and organization nodes.
Since 0.16.0 the host also chooses how a settlement checks the transfers due
at it (every transfer against the state the period's issuers could see, the
default, or one by one against the state the earlier transfers left), the
society queue is a head record and one batch record per admitting boundary,
and a packet that finds the queue full is a recorded outcome, not a drop.
Since 0.18.0 a settlement writes the root once with its derived views
materialized, the host may bound the cohort exchange ledger to the latest
settlement's outcomes, organization relation kinds may be bounded by a
vocabulary, and the society holds intergroup relations (directed, typed
relations between two cohort classes in a region) in their own record,
revised by a public packet and read by the host, which models their causes
and effects above the engine.

Promotion from this domain extension into core requires an independently
implemented second domain system needing the same primitive, evidence that the
abstraction is not specific to belief or religion, and a separate compatibility and
migration decision. Until then, `canwu-api` must not depend on or re-export
`canwu-society`.

The next usability layer is the published `canwu-culture` authoring
extension. It compiles versioned culture definitions into bounded execution
plans above `canwu-society`, so a content author can define targets, cohorts,
channels, transitions, institutions, and cross-extension effects without
hand-building runtime indexes. The current crate provides the compiler,
society adapter, dirty-set API, lifecycle index, tombstones, explicit
reactivation, complete state hydration, compiled effect cadence, and atomic
combined runtime/society lifecycle synchronization. `CultureBoundaryPlugin`
adds in-engine Monthly settlement with exposure ingress, next-boundary signal
batches, and society lifecycle deltas applied by the society plugin; incremental
society aggregation/projection settlement remains follow-up work. The plan is
externally immutable for a run revision and carries its content hash and
cardinality budgets.

Culture targets have an explicit `Active`, `Dormant`, or `Retired` lifecycle.
A target with no engaged population may become `Dormant` after a configured
quiet window and leave the culture hot/dirty indexes; an explicit society sync
also stops its compiled culture transition rules. Continued dormancy may produce a `Retired`
tombstone. Society synchronization then removes target-scoped dynamic
distributions, derived state, and signal inputs while preserving historical
references. Only an explicit reactivation may create a new target generation.
The complete runtime state is snapshot-compatible; with `CulturePlugin` the
host drives boundary/replay integration, and with `CultureBoundaryPlugin` the
engine does.
This is a hot-state optimization, not historical deletion. Since 0.18.0 the
law extension also settles routine justice in aggregate: a plan may declare
a caseload profile, and a host reports intake, resolutions, and review flows
per jurisdiction and period into bounded aggregate caseload records with a
clearance rate, beside the proceedings it follows one by one.

The complete authoring, incremental settlement, lifecycle, and benchmark
contract is specified in the [culture authoring SDK and lifecycle design](proposals/culture-authoring-sdk-and-lifecycle.md).

Legal institutionalization is implemented as the downstream `canwu-law`
extension. It
consumes admitted social evidence and materializes holder-bound decision outbox
items. A three-stage host adapter durably prepares the revision, enqueues and
settles controller-bound `DecisionTicket` options, then acknowledges exact
accepted outcomes and ticket bindings from the persistent decision journal.
An authorized command writes only a pending legal intent, and a later canonical
law boundary atomically commits the affected legal shards, including immutable
source and law versions plus the stable rule. Legal validity, knowledge,
applicability, enforcement, and compliance remain separate.
The [legal institutionalization framework](proposals/legal-institutionalization-framework.md)
defines this boundary and the retention of enacted law after culture retirement.
The generic crate covers compilation, institutional procedure, authorized
pending intents, immutable sources and law versions, scheduled operations,
cases, findings, rulings, applicability, succession, and sparse retirement
indexes. The crate provides typed `LegalMutation` ingress, deterministic outbox
dispatch through the public decision API, indexed wake/expiry work, and actor
contexts derived through bounded holder knowledge queries. The plugin owns
atomic sharded persistence and authenticated archive placement; the application owns orchestration and all
concrete election, administration, justice, and
enforcement systems. Since 0.13.0, procedure stages can weigh seats, require a
number of unit blocks with a deterministic status-quo or casting-seat
tie-break, and run advisory consultation stages whose ballots are recorded but
never counted; seat weights, blocks, and the tie-break choice are content.

### Reference content and starter kits

Canwu should ship or maintain a first-party collection of reference content
packs, reference integrations, and starter kits above the generic domain
extensions. This is a usability layer for engine users, not a promotion of
historical content into the kernel.

Reference content packs provide versioned, namespaced, serializable definitions
such as technology families, process variants, social targets, scenario seeds,
localization, balance profiles, and provenance. Reference integrations provide
small public-API implementations that map those definitions to a world,
production, information, or society model. Starter kits compose both into a
runnable host application with a complete vertical slice.

The collection is expected to grow. A pack must be usable with more than one
compatible integration, and an integration must be replaceable without
rewriting the pack. Packs and integrations remain downstream packages, with
independent versions and content hashes recorded in the scenario/run manifest.
The runtime must consume validated materialized data and registered handlers;
it must never read an unverified external content file during settlement.

The first-party acceptance bar is higher than an API snippet: every starter kit
must use only the supported public API, exercise authoritative commands and
boundaries, expose actor-relative reads where relevant, and prove save/load,
fork, and exact replay. It is reference code and content that users can copy or
replace, not a privileged compatibility path.

The first complete implementation is documented as the
[Ming fiscal case](ming-fiscal-case.md): `canwu-fiscal` owns
generic procedure, `canwu-ming-fiscal` owns source-cited longitudinal content,
and `canwu-ming-fiscal-reference` composes three runnable starts with the
reference world. Resource truth remains in host resource and logistics domains;
fiscal completion is admitted only through exact external record-version
evidence. Since 0.12.0 a fiscal authority binding may also name an acting actor
next to its standing authorized actor. The acting actor is admitted only while
the binding's authority basis, an exact application record version of a
declared kind, is still current, and settlement checks it again; appointment,
delegation, and their records remain application content. Since 0.15.0 a
settled rebind replaces a binding's actors and basis at runtime, a separate
audit binding admits an outside auditor for audit findings only, several
fiscal actions settle in one boundary in admission order, and an observer's
report is published as a summary and parts so that only what changed is
republished. Since 0.16.0 the fiscal state is partitioned into records (a
root, offices, one scope ledger per scope binding with one book per hot
accounting cycle and, since 0.25.0, eight settled buckets per scope for the
requests its receipts have fulfilled, jurisdictions, observers, a directory, index pages, and a
report queue) so that a boundary reads and writes only the records its
packets name; actions arrive in batches, each against its target's own
revision; closed cycles leave the hot records through an archive with the
resource archive's lookup index; an institution's appointment policy says who
nominates, appoints, and petitions for the removal of its auditors; a
government holds reports with no actor; since 0.17.0 an observer's report
has a cadence (on change, or at aligned interval times) and a granularity
(scope rows, or one row per institution and mechanism), the report system
publishes within its share of the engine's publication budget, superseded
report records are cleared at publication unless the host keeps them, and
parked holders are re-checked in rotation; and no fiscal packet fails a
boundary. Since 0.18.0 the host archive helpers read only the records a
commit needs and take the sealed cut from the run itself, so a sealing host
seals at each save, and a report part is encoded compactly. The lifetime
caps of 0.15.0 are gone: a run is bounded by its hot cycles and record byte
budgets, not by how long it has run. Since 0.23.0, a batch set settles a
person's batches for several offices in one round, and one aggregated
evidence record settles one receipt in each scope it names.

## Debug client

The first-party client remains a reference consumer. It should prioritize world
inspection, deterministic controls, schema-driven fields, event provenance, and
debug commands. Production map rendering and game interaction belong in adapter
projects such as `canwu-bevy`, `canwu-unity`, `canwu-godot`, and `canwu-web`.
