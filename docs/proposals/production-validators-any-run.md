# Production restore validators on any run handle (G-141)

## Problem

CM restores saves into a `CompactedCanwu` (G-138 step A). The production
check it runs on load, `validate_production_runtime_with_archives`, took
`&Canwu`, so a host could not run it on a restored compact run. The row asks
that it, `validate_production_runtime`, and the private function behind both
take `H: canwu_api::CanwuRun + ?Sized`, as `check_production_archive_restore`
already does, and give the same result on both handles from the same stores.
A save must validate on the restored handle exactly as the live run does,
with no format change (CM Design ruling, fix 1).

## Contract

- `validate_production_runtime<H: CanwuRun + ?Sized>(&H)` and
  `validate_production_runtime_with_archives<H: CanwuRun + ?Sized>(&H, …)`
  take either handle, or `&dyn CanwuRun`.
- `CanwuRun` gains nine required methods, each the method of the same name on
  both handles: `domain_record_version`, `knowledge`, `boundaries`,
  `command_attempts`, `random_draws`, `decision_ticket`, `decision_trace`,
  `continuation_base`, and `evidence_exists`. `Canwu` gains an inherent
  `continuation_base`; both handles read it from one engine read
  (`Simulation::continuation_base`), `None` on a `Canwu`. Every `CanwuRun`
  read stays on the trusted-host side; none reaches an actor.
- The handle's history cut is the end of its last seal, else its continuation
  base; a `Canwu` has none.
- A decision receipt's command attempt is checked with
  `evidence_exists(EvidenceRef::CommandAttempt(id))`, which answers from the
  run's counters: an attempt behind the cut exists, an ID never issued does
  not. On a run that holds its history this is the old answer.
- An incident receipt whose evaluation boundary is at or behind the cut skips
  the draw match and the source-version lookup. After a continuation restore,
  the continuation hash that `from_continuation_checkpoint_verified` compared
  covers its bytes; after a seal or a release, the production boundary that
  wrote it built it from its own draws, so only a re-validation is skipped.
  Every later receipt is checked in full, as before.
- Activation keeps unchecked receipts away from a cut (fixes 3 and 4). At
  every activation (a run's creation and the start of an exact replay with
  count 0, a snapshot or checkpoint-and-journal rehydration, a continuation
  restore) the kernel calls the new provided
  `SimulationPlugin::validate_activation_in` with a `PluginActivationContext`:
  the run's committed boundary count, and reads of its retained journal
  limited to the activating plugin's own records and random streams.
  Production refuses an incident receipt evaluated above the count (so a
  host-seeded receipt never forms a run) and, when its evaluation boundary is
  retained, one whose source version and digest that boundary did not write
  or whose trigger and severity samples are not among that boundary's draws.
  All three refusals are `InvalidDomainRecord` with their own messages; no
  format, hash, or semantic hash changes. A delegating plugin must forward
  `validate_activation_in` as well.
- Invariant: a receipt's source version is written by its own evaluation
  boundary (`active_roots` plus phase 10 after `AtomicDomainCommit`), so a
  receipt after the cut always finds its source boundary and its draws
  retained.
- Everything else is unchanged. No `&Canwu` twin and no shim (same version
  only).

## Alternatives rejected

- A crate-private trait in `canwu-production` over both handles: the bound
  would not be `CanwuRun`, which the row names, and a host holding a
  `dyn CanwuRun` could not call the check.
- Reading superseded bodies through `kept_domain_record_version`: it adds an
  evidence-time lookup per body and could, in principle, answer differently
  from the inherent read the check used.
- Declaring the incident draws and source version so the continuation closure
  keeps them: a persisted-shape and closure change, ruled out by "no format
  change".

## Persistence and replay

No persisted shape, format number, hash domain, or plugin semantic hash
changes. The check runs outside every boundary. `CanwuRun` gaining required
methods is source-incompatible for a type outside the workspace that
implements it; it adds the nine reads.

## Known limits

- A pre-cut incident receipt behind a continuation base is trusted on the
  strength of the continuation hash. A host that restores through the
  unverified `from_continuation_checkpoint_with_plugins` gets the checkpoint's
  own embedded hash, which detects corruption only, so a deliberately
  re-hashed receipt there is caught only by the state's own commitments.
- Activation re-reads a receipt only when its evaluation boundary is
  retained. A continuation restore retains no boundary, so there it checks
  the count only and relies on the continuation hash; the unverified-restore
  limit above applies to those receipts. A full-history restore (snapshot or
  checkpoint and journal) retains every boundary, so its receipts' count,
  source, and draws are all checked at activation; anything else in it is
  checked by `validate_production_runtime`, which a host should run before
  the restored run's first seal.
- The continuation gate's `gate_restore_continuation` (feature
  `continuation-gate`, `#[doc(hidden)]`) adopts the source run's registry and
  skips activation, as it always has.

## Acceptance

`crates/extensions/canwu-production/tests/gap_g141_validate_on_compacted.rs`:

- `an_archived_save_validates_alike_on_the_live_and_the_compacted_handle`
- `an_unarchived_save_validates_alike_without_providers`
- `a_missing_archived_record_is_refused_alike_on_both_handles`

`crates/extensions/canwu-production/tests/g3_contract.rs`:

- `a_held_input_whose_consumed_leg_was_archived_restores_from_the_resource_archive`
  (extended: both handles, and a missing leg blob refused alike)
- `gap_g141_history_cut::a_pre_cut_incident_receipt_validates_alike_on_both_handles`
- `gap_g141_history_cut::a_pre_cut_decision_receipt_validates_alike_on_both_handles`
- `gap_g141_history_cut::a_tampered_pre_cut_incident_receipt_is_refused_by_the_continuation_hash`
- `gap_g141_history_cut::forged_pre_cut_attempt_ids_are_refused_alike_on_both_handles`
- `gap_g141_history_cut::a_post_cut_incident_receipt_is_checked_in_full_on_both_handles`
- `gap_g141_history_cut::an_initial_incident_receipt_is_refused_at_activation`
- `gap_g141_history_cut::boundary_written_receipts_pass_rehydration_and_continuation_restore`
- `gap_g141_history_cut::a_forged_source_is_refused_on_a_real_rehydration`
- `gap_g141_history_cut::forged_draws_are_refused_on_a_full_history_restore`
- `persistence::tests::the_activation_context_reads_only_the_plugins_own_records`
  (unit test in `canwu-sim`)
