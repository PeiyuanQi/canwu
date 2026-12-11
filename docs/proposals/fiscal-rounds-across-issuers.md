# Fiscal Rounds Across Issuers

Status: proposed for 0.31.0 (package G-121, branch `fix/g121`; fix pass 1
folded in). It closes downstream gap G-121 (`canwu-fiscal` with `canwu-sim`
host decisions). In `canwu-sim` it changes the enqueue-time revision check
for decisions due now, makes every decision that carries a nested command
take one revision even when refused, and gives a revision mismatch that
arose in the admitting boundary a reason naming its cause; snapshot
validation mirrors both. `canwu-api` re-exports one constant and gains
rustdoc; `canwu-fiscal` gains one fixture,
`crates/extensions/canwu-fiscal/tests/fiscal_rounds_across_issuers.rs`, and
no source change. CM Design accepted (B) and the constant two boundaries
an instant on 2026-12-10.

## Problem

The row, quoted:

> **Contract:** a fiscal round that batches bindings across issuers, or
> several host decisions with nested commands sharing one boundary, each
> keeping its own authority and expected revision. **Acceptance (Canwu
> test):** N issuers' requests on one instant settle in one boundary with the
> same ledger revisions and digests as N boundaries.

Verified in the 0.30.0 source:

- A fiscal command has one issuer. Fiscal admission resolves a role only
  from that issuer, or from the validated decision it rides on
  (`authority_role`, `issuing_actor` in `canwu-fiscal` `plugin.rs`). A
  `FiscalActionBatchSet` therefore covers the offices of one issuer: an
  institution decision covers its own institution, a decision in a person's
  own name covers that person's offices.
- A host whose issuers decide through decisions (a declared run refuses
  `Issuer::Actor`, and fiscal accepts an AI or human issuer only with a
  validated decision) sends one decision with a nested command per issuer.
  `enqueue_decision` refused any request whose `expected_revision` was not
  the run's revision at that moment (`canwu-sim` `runtime/decision.rs`).
  Admission then requires the exact revision again, and every command
  attempt a boundary records advances the revision by one. So the second
  issuer's decision could not be queued until the first had been admitted:
  N issuers at one instant took N admitting boundaries plus one settling
  boundary, where one issuer takes two.
- Tracked commands never had that enqueue-time check: `enqueue_command`
  queues a request at any expected revision, and a host that queues several
  for one instant names consecutive revisions, so one boundary admits all of
  them (the fiscal fixtures' `enqueue_requests` does this; so does
  `canwu-api` `tests/seat_rebinding.rs`). Only decision ingress lacked it.

## Contract

