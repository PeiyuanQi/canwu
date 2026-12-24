# Cancel and Cost of a Checkpoint Restore

Status: implemented in 0.35.0 (downstream gap G-148). It adds one restore
function, one error code, and one method of the plugin activation context. No
record, checkpoint, snapshot, or hash format changes.

## Problem

A restore of a large run from its continuation checkpoint takes about 30
seconds (195 MB of JSON, 68,000 domain records), and nothing could stop it. A
player who left the load screen waited for the restore of a run the host was
about to discard. Its heap also peaked at 3.4 GB for a run that holds
about 1.3 GB.

## The cancel

`CompactedCanwu::from_continuation_checkpoint_json_verified_cancellable` is
`from_continuation_checkpoint_json_verified` with an `&AtomicBool`. The host
sets it to `true` from any thread.

- **One token, passed down.** `RestoreCancel` holds the flag. Every long stage
  takes it as an argument and checks it: at each JSON element, at each 64 KiB
  hashed or compared, and once every 1,024 records in a loop. Other callers of
  the same functions pass a token that is never set.
- **The token remembers.** Layers between a check and the entry point wrap an
  error in a message of their own, usually as `InvalidSnapshot`. The entry
  point therefore looks at the token and not at the error: it returns
  `RestoreCancelled` exactly when one of the token's own checks saw the flag.
  When none did, a damaged checkpoint keeps its own code and message.
- **Plugins.** `PluginActivationContext::check_cancelled` lets an activation
  check stop as well. The trait does not change, and a plugin that never calls
  it only delays the end. `canwu-fiscal` calls it once every 1,024 records.
- **No thread in the engine.** What was built is freed on the calling thread
  after the work has stopped, so the call returns somewhat later than the work
  ends. The host decides on which thread it restores.
- **The host owns the flag.** A restore never clears it, so the host sets it
  back to `false` before the next one.

The targets, for the run above on the Windows development machine: within one
second of the flag all work stops, and within two seconds the call returns
with its memory freed. Measured there on 2026-12-24, with 80 flags spread over
the whole restore, work stopped within 0.26 seconds and the call returned
within 2.31 seconds. The second target is missed, which was accepted for
0.35.0: nearly all of the slowest return is freeing memory. Text that
`ContinuationCheckpoint::to_json` did not write is outside the targets (see
below), and so is an activation check that never calls `check_cancelled`.

## The cost

Each cut removes repeated work. None removes a check.

- **JSON is read straight into the type.** The restore used to parse the text
  to a value tree, decode the type from the tree, and compare the two to find
  unknown fields. It now decodes from the text, encodes the value again, and
  compares that encoding with the text as it is written. Equal bytes prove that
  no field was dropped. On any difference or error the earlier path runs in
  full, so indented or reordered text still restores and every refusal keeps
  its message.
- **The input is hashed once.** The comparison with the stored hash and the one
  with the checkpoint's own hash use the same value.
- **Checks read the checkpoint in place.** The scenario, the header, and the
  domain records were each copied to be checked. The initial scenario is also
  hashed in place when it is in canonical order, which every snapshot requires.
- **The record store is built once.** The knowledge check builds it to resolve
  holders, and the runtime takes it. Nothing changes a record in between.
- **The checkpoint hash is computed once, after all plugins.** Rehydration
  requires each generated descriptor to equal the stored one and adds no random
  stream, because the state check has compared their owners. So the hash after
  the last plugin is the hash the checkpoint carries, or the restore fails. The
  message of a mismatch now says that it was found after the plugins were
  registered, and a checkpoint that a plugin refuses as well reports the
  plugin's error. `register_plugin` outside a restore still refreshes the hash.
- **The final check copies no state.** It hashes the continuation checkpoint
  the restored run would write, reading the large parts from the run. The bytes
  are those of the checkpoint itself, which every restore proves again: the
  hash it must reach was computed over a real checkpoint.

## What stays uninterruptible

Times are for the run above, estimated from the stages of 0.34.0:

- within a plugin's activation check that never calls `check_cancelled`, all of
  it; within `canwu-fiscal`'s, each of the copy of its state, the passes that
  derive its fields again, and their comparison, below 0.5 seconds each;
- from the end of the state check to the first plugin's own records, while the
  runtime is put together and the input's records are freed, 0.5 to 0.7
  seconds;
- after the last element of the knowledge ledger, while its indexes are built,
  0.3 to 0.6 seconds, more with more knowledge;
- the order check and the index of the initial scenario, the shape check after
  the hash, and the declarations of the initial records, 0.1 to 0.2 seconds
  each;
- one search of the initial scenario for a record that no boundary has
  changed, below 10 milliseconds;
- each step of the general JSON path, up to 2.7 seconds. A host avoids it by
  passing the text exactly as the engine wrote it. Nothing tells the host that
  its text took this path.

Most of it is freeing memory, single copies, what a decode does after its
last element (the knowledge ledger builds its indexes there), and the steps of
the general JSON path.

What a plugin receives at activation (a copy of its records) is left for a
later gap. The fiscal check compares each record of the partition as it
builds it and then frees it, so it no longer holds a second copy of the fiscal
records beside the first.
