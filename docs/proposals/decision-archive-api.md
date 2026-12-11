# Decision Archive Through `canwu-api`

Status: proposed for 0.31.0 (package G-136). It closes downstream gap G-136.
It changes `canwu-decision`, `canwu-sim`, and `canwu-api`: it adds methods,
fixes two engine answers the new surface exposes (a decided archive commit no
longer blocks a new one with the same token; a never-held key in a resident
locator bucket is absent), and moves no format number or semantic hash. Same
version only.

## Problem

The row, as filed:

> The decision archive is not reachable through `canwu-api`: `canwu-sim`
> prepares and commits it (`prepare_decision_archive`,
> `commit_decision_archive`), but `CompactedCanwu` keeps it private in 0.24.0
> and 0.27.0 alike, so closed tickets, their attempts and their traces stay in
> the live state for the whole run.
>
> **Contract:** `canwu-api` exposes the decision archive on `CompactedCanwu`
> and `Canwu`: prepare, commit, and load archived history. **Acceptance
> (Canwu test):** an archived ticket leaves the live state and loads back
> equal; identical after seal, restore and `fork`.

In 0.30.0 `canwu-decision` has the whole archive on `DecisionState`, and
`CompactedSimulation` prepares and commits it as maintenance ingress, but
`Simulation` (under `Canwu`) has neither, no runtime has a load, and
`canwu-api` forwards none of them. A host running a campaign of a century
therefore keeps every closed ticket, attempt, and trace hot.

## Contract

Three methods on both `Canwu` and `CompactedCanwu`, each a forward of the
method of the same name on `Simulation` / `CompactedSimulation`:

- `prepare_decision_archive(&self, keys: &[DecisionHistoryKey]) ->
  Result<PreparedDecisionArchive, CanwuError>`: builds the blobs and receipts
  of terminal history (closed tickets, attempts, traces whose ticket is
  terminal or archived) without changing the run. Refused with
  `InvalidDecision`: an open ticket, a trace of an open ticket, a key not hot,
  a key already archived, a duplicate, an empty batch, or more than
  `MAX_DECISION_ARCHIVE_BATCH_ENTRIES` keys.
- `commit_decision_archive(&mut self, prepared, provider: &dyn
  DecisionArchiveProvider) -> Result<IngressReceipt, CanwuError>`: verifies
  the prepared archive against the current state and the blobs `provider`
  reads back, and queues it as `MaintenanceIngressRequest::DecisionArchive`
  due now (priority 0). A blob the provider cannot return or returns
  altered, or a preparation the run has moved past, fails with
  `InvalidDecision` and queues nothing; so does `IdempotencyConflict` (the
  same token still queued with other content), `MixedCommandIngress` (after
  direct command history), and `PluginNotActive`. Repeating a commit that is
  still queued returns its receipt; a commit already decided (applied or
  rejected stale) does not block a new one, even with the same token (fix
  pass 1: the check scans pending ingress only, so `Canwu`, which keeps its
  settled ingress, and a sealed or released run answer alike, and the scan is
  bounded by the queue). On `Canwu` it goes through `gated!`, so the
  continuation gate runs it on its compact shadow too.
- `load_decision_history(&self, key, provider) ->
  Result<Option<DecisionArchiveRecord>, CanwuError>`: the record while hot,
  else the archived blob checked against the committed receipt; `None` for a
  key the run never held, decided locally when its locator bucket is resident
  or holds nothing archived. A bucket is cold only in a run that descends
  from a paged-checkpoint restore (through `fork`, a continuation checkpoint,
  or a snapshot), until the run archives into it again; a key in a cold bucket needs
  a provider that serves bucket pages. A missing or altered blob, or a cold
  bucket the provider cannot serve, is an error, never `None`. (Fix pass 1:
  a resident bucket is the whole committed page, so `canwu-decision` now
  answers a miss in it from the bucket: `load_decision_history` returns
  `None` and `decision_history_location` returns `Absent`, where 0.30.0
  asked the provider for the page and answered an error or `Unresolved`.)

The next boundary decides a queued commit and records it in
`BoundaryRecord::maintenance_changes` (kind `decision_archive`, the prepared
token): `Applied` removes the records from the live state; `RejectedStale`
leaves them hot because the decision history changed after the preparation.
That is a recorded rejection, never a failed boundary. The maintenance
ingress settles after the boundary's decision ingress, seat rebindings, and
any earlier archive commit, so each of these makes it stale: a decision
admitted earlier in the boundary, a seat rebinding applied in it that cancels
an open ticket, and another archive commit applied before it. So
one archive commit applies per boundary: a backlog larger than
`MAX_DECISION_ARCHIVE_BATCH_ENTRIES` (4,096 keys) takes one boundary per
batch, and later batches queued for the same boundary are `RejectedStale`.
The host commits when no decision ingress or seat rebinding is due at the
current instant, or prepares again after a stale disposition. A seal, a
release, a continuation checkpoint, a checkpoint journal, a replay journal,
or a `fork` taken while the commit is queued keeps it queued, and it applies
alike on each.

