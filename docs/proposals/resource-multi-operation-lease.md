# Resource: one lease for several operations of a day (G-125)

Status: built for 0.31.0 (package G-125). Not yet reviewed.

## Problem

The row (CM 59, G-125), verbatim:

> **Contract:** a multi-credit `CompletionOperationBindingV1`: one lease binds several credits of one holder, and
> several debits of one account, in one day-open batch. **Acceptance (Canwu test):** the court's pool holder books N
> same-day credits on one day-open; two carts from one account on one day each leave the day after their own debit;
> a cart's chest takes its silver on its arrival day (CM Design, helpers §K 3, §BL 3, §BR 4). If the worker finds the
> lease cannot give the second, a new gap is filed then (the next free id).

In 0.30.0 three things together let a holder settle one leased operation per minute:

1. A holder's admission epoch (`request_acquisition_in`) moves its next eligible minute on by
   `reacquire_cooldown_minutes` (at least 1) with every lease, so a holder takes one lease a minute.
2. A lease consumes its one grant for exactly one operation key (`consume_completion_certificate`), and that grant
   locks exactly the operation's targets.
3. A credit or debit moves its account to a new revision, so a second lease taken for the same minute on the old
   revision is stale, and one on the new revision cannot exist until the first has settled.

So a host that opens a day at one boundary books the holder's first credit that day and the rest one day-open each.

Engine terms for the three acceptance points:

1. One holder, N credits due at one instant: all N settle in one boundary at that instant.
2. One account, two transfers started at one instant: both debits settle at that instant, each under its own key,
   so each transfer can leave the next day.
3. A transfer's acceptance into an account that also takes another credit at the arrival instant settles at that
   instant, not a day later.

## Contract

