# Resource Re-attach by Changed Buckets

Status: proposed for 0.31.0 (downstream gap G-139). It changes only how
`canwu-resource` reads a kept root again
(`ResourceRootReader::reattach`). No persisted byte, format number, or
semantic hash moves.

It builds on [host-side targeted reads](host-side-targeted-reads.md) (0.22.0,
where `keep` and `reattach` come from) and on the bucket layout of
[resource root write cost](resource-root-write-cost.md),
[resource series scale](resource-series-scale.md), and
[resource live root split](resource-live-root-split.md).

## Problem

The row, as filed:

> A whole read of the resource root after a step costs in proportion to the
> root, not to the change: on a changed live root
> `ResourceRootReader::reattach` decodes the live root and attaches every
> record the requests reach again, cloned from the kept root.

The downstream application measured 668 changed-root whole reads costing
4,740 ms over a 14-month run, about 9.3 ms each by the end and growing with
the root. A same-root re-attach still compared every kept bucket with the run
(`still_held`) and, for a whole root, listed every stored bucket: 1 to 3 ms a
read. The host now skips it by comparing the live root's identity itself.
This is the limit recorded as E-56 ("O(attached records), not O(changed)").

> **Contract:** (1) a whole-root re-attach whose cost follows the buckets that
> changed, the kept decodes shared rather than attached again record by
> record; (2) the live root's identity names every bucket it counts, stated as
> a contract (the 0.24.0 design rewrites the live root in every boundary that
> changes the state), or `reattach` takes that path itself. **Acceptance
> (Canwu test):** a re-attach after a step that changes *k* of *n* buckets
> attaches in proportion to *k*; a re-attach of an unchanged live root checks
> no bucket and equals a fresh read.

## Contract

### The live root names every bucket (part 2)

The live root's identity is its allocation in the run: the copy
`CanwuRun::domain_record` reads and `CanwuRun::domain_record_shared` returns,
compared with `Arc::ptr_eq`. Its version alone is not the identity: a fork and
its parent can hold different live roots under one version.

The contract, stated on `reattach`: while the run holds the very live root a
kept reader read, it holds every bucket as the reader read it, and no bucket
was added. It holds because

- the resource plugin writes buckets only through `ResourceRootWork::persist`,
  which always puts the live root's update first in the same proposal, with
  the state revision one higher (both callers in `plugin.rs`);
- a scenario installs the live root and its buckets together
  (`ResourceState::into_records`);
- no other plugin may write a record the resource plugin owns, and no host
  call writes a domain record; and
- every write of a record stores a new allocation
  (`CanwuRun::domain_record_shared`).

So `reattach` takes that path itself: when the kept reader's request did not
fail, both copies are the run's own, and the live roots are one allocation,
it checks no bucket, decodes nothing, attaches nothing, and takes the kept
state. That equals a fresh read with the same requests, for whole and named
readers alike. A `CanwuRun` implementation that serves one run's live root
beside another run's buckets is outside the contract. The `CanwuRun` trait
docs (`canwu-api`, `domain_record_shared`) state this as an implementer
requirement: a handle serves every current record from one committed state of
one run, and `domain_records_of_kind` should yield the allocations
`domain_record` reads.

### A whole re-attach costs the changed buckets (part 1)

When the live root changed and the kept reader attached the whole root, the
re-attach:

1. Finds the changed buckets in one ordered pass over the bucket records the
   run stores (`domain_records_of_kind`), comparing each with the kept
   records by address. Only a record that is not a kept one has its identity
   parsed. A bucket that is new, gone, or kept without a shared copy counts
   as changed.
2. Decodes the run's live root. It also decodes the kept live root, unless a
   whole re-attach built the kept reader. In that case, the reader kept that
   live root decoded: a clone of the decode it made, which costs less than a
   second decode.
3. Takes the records of the changed buckets out of the kept state (the
   inverse of attaching them), counting what they added to the ledgers.
4. Moves the kept state onto the new live root (`graft_live_root`): the maps
   a live root never holds stay as they are, the maps it shares with the hot
   terminal buckets lose the old live root's entries and gain the new one's,
   and every other part is the new live root's. The records of the unchanged
   buckets move with their maps: they are neither decoded nor attached again.
5. Sets the ledgers to what is left to attach: the new live root's counts,
   less the old live root's, plus what the changed buckets held before.
