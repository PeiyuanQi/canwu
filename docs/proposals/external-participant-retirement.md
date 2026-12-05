# External Participant Retirement

Status: built on branch `fix/e50` (engine finding E-50, review O1 of
[resource live root split](resource-live-root-split.md)), with the fix round
of the two reviews (API and protocol) applied. The owner accepted choices (a)
and (c) below and decided (b) on 2026-11-30: no archive-slot reservation;
an ending happens on time and its record waits in a queue for archive room
(fix round 4, see "Room"); fix round 5 applied the queue reviews (no
participant reserves anything, completion is an ending, two back-pressure
rules); fix round 6 applied the orchestrator's reading of (b),
back-pressure at entry only (no step of a granted participant waits for
room; completed participants awaiting reports reserve nothing; an outcome
bound derived from the participant bound; no order rule in the queue). The
durable tests are written and compile; four were run in fix round 3, and
none written since has been run. Source references in "Problem" are to the 0.27.0 tree this branch
started from (`crates/extensions/canwu-resource/src`).

## Problem

`ExternalCompletionParticipantBookV1` (`lease.rs`) keeps the resource
plugin's side of a completion lease another plugin coordinates: one
`ExternalCompletionParticipantGrantV1` per acquisition. It has two maps:

- `grants`, which `grant_in` bounds: a new participant is refused with
  `limit_exceeded` once `grants.len() >= MAX_PENDING_LEASE_ACQUISITIONS_GLOBAL`
  (1,024);
- `terminal_grants`, which only `complete` filled. A completed participant
  becomes a hot archive candidate once its report reservations settle, and a
  host archive commit moves it to the content-addressed archive.

A participant that ends without completing, released (`release`), expired
(`expire`) or rejected (`reject_prepare`, the prepare of a participant whose
exact target moved), changed state in place and stayed in `grants` for the
rest of the run. It held no units and no locks, but it counted against the
1,024 bound. A run whose coordinators give up, or let expire, 1,024
participants in total therefore refuses every later participant, for good.
The production and force-supply coordinators both expire participants in
normal play (a preactivation window of 8 boundaries), so a long campaign
reaches the bound. The ended participants also stayed in the live root,
which every resource boundary decodes, validates, and writes whole.

Coordinators read their participant's end from the live root:
`canwu-production` validates `AcknowledgeParticipantReleased` (also used for
an expiry) against `ResourceRuntimeRecord::external_completion_participants
.grants` of the cited resource source, and `canwu-force-supply-reference`'s
`validate_completion_participant_source` does the same for
`AcknowledgeExternalParticipant`. So simply deleting an ended participant
would break an acknowledgement its coordinator still owes.

## Options

1. **Delete an ended participant at once.** Smallest change, but the
   coordinator's owed acknowledgement would then fail, and a late release
   or a replayed packet could no longer be told from a forged one.
   Rejected.
2. **A new acknowledgement-driven prune operation**: the coordinator, after
   recording the end, sends a resource operation that deletes the
   participant. Needs a new operation in the wire protocol, an ordering
   rule per coordinator, and leaves the cap reachable by a coordinator that
   never sends it (a crashed or retired plugin). Rejected.
3. **A time-based sweep** (delete N boundaries after the end). Needs a new
   expiry index and a choice of N that every coordinator must beat; an
   acknowledgement after N would still fail. Rejected.
4. **Retire it through the existing terminal archive, as a completed
   participant already is** (chosen). No new operation; the record stays
   authoritative and readable for any later acknowledgement.

## Decision

### An ended participant leaves the live participants in the operation that ends it

`release`, `expire`, and `reject_prepare` now move the participant from
`grants` to `terminal_grants` (`ExternalCompletionParticipantBookV1::
retire_ended`) after freeing its units and locks and removing its expiry
entry. The runtime (`apply_external_completion_participant`) then clears
its report reservation and marks it archive-ready at once
(`mark_external_participant_archive_ready`), so it joins the archive queue
in the same operation and becomes a hot archive candidate as room allows
(see "Room"). A host archive commit then moves it to the archive exactly as
it moves a completed participant. `grants` now holds
only live participants (held, prepared, consumed), so the 1,024 bound
counts live work only.

### Reads of an ended participant