`EligibilityEnvelopeV1` gains `operation_batch: Vec<CompletionBatchMemberV1>`. A member is an operation key, a
`CompletionOperationBindingV1`, and its exact targets as the lease finds them (its account, allocation leg, demand,
or transfer revisions, and its evidence). An envelope binds one operation (`operation_binding`) or a batch, never both. A batch
has 1 to `MAX_COMPLETION_BATCH_MEMBERS` (6) members with distinct keys, in key order. Each member is a `Credit`,
`ExternalOutflow`, `Loss` (of account stock or of part of a transfer's escrow), `BeginTransfer`, or `CompleteTransfer`,
with a positive quantity, at least one target, and no reserved key. No two members name the same external record.
`EligibilityEnvelopeV1::bound_to_batch` builds it. The envelope digest covers the batch, members' targets included,
so the activation certificate binds it.

A batch lease:

- is taken in one step (`SingleStepLease`); the four-step `Acquire` refuses a batch. Its only participant is the
  resource plugin.
- reserves exactly the terminal records its lifecycle writes as reserved work, up to
  `MAX_BATCH_COMPLETION_RECEIPTS` (64), instead of the fixed 16 a one-operation lease reserves. Its recipe's
  `receipts` must equal that sum. Room accounting already counts each lease's own `recipe.receipts`. The sum is 2
  for a closing `Release` (its outcome and receipt, reserved work), plus each member's records
  (`CompletionBatchMemberV1::terminal_records`). The activation's own outcome and receipt are not reserved: the
  activation is ordinary work, measured when the lease is taken beside every reservation, its own included.
  - **2** for a `Credit` or an `ExternalOutflow`: outcome and receipt.
  - **3** for a `Loss`: with its loss record.
  - **5 + L** for a `BeginTransfer`: outcome and receipt, plus the transfer's advances while the lease holds it,
    which are reserved work: its dispatch, its arrival, and one recall (a cancellation, or a `ReturnPending` advance
    from `ArrivalPending`; a transfer is recalled at most once, and a return has no further advances). L is the
    intermediate links the member declares (`intermediate_links`, at most 13, the most a transfer records), 1 each.
    The host knows the route at activation; the engine does not, so the member declares it. An intermediate
    advance past L is refused as `limit_exceeded` and measured as ordinary work, so it never takes a lease's
    reserved room; the cart still arrives or is recalled within its reservation.
  - **5 + 2k** for a `CompleteTransfer` of any disposition (`AcceptLocal`, transport acceptance, `Return`, `Lose`,
    `ExternalOutflow`): outcome, receipt, the transfer's terminal record, a fulfillment, loss, or outflow record, and
    the demand's closure record, plus 2 for each of the demand's k reservations, whose allocation leg and reservation
    the closure writes. The member declares k (`closure_reservations`); the activation refuses a k below what the
    transfer's demand holds then, and `ResourceState::demand_closure_reservations(transfer)` gives the host that
    number. k can grow while the lease holds: an allocation pass reserves toward an open demand's remainder without
    moving the demand's revision, and lease locks do not hold back allocation. So a member whose demand would close
    at its settlement with more than k reservations is refused alone, as `limit_exceeded`, before anything is
    written. The rejection is recorded under the member's key, which is spent. The host `Release`s the batch, which
    frees the member's own targets at once (below), and ends the transfer under another lease. A demand that does
    not close at that member writes no closure, so the reservation is an upper bound.

  A pure host helper, `batch_lease_can_fit(members)`, returns that sum, or a `CompletionBatchBudgetReasonV1`, and
  the activation checks the record budget exactly the same way, so a host plans how to split a day's work before it
  sends any. Examples: six credits reserve 14; two one-leg cart acceptances and a credit 2 + 7 + 7 + 2 = 18; four
  carts with no intermediate link 22; four carts with 13 links each (74) do not fit, nor do six acceptances of
  three-leg demands (68).

  The helper answers for records only. A larger reservation also costs more completion units: 1,024 a reserved
  record plus the recipe's other terms (`CompletionCapacityRecipeV1::batch_lease_units`; 66,049 for 64 records with
  2 mutations and 1 KB). The activation refuses a lease whose units pass its partition's guarantee (Guaranteed) or
  burst maximum (SharedBurst), or what the run budget has left. A root needs `max_archive_candidates` of at least
  the reservation plus 2, or the lease never fits. A host sizes its partitions for the largest batch it sends.

  The recipe's `receipts` is what the lease reserves when it is taken. As members settle, the room it holds falls to
  what is left to write (integration fix X1, 0.31.0): the full share of each member still to be redeemed, a
  `BeginTransfer` member's share less its outcome while its transfer is open, nothing for a member that settled or
  was released, and the 2 for a closing `Release` until the lease ends. The count reads only the lease book's
  acquisitions and member states, which the live root holds, so a restored or grafted root measures room as the
  live one did. Members' own work is measured against the budgets alone, as before, so a member still to settle
  fits, unless work the limits below name (link overruns, refusals of reserved work) took its room. Example: a day's lease of a credit and two cart starts reserves 14; once the credit and both starts
  settle it holds 2 + 4 + 4 = 10, and once one cart has arrived 6, until the last cart arrives.
- locks, at grant time, exactly the targets its members name together, no more.
- authorizes each member once, at the lease's eligibility instant, under the member's own operation key. The member
  must admit the operation's kind, disposition, and quantity. The operation's targets must all be locked by the grant
  now and, with each account or transfer revision mapped back to the one the lease found, be exactly the member's
  targets: the exact-cover rule of a one-operation lease, per member. So a member cannot cite another member's
  evidence or move its quantity into another account the lease locks. The first member moves the grant to
  `Consumed`.
- lets each member name an account or transfer revision as the lease found it. Before the operation runs, such a
  revision is replaced by the latest revision the lease follows of that record, the one the batch's earlier members
  left. So the members settle one after the other in one boundary, against the record as the batch left it, like the
  items of a `ConsumeBatch`. The outcome keeps the digest of the request as sent; the revision a member settled
  against is not recorded.