`enqueue_decision` (on `Simulation`, `Canwu`, and `CompactedCanwu`) queues a
request whose `expected_revision` is the current revision, or, for a
decision due now (`due_at` is the run's time), any revision ahead of it. It
refuses, queuing nothing, a revision behind, and one ahead for a later
instant (`SimulationRevisionConflict`): boundaries the host did not decide
on could reach it before the decision is due.

- Admission still requires the exact expected revision, and the nested
  command must carry the same revision. Any other is recorded as a rejected
  decision attempt (`SimulationRevisionConflict`), never a failed boundary.
  When the mismatch arose in the admitting boundary (the expected revision
  is at or after the revision the boundary began at), the message carries
  `DECISION_REVISION_MISALIGNED` ("misaligned in this boundary") and names
  the cause: `revision <e> was taken by command attempt <id>`, or
  `<k> steps came before it, not <j>` when the chain is ahead of the run. A
  revision an earlier boundary passed keeps the plain message.
- Option (b): every decision that carries a nested command takes exactly one
  revision, accepted or refused. A refused one (any decision-level refusal:
  revision, entities, availability, ticket, controller, policy, option,
  nested-command mismatch) records its nested command as a rejected command
  attempt. Its error is the first the command's own ingress checks give
  (authority, run policy and revision, time), as snapshot validation
  re-derives it, and otherwise the decision's refusal as an expected command
  rejection: `IssuerUnavailable` for an unavailable issuer or decision
  maker, `InvalidAuthority` otherwise (the command has no validated
  decision; a revision refusal never gets here, since the command's own
  revision check refuses it first), with the message
  `decision request <id> was refused before its command: <reason>`. The
  command never runs. The runtime keeps one guard: a nested command whose
  request ID is already in use (`CommandRequestConflict`) would record
  nothing, since its ID cannot carry a second attempt. That cannot arise:
  enqueue and boundary generation refuse an ID in use, and snapshot
  validation refuses duplicate IDs; validation therefore requires the
  attempt of every refused decision with a command.
- Every command attempt a boundary records advances the revision by one, and
  so does every completed boundary.

Counting (what the k-th decision of an instant must name): the boundary at
the current instant starts at the run's revision `R`. Before the k-th
decision come every tracked command due at that instant, whenever it was
queued (class `Command` is admitted before class `Decision`), and every
decision ahead of it in (priority, queue order), host-queued or
boundary-generated, that carries a nested command. A host should queue the
whole chain at one priority and count the instant's tracked commands first:
with `m` tracked commands due now, the decisions name `R + m` to
`R + m + N - 1`, each with its nested command at the same revision. One
boundary admits all N decisions and their commands, each under its own
controller, authority, and ticket; the next boundary at the same instant
settles every queued fiscal batch, in queue order, each entry against its
target's revision when that boundary began. That is two boundaries for the
instant whatever N is.

A step the host did not count (a tracked command or a generated decision
with a command it did not know of) shifts the whole chain: the first
decision's revision is taken by that step, each refused decision's command
takes the next, and so every decision of the chain is refused with the
misalignment reason and none of their commands runs. The chain fails
closed. To resend, the host queues each decision again next boundary with a
new decision request ID, a new nested command request ID, and the
resolution's `command_request_id` naming the new command request, at
revisions counted afresh.

Canonical order: the order the decisions are queued in, as the ingress
queue orders them (due time, class, priority, issue time, ingress ID): for
one instant and one priority, the order of the `enqueue_decision` calls.

Refusals:

| Case | Where it is recorded | The chain after it |
| --- | --- | --- |
| A batch fiscal admission refuses (authority, binding, unknown or expired revision, bounds) | a rejected command attempt of that decision's nested command | admitted: the attempt took its revision |
| An entry stale at settlement (its target changed since its issuer looked) | a `Rejected` outcome and `canwu.fiscal.action_settled.v1` event | settles |
| A decision refused before its command (ticket, controller, availability, nested-command mismatch) | a rejected decision attempt, and its nested command as a rejected command attempt | admitted: the command attempt took its revision |
| A step the chain did not count, at its instant | each decision a rejected attempt (`SimulationRevisionConflict`, misalignment reason naming the cause), each nested command a rejected command attempt | fails closed: nothing of the chain runs; resend next boundary with fresh IDs |

## Decision: alternative (B), sim-level

The brief offered (A) a fiscal-level round carrying several issuers'
batches, or (B) several host decisions with nested commands in one boundary.
(B) is taken, in its smallest form.

(A) cannot keep each issuer's own authority. A command has one issuer and
one authority envelope; fiscal admits a role only from that issuer or its
validated decision. A round carrying N issuers' batches in one command must
take N - 1 of those issuers on the host's word (a per-batch issuer claim the
kernel never validated), or invent a delegation between controllers. Either
widens fiscal's authority rule well past the 0.23.0 own-name rule, against
the row's "each keeping its own authority". It would also need a new
command, payload, admission path, and plugin identity in `canwu-fiscal`,
next to package G-124's changes to the same functions.

(B) as taken changes no persisted shape and no fiscal code. Each issuer
keeps its own decision, controller, ticket, trace, and nested command,
admitted and authorized exactly as before. A host may queue a decision due
now before the earlier commands of the instant have been admitted, as it
already may a tracked command; a refused decision with a command takes its
revision, so a refusal does not knock out the rest of its chain.

Decisions (CM Design, 2026-12-10):

- (B) over (A), as above.
- The row's "settle in one boundary" is read as a constant two boundaries an
  instant (one admitting, one settling), with the same ledger revisions and
  digests as N rounds; CM restated the acceptance that way. Bench
  expectation: CM's follow-on boundaries fall by N - 1 per instant, from
  N + 1 to 2, not to one.
- Option (b) with the due-instant restriction, and the misalignment reason
  as a structured message detail (below). CM holds its own commands for the
  chain's instant until the chain settles, and resends a failed-closed chain
  next boundary with fresh IDs.

Misalignment reason: a structured message detail, not a new
`DecisionAttemptErrorCode` variant. The code stays
`SimulationRevisionConflict`, so every host that matches on it still does,
and no persisted enum gains a variant; the detail is a fixed marker
(`canwu_api::DECISION_REVISION_MISALIGNED`) followed by the cause, and
snapshot validation re-derives the whole message.

Rejected alternatives:

- **A decision group** (one ingress item holding N decisions, each checked
  against the revision when the group began): a new ingress payload, new
  snapshot validation of the admission chronology, and a weaker revision
  guard for each member. The chain gives the same boundary count with none
  of that.
- **Checking decisions against the boundary's starting revision**: weakens
  the guard for every host, including those that rely on a stale decision
  being refused.
- **Accepting a refused decision's cascade** (option (a)): a refused
  decision left every later decision of its chain a revision short, so one
  refusal knocked out the rest of the instant's round, and a misaligned
  chain could line up again after an uncounted step and apply against a
  state the host did not mean. Replaced by (b) in fix pass 1.

## Persistence and replay