- `participant(acq)` (existing) reads live, then terminal (waiting or hot).
- New `ended_without_completion(acq)`: a terminal participant that is not
  `Completed`.
- New `live_or_ended(acq)`, crate-private: live, else ended without
  completing (a completed participant is left out, as it was never in
  `grants`). Every resource reader that used to find an ended participant in
  `grants` and refuse it by state now uses this, so its refusal code and
  message are unchanged: the prepare, release, and consume authorizations in
  `validate_completion_ingress`, the runtime's prepare lookup (so a late
  prepare of an ended, still-hot participant stays a `VersionConflict`, not
  `NotFound`), the consume and credit external-participant checks,
  `validate_consumed_external_completion_certificate`, the granted
  allocation's lease-holder lookup, `external_locked_production_source`, the
  production output batch's participant lookup, and the adapter certificate
  lookup. Code outside the crate reads `participant` or
  `ended_without_completion`.
- New public resolver `canwu_resource::external_completion_participant_in_view
  (view, acquisition) -> Result<Option<ExternalCompletionParticipantGrantV1>,
  CanwuError>`: the live root, then the participant's hot terminal bucket,
  then (when the archive head has a directory root) the archive through the
  view's plugin archive provider. The caller declares the live root's read
  and `resource_hot_terminal_state_key()`; archive objects need no
  declaration. Every archive lookup error, and an archived record whose
  payload is not a participant, is `InvalidArchive`, which both coordinators
  treat as a failed boundary (production's `fails_boundary` includes it;
  force-supply's `expected_domain_rejection` leaves it out), never a
  refusal: state must not depend on whether the host's store served an
  object. The rustdoc says an `Err` means the boundary must fail.
- New host reader `canwu_resource::resource_external_completion_participant
  (run, store, acquisition)`: the same three places from either run handle,
  with the host's resource archive store. A host that passes a participant's
  end back to production (`AcknowledgeParticipantReleased` carrying the
  ended grant) reads it here, since `grants` no longer holds it.
- In a debug build the resource plugin settles each boundary twice and
  replays the first settlement's archive reads in the second through a
  thread-local recorder. A drop guard (`archive_reads::session`) now clears
  that recorder on every exit, so an error between the two settlements no
  longer leaves replayed reads behind for the public resolver, or any other
  archive read, on the same thread.

### Book operations on an ended participant

- `release` of an ended participant: a revision mismatch is still
  `VersionConflict`; otherwise it returns the participant unchanged (the
  E-67 no-op).
- `prepare`, `reject_prepare`, and `consume` of an ended participant return
  the same `VersionConflict` messages as before. The runtime sends a late
  prepare of an ended participant to `prepare` without checking its targets,
  so it records `prepare`'s refusal whether or not the targets still attach
  (0.27.0 sent it to `reject_prepare` when they did not); the guard in
  `reject_prepare` stays as a defence.
- `complete` of an ended participant: another operation key is
  `IdempotencyConflict` ("names another operation"); the same key is
  `InvalidLifecycle` ("requires a consumed grant"). A completed one keeps
  its idempotent path: the same key returns it (`Ok`), another key is
  `IdempotencyConflict`. The runtime marks a participant for the archive,
  or sets its reports' head requirement, only in the step that ended it
  (it was in `grants` before the step), so a `CompleteExternalParticipant`
  after a resource `Consume` completed the participant under the same key
  is an applied no-op that adds no second record (fix round 7).
- `grant` of an acquisition that has ended now answers as for a completed
  one: `IdempotencyConflict` "external completion acquisition is already
  terminal". 0.27.0 found the ended participant in `grants` and returned it
  for an identical request (or "reused with changed participant data"). Only
  a direct `ResourceState::apply_operation` reaches this: the plugin's
  ingress answers a resent grant by its operation key first. An ended
  participant's grant id may be reused, as E-69 allowed.

### Room: back-pressure at entry only; records queue (owner decision (b), 2026-11-30)

A hot archive candidate takes one slot of `max_archive_candidates` (256 by
default). The owner decided (b) on 2026-11-30: participants end exactly when
due, their records wait in an archive queue when the room is full, and
nothing is held in reserve. The orchestrator applies it as **back-pressure at
entry only** (fix round 6): a new participant's grant is the one participant
operation measured for room, and the only one back-pressure skips; once a
participant is granted, none of its steps waits for room. Only local leases
reserve room: `reserved_terminal_archive_slots` and
`reserved_hot_outcome_slots` both count the recipe receipts (at most 16) of
every active local lease. A completed participant awaiting reports reserves
nothing (fix round 6; round 5 still counted a candidate slot for it, which
let pending reports outgrow the room and keep every observation head out).

**Steps of a granted participant.** A prepare, a
`ConsumeExternalParticipant`, a `CompleteExternalParticipant`, a release,
an expiry that ends live participants, a rejected prepare, and a late or
no-op step on an ended participant whose record is still in the live root,
awaiting its reports or waiting in the queue (applied or refused), are not
measured against the candidate or hot-outcome room. A step
that ends a participant moves it to `terminal_grants`, releases its units
and locks, and clears or keeps its report reservation, in that step. The
step's outcome and the record of each participant it ends join the queue.
Only the state byte cap (`root_limit`) can still skip such a step. Prepare
and `ConsumeExternalParticipant` add no other record: the certificate lives
in the participant's record in the book (`ExternalCompletionParticipantGrantV1`
`certificate`), and neither writes a receipt. So a coordinator's consume
during a backlog applies at once, and the participant leaves `expiry_due`
instead of expiring while the host archives. A step naming a participant
the root no longer holds (archived, or never granted) is ordinary work. The
plugin's ingress skips a release, prepare or consume of one first
(`failed_settlement_checks`). A completion has no such ingress check, so a
late `CompleteExternalParticipant` after the participant's record was
archived is a recorded `not_found` refusal that spends its key. A
coordinator that sends a consume and then a completion (as the economy
reference does with recipes that reserve no reports) can meet this if an
archive commit lands between the two steps; in 0.27.0 that completion was
always applied, because the participant never left the root. So is a late
step on a participant whose record is already a hot archive candidate (fix
round 7): it is measured for room and skipped, or deferred when a plugin
scheduled it, while records wait. Such a step is an applied no-op or a
refusal, so waiting loses nothing; and the outcome bound need not count hot
participants, which the live root holds detached (round 6 counted them,
so the live root and the whole root decided a grant differently).

