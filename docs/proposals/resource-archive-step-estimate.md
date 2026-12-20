# Resource archive step estimate (G-140 hardening H1 and H2): design, built

**Status.** Built for 0.34.0 and reviewed, 2026-12-18 (code review r1, fix round 1, and r2: "OK to test"). CM
Design answered H-Q1–H-Q4 on 2026-12-18. The integrated candidate passed the scoped tests and completed the
key-limit search on 2026-12-19. Section 3 gives the results for 0.34.0.
Hand-back: `run-next/handbacks/h1h2-estimates.md`.

## 1. The contract

`ResourceArchiveStepBudgetV1` keeps its shape, its default (16,384 records, no byte limits), `suggested()`
(1,024 records, 8 MiB read, 2 MiB written) and `MIN_RESOURCE_ARCHIVE_STEP_BYTES` (1 MiB). What a limit covers
changes:

- **`max_read_bytes` (H1).** It bounds two reads together: the reads used to select units (see §3 for sibling reads)
  and the enqueue's read-back, which 0.33.0 left uncharged. The read-back is what
  `PreparedResourceArchiveBatchV1::store_and_verify` loads again after it stores the step's objects. That is the new
  directory, its blobs, membership and temporal pages, the carried blobs, the new lookup pages on the paths of the
  keys the step archives or carries, and every new filter page. Pruned lookup pages are written but not read back,
  so they charge nothing here.
- **`max_write_bytes` (H2).** Every unit is charged the encoded size of what it adds to the commit. That covers its
  record in a blob, its membership and temporal entries, the framing of each blob or page it opens, its share of
  the directory, the rewrite of the lookup pages on its key's path, and the filter pages its insert changes. The
  lookup rewrite is computed from the index pages the prepare read. There is no constant per key and no trial
  rewrite. A pruned leaf is still charged its stored size plus 700 B (H-Q3: left as is).
- **The read-overshoot rule is unchanged.** The planner can exceed the read limit by its progress unit (`forced`) or
  by the one unit it reads and turns down. Every charge made while units are chosen is checked against what is
  left. The charges known only once the step is assembled (the directory, the receipt's place, and on a prune step
  the lookup read-back) are made first at an upper bound and then at their exact size, which only lowers the
  charge. So `read + read-back − declined ≤ limit` holds for every unforced step.
- **The forced unit carries its read-back whole (n6).** The first carry unit is taken whatever the read limit,
  and the write limit or `max_records` can end the chunk inside it (S26). Before H1 its keys added no reads. Now each key's
  read-back is charged, so a forced unit can pass the read limit by up to one blob's read-back, and the step reports
  `forced`.
- **A carry unit's read-back is part of the unit (S26, fix round 1).** A unit is a source blob, its keys' lookup
  paths, and now their read-back. The planner prices every key of the unit in order before taking it. It turns the
  unit down unless the unit's reads plus the largest running total of its read-back fit. So the read limit never
  ends a chunk inside a blob; only the write limit or `max_records` does.
- **A key's lookup read-back share can be negative (fix round 1, S1).** A key that splits a leaf already holding an added key
  takes the split pages that hold no added key out of the read-back. Units are charged as signed amounts. The
  step's totals are exact sums of page sizes and never fall below 0.
- **A budget with both byte limits `None` plans byte-identically to 0.33.0.** Every new charge goes through
  `Spend::fits`, which is `true` when no limit is set, so units are chosen as before; only the estimate differs.
- **`ResourceArchiveStepEstimateV1`** (`#[doc(hidden)]`, diagnostic only) gains one field, `read_back_bytes`: the
  read-back charged against `max_read_bytes`. The struct is now `#[non_exhaustive]`.

## 2. Exact and estimated

