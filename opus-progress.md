# Opus progress — downstream engine gaps / Opus 进度记录

> Updated 2026-12-18 at Canwu **0.32.0**, the latest published release (tag `v0.32.0`, release commit `4305c12` on `main`, published 2026-12-18; 0.31.0, tag `v0.31.0`, release commit `cf7438c`, 0.30.0, 0.29.0, 0.28.0, and 0.27.0 stay published). This file is the to-do list of engine gaps that a downstream application has filed
> against the published crates. The application is Celestial Mandate (CM); its gap ledger (implementation document `59`,
> in the CM repository) gives each row its id (`G-nn`) and the full evidence. Priorities are the ledger's severities:
> High, Medium, Low.
>
> This file holds the current state only. When a release closes a row, delete the row and record the change in its
> proposal and in `docs/versioning.md`.
>
> 0.21.0 closes every row the downstream filed after adopting 0.20.0: G-91 (Medium, from its B33 fix) and G-83 to G-90
> (Low, from its 0.20.0 adoption). Since then the downstream filed **G-92 and G-93** (Medium, 2026-10-26, from its
> day-cost package); 0.22.0 closes both. It then filed **G-94** (Medium, 2026-10-29: in-boundary knowledge pages cost
> the holder's history); 0.22.1 closes it. Since then it proposed **G-95** (Medium, 2026-11-05: no technology
> validation on a run restored from a continuation checkpoint), **G-96** (Low for its first chapter, Medium at series
> scale, 2026-11-06: one fiscal round per office and one evidence record per scope), and **G-97** (from its build: a
> declared run's seat could not move to an heir); 0.23.0 closes all three. It then filed **G-98** (2026-11-13: no
> ticket a person in custody decides), **G-99** (2026-11-15: no condition fall or repair of a worn facility),
> **G-110** and **G-111** (2026-11-18: no expansion project; no capacity change on an open account), and **G-100 to
> G-102** (2026-11-19: one engagement per command group, a garrison's surrender, order confusion by step length);
> 0.24.0 closes all seven. It then filed **G-118** (2026-11-25: a scope ledger rewrites its settled history at every
> write); 0.25.0 closes it. It then filed **G-119** and **G-120** (2026-11-26, the retained boundary history and the
> whole-root resource write behind its memory peak); 0.26.0 closes both. It also proposed **G-117** (`Retire` /
> `Delete` of a create-only record, `canwu-sim`); 0.27.0 closes it, and with it the engine findings E-67 and E-69.
> 0.28.0 closes the engine findings E-50 (ended external participants never left the live book) and E-70 (a lease's
> other grants leaked their units when one expired). 0.29.0 closes **G-133** (a march leg that starts mid-edge). 0.30.0
> replaces `im` with `imbl` behind a private seam (the owner's ruling B318-Q4 (a)); the seam keeps its own `retain`,
> because `imbl` 7.0.2's is wrong on a list that has had `pop_front`. 0.31.0 closes **G-115**, **G-121 to G-126**,
> **G-129**, **G-130**, **G-136**, **G-137**, **G-139**, and step A of **G-138** (the production and fiscal archive
> horizons), and fixes two faults found in 0.30.0: the production input-leg restore, and the maintenance terminal
> root after a seal, a release, or a continuation restore. 0.32.0 closes **G-140** (G-138 step B, the resource
> archive horizon).
> Still open: the known limits the 0.18.0 to 0.32.0 packages left on purpose (§4.2, engine findings E-34 to E-49,
> E-51 to E-54, E-56, E-58, E-59, E-60 to E-66, E-68, and E-72 to E-78; E-50, E-55, E-57, E-67, E-69, and E-70 are
> fixed, E-71 is closed by the owner without a fix; the next free id is E-79), two limits the downstream met and worked
> around (§4.3), and the decisions this run took for the owner to confirm (§6).

## 1. Where things are

| Item | State |
| --- | --- |
| Release | **0.32.0 is published** (2026-12-18, 04:29–04:30 UTC: all 24 library crates on crates.io from the tagged commit with `--registry crates-io --no-verify`, after a clean dry run and CI green on Linux, macOS and Windows on the release commit; the workspace publish stopped after 16 crates on a crates.io `500 Internal Server Error`, and one retry of the other 8 by name published them; the annotated tag `v0.32.0` on the release commit `4305c12`; the GitHub release, published 2026-12-18 04:34:00 UTC; all 24 crates at 0.32.0 in the crates.io sparse index; a registry-only consumer of `canwu-api` and `canwu-resource` at `=0.32.0` builds and runs). One package, the resource archive horizon (G-140, step B of G-138; the 0.32.0 entry of `docs/versioning.md`), a pre-1.0 minor release on the owner's word of 2026-12-12 (CW32-Q1 (a)) and, after the fix pass, 2026-12-18 (CW32-Q3 (a)). The resource state format moves to 10 and the resource, production, `canwu-economy-reference` and `canwu-force-supply-reference` semantic hashes move; no kernel format moves. The three lockfiles move from the yanked `serde` 1.0.229 to 1.0.230. Verification, once on the release tree: fmt; Clippy, plain and with the continuation gate; the workspace tests in a debug build, 1,186 passed, 0 failed, 5 ignored; the continuation gate across the workspace, 1,186 passed, 0 failed, 5 ignored; the 5 release-only `--ignored` tests, all passed, with G-123's bounded p99 at 374 µs against its 0.5 ms limit when measured alone; the debug client check; `cargo doc` with warnings denied; the seven examples (the four public examples and the three Ming fiscal fixtures), with the four published checkpoint hashes; the minimum Rust version (1.88); the performance-harness checks (fmt, Clippy, its tests 4, with `allocation-counting` 6); the G-140 prints (the growth line and the largest unit each horizon step read and turned down); the four semantic hash lines with real BLAKE3; and the website build. Then a fix pass, after the release-build profile of the horizon steps (test 26) went over CM's 14-step line: a filter page is charged only when an insert changes it (it was charged on every load, so carried keys already in the filter spent write-only steps), and the bench harness now loads its half-outcomes cases fully. Rerun once on what the fix touches (`canwu-resource` and the eight crates that depend on it): fmt; Clippy, plain and with the continuation gate; `cargo doc`; the debug client check; the tests, 528 passed, 0 failed, 2 ignored, the same with the continuation gate, and the 2 release-only tests in a release build; the G-140 prints; the three Ming fiscal fixtures, hashes unchanged; the performance-harness checks (fmt, Clippy, 4, 6). Test 26 rerun at `suggested()`: CM's plan at most 8 steps an advance against its line of 14, every month ended inside the month; the stress case (×3 volume, carry 3.5N) 15 steps, printed, not checked; the owner released it with that case printed as a stress row (CW32-Q3 (a)); the key limits measured at 9,280 / 6,400 / 2,700 (half outcomes) and 11,970 / 9,000 / 4,635 (all). 0.31.0 was published 2026-12-11 ( about 16:13 UTC: all 24 library crates on crates.io in one workspace publish with `--registry crates-io --no-verify` from the tagged commit, after a clean dry run and CI green on Linux, macOS and Windows on the release commit; the annotated tag `v0.31.0` on the release commit `cf7438c`; the GitHub release, published 2026-12-11 16:16:44 UTC; all 24 crates at 0.31.0 in the crates.io sparse index; a registry-only consumer of `canwu-api = "=0.31.0"` builds and runs). A pre-1.0 minor release, released on the owner's word of 2026-12-11 (CW31-Q1 (a)): thirteen packages (the 0.31.0 entry of `docs/versioning.md`; their proposals are listed two rows below), and a fix to the maintenance terminal root after a seal, a release, or a continuation restore, which the continuation gate found in the release test run. Verification, once on the release tree: Clippy, plain and with the continuation gate; the workspace tests in a debug build, 1,122 passed, 0 failed, 5 ignored; the continuation gate across the workspace, 1,122 passed, 0 failed, 5 ignored; the 5 release-only `--ignored` tests, all passed, with G-123's bounded p99 at 355 µs against its 0.5 ms limit when measured alone (the test is timing-sensitive: it read 814 µs beside a full debug run); the debug client check; `cargo doc` with warnings denied; the seven examples (the four public examples and the three Ming fiscal fixtures); the minimum Rust version (1.88); the performance-harness tests (4); the hash checks with real BLAKE3; the package contents of all 24 crates (`cargo package --list`); and the website build. 0.30.0 (2026-12-06 01:49 UTC, tag `v0.30.0`, release commit `a5bdf65`) replaced `im` with `imbl` behind the private seam `canwu_core::collections` (the 0.30.0 entry of `docs/versioning.md`). 0.31.0, 0.30.0, 0.29.0, 0.28.0, 0.27.0, 0.26.0, 0.25.0, 0.24.0, 0.23.0, 0.22.1, 0.22.0, 0.21.0, and 0.20.0 stay published and are not yanked; 0.19.0 was yanked on 2026-10-24. The downstream pins `=0.24.0`; its package B761 moves it to `=0.27.0` (CM 0.157.0), B1049 moves it to `=0.28.0`, and the move to `=0.29.0` follows as a package of its own (planned for CM 0.158.0); when it takes `=0.30.0`, `=0.31.0` and `=0.32.0` is its call. |
| Policy | **Same version only** (owner, 2026-10-14): Canwu crates depend only on the exact same version of each other (`=0.32.0`); nothing written by an earlier release is read; no migration. |
| Proposals of 0.32.0, 0.31.0, 0.30.0, 0.29.0, 0.28.0, 0.27.0, 0.26.0, 0.25.0 and 0.24.0 | 0.32.0: G-140's `docs/proposals/resource-archive-horizon.md`. 0.31.0: one per package: G-136's `docs/proposals/decision-archive-api.md`; G-126 and G-115's `docs/proposals/crossing-running-sum-and-wave-capacity.md`; G-124's `docs/proposals/fiscal-runtime-scope-install.md`; G-139's `docs/proposals/resource-reattach-by-changed-buckets.md`; G-123's `docs/proposals/routing-bounded-search-and-reach.md`; G-130's `docs/proposals/knowledge-arrivals-read.md`; G-129's `docs/proposals/domain-record-change-index.md`; the production input-leg fix's `docs/proposals/production-input-leg-archive-fallback.md`; G-121's `docs/proposals/fiscal-rounds-across-issuers.md`; G-125's `docs/proposals/resource-multi-operation-lease.md`; G-122's `docs/proposals/resource-demand-expiry-at-instant.md`; G-137's `docs/proposals/deleted-record-watermarks.md`; and G-138 step A's `docs/proposals/archive-horizon.md`. 0.30.0: none (the owner's ruling to replace `im`; the contract is the 0.30.0 entry of `docs/versioning.md`, the module docs of `canwu_core::collections`, the comment on `PersistentList::retain`, and the rustdoc of the changed `DecisionState` items). 0.29.0: G-133's `docs/proposals/mid-connection-leg-start.md`. 0.28.0: E-50's `docs/proposals/external-participant-retirement.md`; E-70 has none of its own (its contract is the 0.28.0 entry of `docs/versioning.md`, the rustdoc of `CompletionLeaseBookV1::expire_capacity`, and `tests/resource_lease_sibling_expiry.rs`). 0.27.0: none: G-117 was built from the downstream's gap row and the owner's ruling (§6 item 21), E-67 and E-69 from this file's rows and their reviews; the contract is the 0.27.0 entry of `docs/versioning.md` and the rustdoc. 0.26.0: G-120's `docs/proposals/resource-live-root-split.md`; G-119 has none of its own (its contract is the 0.26.0 entry of `docs/versioning.md` and the rustdoc). 0.25.0 and 0.24.0: none of their own: G-118 was built from the downstream's gap row, and in 0.24.0 the four packages were built from the downstream's gap rows. `docs/proposals/military-engagements.md` is updated in place for G-100 to G-102. 0.23.0's proposals are `technology-restore-validation.md` (G-95), `fiscal-batch-sets-and-aggregated-evidence.md` (G-96), and `seat-rebinding.md` (G-97); earlier releases' proposals are listed in their entries of `docs/versioning.md`. |
| Branches and worktrees | `main` (0.32.0). The release branch `release/0.32.0` (local and remote), the landing branch `g140/land`, their worktrees, G-140's code worktree `.worktrees/g140-r` and the tag worktree are removed after the publication. The work for the next release continues, uncommitted, in its own worktrees on the 0.32.0 tree (§5 item 1). The git-ignored run folder `.worktrees/run-next` keeps the run state, the cargo gate, the release scripts, the CM adoption notes, the E-71 archive (§6 item 24), and the reference-tracking proposal (§6 item 27). |
| Release procedure | `.agents/skills/canwu-contributor-release/SKILL.md` and `docs/releasing.md`. The orchestrator runs the full verification list once on the integrated release tree and the pre-release tests (the public examples, the performance-harness checks, the release-only `#[ignore]` scale tests in a release build, the continuation gate) before tagging (the counts go in the release row). |
| What the adopter must know first | For 0.32.0: pin every Canwu crate at `=0.32.0` and write fresh saves (resource state format 10, and new resource, production, `canwu-economy-reference` and `canwu-force-supply-reference` plugin identities; a format-9 resource root is refused); read `archived_resource_terminal_record` and `archived_resource_operation_outcome` as `ResourceArchivedRecordV1` (`found()` or `as_found()` where the code read `Some`), add the new fields to struct literals, and add an arm for `ResourceError::ArchiveBehindHorizon`; to adopt the resource archive horizon, set `ResourceLimitsV1::archive_horizon` at activation, register an archive pin participant for each plugin of your own that holds a live object for which an archived resource record is read, check a first holding of an already archived record with `resource_archive_pin_admissible_in_view`, and assert that `unowned_archive_pin_targets()` is empty; run an advance on a fixed cadence, one step in each boundary with the previous step's retention acknowledgement enqueued first, then prune-only steps until no prune pass is open, before the month-end durable save; cancel a held page drop when a later applied commit writes its page; sweep with `resource_archive_sweep_floor`, and run `check_resource_archive_restore` and then the prefill on every load; see the upgrade notes of the 0.32.0 entry of `docs/versioning.md`. For 0.31.0: pin every Canwu crate at `=0.31.0` and write fresh saves (continuation checkpoint format 5, military schema 4, fiscal schema 8 at `0.8.0-experimental`, resource state format 9, and new resource, production, fiscal and military plugin identities); add the new fields to struct literals, add arms for `InterceptMode::RunningSum` and `FiscalAction::InstallScope`, and read the production and fiscal archive lookups as `ArchivedRecordV1`; rebuild military rulebooks with `wave_awaits_host`; call `enqueue_resource_demand_expiry_wake(run)` once after creating the run and after every load, settle a boundary at each pending demand-expiry wake if you step with raw `settle_boundary` (stepping past one is refused with `InvalidBoundary`), and keep the `expires_at <= now` reader guard; plan a batch lease with `batch_lease_can_fit` and release a batch with refused or unsent members; count revisions by the counting rule for a decision chain, and record again any golden digest of a run with a refused decision that carries a nested command; send an action on a newly installed fiscal scope in the boundary after its install; follow the `knowledge_arrivals` cut rule exactly; re-read a kind in full on `RecordChangeWindowExceeded`; declare `creates` on the one system that creates a watermarked kind; with an archive horizon, write `ArchiveSweepFloorV1` durably before a sweep deletes anything and run both restore checks on every load; see the upgrade notes of the 0.31.0 entry of `docs/versioning.md`. For 0.30.0: pin every Canwu crate at `=0.30.0` and write fresh saves (no format number or semantic hash changes, but the version check refuses every 0.29.0 save); read `DecisionState::controllers()` and `tickets()` (ID-ordered iterators; `controller(id)` and `ticket(id)` unchanged) instead of the former public fields; `DecisionArchiveReachability`'s sets and `required_archived_dependency_page_keys()` are `BTreeSet`s, `decision_archive_bucket_page_ids()` is an iterator, and `from_paged_checkpoint_root*` takes a `BTreeMap` page directory; `HolderLedgers::ptr_eq` is `true` for two empty ledgers; do not use `canwu_core::collections`; a host that uses `imbl` itself avoids `Vector::retain`, `sort`, `sort_by` and `focus_mut` on a front-popped vector; see the upgrade notes of the 0.30.0 entry of `docs/versioning.md`. For 0.29.0: pin every Canwu crate at `=0.29.0` and write fresh saves (the movement plugin's semantic hash and its report schema hash change); re-size every `DelayLeg` on a leg under way, because `until` is now when the leg walks on, not when it arrives (to delay an arrival by N minutes, hold until now + N; lift a hold with `until` = now; read the held arrival from `MovementLegHoldV1::held_due()`); add `start: None` to `RoutingRequest` literals, `start_bp: 0` to `RouteLeg` literals, `frozen_bp: None, remaining: None` to `MovementLegHoldV1` literals and `stopped_bp: None` to `MovementOrderRecordV1` literals; code that read `current_endpoint` as a string reads `.as_ref().and_then(RoutePlace::node)`, and a movement report reader handles both arms of `origin`, `last_known_endpoint` and a leg's `from`; exhaustive matches on `MovementErrorCode`, `RoutingError`, `TransportError` and `MovementOrderError` add the new arms; a reroute of a leg under way is `FailLeg` then `Reroute` at the same instant, from `present_place`; see "Upgrading from 0.28.0" in the 0.29.0 entry of `docs/versioning.md`. For 0.28.0: pin every Canwu crate at `=0.28.0` and write fresh saves (the semantic hashes of `canwu-resource`, `canwu-production`, and `canwu-force-supply-reference` change; a 0.27.0 root that holds an ended participant in `grants`, or a participant completed by a `Consume` with no report reservation, is refused); commit the archive while `ResourceState::terminal_archive_waiting` is not empty, not only on a hot-record threshold (`hot_terminal_records()` leaves queued records out), or the `archive_backlog` back-pressure on new grants never lifts; `ExternalCompletionParticipantBookV1::participant` never reads the archive, so look up an earlier participant with `external_completion_participant_in_view` (boundary) or `resource_external_completion_participant` (host); a late `CompleteExternalParticipant` after the archive commit is a recorded `not_found` refusal that spends its key; `ResourceState` gains a public field, so its struct literals and exhaustive patterns change; code that read ended participants from `grants` reads `terminal_grants` or the readers; a direct caller of `CompletionLeaseBookV1::expire_capacity` receives an expiring lease's other grants after the due grants; see the upgrade notes under both 0.28.0 leads of `docs/versioning.md`. For 0.27.0: pin every Canwu crate at `=0.27.0` and write fresh saves (no format number or semantic hash changes, but the version check refuses every 0.26.0 save); a type of your own that implements `CanwuRun` adds `kept_domain_record_version` (`domain_record_version` for the reference, with that version's `evidence_time`); a `validate_activation` hook, and any code that decodes every record it reads, skips tombstones (`DomainRecord::is_deleted()`) first, since a tombstone's payload is `null` and `decode_payload` on it fails with `InvalidDomainRecord`; an initial scenario that seeds a deleted record gives it the payload `null`; to drop a create-only record its owning plugin retires it with no successor and deletes it afterwards, only after every consumer that cites its version has settled (a `Retire` with a successor, like an `Update`, fails the boundary; after a retire the current-version readers refuse the cited version, so a consumer that must keep reading it declares it payload-required while it is still current or retained and reads it through `kept_domain_record_version`); mint a fresh resource grant id for every live acquisition (a `GrantExternalParticipant` under the id of a live participant of another acquisition is a recorded `idempotency_conflict`; an ended participant's id may be reused); a hand-built `ExternalCompletionParticipantBookV1` or economy reference state gives every prepared or consumed grant its exact target locks; a coordinator may now release a participant whose prepare was rejected; see the upgrade notes under the three 0.27.0 leads of `docs/versioning.md`. For 0.26.0, which a host on 0.25.0 or earlier also crosses: pin every Canwu crate at `=0.26.0` (a run that registers the resource or production plugin or either reference integration is also refused by its semantic hash); `ContinuationBase::continuation_hash` is `Option<String>` (`None` after a release): compare it with `.as_deref()` right after a load, before the first release; a host that seals only to free memory and saves only continuation checkpoints calls `release_evidence` instead, after draining `outbox_entries()`, and writes any compact or paged checkpoint or segment-based save before its first release; add the arms `ReviseRunBudget` (`ResourceOperationRequestV1`, `ResourceOperationKind`) and `Partition` (`ResourceLiveRecordKeyV1`, `ResourceLivePayloadV1`) and the four new `ResourceLiveLedgerV1` counts; build a `ResourceState` without a struct literal; build budgets with `RunBudgetRevisionV1::seal` or `install_run_budget` (they sort; namespaces at most 160 bytes); a partial-root reader that read `run_budget.partitions` or `completion_leases.epochs` uses `ResourceState::partition` / `holds_partition` / `admission_epoch` / `partition_count` after `attach_live` of the `Partition` key, and `apply_operation` runs on a whole state or after attaching the partitions it names; retire or add authorities with `enqueue_resource_run_budget_revision`; see the upgrade notes under both 0.26.0 leads of `docs/versioning.md`. For 0.25.0: pin every Canwu crate at `=0.25.0` (a run that registers the fiscal plugin or the Ming reference adapter is also refused by its semantic hash); add `settled: BTreeMap::new()` to `FiscalState` and `FiscalCycleBook` literals and a `Settled` arm to matches on `FiscalRecordKind`; find a request with `FiscalState::execution_request` (open or settled), since a fulfilled request leaves its book's `execution_requests` / `execution_receipts` and `book_of_request`; a plugin reading requests from records reads the ledger, then `fiscal_settled_reference`, and declares a read of `canwu.fiscal:settled`; `recompute_derived` returns `Result`, so validate after it; see "Upgrading from 0.24.0" in the 0.25.0 entry of `docs/versioning.md`. For 0.24.0, which a host on 0.23.0 also crosses: (1) Pin every Canwu crate at `=0.24.0`; the exact engine-version check refuses 0.23.0 saves, a commitment at format 8 is refused by its format, and a run that registers the resource, production, or military plugin is also refused by that plugin's semantic hash. (2) Source changes: `custody_addressed: None` on every `DecisionTicketDraft` and `DecisionTicket` literal and `cancelled_custody_tickets: Vec::new()` on `BoundaryPersonAvailabilityChange`; the new arms `SetAccountCapacity` (`ResourceOperationRequestV1`, `ResourceOperationKind`), `RecordFacilityCondition` (`ProductionOperation`), `Expand { .. }` (`FacilityProjectKind`, no longer `Copy`), `OpenGroupEngagements`, `SurrenderSiege`, and `Surrendered`; military literals add `group: None` and, on each side, `confusion_carry: 0` and `confusion_paid_to` at the opening time, and a rulebook renames `cohesion.confusion` to `confusion_per_day` with the cost of one source per day of fighting. (3) A captor's question: open the ticket with `custody_addressed: Some(DecisionCustodyAddress::new(captor))` for the captive's own controller, with no command option, and apply the answer in the host; read endings from all three lists: `cancelled_custody_tickets` (`decision_maker_dead`, `custody_ended`, `custody_transferred`), `cancelled_tickets` for a captive who goes missing, and `cancelled_controller_tickets` on the change of another person the ticket's controller acts for; a custodian change within one polity is a transfer and cancels. (4) A store that grows: `enqueue_resource_account_capacity` citing the works' current record, sent while no completion lease locks the account's current revision (an account receiving a production execution's output stays locked for the execution's run); it replaces a second "annex" account. (5) Facilities: `RecordFacilityCondition` citing the host's own current record with its provider-evidence digest, `lifecycle_after` by the 250 ‰ line; `Repair` straight on a `Degraded` or `Damaged` facility; one `Expand` per capacity level, listing every capability. (6) Military: `OpenGroupEngagements` replaces a one-engagement stand-in for a split side in the field (siege assaults are not grouped, so a stand-in for a split besieging side stays); `SurrenderSiege` for a yielding garrison, read by the siege's `end_cause`. (7) The "Upgrading from 0.23.0" notes and "Known limits" of the 0.24.0 entry of `docs/versioning.md`; the 0.23.0 and earlier notes still apply to a host that skipped those releases. |

## 2. High

No row filed by the downstream ledger is open.

## 3. Medium

G-140 (the resource archive horizon, step B of G-138) is closed by 0.32.0 (the 0.32.0 entry of
`docs/versioning.md`; its proposal is listed in §1). G-115, G-121 to G-126, G-129, G-130, G-136, G-137, G-139, and
step A of G-138 are closed by 0.31.0, whatever their severity in the downstream ledger (the 0.31.0 entry of
`docs/versioning.md`; their proposals are listed in §1). One row waits, and this file does not rank it: G-135 (it
waits on the downstream's attribution print).

No other row filed by the downstream ledger is open. G-117 (proposed by the downstream, `canwu-sim` / `canwu-api` /
`canwu-ming-fiscal-reference`: a create-only kind refused every mutation but `Create`, so a host could not carry out
a retention rule over such records, and a tombstone kept the retired payload, so a delete freed nothing) is closed by
0.27.0 (the 0.27.0 entry of `docs/versioning.md`; no proposal).

G-119 (filed 2026-11-26, `canwu-sim` / `canwu-api`: a run kept every
settled boundary's record changes until it sealed, and the seal built a segment a continuation-checkpoint host drops)
and G-120 (filed 2026-11-26, `canwu-resource`: every resource write rewrote the whole live root, run budget and
admission epochs included, and no partition could be retired or added) are closed by 0.26.0 (the 0.26.0 entry of
`docs/versioning.md`; G-120's proposal `docs/proposals/resource-live-root-split.md`).

G-118 (filed 2026-11-25, `canwu-fiscal`: a scope ledger kept every
settled execution request and receipt of its hot books, so each ledger write rewrote the scope's history) is closed
by 0.25.0 (the 0.25.0 entry of `docs/versioning.md`); the downstream dropped the row's conditional part (b), since
`CloseAccountingCycle` already closes a book with an outstanding assessment.

The seven rows 0.24.0 closes carry no severity in the ledger rows as
copied for this run (each names the downstream wave it is wanted by, W5 to W7 or later), so they are recorded here:
G-98 (a ticket a person in custody decides, filed 2026-11-13), G-99 (a facility's condition fall and a repair on a
degraded or damaged facility, 2026-11-15), G-110 (an expansion project, 2026-11-18), G-111 (a capacity change on an
open account, 2026-11-18), and G-100 to G-102 (one engagement per command group, a surrender end cause, order
confusion prorated by step length, 2026-11-19). All are closed by 0.24.0 (the 0.24.0 entry of `docs/versioning.md`;
for G-100 to G-102 also `docs/proposals/military-engagements.md`).

G-95 (no technology validation on a continuation-restored or sealed
run, Medium, proposed 2026-11-05), G-96 (one fiscal round per office and one evidence record per scope, Low for the
downstream's first chapter and Medium at series scale, proposed 2026-11-06), and G-97 (a declared run's seat could not
move to an heir, proposed by the downstream's build) are closed by 0.23.0
(`docs/proposals/technology-restore-validation.md`, `docs/proposals/fiscal-batch-sets-and-aggregated-evidence.md`,
`docs/proposals/seat-rebinding.md`; the 0.23.0 entry of `docs/versioning.md`).

G-94 (in-boundary knowledge pages cost the holder's history, filed 2026-10-29) is closed by 0.22.1
(`docs/proposals/bounded-knowledge-pages.md`; the 0.22.1 entry of `docs/versioning.md`).

G-92 and G-93 (host-side knowledge and resource reads, filed 2026-10-26) are closed by 0.22.0
(`docs/proposals/host-side-targeted-reads.md`; the 0.22.0 entry of `docs/versioning.md`).

G-91 (a continuation restore counted as a seal for the fiscal archive's citation check) is closed by 0.21.0
(`docs/proposals/fiscal-archive-after-continuation-restore.md`).

## 4. Low

No row filed by the downstream ledger is open. G-83 (`docs/proposals/movement-kept-bookings.md`), G-84
(`docs/proposals/decision-ticket-option-bias.md`), and G-85 to G-90 (`docs/proposals/military-engagement-revisions.md`)
are closed by 0.21.0.

### 4.1 Recorded, not proposed

None. G-38 (the `canwu-military` shape contradicted the downstream design) is closed by 0.20.0's engagement engine
(`docs/proposals/military-engagements.md`); its criterion of a second independent host adopting the crate is open
(§4.2, part of the military limits).

### 4.2 Known limits left by the 0.18.0 to 0.32.0 packages (engine-side; not numbered by the downstream ledger)

Each is stated in the "Known limits" of its release in `docs/versioning.md` and in its proposal. `E-nn` ids are local to this
file and continue the earlier numbering; the next free id is E-79. Severity is this file's suggestion; none blocks the
downstream adoption. E-67 (releasing a `Rejected` external completion participant subtracted its reserved units a
second time) and E-69 (ending a completion grant freed target locks it did not own; found by the E-67 review, so it
never had a row here) are closed by 0.27.0 (the 0.27.0 entry of `docs/versioning.md`). E-50 (an ended external
participant never left the live book, so after 1,024 of them every new grant was refused) and E-70 (one grant's
expiry leaked the reserved units of its lease's other grants) are closed by 0.28.0 (the 0.28.0 entry of
`docs/versioning.md`). E-71 is closed by the owner without a fix (§6 item 24).

| Id | Sev. | Crate | Limit | Possible fix |
| --- | --- | --- | --- | --- |
| E-34 | Low | `canwu-resource` | Demands, legs, transfers, leases, and report grants are still decoded whole in the live root; a pooled demand attaches every account (~30 µs per account, so canonical accounts stay 8,192); the per-holder custodian index is one unsharded entry (~250 KB rewritten per account creation at 10,000 accounts); the 0.16.0 deferral limits stand (deferred plugin work retried about once a day and blocking the seal, an activated lease never expires, a `Requested` acquisition holds its reservation, a skipped output batch leaves `CompletedPendingOutputSettlement`). | Split the remaining live state; shard the custodian index; scheduled retries and lease expiry. |
| E-35 | Low | `canwu-production` | A batch item still copies and validates its root (~3.5 ms at 1 MB), so roots must be sized by scope; each observation prune scans the whole rollover table twice (heavy only at the maxima); production reports are still kept for life per holder; an activated lease that never runs stays in its root; roots come from the scenario only. | Per-root write sets; a key-indexed rollover; report retention per site subject. |
| E-36 | Low | `canwu-sim` | A paged restore still verifies the whole evidence prefix, so the continuation checkpoint stays the world-scale save; knowledge maps are rebuilt from the ledger at every paged checkpoint; the seal copies sealed records (~2.6 µs per index entry); restoring a 662 MB unsealed snapshot still takes ~29 s (evidence validation ~14 s); the restore budget bounds assembled bytes, not heap (~16× for adversarial JSON). | Incremental paged knowledge maps; evidence validation by sealed segment; a heap-aware restore meter. |
| E-37 | Low | `canwu-sim` | Queued commands admitted inside a boundary still refresh the checkpoint hash once per admission (early and cheap; E-31 follow-up); a publisher that does not read the publication budget and overshoots fails the boundary (undeclared-write class, by design). | Fold in-boundary admission refreshes into the boundary's hashing phase. |
| E-38 | Low | `canwu-fiscal`, `canwu-sim` | At the world due instant the view's `current_domain_record_version` costs ~75 ms (45,065 calls), and the engine's share of the due instant and its heap peak (306 MB) are not yet profiled. | A cheaper version read on the view; profile the engine share. |
| E-39 | Low | `canwu-law` | A law boundary at ~1,555 jurisdictions still decodes the plan once (~8 ms); directory object routes grow with live legal objects; the provider index costs ~9 µs per kept packet per boundary and keeps only the newest 256 (citation window); a delegation with no `expires_at` stays for the run. | A decoded-plan cache; directory sharding. |
| E-40 | Low | `canwu-society` | The society root is still one record (10 MB at 4,000 cohorts, about half materialized views); under the default `Keep` the ledger grows; the intergroup relations record is rewritten whole on each revision boundary. | Shard the root; archive the ledger. |
| E-41 | Low | reference crates (`canwu-force-supply-reference`) | Past the byte cap, the force-supply plugin's acknowledgements of resource and externality outcomes can still fail a boundary (should defer as `canwu-resource` does). The correspondence half (a malformed `recurring` connection payload in a carrier's knowledge failed the boundary) is closed by 0.20.0: a seed that states such a connection is refused with `KnowledgeSeedRefusal::InvalidConnection`; a malformed fact installed by the initial scenario or another publisher still fails the carrier's planning boundary, and correspondence still plans with plain `plan_route` (no `RoutingIndex` kept across planning reads). | Deferral for force-supply acknowledgements; a planning-snapshot cache keyed by the carrier's read-set digest if the index pays. |
| E-46 | Low | `canwu-resource` | Conservation totals are global across resources and units; the design asks for totals per resource and unit. Authority, not the identity check, stops minting. | Per-resource-and-unit totals when a consumer needs them. |
| E-47 | Low | `canwu-resource` (0.19.0) | The link history keeps 14 in-transit links (later intermediate links of a longer execution stay in the movement root only); an open transfer costs about 5.2 KB of live root at 16 links (about 43 MB at 8,192 transfers); a demand with more than `(max_archive_candidates − 1) / 2` legs (127 at the canonical 256) can never close; an operation key can be taken before any lease carries it, so issuers must not use guessable keys for provider operations; an unbound lease other than a tracked inflow authorizes whatever its targets allow; partial losses are capped only by the escrow; a rescope checks its evidence's currency and kind, not what it says. | A per-demand leg cap; key reservation by the issuer; a compact link encoding. |
| E-49 | Low | `canwu-correspondence` (pre-existing, found by the 0.20.0 package) | Many command-handler refusals are raised as `InvalidDomainRecord`, which the engine does not count as an expected command rejection (`is_expected_command_rejection`), so they fail the command's boundary instead of being recorded: on `initiate_correspondence_v1` a malformed key or profile, a zero execution or dispatch version, a deadline before admission, a prepared dispatch that is missing, stale, not prepared, not single-recipient, or of another channel profile, or a sender that does not match it; on `resolve_correspondence_v1` a missing operation, an overlapping information operation, a recovery the operation's state does not allow, or a non-terminal attempt or inactive dispatch. Authority refusals (the 0.20.0 carrier check included) are `InvalidAuthority` and recorded. A host that validates these before it sends never meets them. | Recode each as an expected command rejection (`InvalidAuthority`, or a new expected code) so a malformed command is recorded on its attempt. |
| E-51 | Low | `canwu-military` (0.20.0, 0.21.0) | No failure-mode model; two sides per engagement; no automatic contact; vessels are components; one wave size per crossing; reports are bands; retired records stay in the store and are validated at every load (about 2 KB per closed fight); an outcome signal whose target ingress no plugin registered fails the first closing boundary; no second independent host has adopted the crate yet (G-38's criterion (f)). 0.21.0 adds: a command admitted by the timed step's boundary (queued as ingress for its instant or proposed during it) applies in the next cut, after the step, so a day's orders still cost their boundaries; report holders are fixed at the opening, so a subject opened without them never queues a report; joined and released forces change the siege from its next siege day, and a besieger that joins during a relief stands beside it; a fight's duration is fixed at its opening and a fight the plugin opens takes its kind's; revised crossing defenders do not enter a fight in progress. | A per-wave size on `ReviseCrossing`; fidelity classes in reports; a second host adoption. |
| E-52 | Low | `canwu-movement` (0.21.0) | Closed bookings are not in the live runtime (a booking that closes in the boundary it was decided appears in no report); a replaced booking's identity is free again once its replacement leaves; the per-execution bound of 64 counts the leg under way's consumed lots and lost lots not yet replaced (two legs of 32 lots); one runtime-wide bound of 16,384 without a per-owner quota; each `RequestBooking` scans every kept binding for a `replaces` naming its identity; an `OfferPool` window can be narrowed past a consumed booking that left; a report near 64 kept bookings and 64 legs with maximal labels can pass the 64 KiB knowledge payload limit and is withheld. | A per-owner quota and a `replaces` index if a host meets them. |
| E-53 | Low | `canwu-decision` (0.21.0) | A trace records one bias per option and its ticket part is the bias on the ticket version the trace names (not recoverable for a deferring trace after a later `ReplaceOptions`, since hot history keeps only the latest version); only the shipped utility evaluator reads the ticket bias (rule, human, external, and LLM policies ignore it, `ExternalDecisionRequest` does not carry it); a policy built on `WeightedUtilityEvaluator` cannot opt out; the bias is unbounded (the host clamps when it drafts). | A per-version option record in hot history, or a two-part evaluation field, if a host needs the split after a re-bias. |
| E-54 | Low | `canwu-fiscal`, `canwu-sim` (0.21.0) | A continuation-only host keeps no segment, so the versions its archived books cite are in nothing it holds once the books leave the run (the archived book names them by identity); a host that seals at each save archives, in its first session after a continuation restore and until its first seal there, books whose citations the next seal puts in a segment rather than one that already holds them. | Seal at each save before the continuation checkpoint (already the documented practice); an archive commit that carries cited bodies was rejected as larger than the gap. |
| E-56 | Low | `canwu-resource` (0.22.0) | A re-attach after the live root changes (nearly every step that settles resource work) decodes the live root and the changed buckets but attaches every record its requests reach again from the kept decodes: O(attached records), not O(changed). Reuse needs the run's own record allocations: a kept root from a view reader, or from another process, re-reads everything. | A host that needs work in proportion to what changed reads targeted records. |
| E-58 | Low | `canwu-resource` (0.22.0) | `resource_operation_outcome_by_id`, `latest_resource_fulfillment`, `exact_resource_completion_certificate`, `resource_report`, `resource_observation_witness`, and the validators still read the whole root: no key names what they scan, or their checks read records no key reaches. | Not proposed. |
| E-59 | Low | `canwu-knowledge` (0.22.1) | A page that filters by subject reads the entries of its schemas and time range that lack the subject (only schema, `learned_after`, the cursor, `learned_at_or_before`, and `CurrentHeads` are seeks), and a page naming no schema seeks once per schema the holder ever held. A commit that clears or removes an entry re-hashes the holder's views after the hash copy before it (one per 256 views), once per holder, paged or not: clearing an old entry under a long history costs that history once (10,000 entries: 14 ms in a release build); an existing body given below the holder's highest global ID costs the same. Each admission hashes its view (about 3 µs), decoding re-hashes every view (median +14% on a 3.7 MB ledger), memory +10% per entry and 9 KB per holder. | The chunked view root (`docs/proposals/bounded-knowledge-pages.md`, alternatives) bounds the re-hash but changes the read-cut root and every hash over a stored cut; not taken (§6 item 9). Revisit if the downstream's clearing commits show the re-hash. |
| E-60 | Low | `canwu-technology` (0.23.0) | `validate_technology_runtime_on` does not replay provenance: operation outcomes before the run's history cut are not recomputed. Before the cut, a consumed intent's provider ingress and finalizer change are not read; what the run held there rests on the continuation hash the host stored, or on the sealed segments. A forged identity of an older version of a current record that obeys the identity rule (not version zero, its record current, older than the current version and from a boundary no later than it) cannot be told from a real one without the full journal, so the plugin and both validators accept it on every handle, and its time is the forged boundary's, which can be earlier than the record existed; when owner-authorized maintenance updates a record earlier in the boundary, the full validator's replay may refuse a forged identity of it that the plugin accepted (technology registers no maintenance). `TechnologyRestoreAccess` is an open trait: an outside implementor must add any read a later release adds. The two consumed-intent checks are duplicated (about 100 lines). | A host that needs provenance keeps a full save and runs `validate_technology_runtime`. Declaring generic citations identity-only would refuse forged identities but declares far more than the exact closure; not taken (`docs/proposals/technology-restore-validation.md`, alternatives). Merge the consumed-intent checks when the refusal order may change. |
| E-61 | Low | `canwu-fiscal`, `canwu-ming-fiscal-reference` (0.23.0) | A controller whose authority is an actor and whose command subject is that same person holds the person's fiscal roles in any set command a ticket offers it, even a one-batch set (the host decides which tickets offer one). A set has one issuer: offices held by different persons take one set per person, and where those persons decide through decisions, each person's decision still takes its own round. The reference integration's boundary system does not yet skip aggregated evidence, so aggregated evidence sent to it as raw plugin ingress can still fail that boundary (its enqueue helper refuses it). Aggregated evidence saves evidence records and ingress, not ledger writes: each scope still takes its own receipt. Receipts citing aggregated evidence leave the per-scope path's books but for their citations, so the ledger records and hashes differ from it (the named departure from the gap row's equal state hash). | Skip aggregated evidence inside the reference integration's boundary as a recorded refusal; a multi-issuer set only if a host needs one round across persons. |
| E-62 | Low | `canwu-sim`, `canwu-api` (0.23.0) | A run with direct command history cannot rebind its seat (`MixedCommandIngress`); read-only and replay-purpose runs cannot rebind (`InteractionReadOnly`), so a replay-purpose run keeps its configured binding. A boundary-window summary counts a seat rebinding under the command class (filter player commands on kind). One rebinding per seat may be queued at a time, and a retry after its boundary is refused at the call as stale. A rebinding changes the person, controller, and permission profile only, never the seat or its institution, and cancels tickets only when the person changes, for the seat's controllers that act for the previous person. A seat bound to an institution without a person cannot be rebound (`InvalidAuthority`). A continuation's authoritative state hash does not cover the binding in force (restore through `from_continuation_checkpoint_verified` with the stored continuation hash). `CanwuRun` does not gain `rebind_seat`. | Binding the seat in the control commitment was rejected (the state hash would cover seat policy; `docs/proposals/seat-rebinding.md`, alternatives). Widen a limit only if a host meets it. |
| E-63 | Low | `canwu-decision`, `canwu-sim` (0.24.0) | A custody-addressed ticket offers no command option (command admission still refuses the captive as issuer), so the host applies the answer. The mark is set only at `Open`. The controller-authority exemption covers only a controller whose authority person is the decision maker; a ticket whose controller acts for another person who becomes unavailable is cancelled with `controller_authority_unavailable` in that person's `cancelled_controller_tickets`. A captive who goes `Missing` is cancelled with `decision_maker_unavailable` in `cancelled_tickets`, not in `cancelled_custody_tickets`, so a host reads all three lists. `Hostage` is available, so a captive who becomes a hostage of the same custodian ends the ticket with `custody_ended`; a change between `Captive` and `Detained` under the same custodian keeps it. A transfer is any changed custodian: the engine cannot tell a move within one polity from one to another. A mismatched custodian at `Open` is `InvalidDecision`, with no code of its own. | A command option answered through a host-named issuer, or a custody reason for `Missing`, only if a host needs them. |
| E-64 | Low | `canwu-resource` (0.24.0) | `SetAccountCapacity` is the host's only; the engine checks its evidence's currency and kind, not what it says (as for a rescope, E-47). A completion lease that locks the account's current revision refuses it, so an account receiving a production execution's output cannot be resized during that execution's run. A lowering counts the escrow of every open transfer naming the account at either end, also one on its way back to another account, so it can refuse a capacity the stock would fit; other credits may still fill the room a lowering left for stock in flight. A closed account's capacity cannot change. The rule is stricter than the gap row's "`capacity_after` at or above the balance" (§6 item 15). | Count only the escrow that can still be credited to the account, if a host meets the refusal. |
| E-65 | Low | `canwu-production` (0.24.0) | `RecordFacilityCondition` only lowers a condition and takes no `Repairing`, planned, or retired facility; a worn `Operational` facility above 250 ‰ records `Degraded` before a `Repair` is admitted. Its evidence check is the record's currency, the provider-evidence digest, and a non-empty capability: any record kind, the binding's `kind` and `available_quantity` unchecked, and never what the record says. Every completed project, an `Expand` included, returns the facility `Operational` at 1,000 ‰, so an expansion also restores the condition. One open project per facility generation: no expansion during a repair. `Expand` names the whole capacity map (at most 64 capabilities, none dropped or lowered). Pre-existing (0.23.0 has the same rule), now stated in the README and the 0.24.0 entry: while any of the allocations that overlap at a time is `Reserved`, their sum is held to the condition-adjusted capacity (`FacilityAsset::usable_capacity`); once all are `Consumed` the bound is the nominal capacity. `StartExecution` accepts only `Reserved` allocations and turns them `Consumed` before the state is validated, and it checks neither the facility's condition nor its lifecycle, so an execution whose allocations overlap no reserved one starts within the nominal capacity on a worn or `Damaged` facility too; a host that wants a worn facility to take less work sizes its allocations by `usable_capacity`. Whether `StartExecution` should check condition and lifecycle is passed to the CM adoption plan as a possible next gap row; nothing is promised here. | A partial restore (a project that completes below 1,000 ‰), or a condition and lifecycle check at `StartExecution` and a capacity check on consumed allocations, if the downstream files the row. |
| E-66 | Low | `canwu-military` (0.24.0) | Siege assaults are not grouped (a siege's forces are not free), so a besieging side split into command groups fights one assault and a host's stand-in for that case stays. Every command group of an engagement group is one owner's; the shared side takes no joiner; a command group whose opening share of the shared men would be 0 is refused. A shared-side input or order, and a profile revision from either side, advances the `host_revision` of every open engagement of the group. A held engagement of a group closes only when the host resumes or abandons it: after a group-wide `Abandon` by the shared defenders of a grouped relief lifts the siege, a held member keeps the besiegers engaged until then. The day of `confusion_per_day` is `siege.day_minutes`; a resumed engagement starts its confusion afresh, so a held span costs nothing (a resumed member of a group keeps the shared side's paid-up-to time); a confusion remainder below one point is never charged once the engagement closes; a step records no separate trace of the confusion cost. An assault closed by a surrender reads `AttackerPrevailed` with `site_fell`, as a storm: the siege's `end_cause` tells them apart. The synthetic rulebook keeps the figure 50 under the new per-day unit. | Grouped assaults (a siege side with command groups) if the downstream's siege design asks; a confusion term on `StepV1`. |
| E-68 | Low | `canwu-sim`, `canwu-resource` (0.26.0) | G-119: a release still computes the continuation closure, the request tables, and the time index over the released records (only the segment copy and the archive index are skipped; its cost is not measured); a fork made before a release keeps the released records until it is dropped; a released run cannot be replayed or audited from segments, and the outbox delivery identities of released boundaries are gone. G-120: the rest of the live root (open demands, transfers, leases in flight, report grants, observation heads, external participants) is still decoded whole and copied per operation; the canonical live bucket count doubles for every root; `ResourceState::apply_operation` on a partial state reads an unattached partition as absent and records `invalid_authority`; the benchmark's partition dimension (`resource-root-profile --partitions`) is written but not yet measured in a release build. | A measured release cost and the partition benchmark; live-root demand and transfer buckets if the downstream's profile asks. |
| E-72 | Low | `canwu-resource`, `canwu-production`, `canwu-economy-reference` (0.28.0) | E-50's known limits: the unpublished economy reference's own participant book still grows; production keeps `completion_acquisitions`; the archive grows by one record for every ended participant; a participant step can still skip as `root_limit`; a local lease expiry is still measured and can skip for room (the external expiries due with it go on, through an `"external_only"` successor tick); a late step on a participant whose record is a hot candidate can be skipped or deferred for room; no end-to-end test covers a rejected acknowledgement, or promotion after a production output batch (the 0.28.0 entry of `docs/versioning.md`). Dropping a record that nothing refers to, instead of archiving it, is weighed in a proposal outside the repository (§6 item 27). | Keep every record until a game ends more than about 5,000 participants a year (the downstream ends about 2); then build declared references, as §6 item 27 describes. |
| E-73 | Low | `canwu-routing`, `canwu-transport`, `canwu-movement` (0.29.0) | G-133's known limits: a hand-built plan must prorate its first leg itself (the planner does it only for `RoutingRequest::start`); the first leg carries its connection's whole risk and resource cost, and still obeys the connection's timetable; a failed leg leaves `current_endpoint` where it was, and only `present_place` gives the failure point; the search's step record grows from 48 to 56 bytes, with no before-and-after figure from `examples/routing_scale.rs` (the 0.29.0 entry of `docs/versioning.md`). | When the downstream's marches need prorated risk or cost, or a routing benchmark shows the larger step record. |
| E-74 | Low | `canwu-core`, `canwu-knowledge` (0.30.0) | The `imbl` swap's known limits: `PersistentList::retain` clones every kept element into a new list when it drops any, so the result shares nothing with an earlier clone; `PersistentList::ptr_eq` never reports sharing for a list held inline, and two empty collections that never held an entry report sharing; the fault behind `imbl` 7.0.2's `Vector::retain`, `sort`, `sort_by` and `focus_mut` is not fixed upstream (no report, owner CW30-Q2 (c)), and the seam forwards none of them; restoring a snapshot that holds a large knowledge ledger is about 10 % slower (745 → 827 ms at 16,384 held records) (the 0.30.0 entry of `docs/versioning.md`). | A sharing `retain` once an `imbl` release fixes `Chunk::as_mut_slice_ptr` and passes the differential tests; profile the knowledge-ledger restore if the downstream's load time shows it. |
| E-75 | Low | `canwu-resource`, `canwu-api` (0.31.0) | G-139: a changed-root re-attach finds its changed buckets by one pass of address comparisons over all stored buckets, so it is O(n) in buckets, not O(k) in changes; `CanwuRun` does not expose the records a boundary wrote. A kept root from a loaded reader decodes both live roots on its first changed re-attach (the 0.31.0 entry of `docs/versioning.md`). | When a host's re-attach cost shows the bucket pass: a change list on `CanwuRun` (G-129's record change index may serve it). |
| E-76 | Low | `canwu-sim`, `canwu-production`, `canwu-fiscal` (0.31.0) | G-138 step A, decision 3: activation also runs at restore and a record carries no provenance, so the engine cannot refuse a forged but consistent initial archive head, which can date its pre-activation chain as old on its first day. The downstream builds roots only through the scenario constructor and restore, and is not asking for a change. | Only if cheap: a kernel flag that tells activation from restore. |
| E-77 | Low | the 0.31.0 packages | The other known limits 0.31.0 leaves on purpose, each in the "Known limits" of the 0.31.0 entry of `docs/versioning.md` and in its proposal: no list of closed decision history and no error code for unavailable archive history (G-136); no memory per ferry, no sum or capacity in `CrossingReportV1`, and a crossing that waits for the host for good under `wave_awaits_host` (G-126, G-115); no runtime removal or transfer of a fiscal scope (G-124); no mid-connection start for `reach` (G-123); no host-handle read of the record change index (G-129); a batch lease is local to the resource plugin and never expires (G-125); a demand reads `Open` past its instant while room is short, and one that can never fit stays due until cancelled (G-122); no watermark getter on the host handles (G-137); `BehindHorizon` cannot tell aged-out from never-archived (G-138 step A). | When the downstream meets one. |
| E-78 | Low | `canwu-resource`, `canwu-sim`, `canwu-api` (0.32.0) | G-140's known limits, each in the "Known limits" of the 0.32.0 entry of `docs/versioning.md` and in its proposal: only a run activated with the limit gets a horizon, and a root activated with an archive already present cannot cut below the first commit applied under the limit; payloads behind the cut are gone, and pin completeness is each holder plugin's contract; after a sweep only the latest save lineage restores, and exact replay across a sweep is given up; a paused month grows at the rate before the horizon, and the cut lags while an advance's steps outnumber the boundaries between advances; the filter grows with every `Outcome` and `Loss` key that leaves; the restore check does not find filter damage below the root (the strict prefill does, up to the cache's cap, and the offline audit beyond it); a misspelled owner plugin name in an archive name looks like an absent owner; commit directories are bounded in count, not yet in bytes. | When the downstream meets one; the byte bound on commit directories after its bench and adoption runs. |

### 4.3 Limits the downstream met and worked around (not filed)

| Id | Sev. | Crate | Limit | Downstream handling |
| --- | --- | --- | --- | --- |
| E-42 | Low | `canwu-movement` | Capacity pools are never retired, so a runtime holds at most 256 pools over its life. | Pools are opened sparingly; a long campaign may reach the limit. |
| E-43 | Low | `canwu-movement` | The holder-relative `movement_report` serves person holders only; institution owners get no report from it, and pool custodians learn booking identities from the host (they revoke by reading the runtime). | The application publishes its own movement knowledge for institutional holders. |

Also met downstream, both already in §4.2: E-34's activated lease that never expires (the application releases its
own leases) and E-37's publication-budget overshoot (the application's publishers reserve within the budget).

### 4.4 Engine facts the downstream design loop asked to confirm (answered 2026-10-19 from the 0.18.0 source; unchanged by 0.21.0)

1. Transition timing: **wrong as stated.** A transition manifest commits in the boundary it is ready in, never one
   boundary later. Its coordinator chooses `ready_at`, not the engine: a manifest registered in phase 7 may be ready in
   the same boundary; one registered in phase 10 or 12 must name a later boundary, at most 1,024 ahead. At `ready_at`
   the participants stage in phase 10, the kernel audits in phase 11, and the writes commit in that same boundary ("a
   manifest never spans two boundaries", `canwu-sim` `runtime/transitions.rs`, module docs and `ready_at_is_valid`).
   Only writes with `NextBoundary` visibility become readable from the next boundary. A boundary is a sequence number,
   not a day.
2. Correspondence planned legs: **yes for a trusted host adapter, no for a restricted viewer.** The adapter reads
   `typed_domain_record(&run, &correspondence_operation_ref(key))` and decodes a `CorrespondenceOperationRecord`, whose
   `route_plan.legs` hold each leg's connection, nodes, mode, and planned departure and arrival, beside the
   execution's legs and itinerary revisions. That is ground truth (dispatch publishes nothing to the sender or the
   carrier), so it must not reach an actor as it is. `CanwuViewer` has no domain-record read. The actor-relative way is
   to plan again from the actor's own knowledge (`planning_snapshot_from_knowledge_result` over
   `planning_knowledge_query()`, then `plan_route`), which matches the engine's plan only while the actor's knowledge is
   what the carrier planned with.

## 5. Next steps

1. **Next engine work, after 0.32.0:** the downstream's row G-141 (the production validators on any run), and W1
   and G-142 (archive filter lookups held for one boundary; a resource settle linear in its passes), which came out
   of the 0.32.0 measurements. All three are built and reviewed, uncommitted, in their own worktrees and in the
   integration worktree `.worktrees/int-033`; they ship as one release on the owner's word. The next package after
   them comes from the downstream's next gap rows (item 2) or the §4.2 limits (item 4).
2. **The downstream's adoption of 0.27.0 to 0.32.0** follows its own plan: it pins `=0.24.0` today; its package
   B761 moves it to `=0.27.0` (CM 0.157.0), B1049 to `=0.28.0`, and a package of its own to `=0.29.0` (planned for CM 0.158.0; adoption notes sent to its
   driver on 2026-12-05: `.worktrees/run-next/cm-adoption-0.29.md`); 0.30.0's notes went to its driver on 2026-12-06
   (`.worktrees/run-next/cm-adoption-0.30.md`); 0.31.0's on 2026-12-11 (`.worktrees/run-next/cm-adoption-0.31.md`), and its
   driver plans to skip `=0.30.0` and move straight to `=0.31.0` (CM 0.159.0). For 0.30.0 it reads the decision maps through methods (§1). For 0.29.0 it re-sizes its `DelayLeg` holds and
   removes its `Deviation (G-133)` stand-off (§1). For
   0.27.0 it must: add `kept_domain_record_version` to any type of its own that implements `CanwuRun`; skip
   tombstones (`DomainRecord::is_deleted()`) in `validate_activation` and in every decoder that reads all records;
   seed deleted records with a `null` payload; and **confirm that it mints a fresh resource grant id for every live
   acquisition** (a reused live id is now a recorded `idempotency_conflict`). For 0.28.0 it must commit the archive
   while `terminal_archive_waiting` is not empty, and read earlier participants through the new readers (§1); it
   plans to retest a refused and an expired participant. 0.31.0 answers the rows it has filed since 0.26.0 (G-115,
   G-121 to G-126, G-129, G-130, and G-136 to G-139; G-138 in its step A). Its adoption of 0.31.0 is a package of its
   own: the host duties are the upgrade notes of the 0.31.0 entry of `docs/versioning.md` (§1). 0.32.0 answers
   G-140; its adoption is a package of the downstream's own too, with the host duties in the upgrade notes of the
   0.32.0 entry (§1); its adoption notes went to the downstream's driver on 2026-12-18
   (`.worktrees/run-next/cm-adoption-0.32.md`). G-135 waits on the downstream's attribution print.
3. **The downstream's adoption of 0.24.0 to 0.26.0** follows its own plan (its ledger records the adoption of G-98 to
   G-102, G-110, G-111, and G-118 to G-120 at their pins; 0.26.0 brings G-119's release at its save points and
   G-120's revision for fallen or new authorities) and the rows it files against them. G-94's real check is still its
   `Daily` p99 past campaign month 22; if its clearing commits show E-59's re-hash, measure how old the cleared
   entries are before choosing anything.
4. Then the §4.2 limits by downstream need: **E-49** if a host wants malformed correspondence commands recorded
   rather than validated before sending; E-41's force-supply deferral if a host runs the reference economy near its
   byte cap; E-46 to E-47, the military limits (E-51), the 0.21.0 limits (E-52 to E-54), E-59, the 0.23.0 to 0.26.0
   limits (E-60 to E-66, E-68), the 0.28.0 limits (E-72), G-133's (E-73) and the `imbl` swap's (E-74) as the downstream's slices ask; §4.3 if the downstream
   asks.
5. Each change set follows the 0.18.0 pattern: one worktree and branch per package under `.worktrees/`, a proposal,
   durable tests that bite, an independent code review (two for persistence-heavy packages) and a delta review of the
   fixes, integration on a release branch, the pre-release tests of the release skill (the continuation gate
   included), then one release commit with the shared docs, the website (with its accuracy and copy reviews), and the
   skills.

## 6. Open decisions (owner)

Decisions the 0.21.0 run took under the owner's instruction of 2026-10-25 (address every open downstream row, release,
deploy the website, and move the downstream to the new release), each recorded in its proposal and listed here for the
owner to confirm:

1. **G-83's bounds.** `bookings_per_execution` counts what an execution keeps at once (closed and replaced bookings
   leave it) and is raised from 16 to 64, so a leg of more than 16 lots books them at once with room for a later leg's
   lots while the current leg is under way; a new runtime-wide bound `bookings_per_runtime` of 16,384 (0.20.0's implied
   maximum of 1,024 orders × 16) keeps the worst-case runtime record where it was. Rejected: counting only `Requested`
   and `Confirmed` against the bound while keeping the rest (the record still grows for the execution's life), a
   tombstone or digest chain, moving consumed bookings out at departure, a per-leg bound
   (`docs/proposals/movement-kept-bookings.md`).
2. **G-84's shape.** The per-ticket bias sits on `DecisionOption` (`bias: i64`, `with_bias`) beside the policy's own
   `with_option_bias`; the evaluator records the sum on the existing `DecisionOptionEvaluation::bias` (not two fields),
   the guarded policy's semantic hash does not cover ticket biases, and the bias is unbounded (the host clamps). It
   revises 0.20.0's decision 5 ("the option bias sits on `WeightedUtilityEvaluator` rather than `UtilityProfile` or
   `DecisionOption`"): the policy's standing bias stays there; the ticket's rides the option. The decision commitment
   moves to `canwu.commitment.decisions.v4` (commitment format 8) and the decision archive to format 2
   (`docs/proposals/decision-ticket-option-bias.md`).
3. **G-89's release is on `ReviseSiege`**, not `PlaceForce`: `ReviseSiegeV1::release` takes forces off either side of a
   siege under the siege's `expected_host_revision`, so every change to a siege's sides is a siege command, and a
   besieger that joined with `JoinSiege` can leave again; a release that would leave no besieger is refused
   (`LiftSiege` ends a siege), and one that leaves no defender lets the place fall `Abandoned` with nobody dispersed.
   Rejected: `PlaceForce` admitting a defender (`docs/proposals/military-engagement-revisions.md`). With it, from the
   same proposal: `OpenEngagementV1::max_minutes` rather than a second assault kind (G-86); the timed step as a public
   plugin ingress the host queues (`military_timed_step_v1`) rather than a delayed `Step` command, the commands its
   boundary admits applying in the next cut after the step (G-90); a join during the siege's assault or sortie that
   also enters that fight, and one owner refused on both sides of a siege by `JoinSiege` and `InvestSite` (G-87);
   `ReviseCrossing::defenders` replacing the list under `OrderCrossing`'s checks, the issuer controlling every
   defender it removes unless trusted or the crossing force's controller (G-88); no report queued for a subject whose
   sides name no holder, the queue staying in the registry (G-85).
4. **G-91's shape: a continuation restore is not a seal.** `sealed_evidence_cursor()` answers where the run's own last
   seal ended and is `None` until a run seals after it is created or restored, so the fiscal archive's citation check
   refuses only past a cut the run itself sealed; `canwu-fiscal` changes no code. Rejected: recording in the
   continuation checkpoint whether its cut was sealed (a checkpoint is byte-equal whether the writer sealed or not),
   letting the archive commit carry the cited bodies (larger than the gap), a seal the host makes and discards
   (`docs/proposals/fiscal-archive-after-continuation-restore.md`). A host that read the cursor for where retained
   evidence begins combines it with `continuation_base()` (versioning notes).
5. **The Chinese terms** of the release, in `docs/terminology.md` and both website term pages: 选项偏置 (option bias)
   widened to cover `DecisionOption::bias`; 票据选项偏置 (ticket option bias); 在持预订 (kept booking); 已了结预订 (closed
   booking); and the military terms 定时战斗步 (timed step), 加入围城 (siege join), 撤出围城 (siege release), 交战时限
   (engagement time limit), marked for the owner in `docs/terminology.md` until confirmed. The fiscal wording is kept and
   made exact (封存切点 is the run's own last seal; 起点切点 is not a seal); no new fiscal term.
6. **E-55 fixed in the release.** The release's continuation gate (never run workspace-wide for 0.20.0) failed 11
   `canwu-economy-reference` tests, the same on 0.20.0: the unpublished `canwu-force-supply-reference` root cited
   earlier versions of itself without declaring them, so a seal dropped them and the resource's later declaration
   was refused (`ArchiveNotReady`). Fixed in the reference crate, not the engine (the engine's refusal is its
   designed guard): the root declares those versions identity-only while a live acquisition, grant, or certificate
   cites them, and refuses a citation of a version it has not written; its root format moves 2 → 3. Reviewed and
   delta-reviewed; the whole gate passes.

Decisions the 0.22.0 package took (G-92 and G-93, `docs/proposals/host-side-targeted-reads.md`), for the owner to confirm:

7. **The Chinese term 已读资源根** (kept resource root), in `docs/terminology.md` and both website term pages, marked for
   the owner in `docs/terminology.md` until confirmed.
8. **`verify-targeted-reads` is opt-in.** The whole-root cross-check of the targeted resource helpers is a feature of
   `canwu-resource`, off by default and on only in Canwu's own tests, chosen over an always-on check (which made each
   helper cost a whole read in downstream debug builds and could panic there).

Decided by the owner for 0.22.1 (G-94, `docs/proposals/bounded-knowledge-pages.md`):

9. **Hash continuity over a bounded clearing cost** (owner, 2026-11-05, "release it" on the branch as built). The read-cut
   root keeps its material, kept as a running hash, so no stored read cut or hash over one changes; the price is E-59's
   one-time re-hash when an entry leaves. The chunked view root, which bounds that cost and changes the root, was not
   taken.

Decisions the 0.23.0 packages took (G-95 to G-97), each recorded in its proposal, for the owner to confirm:

10. **G-95's identity rule.** The technology plugin and both validators accept a cited version the run no longer holds
    by its identity (a committed boundary established it, not version zero, its record current, older than the
    current version and from a boundary no later than it), so sealed, restored, and uninterrupted runs decide alike; a
    forged identity that obeys the rule is accepted (E-60). A record's payload continuation also declares what each
    supersedable cited version declares. The restore validator reads through a trait in `canwu-technology`
    (`TechnologyRestoreAccess`), not new `CanwuRun` methods.
11. **G-96's shape.** Only the set command admits the own-name decision (the batch command keeps 0.22.1's rule), and
    receipts citing aggregated evidence record that one version, so the books equal the per-scope path's but for
    their citations and the state hash differs: a named departure from the gap row's equal state hash.
12. **G-97's shape.** A seat rebinding is host ingress, not a command, decided before any other ingress its boundary
    admits; only life state refuses a person (a detained or captive heir may hold the seat); the binding in force is
    in the checkpoint hash and the boundary chain, not in a commitment root or the authoritative state hash.
13. **The Chinese terms** of the release, in `docs/terminology.md` and both website term pages: 行动批次组 (fiscal
    action batch set), 本人名义决策 (decision in one's own name), 汇总执行证据 (aggregated execution evidence), 证据分项
    (evidence part), and 席位改绑 (seat rebinding), marked for the owner in `docs/terminology.md` until confirmed.

Decisions the 0.24.0 packages took (G-98 to G-102, G-110, G-111), each recorded in the 0.24.0 entry of
`docs/versioning.md`, for the owner to confirm:

14. **G-98's shape.** The host sets the mark at `DecisionMutation::Open` (`DecisionTicketDraft::custody_addressed`, a
    `DecisionCustodyAddress { custodian }`), as the run-11 corrected contract asks. Decided beyond the row: the mark
    refuses `DecisionAction::Command` options (the captive's answer could never be issued as a command); a missing
    captive keeps `decision_maker_unavailable` in `cancelled_tickets` (the row is silent); the same custodian's
    `Captive` ↔ `Detained` change keeps the ticket, and `Hostage` ends it with `custody_ended`; the controller
    exemption is narrow (only the decision maker as authority person); a mismatched custodian is
    `InvalidDecision` with no new error code; the custody pass of the sweep runs only for a person with an open
    custody-addressed ticket. Commitment format 9 (`decisions.v5`) and decision archive format 3; the snapshot,
    journal, paged, and continuation formats keep their numbers.
15. **G-111's shape, stricter than the row.** A tuple variant around a request struct with an `operation_key` and
    `expected_account_revision`, as every resource operation has; `capacity_after: Option<u64>` (`None` removes the
    bound); host-only ingress like a rescope. Beyond the row's "admitted when `capacity_after` ≥ the balance": a
    lowering must also leave room for the escrow of every open transfer naming the account; a closed account is
    refused (a rescope accepts one); a completion lease locking the account's current revision refuses the change.
16. **G-99's and G-110's shape.** `RecordFacilityCondition` carries a `ProductionEvidenceBinding` whose record may be
    of any kind, checked for currency and digest after the authority and fall rules; a record that changes nothing
    is refused; a `Repairing` facility takes none. `Expand`'s `capacity_after` is a per-capability map (the asset's
    capacity is one), at most 64 entries, none dropped or lowered; an `Expand` completes `Operational` at 1,000 ‰
    like every project, also from `Degraded`, `Damaged`, or `Repairing`. Fixed with them: a facility leaves the
    incident due index when it stops being eligible, and a completed project pins only its result's site and, at
    the result's generation, its capacity.
17. **G-100 to G-102's shape.** G-100: one command, `OpenGroupEngagements`, opens every
    engagement of the group; the shared forces' men are split by largest remainder at every step, the shared
    side's cohesion, shock, and order-confusion state are one figure copied to every open member, shared-side
    inputs and orders apply to the whole group, and the group keeps one step grid (a profile revision on one
    revises and resumes every open member); an opening share of 0 is refused and a member whose share falls to 0
    skips its step; siege assaults are not grouped. G-101: a surrender end cause (`SurrenderSiege`, `SiegeEndCause::Surrendered`) rather
    than a release from the assault, which could empty a side and still close as a storm. G-102: the rulebook's
    `confusion_per_day` with a carried remainder and a paid-up-to time (`SideStateV1::confusion_carry`,
    `confusion_paid_to`), charged by the plugin after the resolver for the minutes since the side was last
    charged, rather than a finer cohesion unit or a `StepProfileV1` field; the day is `siege.day_minutes`; the
    reference content keeps the figure 50 under the new unit. Military `SCHEMA_VERSION` 3.
18. **No proposals for 0.24.0.** The packages were built from the gap rows under the owner's request to finish the
    open gap changes; the contract is the 0.24.0 entry of `docs/versioning.md`, the rustdoc, and the crate READMEs,
    with `docs/proposals/military-engagements.md` updated in place.

**Terms for the owner to confirm** (0.24.0; in `docs/terminology.md` and both website term pages, marked for the
owner in `docs/terminology.md` until confirmed):

| English | Proposed 中文 | Code |
| --- | --- | --- |
| custody-addressed ticket | 在押人物票据 | `DecisionTicketDraft::custody_addressed`, `DecisionCustodyAddress` |
| account capacity change | 账户容量变更 | `ResourceOperationRequestV1::SetAccountCapacity`, `enqueue_resource_account_capacity` |
| facility condition record | 设施状况记录 | `ProductionOperation::RecordFacilityCondition` |
| expansion project | 扩建项目 | `FacilityProjectKind::Expand` |
| command group | 指挥组 | `CommandGroupV1` |
| engagement group | 交战组 | `EngagementGroupV1`, `OpenGroupEngagements` |
| siege surrender | 围城投降 | `SurrenderSiege`, `SiegeEndCause::Surrendered` |
| daily confusion cost | 每日号令混乱代价 | `CohesionRuleV1::confusion_per_day` |

The pages also use, without a term row, 看管方 for a custodian (already on the integration page) and 号令混乱 for
order confusion.

Decisions the 0.25.0 package took (G-118), recorded in the 0.25.0 entry of `docs/versioning.md`, for the owner to
confirm:

19. **G-118's shape.** A request fulfilled to its quantity moves, with all of its receipts, into one of
    `FISCAL_SETTLED_BUCKETS` (8) per-scope `canwu.fiscal:settled` records chosen by a digest of its request ID; a
    bucket is never retired. Eight rather than sixteen: every record keeps one retained seal receipt for good, so more
    buckets cost more records for the run, while a bucket write costs about an eighth of the scope's unarchived
    settled history. Rejected: one record per settled request (records without bound, and a deleted identity can
    never be reused) and tombstones. The book keeps per-assessment settled figures, so totals, reports, caps and
    invariants read as before; the archive merges the entries back (archive blob format stays 1); watermarks are
    untouched. Part (b), close with a remainder, was not built: `CloseAccountingCycle` already closes such a book.
20. **The Chinese term** of the release, in `docs/terminology.md` and both website term pages: 结清分桶 (settled
    bucket).

Decided by the owner for 0.27.0 (G-117, E-69; the 0.27.0 entry of `docs/versioning.md`):

21. **Payload-free tombstones** (owner, 2026-11-28). `Delete` leaves a tombstone that holds JSON `null`, for every
    record kind, so a delete frees the payload; a create-only record is retired without a successor and then
    deleted by its owning plugin only. Decided with it, for the owner to confirm: a refused successor or `Update`
    fails the boundary like any refused `MutateRecord` (no recorded-rejection path); the kept read is a new required
    `CanwuRun` method; the Ming fiscal validator reads receipt evidence through it.
22. **E-69 joined the line** (owner, 2026-11-28, "fix and release"). Decided with it, for the owner to confirm: a
    grant id is unique among live external participants, and a reuse is a recorded `idempotency_conflict`
    (`invalid_domain_record` in the economy reference), where 0.26.0 accepted it; an ended participant's id stays
    reusable.
23. **The Chinese terms** of the release, in `docs/terminology.md` and both website term pages: 只可创建 (create-only),
    退役 (retire, of a domain record), and 墓碑 (tombstone), marked for the owner in `docs/terminology.md` until
    confirmed.

Decided by the owner after 0.27.0:

24. **E-71 is closed, not fixed** (owner, 2026-11-30, "Close E-71"). A deleted initial-scenario record keeps its
    seeded payload in memory and in continuation saves; a host that will drop evidence creates it at runtime, not in
    the initial scenario. A design that dropped those payloads from continuation saves (commitment format 10) was
    built and reviewed on 2026-11-29 and set aside: it withdrew 0.27.0's rule that a seeded version stays readable
    through `kept_domain_record_version`, which the Ming fiscal validator and production's restore validation rely
    on, and left no way to keep a seeded body. Its diff and proposal are archived outside the repository, in the
    Canwu dev agent's run folder (`.worktrees/run-next/e71-archive/`), not on a branch.

The owner confirmed the 0.28.0 line's three items on 2026-12-11 (card CW31-Q3 (a)): E-50's shape with its two build
details (a late `CompleteExternalParticipant` after the archive commit is a recorded `not_found` refusal that spends
its key; at most 5 queued outcomes per participant and 5,120 in all), the term 归档队列, and keeping every ended
participant's record for now (the reference-tracked proposal is not built). They are recorded in
`docs/proposals/external-participant-retirement.md` and the term sheets. The owner confirmed the 0.31.0 terms the
same day (card CW31-Q2 (b)): 需求失效延后 and 基点 as written, and 归档上限 (archive horizon) in place of 归档视界.
The owner confirmed the five 0.32.0 terms on 2026-12-12 (card CW32-Q2 (a)), as written: 归档上限步 (horizon step),
归档引用声明 (archive pin), 拒绝线 (refusal line), 切点 (cut), and 归档上限过滤器 (horizon filter).

Every decision through 0.20.0 is decided and confirmed by the owner and recorded in its proposals, its
`docs/versioning.md` entry, and the term sheets.

## 7. Working rules

- Follow `AGENTS.md`: change-surface map, independent review for persistence, replay, determinism, and performance changes, tests only as durable evidence, and one coherent commit per change set when a commit is asked for.
- Test in proportion to the change; the integrating agent runs the full verification once for the integrated whole, and the pre-release tests of the release skill (the continuation gate included) once before tagging.
- Keep application vocabulary out of the core: proposals describe generic contracts, and downstream ids (`G-nn`) appear only as "downstream gap G-nn".
- A plugin boundary decision must not depend on retained evidence: sealing removes it and exact replay keeps it. Read record versions through `replay_stable_domain_record_version`, knowledge to supersede through `knowledge_heads`, and treat `knowledge_changes_by_correlation*` as evidence reads. Never declare initial-scenario record versions as payload-required (refused at load since 0.18.0); declare the versions a hot record cites identity-only where no rule reads their bodies (0.20.0).
- An expected refusal is a recorded rejection, a skipped packet with a trace, or a deferral, never a failed boundary: a failed boundary cannot be stepped past, and due ingress cannot be cancelled. Every new operation states which refusals can still fail a boundary. A knowledge publisher reads the publication budget before it proposes, and checks its holder with `knowledge_holder_accepts_publication` before it reserves or publishes.
- Never iterate an `im` ordered map or set in reverse and never use `get_prev` / `lookup_prev` (im 15.1 drops elements past three tree levels); forward ranges with a lower bound, full forward iteration, and `get_min` / `get_max` are safe. Runtime state and journals are shared (`im`, `Arc`, `SharedJournal`): change them only through their copy-on-write methods.
- Same version only: no compatibility work with an earlier release's bytes or hashes.
- Workers in parallel worktrees use their own `target` dir and their own scratch file names (a shared `CARGO_TARGET_DIR` runs stale binaries; shared scratch names get overwritten).
- Releases, tags, crates.io publication, and yanks are the owner's.
- When a row ships, delete it here, record it in its proposal and `docs/versioning.md`, and the downstream ledger records the adoption.