- settles its members in the order their operations settle: the order the plugin admits them, in a run its
  canonical ingress order, not key order. When stock or capacity runs short, the member that settles later is the
  one refused. A host that has a priority sends its operations in that order.
- while a member is still to be redeemed, follows the accounts and transfers each member settles to their new
  revisions: the grant locks those too. Another lease, a rescope, or a capacity change cannot take them in between.
  An operation that does not check lease locks (a protected floor install, a transfer advance or cancellation) can
  still move such a record; a later member naming it is then refused as stale, never applied against a state its
  host did not mean. Once no member is waiting, the grant gives the followed revisions back and keeps exactly what
  it found, as a one-operation lease does.
- records each member's own outcome and its own `Completed` receipt.
- completes, with its reports, once every member has settled or been released. A `BeginTransfer` member counts as
  settled when its transfer reaches its terminal disposition, as the start lease of one transfer does today.
- is ended early by `Release`. That gives up every member not yet redeemed, and the lease completes then, or when the
  last transfer it started ends. The `Release` gives up at once the locks on every target only given-up members
  name (a refused or unsent member's transfer, evidence, leg, or demand), so another lease can take them while a
  cart the batch started is still on the road. A target an unreleased member also names (a shared account) stays
  locked, as the lease found it, until the lease completes.

A member whose operation names targets other than its own (another member's evidence, an unlocked revision) is
admitted as a tracked command, because tracked admission checks only that the command is a member within its binding,
and is refused at settlement. That refusal is recorded under the member's key, so the key is spent: a corrected
resend is refused at admission as a reused key, and the member can only be released. A lease of one operation
behaves the same way in 0.30.0.

A member that fails is refused alone: the operation is a recorded rejection, the root is restored to before it (no
member state, grant state, lock, or receipt changes), and the other members settle. The refused member's key carries
the rejection; it cannot settle again after the eligibility instant, and the lease keeps its locks, the followed
ones included, until the host `Release`s it, which frees the targets only that member names. A corrected operation
needs a new lease and a new operation key.

Tracked commands: a tracked command may redeem a batch lease only under one of its member keys and within that
member's binding. A tracked external inflow credit may redeem a batch as well as a bound lease. A holder's tracked
`Acquire` may carry neither a binding nor a batch.

A lease without a batch behaves, encodes, and digests exactly as in 0.30.0.

## Alternatives rejected

- **Several leases per holder per minute** (drop or bypass the cooldown). This leaves point 3 open: the second lease
  cannot lock the account revision the first operation will make. It also weakens the per-holder admission budget the
  partitions exist for.
- **A list of bindings without key-per-member.** One certificate key for several operations would give them one
  outcome identity. Each operation must keep its own key, outcome, and receipt.
- **All-or-nothing batch operation** (a new request kind settling every member at once). That is a parallel lease
  kind and a parallel request kind. It also makes one bad credit refuse a whole day's pay. Separate operations under
  one lease keep every existing request and refusal.
- **Locks on "any revision" of an account.** A looser lock would let other work change the record between members.
  Following the exact revisions the members produce keeps every lock exact.

## Persistence and replay

- `RESOURCE_STATE_FORMAT_VERSION` 8 → 9. The envelope's `operation_batch` (members with their targets) and the
  lease book's `batch_members` (per batch lease, the members no longer waiting: `settled`, `transfer_open`,
  `released`) are omitted while empty. A root without batch leases encodes as before except for the format number;
  a test pins a non-batch envelope's digest, unbound and bound, to its 0.30.0 value.
- A member's `closure_reservations` and `intermediate_links` are omitted while 0, so a batch without them encodes
  as before this field existed. A batch lease's recipe may hold up to 64 receipts; the book's validation checks
  that it equals `batch_lease_can_fit` of its members, and a lease without a batch still holds at most 16.
  `CompletionCapacityRecipeV1::validate` and `canonical_units` keep the 16 bound for every other caller.
- `RESOURCE_SEMANTIC_HASH` moves to `29349591b5d51aa53ba156c7faf027d5dc5777cb98b613eed8bdb859195d6863`, the BLAKE3 of
  this package's own 0.31.0 line. It is recomputed at the merge with the other 0.31.0 resource packages. (Integration: superseded by the combined 0.31.0 hash `d4e29955e8b7dc765986c0fbf8f020d562f2d7a3f1c197f2827a6b1cb9d89b9b`, whose line also names G-122's demand expiry and says a batch lease "reserves at most" its members' records; the line is recorded in `plugin.rs` and in the 0.31.0 entry of `docs/versioning.md`.) A 0.30.0 save is refused at load by the plugin semantic hash and the format
  number, under the same-version-only rule.
- Everything is ordered (`BTreeMap`, key-sorted members, sorted target lists), so restore, replay, and forks see the
  same state. The followed locks are part of the grant's `target_versions` and of `target_locks`, which the book's
  validation already checks against each other. Restore validation also checks the batch invariants: member states
  belong to their lease; an active lease with a consumed grant has redeemed a member and one with an unconsumed
  grant none; a completed lease has closed every member; the grant locks, besides what the lease found, only later
  revisions of the accounts and transfers it found, and those only while a member waits; a member marked
  `transfer_open` started a transfer still open under its own key and lease, and every open transfer started under a
  batch lease is such a member.
- Finished leases retire with their member states.

## Known limits

- A batch is local to the resource plugin. A lease with an external participant, an adapter `Accept`, or an adapter
  `ExternalOutflow` under a provider's grant cannot be batched.
- At most 6 members a lease, and fewer when their records pass 64 (long routes, demands with many legs). A day with
  more operations for one holder takes another lease the next minute, or more batch leases for other holders.
  `recipe.mutations` is not charged per member.
- Refusals of reserved work are not counted, as in 0.30.0: a stale or invalid advance or cancellation of an open
  transfer, or a refused acceptance, writes its outcome as reserved work. Only the link past a member's declared
  count is measured as ordinary work. Since 0.31.0 (X1) a lease keeps no room beyond what its members can still
  write, so each such refusal can leave the last reserved write in the root one record short; that write waits for
  the next archive commit.
- Pre-existing, not changed here: a single-step lease of one operation reserves 16, and its activation's 2 records
  are not drawn from them. A one-operation start lease writes the start's outcome and receipt, the dispatch, and the arrival (4)
  under its reservation, so it covers 12 intermediate links, or 11 if the cart is also recalled after
  `ArrivalPending`; a transfer may record 13, so a long route overruns it by up to 2. A one-operation acceptance
  writes 5 + 2k, so it overruns 16 once its demand has k ≥ 6 reservations. Both take room other leases reserved,
  as R10 and R11 of the review describe for batches. A four-step lease's `Grant`, `Prepare`, and `Activate` draw 6
  more from its 16, so a four-step one-operation start lease covers 6 intermediate links (5 with a late recall), and
  a four-step acceptance overruns once k ≥ 3.
- `Consume`, `ConsumeBatch`, and `BeginExchange` are not batch members. `ConsumeBatch` already settles several items
  under one lease.
- Every member settles at the lease's eligibility instant. A member sent later is refused, as a one-operation lease's
  operation is.
- An activated lease never expires, batch or not. A batch lease with members refused or left unsent stays until the
  host `Release`s it, and holds its locks, the followed ones included, until then. A member refused or never sent
  keeps its full share of the room reserved until that `Release`, so a host releases a batch lease as soon as its
  last member is sent. A cart on the road keeps its member's remaining share (its declared records less the
  start's outcome; advances already made are not subtracted) and the `Release`'s 2 until it arrives. After the `Release`, a lease
  with a cart on the road keeps only the targets its unreleased members name, until the cart ends.
- A demand-expiry sweep at the lease's instant (G-122) runs before the boundary's operations. A demand expiring at
  that instant moves its demand and leg revisions, so a `BeginTransfer` member drawing on it is refused alone, and
  the batch needs a `Release`. A one-operation lease behaves the same way.
- Only account and transfer revisions are followed. A member naming an allocation leg or demand that an earlier member
  changed is refused. In the transfer start this never arises, because each cart has its own leg and demand.
- The cooldown is unchanged. A second lease for the same holder at the same minute is still refused.

## Acceptance mapping

Tests: `crates/extensions/canwu-resource/tests/gap_g125_resource_batch_lease.rs`.

| Point | Test |
| --- | --- |
| 1. The pool holder books N same-day credits in one day-open | `the_pool_holder_books_several_credits_under_one_lease_in_one_boundary`: four tracked inflow credits sent at one minute under one lease; three settle in one boundary at that minute, each with its own outcome and receipt; the fourth, stale, is refused alone; a non-member is refused at admission; a second same-minute lease is refused for the cooldown; `Release` ends the lease |
| 2. Two carts from one account each debit on their day | `two_carts_from_one_account_each_debit_it_under_one_lease_at_one_minute`: two `BeginTransfer`s at one minute, both naming the account as found, both debit; the lease ends when the second cart is accepted |
| 3. The chest takes its silver on the arrival day | `a_chest_takes_its_silver_on_the_carts_arrival_day_beside_another_credit`: an inflow credit to the chest and the cart's `AcceptLocal` into it settle at the arrival minute under one lease |
| Save/restore mid batch, replay | the first test restores the run and replays the journal while a member is still waiting, then releases in both runs and compares roots and checkpoint hashes; the detached tests save and restore the root after each step |
| Each member names exactly its own targets | `a_member_redeems_only_its_own_account_and_evidence`: one remittance cited by two credits, and a credit moved into another locked account, are refused; a lease locking more than its members name is refused |
| Arrival order; a refusal leaves nothing behind | `members_settle_in_arrival_order_and_a_refused_one_leaves_nothing_behind` |
| A record moved from outside makes a later member stale | `a_member_naming_a_record_an_outside_operation_moved_is_refused_as_stale` |
| Release with a cart on the road | `a_release_while_a_cart_is_on_the_road_ends_the_lease_when_it_arrives` |
| Record budget by kind | `batch_lease_can_fit_answers_as_the_lease_activation_on_every_kind_mix` (all 461 mixes of 1 to 6 members, each with its own closure reservations 0 to 3 and links 0 to 13; the activation takes the helper's sum and refuses one more or one fewer) |
| A spent key after a mismatch | the first test: the refused fourth credit, resent corrected, is refused at admission as a reused key |
| Reports of a batch lease | each way a batch completes makes its reserved report ready: through its last transfer (the release test: ready only once the cart on the road arrives), through its last member (`a_chest_takes_its_silver_on_the_carts_arrival_day_beside_another_credit`), and through a `Release` (`a_release_that_completes_a_batch_lease_makes_its_report_ready`) |
| A release frees a given-up member's targets | the release test: the released cart's leg and demand are free at once, and another lease starts that cart while the first is on the road; the shared treasury stays locked |
| Demand closure reserved | `a_cart_acceptance_reserves_its_demands_whole_closure`: two one-leg acceptances and a credit reserve 18; a member reserving fewer reservations than its demand holds is refused at activation; the acceptance writes the 7 records it reserved |
| Demand closure grown after activation | `an_acceptance_whose_demand_gained_a_reservation_is_refused_alone`: the demand is raised and gains a second leg, served by another cart, after the lease is taken; the member's acceptance is refused alone as `limit_exceeded`, nothing else is written, and its key is spent |
| Intermediate links reserved | `a_cart_records_only_the_intermediate_links_its_member_reserved`: one declared link is recorded, a second is refused, the cart still arrives |
| Shape refusals; 0.30.0 digests | `a_batch_is_refused_when_misshapen` |
