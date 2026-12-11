# Domain Record Change Index

Status: implemented on branch `fix/g129` for Canwu 0.31.0; not released. It
answers downstream gap G-129. It changes `canwu-sim` and `canwu-api` only.
Same version only: nothing written by an earlier release is read.

## Problem

The row, quoted:

> **Read:** `SimulationView::domain_record_changes_of_kind(kind, since: BoundaryId, after: Option<cursor>, limit)` →
> a page of `(DomainRecordRef, version, Created / Updated / Retired)` under the kind's declared read, and
> `domain_record_kinds_changed(since)` → kinds, limited to the kinds the system declares; backed by a per-kind change
> index in state for a bounded window of boundaries (a run-configuration field), so it does not depend on retained
> evidence. **Acceptance (Canwu tests):** on a fixture of 10,000 changes over 50 kinds the page equals a scan of the
> boundary records in the window; a kind with no change in the window answers without visiting a record; the answer
> is identical after `seal_evidence`, after a continuation checkpoint and restore, and in a `fork`; a kind the system
> did not declare is refused; a `since` older than the window fails closed with its own error code.

A boundary system can read one record or page a kind by reference, but cannot
ask which records of a kind changed since a boundary: only the host reads
`BoundaryRecord::record_changes`, and a seal removes it. A system that waits
on another plugin's records re-reads them every boundary.

## Contract

- **Window.** `RunConfiguration::record_change_window: u32`, a count of
  boundaries, from 0 to `MAX_RECORD_CHANGE_WINDOW` (4,096); default 0, which
  keeps no index. Omitted from the wire, and so from the configuration hash,
  at 0. Builder `with_record_change_window`; undeclared provenance reads 0.
  Fixed for the run.
- **Indexed kinds.** `BoundarySystemContract::record_change_reads:
  Vec<DomainRecordKind>` (fix pass 1, CM Design's ask): the kinds a boundary
  system reads changes of. Each needs the kind's state key in `reads`
  (`InvalidPluginRegistration` otherwise); sorted and deduplicated at
  registration; omitted from the wire when empty, so no existing descriptor
  or semantic hash moves. The run indexes the union over every registered
  boundary system, derived from the persisted descriptors at registration and
  at restore; there is no new run-configuration field. Changes to any other
  kind cost nothing.
- **Index.** The run keeps the changes of the indexed kinds in the latest
  `window` settled boundaries, `(latest − window, latest]`, per kind, keyed
  by `(boundary, change_index)`, where `change_index` is the change's
  position in that boundary's `record_changes` (as in
  `DomainRecordVersionSource::BoundaryChange`). A kind with no change in the
  window has no entry. Updated at boundary commit (O(indexed changes)
  inserts), pruned there (O(indexed kinds + expired changes)).
- **Read.** `SimulationView::domain_record_changes_of_kind(kind, since, after,
  limit) -> DomainRecordChangePage`: every change of `kind` committed by a
  boundary after `since`, in boundary and position order, `limit` at most
  (1 to 10,000, as for `domain_records_of_kind_after`). The page holds
  `kind`, `since`, `through` (the latest settled boundary it covers),
  `changes` and `next`. An entry holds `boundary`, `change_index`, `record`,
  `version` (the version the change made) and
  `change: DomainRecordChangeKind` (`Created`, `Updated`, `Retired`; a
  deletion reads `Retired`). `after` is the previous page's `next`, an
  exclusive `DomainRecordChangeCursor { boundary, change_index }`; `next` is
  `None` on the last page, and then the reader has every change through
  `through`, its next `since`. Every change is listed: a record changed by
  two boundaries appears twice, and a record retired and then deleted
  appears twice as `Retired`, at consecutive versions (the record's
  lifecycle tells which); a deletion marker G-137 drops is no change and
  reads nothing.
- **Kinds.** `SimulationView::domain_record_kinds_changed(since) ->
  DomainRecordKindsChanged { since, through, kinds }`: the kinds with a
  change after `since`, in kind order, among the indexed kinds whose exact
  state key the reader declares.
