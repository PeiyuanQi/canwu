# Fiscal Scope Install at Runtime

Status: proposed (G-124), not released. Code in `canwu-fiscal`; the
acceptance fixture is
`crates/extensions/canwu-fiscal/tests/fiscal_runtime_scope_install.rs`.

## Problem

The downstream row:

> **Contract:** `FiscalAction::InstallScope { binding: FiscalScopeBinding }`,
> admitted under the binding's institution's authority in a boundary like the
> other actions: it adds the scope with an empty ledger (making its office and
> jurisdiction as `add_scope` does), refuses an id already bound (no replace
> at runtime), and is digested and snapshotted with the root.

Today a scope binding enters a run only through `FiscalState::add_scope`,
when the scenario is authored. A county captured during a campaign cannot be
assessed or collected by the captor's office, because that office has no
scope for it. Hosts work around this by installing every possible captor
scope at genesis.

## Contract

- `FiscalAction::InstallScope { binding }` targets the office of
  `binding.institution`. The issuer acts under an authority binding of that
  institution, as its principal or acting actor, as for the other scope
  actions. A binding of another institution, an audit binding, or an
  appointment policy is refused at admission. The office always exists,
  because the issuer's authority binding lives in it.
- Settlement does what `add_scope` does on an authored state. It makes an
  empty ledger at revision 1, ranked in ID order among its office's scopes,
  and the scopes after it move down one rank. It makes the region's
  jurisdiction if the region had no scope. It adds the scope to the office
  and jurisdiction counts and mechanisms, to both scope indexes, to the
  root's new `scope_count`, and to the rows of every observer that sees the
  office. Any observer whose rows moved is owed every part of the cycles its
  report shows again. The report system publishes only the parts that
  changed.
- These refusals are recorded outcomes on the office's ring, with the
  settled event's reason:
  - an ID already bound, at genesis or by an earlier install:
    `FISCAL_SCOPE_ALREADY_BOUND`. Ledgers are never deleted and the archive
    takes only books, so an ID once bound is never reused.
  - a binding that fails the ledger check every authored ledger passes
    (region not in the catalog, institution reference too long).
  - a state that already has `MAX_FISCAL_SCOPE_BINDINGS` scopes:
    `FISCAL_SCOPE_BINDINGS_EXHAUSTED`.
  - observer rows past `MAX_FISCAL_OBSERVER_ROWS` (observers have the row
    cap only, no byte budget), a re-ranked ledger past its byte budget with
    its ring reserve (`FISCAL_RECORD_BUDGET_EXHAUSTED`), or the boundary's
    ledger-write limit (`FISCAL_BOUNDARY_ACTION_LIMIT`). The write limit is
    counted from the office's index before any of the office's ledgers is
    loaded.
- Settlement re-checks that the issuer's binding belongs to the binding's
  institution. This is defensive: `RebindAuthority` replaces only the
  persons of a binding, never its institution, so the check cannot fail
  after admission passed.
- A refused install keeps nothing it would have changed. Settlement builds
  the install on a copy, plans the new index pages before any bookkeeping
  (an unreadable page, or an index that already lists the ID, refuses the
  install there), and takes the copy and the pages back only when every
  check passed. The report-queue pages of the office's observers, which the
  relayout's owed work joins, are read while the install's records load,
  so taking the install back reads nothing that could fail. Only the
  office's outcome ring records the refusal.
- Refusal order. Settlement checks an install in this order and records the
  first reason that applies:
  1. a stale revision;
  2. the ledger-write limit (`FISCAL_BOUNDARY_ACTION_LIMIT`), for an ID not
     yet bound, counted from the office's index;
  3. the issuer's authority (an earlier entry of the boundary may have
     rebound the issuer's binding);
  4. the per-boundary and per-record action limits
     (`FISCAL_BOUNDARY_ACTION_LIMIT`, `FISCAL_RECORD_ACTION_LIMIT`);
  5. an ID already bound (`FISCAL_SCOPE_ALREADY_BOUND`);
  6. the binding's institution (the defensive re-check);
  7. the scope cap (`FISCAL_SCOPE_BINDINGS_EXHAUSTED`);
  8. the validity, byte budgets and row cap of every new or changed record.

  So an install past the ledger-write limit whose issuer also lost his
  authority shows the limit. No state differs between the orders.
- Malformed IDs and over-long subject text are refused at admission, like
  every other action's bounds.
- An install may be an entry of a batch or a batch set.
- Same boundary (confirmed from the code and tested by
  `an_action_on_the_new_scope_waits_for_the_boundary_after_the_install`):
  admission runs at the event-ingress phase and reads the records as they
  stood at the start of the boundary; the install settles in the
  domain-delta phase of the boundary after the one that admitted it. So an
  action on the new scope sent in the install's boundary as a separate
  command is refused at admission with "fiscal action scope is
  unavailable", and the install still settles. Carried in the same batch
  as the install, it refuses the whole batch command at admission, the
  install included (CM Design, 2026-12-10: this stays). A capture
  therefore takes two commands: the install, then, after its `Applied`
  outcome, the action on the new ledger, against revision 1.