**Ordinary work.** A resource `Consume` that completes a participant stays
ordinary work: it also adds a consumption, a fulfillment, and possibly a
demand closure, which cannot wait in the queue (only participant and
outcome keys may, and the live and bucket split depends on that). A
third-party coordinator whose recipes reserve no reports and that completes
its participant through that `Consume` takes this path, and may be skipped
or deferred for room like any other work; production never does, since its
recipes always reserve reports. Other work a participant's certificate
covers (a production output batch's credits) is ordinary work too. Ordinary
work never takes room a local lease reserved. Work a local lease certifies
is measured against the budgets only, since it draws on its own
reservation; with pending reports no longer reserving, this is no longer a
side change but the plain rule.

**The queue.** `mark_external_participant_archive_ready` takes the next
terminal sequence for the participant's record and puts it in
`ResourceState::terminal_archive_waiting` (sequence to
`ResourceTerminalRecordKeyV1`). A participant step's own outcome waits there
too, under its outcome sequence. No order between an outcome and a
participant's record is required: a release, an expiry, or a rejected
prepare marks its participants before its outcome takes a sequence, while a
completion that reserves reports queues its outcome first and its
participant's record when the last report settles or is given up, and a
late step queues its outcome after its participant's record. (Fix round 5
required each waiting outcome to precede no participant it ended; a
completion with reports at a backlog broke it, and the rule was dropped.) A
waiting record stays in the live root (`terminal_grants` and `outcomes`), so
`participant()`, `live_or_ended`, `ended_without_completion`,
`external_completion_participant_in_view`, the host reader
`resource_external_completion_participant`, production's and force-supply's
acknowledgements, and the late-step paths find it exactly as they find a
hot one; a late prepare still records `version_conflict`. A waiting record is
not a hot terminal record.