| Part | Write charge | Read-back charge |
|---|---|---|
| Blobs (selected and carried) | exact: framing on the first record of each 256, then record + comma | exact, the same |
| Membership and temporal pages | exact, at each record's place in the sequence-ordered selection | exact, the same |
| Directory | upper bound while choosing (every optional field set, counts at `u64::MAX`, ids added as blobs open), then exact | the same |
| Lookup pages on added keys' paths | exact: interiors at stored size (+ one child per new nibble), leaf groups as the canonical subtree over stored + added entries, split included | exact: the same pages less split leaves holding no added key |
| Previous receipt | at the widest ordinal, corrected to its place once the selection is done | the same |
| Filter pages | exact (the filter extension's count, unchanged) | exact, equal to the write |
| Pruned leaves | estimate: stored size + 700 B (unchanged) | none (not read back) |
| Lookup read-back on a step that prunes | — | exact once assembled, from the step's own new pages, with no store read; while choosing, each added key holds one largest leaf (8 widest entries, about 1.3 KB) in reserve. The reserve for the keys added before the first pruned leaf is taken in one lump with that leaf, so after a large carry chunk a step usually turns down its first prune leaf and prunes in the next step. That is conservative and correct (n4). No `cm`/`cm3` cell carries and prunes in one step. |
| Opening's line search and pin lookups | — | the opening writes the receipt's objects only, charged as above |

## 3. Measured: before and after

G-140 test 26, `resource-archive-profile --preset horizon` at `suggested()`, release build, groups `cm` and
`cm3`, two measured months per cell, Canwu Windows machine, 2026-12-18. The after-runs are of the fix-round-1 build
(rerun 2026-12-18, 13:58–14:10 UTC). Fix round 1 moved a carry unit's read-back to the unit's own check (S26), so
a stress-row chunk that the read-back ended inside a blob now ends at the blob before it; the other ten cells plan
step for step as the build before it did. The machine was shared with other workers' builds, so step times are
noisy. "Before" is the 0.33.0 candidate tree. The before `cm3` run carried
harness-only counters by object kind, and its steps reproduced the untouched run exactly. The before read-back
column divides by the measured read-back, since 0.33.0 charged none. By kind: c carry, f filter, o open,
p prune.

| Cell | Run | Steps/month | By kind | Every month fit | Carry write est ÷ measured, median (range) | Largest carry write | (measured read − est read) ÷ est read-back, carry+filter | Largest carry/filter read (× 8 MiB) | Slowest step | Month horizon time |
|---|---|---|---|---|---|---|---|---|---|---|
| cm half, C=0 | before | 2 | 1o 1p | yes | – | – | – | – | 59 ms | 0.16–0.16 s |
| cm half, C=0 | after | 2 | 1o 1p | yes | – | – | – | – | 55 ms | 0.15–0.15 s |
| cm half, C=N | before | 3 | 1f 1o 1p | yes | – | – | – | 2.20 MB (0.26) | 67 ms | 0.21–0.22 s |
| cm half, C=N | after | 3 | 1f 1o 1p | yes | – | – | 1.00 (1.00–1.00) | 1.98 MB (0.24) | 65 ms | 0.20–0.20 s |
| cm half, C=3.5N | before | 5 | 2c 1f 1o 1p | yes | 0.88 (0.88–0.89) | 2.39 MB | – | 5.82 MB (0.69) | 151 ms | 0.79–0.87 s |
| cm half, C=3.5N | after | 5 | 2c 1f 1o 1p | yes | 1.00 (1.00–1.00) | 2.10 MB | 1.00 (1.00–1.00) | 6.03 MB (0.72) | 121 ms | 0.73–0.74 s |
| cm all, C=0 | before | 3 | 1f 1o 1p | yes | – | – | – | 1.92 MB (0.23) | 79 ms | 0.25–0.26 s |
| cm all, C=0 | after | 3 | 1f 1o 1p | yes | – | – | 1.00 (1.00–1.00) | 1.93 MB (0.23) | 81 ms | 0.25–0.25 s |
| cm all, C=N | before | 4 | 2f 1o 1p | yes | – | – | – | 4.90 MB (0.58) | 160 ms | 0.60–0.62 s |
| cm all, C=N | after | 3 | 1f 1o 1p | yes | – | – | 1.00 (1.00–1.00) | 4.83 MB (0.58) | 72 ms | 0.29–0.30 s |
| cm all, C=3.5N | before | 5 | 2c 1f 1o 1p | yes | 0.88 (0.88–0.89) | 2.39 MB | – | 8.17 MB (0.97) | 329 ms | 1.82–1.96 s |
| cm all, C=3.5N | after | 6 | 2c 2f 1o 1p | yes | 1.00 (1.00–1.00) | 2.10 MB | 1.00 (1.00–1.00) | 8.39 MB (1.00) | 153 ms | 1.00–1.04 s |
| cm3 half, C=0 | before | 5 | 2f 1o 2p | yes | – | – | 1.00 (1.00–1.00) | 5.51 MB (0.66) | 183 ms | 0.87–0.92 s |
| cm3 half, C=0 | after | 5 | 2f 1o 2p | yes | – | – | 1.00 (1.00–1.00) | 5.48 MB (0.65) | 196 ms | 0.60–1.06 s |
| cm3 half, C=N | before | 6 | 2c 2f 1o 1p | yes | 0.90 (0.89–0.92) | 2.35 MB | 1.00 (1.00–1.00) | 5.70 MB (0.68) | 91 ms | 0.67–0.71 s |
| cm3 half, C=N | after | 6 | 2c 2f 1o 1p | yes | 1.00 (1.00–1.00) | 2.10 MB | 1.00 (1.00–1.00) | 5.66 MB (0.67) | 111 ms | 0.74–0.82 s |
| cm3 half, C=3.5N | before | 13 | 8c 1f 1o 3p | yes | 0.80 (0.77–0.90) | 2.65 MB | 1.00 (1.00–1.00) | 10.71 MB (1.28) | 272 ms | 2.93–3.00 s |
| cm3 half, C=3.5N | after | 15 | 9c 2f 1o 3p | yes | 1.00 (1.00–1.00) | 2.10 MB | 0.96 (0.83–1.00) | 8.36 MB (1.00) | 176 ms | 2.85–3.00 s |
| cm3 all, C=0 | before | 7 | 4f 1o 2p | yes | – | – | 1.00 (1.00–1.00) | 5.12 MB (0.61) | 108 ms | 0.80–0.93 s |
| cm3 all, C=0 | after | 7 | 4f 1o 2p | yes | – | – | 1.00 (1.00–1.00) | 5.11 MB (0.61) | 97 ms | 0.75–0.86 s |
| cm3 all, C=N | before | 8 | 2c 4f 1o 1p | yes | 0.90 (0.89–0.91) | 2.35 MB | 1.00 (1.00–1.00) | 5.48 MB (0.65) | 113 ms | 1.08–1.12 s |
| cm3 all, C=N | after | 8 | 2c 4f 1o 1p | yes | 1.00 (1.00–1.00) | 2.10 MB | 1.00 (1.00–1.00) | 5.28 MB (0.63) | 88 ms | 1.01–1.02 s |
| cm3 all, C=3.5N | before | 15 | 8c 3f 1o 3p | yes | 0.78 (0.76–0.90) | 2.65 MB | 1.00 (1.00–1.00) | 10.69 MB (1.27) | 216 ms | 3.70–3.86 s |
| cm3 all, C=3.5N | after | 17 | 9c 4f 1o 3p | yes | 1.00 (1.00–1.00) | 2.10 MB | 0.98 (0.85–1.00) | 8.44 MB (1.01) | 182 ms | 3.67–3.67 s |

- **Carry band (H-Q2): met.** Across all 52 carry steps the charge equals the bytes written (median, minimum and
  maximum 1.0000). The band was a median of 0.95–1.05 with none under 0.90 and none over 1.20. Filter and opening
  steps are also 1.0000. Prune steps stay outside the band, as ruled: 0.77–2.03, median 0.93 (before 0.30–2.02).
- **Read-back (H1): exact.** On every applied step of both groups, the charged read-back equals the bytes the
  enqueue read back of the objects it had just stored, prune steps included.
- **Steps a month.** No cell of CM's plan passes 14. `cm` C=N at all outcomes drops from 4 steps to 3. The `cm3`
  C = 3.5N stress row rises from 13 to 15 (half) and from 15 to 17 (all): the read-back now counts against 8 MiB,
  so a carry chunk ends sooner. That is H-Q4's print for CM Design.
- **Largest read.** A step's enqueue read was up to 10.7 MB (1.28 × 8 MiB) in the stress row and is now at most
  8.44 MB (1.006 × 8 MiB). The enqueue's own read is its check's reads plus the read-back. The check rebuilds the
  step from its plan. For a declined leaving record or prune leaf it re-reads the unit's blob or leaf, which it
  loads before it can stop, but not the filter pages that unit's insert read; a declined carry blob is not in the
  plan, so the check never re-reads it. So on an unforced step the enqueue's read is at most the prepare's charge,
  the declined unit included: `enqueue read ≤ read_bytes + read_back_bytes ≤ limit + declined`. A forced step's
  charge passes the limit by its forced unit, so only the first `≤` holds there. One read lies outside the charge:
  when testing whether a page can fold, `LookupEdit::delete` can read untouched sibling pages after the charge
  is fixed. The enqueue check can read them again, even when the pages stay separate. This can exceed the first
  bound by the size of those reads. At `suggested()` the prune steps in test 26 read under 1 MB. The one step over 8 MiB (`cm3` all, 3.5N, day 994) took no forced unit. Its enqueue read
  8,442,098 B splits into 8,346,784 B charged (units taken, read-back included), 95,314 B of its declined leaving
  record (the record's blob, of a 207,482 B sizing read) and 0 B other. The harness prints each step's turned-down
  unit and splits any enqueue read past the limit into charged, declined and other; "other" was 0 on every such
  step. A nonzero "other" is a finding for CM Design, except for unchanged siblings read while checking whether a page can fold.
- **Key limits.** The limits `resource-archive-horizon.md` §5 states (9,280, 6,400 and 2,700 filter keys a month at
  half outcomes; 11,970, 9,000 and 4,635 at all outcomes) were measured on 0.32.0, with the read-back uncharged. The
  0.34.0 search used increments of 10% of the original estimate. With daily boundaries and two ordinary
  commits per month, the advance and prune pass must finish within the month in at most 28 steps.
  Charging the read-back against 8 MiB reduced capacity by about 10–22% in carry-heavy months.

  | Carry | Half outcomes, fit / first miss | All outcomes, fit / first miss |
  | --- | ---: | ---: |
  | Little | 9,280 / 10,440 | 11,970 / 13,300 |
  | N | 5,760 / 6,400 | 8,100 / 9,000 |
  | 3.5N | 2,100 / 2,400 | 3,605 / 4,120 |

- **Integrated 0.34.0 candidate.** Test 26 reproduced the step counts above, including 15 and 17 in the
  stress cases. All 12 cases fit their month. Read-back charges matched all 160 measured steps. The largest
  carry write was 2,096,948 B and the largest enqueue read was 8,442,098 B with the split above. The slowest
  step took 216 ms while builds ran. The timing table above describes the earlier fix round.

## 4. State, format, hash and recorded results

- **State:** unchanged. The budget and the estimate are never state.
- **Format:** unchanged. No stored object, save or wire layout changes.
- **Semantic hash:** unchanged.
- **Recorded results:** unchanged for a budget without byte limits, which plans as 0.33.0 did. With byte limits a
  step may now take fewer units (the read-back counts against the read limit), so the step boundaries of a
  byte-limited run differ from 0.33.0. Each step still commits the same kind of object and verifies the same way.

## 5. Tests

- New: `horizon_tests::a_step_charges_exactly_what_its_enqueue_reads_back`. A cutting advance over 6,000 records
  with 1,500 pinned and carried, at the smallest byte budget, through its prune pass. For each step it compares
  `read_back_bytes` with the loads `store_and_verify` makes on a copy of the store, and it requires opening, carry,
  filter and prune steps.
- Changed: `gap_g140_resource_archive_horizon.rs`, `budgeted_step`. Its read bound now covers the prepare's reads
  plus the enqueue's read-back, `read + back ≤ max(limit, read_bytes + read_back_bytes − declined) + declined`, and
  an unforced step's charge including the read-back must stay within the limit.
- Changed: test 30's helper `stall_bound` (used by tests 17 and 30) sums `read_bytes + read_back_bytes` into `T_r`
  (CM Design, 2026-12-18) and prints the read-back. The bound is computed from the run, and the change only raises
  it.
- New, fix round 1, in `horizon_step.rs`:
  - `a_key_that_splits_a_leaf_of_an_added_key_charges_a_negative_read_back` (S1). A selected key splits a leaf that
    already holds a carried key. Its read-back share is negative by more than a 400-byte record's bytes. The
    planner takes both units, with and without byte limits. The charges equal the lookup extension's own edit: the
    pages written, and the pages read back.
  - `the_fold_reserve_covers_a_prune_that_collapses_an_added_keys_path` (N3). A prune folds the interior page on an
    added key's path into one leaf. The exact read-back passes the key's price and stays within it plus one reserve.
- The planner `debug_assert!`s, on every step that prunes, that the exact lookup read-back is within the charge
  plus the reserve. Every debug-build test with a prune step checks it.
- New, CM Design's condition (2026-12-18):
  `horizon_tests::a_selected_key_that_splits_a_leaf_of_an_added_key_completes_its_advance`. Two whole advances, once
  at `suggested()` and once with both byte limits `None`, over names steered so that a selected key splits a leaf
  that already holds an added key. Every step must prepare without an error, keep an unforced step's charge within
  each byte limit set, charge exactly the read-back its enqueue reads back, and apply; a test-only probe counts the
  selected keys taken with a negative lookup share, and the test requires at least one. No engine record is small
  enough for a whole unit's read-back to be negative (the records encode at about 800 B), so that case stays with
  the unit test above.
- These checks passed on the integrated candidate. The split-key probe measured a minimum lookup share
  of −480 B, zero negative whole units and a smallest unit of 1,061 B.