## Alternatives rejected

- **A host ingress instead of an action.** The row asks for an action
  admitted under the institution's authority, and an ingress would bypass
  the authority check and the outcome ring.
- **Replace or rebind on an existing ID.** The row says no replace at
  runtime. A replace would orphan books and settled buckets keyed by the old
  binding.
- **Append the new scope at the end of the office's ranks.** This would make
  a runtime state differ from the same state authored with `add_scope`, which
  ranks in ID order. Every derived-field check and the record audit would
  then need a second rule. Ranking in ID order costs a ledger rewrite for
  each later scope, and hosts avoid that cost by picking IDs that sort last.
- **Target the new ledger.** It does not exist at admission, and admission
  needs an existing target and revision.

## Persistence and replay

- `FISCAL_RUNTIME_SCHEMA_VERSION` 7 → 8. The root gains `scope_count`
  (derived, `skip_serializing_if` zero), and scope index pages are now
  rewritten.
- The index record schema loses `CreateOnly`. The settlement system now
  writes `canwu.fiscal:index`, and the report system still only reads it.
- The fiscal plugin version moves from `0.7.0-experimental` to
  `0.8.0-experimental`.
- The semantic hash moves from
  `c0ec6a495b2679dd773d182eb3bf796bca2b9332b56f9052d4b188f540581475` to
  `27b25a2007e07e8fa89eba1dda304467f417e2ae9e726854ae3a265e69984d2b`, the
  BLAKE3 of `canwu-fiscal plugin semantic hash 0.8.0-experimental: a fiscal
  scope installed in a running campaign`. (Integration: superseded by the
  combined 0.31.0 hash `52a26ae351e7334034c49cc9a8ee389e73dcc175b2ecf07c17429adc5bc54bf4`,
  which also names G-138's archive horizon; the 0.31.0 entry of
  `docs/versioning.md` gives its line in full.)
- The install writes only through the action packet and boundary records,
  so restore, continuation checkpoints, and journal replay carry it like any
  other action. Records stay the exact partition of the state, as
  `audit_fiscal_record_set` checks.
- A 0.30.0 save is refused because its semantic hash and schema version
  differ. Under the same-version rule there is no migration.

## Known limits

- The cost of an install grows with:
  - the ledgers of its office that sort after its ID, each rewritten for its
    rank;
  - the observers of the office, and the offices each sees after it;
  - the index pages from its place on.

  A host that gives captured scopes IDs sorting after the office's existing
  ones rewrites no other ledger and only the last index page.
- An install that would rewrite more ledgers than
  `MAX_FISCAL_LEDGER_WRITES_PER_BOUNDARY` is refused with the boundary-limit
  reason, found from the office's index before those ledgers load.
- The office and observer rewrites a relayout causes (the observers of the
  office times the offices each sees after it) have no per-boundary bound of
  their own.
- A re-ranked ledger that already sits inside its ring reserve makes every
  install that sorts before it fail with `FISCAL_RECORD_BUDGET_EXHAUSTED`, a
  reason about another record. IDs that sort last avoid it.
- An action on the new scope cannot ride in the install's boundary (see
  the contract).
- There is still no runtime removal or transfer of a scope. A county lost
  again stays bound to its captor's office, and the host stops acting on it.
- An observer that sees the office republishes the cycles whose rows moved.
  With many observers, that is a report burst in the install's boundary,
  bounded by the usual publication limits.

## Acceptance mapping

All in `crates/extensions/canwu-fiscal/tests/fiscal_runtime_scope_install.rs`
unless named otherwise.

| Row sentence or rule | Test |
| --- | --- |
| (a) installed mid-campaign under a second office, assesses and collects, receipts on its own ledger; jurisdiction made, observer rows moved, report republished | `a_scope_installed_under_a_second_office_assesses_and_collects` |
| (b) a second install of the same id is refused with a reason; an install under another institution's binding is refused at admission | `a_second_install_of_the_same_id_is_refused_with_a_reason` |
| (c) save and continue after the install keeps the scope and its ledger | `a_save_after_the_install_keeps_the_scope_and_its_ledger` |
| (d) a replay of the same inputs gives the same digests | `a_replay_of_the_same_inputs_gives_the_same_digests` |
| (e) an install whose ID sorts last rewrites no other ledger | `an_install_whose_id_sorts_last_rewrites_no_other_ledger` |
| index pages re-chunked across a full page | `an_install_on_a_full_index_page_carries_its_last_scope_to_the_next_page` |
| same batch and same boundary rule | `an_action_on_the_new_scope_waits_for_the_boundary_after_the_install` |
| a refused install keeps nothing | `a_refused_install_leaves_no_index_page_ledger_or_observer_row_behind` |
| the root's `scope_count` is checked on restore | `tests/fiscal_record_partition.rs`, `a_derived_field_out_of_step_is_refused` |