**Promotion.** `promote_waiting_terminal_records` moves the oldest waiting
record into the hot candidates under the same sequence while
`hot + 1 + reserved slots <= max_archive_candidates` (and, for an outcome,
`hot outcomes + 1 + reserved hot outcome slots <= max_operation_outcomes`),
and stops at the first that does not fit, so the order never changes and
the room reserved for local leases stays free. It runs after every applied
measured operation and every participant step (refused ones included, so a
refused step's outcome takes a free slot at once when nothing older waits),
after a production output batch, after report settlement, at the end of an
expiry tick, and after an applied archive commit. Because it fills every
slot that frees, all work that needs a free slot is skipped as
`archive_backlog` (or deferred, when a plugin scheduled it and it can wait)
while records wait; the host should archive until the queue is empty. One
tick that ends 1,000 participants queues 1,001 records; at 256 candidates
one commit promotes at most 255 beside its receipt and the reservations, so
the queue clears in about four to five commits. The archived record is the
same `ResourceTerminalArchiveRecordV1` under the same
`ResourceTerminalRecordKeyV1::ExternalCompletionParticipant(acquisition)`
key as before; its `terminal_sequence` is the sequence taken at its end.

**Reports.** A reserved report settles from an observation head at or after
the completion's revision, and `RecordObservation` is ordinary work, skipped
while records wait. It is not kept out for good: completed participants
awaiting reports reserve nothing, new participants stop at the bounds below,
and the granted ones end once each, so the queue drains as the host
archives, and the head then fits. A report has no deadline: the reservation
waits for that head however long it takes, or the report is given up (the
grant has no head at all, or its holder cannot receive knowledge), and the
participant's record joins the queue either way.

**Back-pressure.** Two rules bound the queue, each counting the new
participant:

- participants: `live + completed awaiting a report + waiting participant
  records <= 1,024` (`MAX_PENDING_LEASE_ACQUISITIONS_GLOBAL`);
- outcomes: `waiting outcomes + 5 x (live + completed awaiting a report +
  waiting participant records + 1) <= 5,120` (`MAX_WAITING_RESOURCE_OUTCOMES`,
  which is `MAX_QUEUED_OUTCOMES_PER_EXTERNAL_PARTICIPANT` (5) times the
  participant bound). It counts only what the live root holds, so the live
  root and the whole root decide alike; a participant whose record is a hot
  candidate queues nothing more, since its late steps are ordinary work. A
  participant queues at most five outcomes over its life: its
  prepare, consume, completion, and release each take an operation key its
  acquisition alone derives (`participant-prepare:{acquisition}` and so
  on), and the expiry that ends it is one more; its grant's outcome is
  measured and never queues; a step naming a participant the root no longer
  holds, or one whose record is hot, is ordinary work. A grant fits only
  when nothing waits (while records wait, promotion keeps every ordinary
  slot full, and a grant needs a candidate and an outcome slot), so after a
  grant every outcome that can still queue belongs to a participant counted
  then, and the waiting outcomes stay within 5,120 until the next grant,
  which checks again. With nothing waiting, the rule follows from the
  participant rule; it stays as a defence. Validation checks `waiting outcomes <= 5,120` and fails the
  boundary loudly (`InvalidDefinition`) otherwise; nothing counts on
  outcomes staying under 1,024.

A new participant grant (an acquisition the book does not hold) that would
break either rule is skipped: `archive_backlog` when archive commits alone
make room (they archive the hot ended participants and drain the queue,
which leaves live participants and completed ones awaiting reports, and the
grant fits beside those, and promotion can run: `reserved slots + 2 <=
max_archive_candidates`, and a waiting outcome fits beside the reserved
hot-outcome slots); otherwise `reserved_capacity`, when completed
participants' reports fill the participant bound or local leases reserve
`max_archive_candidates - 1` slots or more, so the queue drains only as
those leases end (no new lease starts while records wait). The skip detail
says which. When the book itself holds 1,024 live participants the grant is
refused with `limit_exceeded` as before. A host that never archives stops
getting new participants; no step of a granted participant stalls. A
plugin-scheduled grant does not occur in this tree (grants are host-sent).

**Bytes.** The participant bound caps the participant bodies in the live
root at 1,024 (some 1.5 MB, the worst case of 1,024 live participants in
0.27.0). The new bytes are the waiting outcomes: at most 5,120 of some 0.7
to 0.9 KB plus their map entries, under 5 MB, against the 256 MiB cap.

**Expiry tick.** A local lease's expiry is still measured. When it does not
fit, the tick records the skip and schedules itself again at the same
instant with `"external_only": true`, which expires due external
participants (and cleans aborting leases) without retrying the local expiry,
so a later external expiry still happens on its own boundary. An applied
archive commit schedules a full tick, which replaces an external-only
successor scheduled in the same boundary, so only one tick chain runs. An external expiry skipped for the byte cap schedules no
successor; the next applied archive commit resumes it.

### Validation

`ExternalCompletionParticipantBookV1::validate`:

- every entry of `grants` is live (held, prepared, consumed); otherwise
  `InvalidDefinition` "an ended external completion participant is still
  among the live ones";
- a `terminal_grants` entry is `Completed` with a certificate, or
  `Released`, `Expired`, or `Rejected` without one; a held, prepared, or
  consumed one is invalid;
- a terminal participant is in no `expiry_due` entry.

`ResourceState::validate` (`validate_terminal_archive_waiting`):

- each waiting sequence is below the next sequence and is not a hot
  candidate's; each waiting key is neither a hot candidate nor waiting twice;
- a waiting `Outcome` key names a root outcome whose sequence is that
  sequence; a waiting `ExternalCompletionParticipant` key names a
  `terminal_grants` entry that is not awaiting a report; no other key kind
  waits;
- the queue is at most `1,024 + 5,120` long (the participant and outcome
  bounds), checked first;
- a waiting outcome is a `CompletionLease` outcome whose key is a
  participant step's (`participant-prepare`, `-consume`, `-complete`,
  `-release`, or `-expire`), either applied with a result that names a
  lease or refused; no order against waiting participants is required
  (see "The queue");