- No snapshot, journal, checkpoint, continuation, paged-envelope, or fiscal
  format number moves, and no persisted type changes shape.
  `DecisionIngressRequest` is unchanged; a queued request ahead of the
  revision is an ordinary queued decision ingress. A refused decision's
  command is an ordinary rejected `CommandAttemptRecord`, and the
  misalignment reason is message text in the existing rejected decision
  attempt. Runs with a decision refused before its command now record one
  more command attempt and revision than a 0.30.0 run did; under the
  same-version rule nothing older is loaded.
- Snapshot validation mirrors the new admission: `reconstruct_decision_ingress`
  re-derives the misalignment message from the boundary's starting revision
  and its `admitted_attempts`, requires a refused decision's rejected command
  attempt (except for `CommandRequestConflict`, which it never derives) and
  advances the revision for it; the command journal check requires that
  attempt's error to be the decision's refusal whenever the command's own
  ingress checks pass. The boundary admission check takes a decision's
  nested-command expectation from the command journal, which a decision
  archive never touches, using the resident decision attempt only as a
  cross-check, so a run whose decision attempts were archived restores
  (before, an accepted one failed through `snapshot_with_segments`); it also
  removes a non-accepted decision with a command from its rebuilt pending
  queue (before, a later boundary in such a snapshot failed validation).
- A run saved with a queued chain restores and settles it as the unsaved run
  does, from a snapshot and from a continuation checkpoint (fixture: the
  restored run's snapshot, and the continued run's checkpoint hash and
  ledgers, after the round equal the original's).
- Exact replay re-queues each decision at the point it was queued, at the
  same revision, so it now accepts what the original accepted
  (`Fixture::assert_restore_and_replay` in both tests).
- Fiscal plugin: no change, so its version and semantic hash stay where
  G-124 puts them; this package needs no fiscal bump on top of G-124's.
- A 0.30.0 save is not loaded (same version only); nothing is migrated.

## Against N boundaries

The fiscal records the one round leaves equal those of N rounds, one per
issuer in the same order at the same instant, when the issuers' entries
touch disjoint targets (as in CM's shipped seed, one office per issuer):
every scope ledger's revision
and its whole record (digest), every office, every jurisdiction, and the
settled-action events. Fiscal records carry no command, ingress, or boundary
identity, and each entry is checked against its target's revision when its
settling boundary began, which for N rounds is the revision its issuer saw.

What differs, as it must: the run's revision numbers, the boundary records
and which boundary admitted each decision and command, the ingress order of
the settlement packets, the report system's runs (one instead of N + 1), and every
boundary-level digest and checkpoint hash.

## Known limits

- A step the host did not count fails the whole chain closed (see
  Contract); the chain's issuers lose the instant's round and are resent
  next boundary with fresh IDs.
- Two issuers whose entries touch one target at one instant are not
  claimed equal to N rounds and are not tested: in one round each entry is
  checked against the target's revision when the settling boundary began,
  so an overwrite after another is rejected as stale (`STALE_OVERWRITE`),
  where in N rounds, deciding after the first had settled, it may apply.
  The equality is stated and tested for disjoint targets only.
- The host must count (see Contract): every tracked command due at the
  instant, and every decision with a nested command ahead in the chain.
- The fiscal per-boundary limits (65,536 applied actions, 64 per record,
  65,536 ledger writes) now apply to all N issuers' batches together, as
  they do to the batches of tracked commands admitted in one boundary.

## Acceptance mapping

| Row | Evidence |
| --- | --- |
| N issuers' requests on one instant settle in one boundary | `four_issuers_decisions_settle_in_one_boundary_as_in_four_rounds`: four offices, four controllers, one boundary admits the four decisions, the next settles the four batches at the same instant |
| with the same ledger revisions and digests as N boundaries | the same test compares every ledger's revision and a canonical digest of its record, every office and jurisdiction, and the settled-action events with four rounds |
| each keeping its own authority | each decision is resolved by its own controller and its command admitted under its own institution authority; `a_refused_issuer_is_recorded_and_the_others_settle` refuses one issuer's batch on authority |
| and expected revision | each decision names its own revision; the refused batch's attempt keeps the chain; a stale entry is a rejected outcome; the others settle |
| a decision refused at the decision level (R1, option (b)) | `a_decision_refused_before_its_command_takes_its_revision_and_the_others_settle`: the granary resolves at a ticket version it does not have; its command is a rejected attempt at its revision; the other three settle with the same ledgers, digests, offices, jurisdictions, and settled actions as four rounds |
| a misaligned chain fails closed (R1) | `a_misaligned_chain_applies_nothing`: a tracked command due at the instant, uncounted, takes the first revision; every decision is refused with the misalignment reason and no office's ledger changes |
| the cascade test, reworded for (b) (fix item 2, R4) | `a_misaligned_chain_names_its_cause_and_a_resend_settles`: each rejection names the attempt that took its revision (the uncounted step, then each refused decision's command); resent next boundary with fresh decision and command request IDs, all four settle |
| save, restore, replay | a queued chain restores and settles identically from a snapshot and from a continuation checkpoint (`four_issuers_...`); every test restores and replays exactly |