The rustdoc of the `Canwu` methods tells the host the rest of the contract:
store every blob with `DecisionArchiveStore` before committing; the host
tracks the ticket, attempt, and trace IDs it may archive itself (the run
keeps no list of what closed); and do not archive a ticket a later ticket may
name as `parent_ticket` (an `Open` naming an archived parent is a rejected
attempt, `TicketNotFound`). The `CompactedCanwu` methods point to them.

In `canwu-sim`, `Simulation` gains the three methods (the implementation),
and `CompactedSimulation::prepare_decision_archive` and
`commit_decision_archive` now forward to them, with unchanged behaviour;
`CompactedSimulation::load_decision_history` is new.

## Alternatives rejected

- **A `CanwuRun` trait method.** Every implementation would have to add it,
  and no extension helper needs to archive decisions; the inherent methods
  are the smaller surface.
- **A one-call archive (prepare, store, commit).** The store is the host's;
  the two-step contract lets it make the blobs durable before the commit, as
  the evidence seal does (`prepare_evidence_seal`, `commit_evidence_seal`).
- **Applying the commit at once instead of at the next boundary.** That
  would be a mutation outside canonical ingress and would not replay.
- **`archive_reachability_manifest` on `CompactedCanwu`.** Left out of this
  package: it is a plain forward, but it scans the retained ingress journal
  and the given checkpoints, and on a sealed or released run whether that
  covers every queued archive commit was not proven here; and a compact host
  need not sweep decision blobs to meet this row (keeping a blob is always
  safe). Accepted by CM Design. G-138 (0.31.0) has since added it, with that
  proof (`docs/proposals/archive-horizon.md` §6). On both handles the
  manifest loads every committed bucket page from the provider, resident or
  not, so building it needs a provider that serves
  `load_decision_archive_bucket_page` once a decision bucket is committed.
- **A new error code for unavailable archive history.** `decision_error` maps
  every `DecisionError` to `InvalidDecision`; changing it would change other
  methods' errors. Left as is.

## Persistence and replay

No persisted shape changes. Snapshot, commitment, checkpoint/journal, paged
envelope, continuation, and decision archive formats (3) are unchanged, and
no semantic hash moves. The two fix-pass changes are in reads and in the
queue check, which nothing persists or hashes; a replay stays exact because a
recorded commit was pending when it was first queued. The commit was already canonical maintenance ingress:
replay re-applies it from the journal (`replay.rs`), validation re-checks it,
a continuation checkpoint carries the receipts in the decision state, and a
fork copies them. Nothing a save holds changes shape, so a 0.30.0 save is
byte-compatible in shape; under the same-version policy it is still not
promised to load on 0.31.0.

## Known limits

- The run keeps no list of closed tickets, attempts, or traces: the host
  tracks the IDs it may archive.
- A cold locator bucket (a run restored from a paged checkpoint) needs a
  provider that serves `load_decision_archive_bucket_page`; an unavailable one
  surfaces as `InvalidDecision`, not a distinct code.
- One archive commit applies per boundary.
- An archived ticket can no longer be a `parent_ticket`.
- The archive frees live decision state; the host's blob store still grows.
  The decision archive has no horizon. A host may collect a blob that is not
  in the merged manifest's (of the latest durable save and the live run, as
  `archive-horizon.md` §6 builds it) `decision_blob_ids`, and a bucket page
  that is not in its `state_page_ids`. G-138's plugin archive sweep (`archive_sweep_keep_set`)
  never covers decision blobs or bucket pages
  (`docs/proposals/archive-horizon.md` §6).

## Acceptance mapping

`crates/api/canwu-api/tests/gap_g136_api_decision_archive.rs`, one named test
per acceptance case (fix pass 1):

- `an_archived_ticket_leaves_the_live_state_and_loads_back_equal`: on both
  handles, a resolved ticket, its `Open` and `Resolve` attempts, and its trace
  load hot as live, are archived (`Applied`), leave the live state, are
  located `Archived`, and load back equal; a never-held ticket in a resident
  locator bucket is `Absent` and loads `None` from a blob-only provider.
- `an_archived_ticket_is_identical_after_seal`: with the commit queued, a seal
  of a compact run, a release of its fork, and a seal of the `Canwu` run made
  compact; each settles to `Applied` at the unsealed run's checkpoint hash
  and answers alike; a seal after the apply too.
- `an_archived_ticket_is_identical_after_restore`: with the commit queued, a
  continuation restore, a checkpoint-journal restore, an exact replay, and a
  continuation restore of a sealed run, each at the queued checkpoint hash;
  each settles to `Applied` at the original's hash and answers alike; the
  three restores again after the apply.
- `an_archived_ticket_is_identical_after_fork`: on both handles, a fork taken
  while the commit is queued applies it on its own to the same checkpoint
  hash; a fork after the apply answers alike.
- `a_commit_behind_a_decision_in_its_boundary_is_rejected_stale_then_retried`:
  on both handles, a commit of unstored blobs fails with `InvalidDecision`; a
  commit behind a decision admitted in the same boundary is `RejectedStale`
  and the records stay hot; after the late attempt is archived alone,
  preparing again repeats the rejected token, queues, and applies.