- each `terminal_grants` entry is exactly one of: awaiting a report, a hot
  candidate, or waiting;
- `live + awaiting a report + waiting participant records <= 1,024` and
  `waiting outcomes <= 5,120`, each its own `InvalidDefinition`.

The hot-terminal ledger check subtracts waiting outcomes from the root's
outcomes before comparing them with the attached candidates.

The archived-closure check (`archive.rs`) accepts an ended participant: no
certificate; revision 3 if it was prepared (`activation_deadline_boundary`
set), else 2; a rejected participant was never prepared; a rejection reason
is present unless it expired. The common checks (acquisition, operation key,
owner, canonical targets, recipe, quantity, remainder 0, `exact_evidence ==
[coordinator_source]`, semantic digest) apply to both.

## Protocol changes per coordinator

No new operation and no new ingress kind.

- **`canwu-production`.** `AcknowledgeParticipantReleased` reads the cited
  resource root's live participants first; if the participant is not live,
  it uses the resolver and refuses a `Completed` result, so a completion is
  still acknowledged only by `AcknowledgeParticipantCompleted`, which
  finalizes the execution or project. `AcknowledgeParticipantCompleted`,
  `completion_participant_root`, and `settle_completion_step` use the
  resolver, so a completed participant may now also be read from the
  archive. `acknowledge_participant_terminal` accepts a `Rejected` grant
  whose mirror is `Held`: a rejected participant is acknowledged like a
  released one (0.27.0 could not record it at all).
- **`canwu-force-supply-reference`.** `validate_completion_participant_source`
  reads the live participants, then the resolver, and so can now acknowledge
  a `Completed` resource participant too (0.27.0 read only `grants`, which
  never held one); force's monotonic mirror checks order the
  acknowledgements. `resolve_resource_outcome` reads the participant from
  the attached root (live or hot terminal), then the resolver, like the
  validator, so a participant archived before its outcome is acknowledged
  is still found.
- **`canwu-economy-reference`.** `grain.rs` reads the resource participant
  with `participant()` (live or hot terminal) instead of indexing `grants`,
  so the loop no longer panics if the participant ended (expired, or its
  prepare rejected) between its steps. Its own participant book
  (`economy.rs`, `completion_participants`) keeps every ended participant
  for the run (see "Known limits").

## Persistence, formats, and hashes

- **No persisted format number changes.** `terminal_grants` and the
  `ExternalCompletionParticipant` archive payload already exist.
- **Format addition (fix round 4):** `ResourceState::terminal_archive_waiting`
  (`BTreeMap<u64, ResourceTerminalRecordKeyV1>`), `#[serde(default,
  skip_serializing_if = "BTreeMap::is_empty")]`: omitted while empty, so a
  root with nothing waiting encodes as before and an older root decodes. It
  lives in the live root (continuation, snapshot and restore carry it with
  the root); waiting outcomes declare their evidence in the live root's
  identity evidence.