- **Declared read.** The changes read requires the kind's exact state-key read
  and, for a boundary system, the kind in that system's own
  `record_change_reads` (fix pass 2, review r2 R9); another reader (a plugin
  command, an event system) needs the kind indexed, that is, declared by some
  boundary system. `UndeclaredStateRead` otherwise. The kinds read leaves
  out exactly the kinds the reader could not page, so a boundary system that
  drives re-reads from it declares a change read of every kind it waits on;
  no other plugin's declaration can then remove one silently.
- **Fail closed.** With `latest` the latest settled boundary (for a boundary
  system, the one before its own), `since < latest − window` fails with the
  new `ErrorCode::RecordChangeWindowExceeded`; `since > latest` fails with
  `ValueOutOfRange`. Never a partial page. A plugin command that propagates
  `RecordChangeWindowExceeded` is recorded as a rejection (it is in
  `is_expected_command_rejection`); a boundary system that propagates it
  fails its boundary, so it handles the refusal by re-reading the records it
  waits on.
- **Visibility.** A boundary system sees committed boundaries only; the
  current boundary's changes are listed from the next boundary on.

## Persistence and replay

The index is derived: a pure function of the committed boundary journal, the
run configuration and the persisted plugin descriptors, like the settled-boundary ledger of
[boundary window](boundary-window.md). It lives in the scheduler
(`RuntimeScheduler::record_changes`, persistent maps), so:

- a failed boundary rolls it back with the transaction checkpoint;
- a `fork` shares it (O(1));
- a seal and a release leave it in place;
- a snapshot restore (and so a checkpoint-and-journal or paged restore,
  which go through it) rebuilds it from the full journal;
