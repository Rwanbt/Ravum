# RFC-JIT-HEAP-STATE — a JIT host `State` holding `String` and `Vec`

- **Status**: `PROPOSED`. Not ratified. A prototype exists, **off by default**,
  behind an explicit experimental API. No language rule, IR instruction or IR
  version changes.
- **Scope**: the JIT hot-swap engine, entry `run(&mut State, u64, u64, f32)`
  (`HostCall`, not real-time) only.
- **Context**: `docs/archive/design/HEAP-STATE-PROPOSAL-2026-11-29.md` (alternative A1,
  session heap), with the collector of RFC-IR-HEAP-RECLAIM (`PROPOSED`).

## Default behaviour

`HotEngine::start` refuses such a `State` (`E-HR-STATE-HEAP`), as before.
Real-time entries refuse it even with the flag, and a module with a real-time
entry still refuses every heap instruction (INV-05). `watch --backend jit` has
no flag: it cannot enable the prototype.

## Enabling

`HotEngine::start_experimental_heap_state(&module, entry)`.

## Design

| Concern | Choice |
|---|---|
| Ownership | The runner owns one heap, next to the state words. A retired version that carries a migrated state also carries its heap; the editor side destroys both. |
| Handles | Unchanged: slot index and generation. A freed object's handle faults, never names another object. |
| Roots | Between two calls, the state words, scanned conservatively. Collection runs after every successful call, `init` and `migrate`. |
| Transaction | A call runs on a **copy** of the heap. Success commits state and heap; a trap, fault or panic drops the copy and restores the words. |
| Schema identity | The HR-1.1 digest of `State`. Same digest: the heap is kept as is. Other digest: `migrate` is required, else `StateSchemaChanged`. |
| Migration | The runner copies words and heap at the same safepoint. `migrate` runs on the editor side on that copy; the runner adopts state and heap together. |
| `init` | Required when `State` holds handles (a zeroed word is not an object). |

## Limits (not guarantees)

- **Cost**: every call copies the whole live heap, and so does a migration
  snapshot (which also takes a lock in `poll`). Not measured.
- **No collection during a call**: the engine cannot name the state words as
  roots while compiled code writes them. One call's allocations, temporaries
  included, plus the kept heap must stay under `HEAP_LIMIT` (256 MiB), else the
  call faults and is rolled back. `RAVUM_GC_STRESS=1` therefore exercises no
  in-call collection of these calls.
- **Peak memory**: after a migration the runner's previous version keeps the
  old heap until the next adoption, on top of the live heap, the per-call copy
  and the copy `migrate` works on: bounded, but possibly several times `HEAP_LIMIT`.
- Conservative scan: a scalar that looks like a live handle keeps that object.
- HR-1.9 (DEC-1226-1): `migrate` runs inside `poll`, between two calls, on a
  copy of the heap; no call is lost.
- Versions are not rolled back for a `HostCall` trap (as today).
- State words are not a snapshot: `restore_state_words` panics with a heap
  state; nothing survives a restart of the host process.
- `Map`, `Arena`, references and resources still have no accepted schema.
- A Rust panic inside a host call is not covered by a test.

## Evidence (`TESTED`, one machine)

`crates/ravum-lang-jit/tests/heap_state.rs`: refusal without the flag and for
DSP, swap, migration, missing or trapping `migrate`, rollback of contents
after a trap, handles in enum, `Result` and packed fields, and 150 swaps (100 of
them migrations) with a constant object count.

## Open decisions

1. Keep, change or drop the prototype.
2. Copy per call, or a journal of heap mutations.
3. Collection during a call (needs the state words as roots, hence a raw read of
   the state buffer by the collector).