6. Decodes and attaches every entry of the changed buckets, then checks what
   a whole read checks as far as they bear on it. The ledgers must come to
   count no unattached record, each changed hot terminal bucket must declare
   what its entries cite, and the demand closures must hold: each hot
   reservation stored in a changed bucket belongs to a hot demand, and no hot
   reservation belongs to a demand that left a changed bucket. A live external
   participant whose id an unchanged bucket's hot terminal participant holds
   is refused with the error a whole read gives ("resource bucket ledgers differ
   from the stored entries"). The check costs one lookup per live participant
   grant, in proportion to the live root, as the graft does.

Its work is one live-root decode (two on the first re-attach of a loaded
reader) and one clone of it, one pass of address comparisons over
the stored buckets, and decode and attach work in proportion to the records
of the *k* changed buckets. It is no longer proportional to the attached
records. Any other re-attach (named records, a reader over a view, a failed
request, or a changed bucket count) works as in 0.30.0.

`graft_live_root` destructures the new live root field by field. A field added
to `ResourceState` does not compile there until someone places it. With
`verify-targeted-reads` (Canwu's own test runs), every re-attach also reads
afresh with the kept requests and panics when the states differ.

### Diagnostics

Two `#[doc(hidden)]` counters sit beside `buckets_decoded`. They are host
diagnostics that depend on process history, and they must never feed a
simulation input:

- `ResourceRootReader::buckets_checked`: kept buckets compared with the run's
  records. Zero for an unchanged live root, *n* stored for a changed whole
  root, and every kept bucket otherwise.
- `ResourceRootReader::records_attached`: bucketed records attached to the
  reader's state.

## Alternatives rejected

- **Structural sharing of the whole state through `canwu_core::collections`.**
  This would make `ResourceState`'s public `BTreeMap` fields persistent maps,
  which is a breaking change to a public type that every resource operation
  uses. Moving the kept state onto the new live root already shares the
  unchanged buckets' records, because the kept reader is consumed.
- **Rebuilding from the new live root and moving each kept record in.**
  That costs work in proportion to the attached records, which is the cost
  the row reports.
- **A change list from the engine** (the records a boundary wrote) to find
  changed buckets without a pass over *n*. It would need a new `CanwuRun`
  method and journal surface. The pass costs one address comparison per
  bucket, with no lookup by reference. Left as a known limit.
- **Recording changed buckets in the live root.** That would change persisted
  bytes and the format for a read-path gain.

## Persistence and replay

Nothing persisted changes. No format number moves: not the snapshot,
commitment, checkpoint, continuation, `RESOURCE_HOT_TERMINAL_BUCKET_FORMAT_VERSION`
(2), or `RESOURCE_LIVE_BUCKET_FORMAT_VERSION` (3). The resource plugin's
semantic hash does not move, because no boundary behaves differently. A
`KeptResourceRoot` is host memory and never saved. A 0.30.0 save loads and
runs as before. A kept root re-attached to a restored, reloaded, or forked run
finds the buckets that run wrote (or all of them, for a restored run) changed,
and reads them.

## Known limits

- Finding the changed buckets of a whole root is one pass of address
  comparisons over the *n* stored buckets: *O(n)*, cheap, but not *O(k)*. An
  engine change list would remove it.
- A changed-root whole re-attach decodes the new live root and clones the
  decode, so the next re-attach does not decode it again. A kept root of a
  loaded reader (not a re-attached one) has no decode, so its first changed
  re-attach decodes both live roots. A kept whole root holds one decoded live
  root more in memory.
- A re-attach of named records (not `attach_all`) after the live root changed
  still repeats its requests and attaches every record they reach again.
  This is in proportion to the read, not to the root.
- The buckets the changed-root path did not touch are not re-validated: by
  the contract, they are what was validated when they were read.

## Acceptance mapping

| Contract or acceptance | Where |
| --- | --- |
| (2) the live root names every bucket, stated | `root.rs` rustdoc on `reattach` ("The live root names every bucket") |
| (2) `reattach` takes that path itself | `root.rs` `reattach` → `reattach_unchanged` |
| (1) cost follows changed buckets; kept decodes shared, not attached again | `root.rs` `reattach_whole`, `changed_buckets`, `graft_live_root`, `attach_changed_buckets` |
| a re-attach after *k* of *n* changed attaches in proportion to *k* | `tests/gap_g139_resource_reattach_by_changed_buckets.rs` `a_step_changing_k_of_n_buckets_reattaches_in_proportion_to_k` |
| an unchanged live root checks no bucket and equals a fresh read | same file, `an_unchanged_live_root_checks_no_bucket_and_equals_a_fresh_read` |
| equals a fresh read across forks, reloads, archives | existing `gap_g93_resource_host_reader.rs`, plus the `verify-targeted-reads` check on every re-attach |
| the run budget partition split (epochs, a retired and an added partition) through a whole re-attach | `gap_g120_resource_live_root_split.rs` `a_kept_whole_reader_reattaches_across_an_epoch_and_a_budget_revision` |