- an exact replay rebuilds it at each commit;
- the continuation checkpoint carries it as `record_changes`, in boundary and
  position order, omitted when empty. Its restore checks it against the
  restored store and its provenance index: every change in the window and of
  an indexed kind, strictly in order; each record's changes consecutive
  versions, a creation only as its first entry (at version 1), nothing but a
  retirement after a retirement; each record's latest change the version the
  store holds, with a matching lifecycle, established by exactly that
  `(boundary, change_index)`; and every record of an indexed kind whose
  current version a boundary in the window established has that change as
  its latest entry; a retirement after a retirement (a deletion) only as a
  record's last entry and only for a record deleted in the store, and a
  deleted record with two or more entries must end that way. A record the
  store does not hold is refused, unless G-137 dropped it. Since the G-137
  merge (`record_changes.rs`, the restore's record loop), such a record is
  accepted only when all four of these hold:
  1. its latest change in the window is a retirement (`Retired`);
  2. that retirement is its deletion (a retirement after a retirement), or
     it is the record's only entry in the window;
  3. the current-version index has no entry for it;
  4. its identity is released (`released_domain_record_identity`): its kind
     is watermarked, the store does not hold it, and its ID sorts below the
     greatest ID the store holds of that kind.

  Duplicates also fail the restore's round trip.

Formats: continuation checkpoint format 4 → 5 (new field; its hash material
gains the field, skipped when empty). Snapshot, commitment, checkpoint hash,
state hashes, paged checkpoint, run-configuration format and plugin semantic
hashes do not move. A run whose window is 0 writes the same snapshot bytes
and hashes as 0.30.0, and, if it has settled no maintenance, a continuation
checkpoint that differs only in its format number. (Format 5 also carries
`maintenance_root`, omitted when the run has settled no maintenance; see the
0.31.0 entry of `docs/versioning.md`.) A 0.30.0 continuation checkpoint is
refused by its format number; a 0.30.0 snapshot is not otherwise affected.

Cost, from the types (review r2): about 280 bytes of memory per indexed
change (the `Arc`ed entry, about 128 B; its three strings, about 90 B; the
map slot, about 57 B; plus the per-kind outer map), and about 164 bytes of
continuation JSON per change (about 122 bytes of fields plus the kind and ID
text). Review r1's 300 to 380 B counted a per-boundary kind list that fix
pass 1 removed. The index holds `window × indexed changes per boundary`
entries. At CM Design's window of 1,024 boundaries and 50 indexed changes a
boundary (51,200 entries; 20 boundaries a game day is about 51 days), that
is about 14 MB of memory and about 8.4 MB of continuation JSON; at the 4,096
maximum, about 57 MB and 34 MB. Only kinds some system declares a change read of count.
Sharing one `Arc<DomainRecordRef>` per record across its entries would save
about a third of the memory; not done.

Release-note text: "A run that sets `RunConfiguration::record_change_window`
to N keeps the changes of its last N settled boundaries for every record
kind a registered boundary system lists in `record_change_reads`. Memory and
continuation-checkpoint size grow with N times the indexed changes per
boundary: about 280 bytes of memory and 164 bytes of checkpoint JSON per
change, or about 14 MB and 8.4 MB at N = 1,024 with 50 indexed changes a
boundary. Kinds no system lists, and a window of 0 (the default), cost
nothing. A boundary system reads the changes only of the kinds it lists
itself. `record_change_reads` is part of the plugin descriptor: a plugin
build that adds or removes a change read no longer loads saves written by
the previous build (`PluginManifestMismatch`), as with any contract change.
Continuation checkpoint format 5."

## Alternatives rejected

- **Index in authoritative state** (snapshot, commitment roots). It would
  move state hashes and add hashing at every boundary for a value the
  boundary hash chain already commits; the derived form matches the
  settled-boundary ledger.
- **Latest change per record only.** "Equals a scan of the boundary records"
  asks for every change; a reader that wants the latest takes the last entry
  per record.
- **Window declared by the reading system** (as `boundary_schedule_horizon`).
  The row asks for a run-configuration field. The kinds, by contrast, are
  declared by the reading systems (CM Design, fix pass 1).
- **Every kind indexed.** Cost would scale with all changes, read or not.
- **Reusing `DomainRecordOperation`.** The row names three outcomes and a
  delete is a retirement for a waiting reader; the record tells which.
- **Seal-time pruning.** The window is pruned at commit, so a sealed and an
  unsealed run hold the same index.

## Known limits

- The restore check cannot tell that a record's earlier in-window change
  was left out of a carried index when the record changed again later in
  the window, nor the kind of a non-latest change other than the
  retirement before a deletion, nor check the changes of a record no longer
  in the store.
- No host-handle read (`Canwu`, `CompactedCanwu`); hosts read boundary
  records or a plugin's view.
- The byte cost grows with `window × changes per boundary`; there is no cap
  on entries, only on the window.
- A changes-of-kind read through a kind declared only by
  `canwu.core.domain_records` is refused, as `domain_records_of_kind_after`
  refuses it.
- A plugin command may read changes only of kinds some boundary system
  declares; commands cannot declare change reads.

## Acceptance mapping

All in `crates/runtime/canwu-sim/src/runtime/tests/record_changes.rs`:

| Row sentence | Test |
| --- | --- |
| 10,000 changes over 50 kinds, page equals a scan of the window | `record_change_pages_equal_a_scan_of_the_window_over_ten_thousand_changes` |
| a quiet kind answers without visiting a record | same test: the quiet kind has no index entry, and `changes_of_kind_after` counts 0 entries visited at the walk itself (an active kind counts its page plus one); the read takes only the index |
| identical after `seal_evidence`, continuation restore, `fork` | `record_changes_are_identical_after_seal_continuation_restore_snapshot_and_fork` (with eight refused tampered checkpoints) |
| an undeclared kind refused | first test, `UndeclaredStateRead` |
| a `since` older than the window fails closed with its own code | first test, `RecordChangeWindowExceeded`; window 0 in `a_run_without_a_window_keeps_no_index_and_writes_no_record_changes` |
| (CM Design) `since = latest − window` answers, one older is refused, in a boundary system | `a_boundary_system_reads_the_window_edge_and_never_its_own_boundary` |
| (CM Design) only declared kinds indexed; undeclared refused by both reads | `only_kinds_a_system_declares_a_change_read_of_are_indexed` |
| (review r2 R9) a boundary system reads only its own change reads | `a_boundary_system_reads_only_the_changes_it_declares_itself` |