- **A state with an ended participant in `grants` no longer validates.**
  Only a 0.27.0 state can hold one; strict loading already rejects another
  engine version, so write fresh saves. Neither does a 0.27.0 state holding a
  participant completed by a resource `Consume` with no report reservation,
  which 0.27.0 left in `terminal_grants` as no candidate: each terminal
  participant must now be awaiting a report, hot, or waiting.
- **Plugin semantic hashes change** (the lines are assumed for 0.28.0 and
  must be re-hashed if the release takes another number):
  - `canwu-resource`: `5df028797edaa80121892518219728bda488c4902cf28b6279ccc009c7fc6eb7`
    ("canwu-resource plugin semantic hash 0.28.0: ended external completion
    participants retire to the archive, live participants reserve their
    terminal archive slot"). Fix round 5 changes the line to "canwu-resource
    plugin semantic hash 0.28.0: ended external completion participants
    retire to the archive, endings wait in an archive queue while the
    candidate room is full, participants reserve no room, new participants
    wait at the participant bound", and fix round 6 to "canwu-resource plugin
    semantic hash 0.28.0: ended external completion participants retire to
    the archive, steps of granted participants never wait and their records
    wait in an archive queue while the candidate room is full, participants
    reserve no room, new participants wait at the participant and outcome
    bounds, a local expiry skipped for room leaves external expiries
    running", and fix round 7 to the same line with "steps of participants
    the live root holds never wait" for "steps of granted participants never
    wait"; the value is recomputed when the release is assembled;
  - `canwu-production`: `540260536f51ee0cfed6de0a63e6bdf59a51355eda743c9a936f3c6357d2567f`
    ("canwu-production 0.28.0 semantics: an ended resource participant is
    acknowledged from its terminal record, a rejected resource participant is
    acknowledged like a released one");
  - `canwu-force-supply-reference`: `002a18a5eb4fc0d2c8fd1fb0236b0d78c3159229ccbbdd8df24737beec837c67`
    ("canwu-force-supply-reference 0.28.0 semantics: an ended resource
    participant is acknowledged from its terminal record").
- **Replay.** Deterministic: the move happens inside the operation that ends
  the participant, ordered by the book's `BTreeMap`s; the record takes the
  next terminal sequence at its end, waiting or hot. A replay of a 0.27.0 run under this version
  diverges from the first ended participant (expected with a semantic hash
  change).

## Behaviour changes

- A late release, prepare, or consume of an ended participant behaves as
  before while it is in the root (waiting or hot; once hot it is measured
  for room as ordinary work) (applied no-op, or the same recorded rejection; a
  late prepare of a participant never prepared is always `prepare`'s
  `version_conflict`, whatever its targets; a participant that was prepared,
  rejected ones included, has spent its one prepare key
  (`participant-prepare:` and the acquisition), so a different late prepare
  is refused as a reused key, `IdempotencyConflict`, as in 0.27.0).
  Once the host has archived it, the resource plugin's ingress validation no
  longer finds it, so the packet is skipped with a trace: a
  `RESOURCE_INGRESS_SKIPPED_EVENT` with reason `failed_settlement_checks`
  whose detail is the check's message ("external completion participant
  grant is unavailable for ... authorization"). No outcome is recorded and
  the operation key stays free. A resend of a step that did settle while hot
  is still answered from its archived outcome. Owner decision (a) accepted
  this.
- An ended participant declares its coordinator source as hot-bucket
  evidence until it is archived, as a completed one does.
- Released, expired, and rejected participants now add archive records
  (about one terminal record each).
- Fix rounds 4 to 6: no step of a granted participant (ending or not,
  late or refused) is skipped or deferred for candidate or hot-outcome room;
  its records may wait in the queue; while they wait, all other work that
  needs a free slot is skipped as `archive_backlog`; and a new participant
  grant may be skipped at the participant or outcome bound
  (`archive_backlog` or `reserved_capacity`). A participant reserves nothing,
  not even once completed and awaiting reports, so production's
  plugin-scheduled completion is deferred only for the byte cap
  (`root_limit`), and a consume is never lost to a backlog, while certified
  credits are ordinary work. A resource `Consume` that completes an external participant
  with no report reservation now makes it archive-ready (before, such a
  participant never became a candidate and stayed in `terminal_grants`). A
  local expiry skipped for room no longer stops later external expiries.
- `install_run_budget` may now run on a state whose only participants have
  ended (as it already could when they had completed).

## Durable tests (written, not run)

The fix round added the rejected arm and a late prepare to the archive test,
a production acknowledgement of a rejected participant end to end, and the
host reader to the expired test. The second fix round added a damaged
archive blob that fails production's acknowledgement boundary with no
refusal and no state change, a late prepare with a moved account target
(on the participant released from held: the same refusal as the expired
one's; the rejected participant's late prepare is the reused-key
`IdempotencyConflict`), and a snapshot
restore of the archived ended participants. A late release after archive is not tested
(see "Known limits").

- `canwu-resource/tests/resource_contract.rs`
  `ended_external_participants_leave_the_pending_cap`: 1,025 participants on
  one book, each ended by release (held or prepared) or expiry (held or
  prepared); after each, no live participant, no expiry entry, no lock, no
  reserved units; the 1,025th grant succeeds (0.27.0 refused it with
  `limit_exceeded`); a repeated release is a no-op; the book validates.
- `resource_contract.rs` `ended_external_participants_archive_like_completed_ones`:
  five participants (released held, released prepared, expired held, expired
  prepared, and one whose prepare is rejected because its exact account
  target moved) on a `ResourceState` become hot candidates at once; a late
  prepare of each one that was released or expired from held is a recorded
  `version_conflict`; all archive through `prepare_resource_archive`,
  authenticate in the store, and read back as the exact ended participant
  through `archived_resource_terminal_record`, which runs the archive's
  closure checks for each way of ending (the `Rejected` arm included).
- `canwu-production/tests/g3_contract.rs`
  `an_expired_resource_participant_is_acknowledged_after_it_is_archived`:
  production coordinates a lease, its resource participant is acknowledged
  held, expires on its own tick and is then terminal, not live, is archived
  by a host commit (the root no longer holds it, and
  `resource_external_completion_participant` reads the exact expired grant
  from the archive), and production's `AcknowledgeParticipantReleased` then
  applies from the archived record.
- `g3_contract.rs` `a_rejected_resource_participant_is_acknowledged_from_held`:
  the resource participant also locks a resource account; the custodian
  changes the account (its protected floor), the host's prepare of the
  participant is rejected, the participant is terminal (`Rejected`, one
  revision past held, with a reason) and not live, and production's
  `AcknowledgeParticipantReleased` applies from the hot terminal record.
- Existing resource tests that read an ended participant through `grants`
  now read it through `participant` (the stale-target rejection, the E-67
  rejected release, the shared-lock release and expiry, and the reused
  grant id).

- Fix round 4 (`resource_contract.rs`):
  `endings_at_a_full_archive_room_settle_on_time_and_their_records_wait_in_order`
  (a release and an expiry of four due participants at a full room settle on
  time, units and locks free, records wait in ending order, the root
  validates, a late prepare is `version_conflict`);
  `an_archive_commit_promotes_waiting_records_oldest_first_and_they_restore_and_replay`
  (a commit promotes the oldest records up to the free room; the host
  reader, a snapshot restore, and a journal replay see the same queue);
  `a_participant_grant_waits_while_live_and_waiting_records_fill_the_participant_bound`
  (a state past the bound does not validate; a grant at the bound is held
  back with the state unchanged, and applies after a commit);
  `held_external_participants_reserve_no_archive_room` (work that the
  reservation blocked fits beside many held participants). `g3_contract.rs`
  `a_resource_participant_whose_record_waits_for_archive_room_is_acknowledged`.
- Fix round 5 (`resource_contract.rs`): the back-pressure test checks the
  exact `archive_backlog` detail and the `InvalidDefinition` one copy past the
  bound; `a_participant_grant_at_the_bound_beside_local_reservations_waits_as_reserved_capacity`;
  `a_participant_grant_past_the_bound_is_skipped_through_ingress_and_settles_after_a_commit`;
  a resend while the ending's outcome waits; the Consume-path archive.
  `resource_budget_skip.rs`:
  `a_local_expiry_without_room_leaves_a_later_external_expiry_on_its_own_boundary`,
  `an_external_expiry_past_the_byte_cap_is_skipped_and_resumes_after_an_archive_commit`,
  `cleaning_up_an_aborting_lease_at_the_end_of_an_expiry_tick_promotes_waiting_records`,
  `a_plugin_scheduled_completion_at_a_full_room_settles_and_its_records_wait`,
  and report-settlement promotion.
- Fix round 6 (`resource_contract.rs`):
  `a_participant_step_applies_at_once_and_leaves_the_room_a_local_lease_reserved`
  (replaces round 5's deferred prepare);
  `a_prepared_participant_consumes_at_once_during_a_backlog_and_does_not_expire`;
  `held_external_participants_reserve_no_archive_room` now also leaves one
  hot outcome slot, so round 4's reservation of 16 hot outcome slots per live
  participant fails it; the late prepare in the endings test queues its
  outcome. `resource_budget_skip.rs`:
  `a_completion_that_reserves_a_report_at_a_full_room_queues_its_record_behind_its_outcome`
  (reports 1 per holder, one holder, a holder report grant with no head, an
  older waiting record; round 5's order rule refused this root);
  `completions_awaiting_reports_leave_room_for_the_head_they_wait_for`
  (three completions awaiting a newer head, one free slot: the head records
  and the reports settle);
  `a_plugin_scheduled_output_batch_beside_waiting_reports_waits_only_for_the_archive`
  (was `..._is_deferred_until_they_publish`: a waiting report no longer
  reserves a slot). The g3 `deferred_output_batch_settles_and_its_execution_archives`
  no longer claims a full room, which its numbers do not give.

## Known limits

- **Untested paths:** a late release after the participant was archived
  (the skip with a trace), force-supply's acknowledgement from the archive,
  restore and replay of a root holding hot (not waiting) ended
  participants, and promotion after a production output batch (a batch
  frees no room, so its promotion cannot be observed alone).
- **A participant step can still be skipped as `root_limit`** when the
  live root's byte cap would be passed; up to 1,024 waiting participants and
  5,120 waiting outcomes (about 1.5 MB and under 5 MB) can sit in the live
  root while a host does not archive.
- **A backlog stops ordinary work.** While records wait, every operation
  that needs a free slot is skipped or deferred until commits drain the
  queue (about four to five commits for 1,000 endings at 256 candidates).
- **A local lease's expiry** is still measured against room (not part of
  decision (b)); external expiries go on meanwhile. The external-only tick
  chain never retries local expiries, so a local expiry due later than a
  skipped one, or one a release has unblocked, waits for an archive commit,
  a grant, or a host tick (round 4 stopped the whole chain, so this is no
  regression); an external `root_limit` skip schedules no successor either.
- **Observation heads wait for the queue.** `RecordObservation` is ordinary
  work, so while records wait the reports of completed participants wait
  too, until commits drain the queue, and their participants keep their
  places in the participant bound. A head is skipped, not deferred, whether
  the host or a plugin's adapter sent it: as for any host packet, its
  provider sends it again once room returns.
- **Local leases reserving `max_archive_candidates - 1` or more** stop
  promotion until they end; they end by their own reserved work, so the
  queue still drains.
- **`canwu-economy-reference` keeps its own ended participants**
  (`completion_participants` in `economy.rs`) for the run and scans them on
  every grant; it has no count cap, but it grows. Not changed here.
- **`canwu-production` keeps expired and aborted acquisitions** in
  `completion_acquisitions` until an archived execution or project releases
  them; its pending cap counts only pending ones. Not changed here.
- **The archive grows** by one record per ended participant; the archive
  volume rules of [resource archive lookup and volume](resource-archive-lookup-and-volume.md)
  apply.
- No measurement.

## Owner decisions

- **(a) A late step after archive** becomes a skipped packet with a trace
  (as built). **Accepted** by the owner.
- **(b) Room for ended participants.** **Decided** by the owner on
  2026-11-30: neither the standing reservation nor an expiry capped at the
  free room; endings happen on time and their records queue for archive room,
  nothing is held in reserve. Applied by the orchestrator as back-pressure at
  entry only (fix round 6): new grants wait at the participant and outcome
  bounds, and no step of a granted participant waits (see "Room").
- **(c) Production's acknowledgement of a rejected participant** as a
  terminal acknowledgement from `Held` (as built). **Accepted** by the owner.
