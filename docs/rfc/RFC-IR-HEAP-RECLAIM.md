# RFC-IR-HEAP-RECLAIM — freeing the run heap during a run

- **Status**: `PROPOSED` (implementation of DEC-1224-2). No language rule, IR
  instruction or IR version changes; no observable behaviour changes except
  that fewer runs stop with `fault: heap limit`.
- **Scope**: the IR interpreter and the JIT. The published (`rustc`) build is
  unchanged.

## Problem

`String`, `Vec`, `Map`, `Arena` and aggregates stored in them were freed only
when the run ended. A loop allocating one object per iteration grew without
bound and faulted, while the published build stayed flat.

## Choice: trace from roots, not drop at scope end

A handle is one word, copied freely by the IR: a borrow or a slice *is* the
handle, container leaves pass through integer locals, `MapVals` copies words,
a channel queues the handle of a sent `String`. Dropping at scope end would
require every such copy to be proved dead by the lowering; one missed case is
a use after free. The checker's ownership facts do not describe the copies the
lowering introduces.

The engines therefore collect by mark and sweep. Nothing is freed unless no
word that could name it remains.

- **When**: between two instructions only, once the charged bytes pass twice
  the live size (at least 1 MiB, and never past half the remaining headroom
  under `HEAP_LIMIT`). An operation that builds several objects therefore
  never sees a collection in the middle.
- **Roots, interpreter**: the locals of every frame, the frame memory below
  the stack pointer, the same for every fiber without the turn, arguments of
  fibers not yet started, queued task arguments, results of ended fibers, and
  `Host::retained_words` (channel queues).
- **Roots, JIT**: compiled functions that may hold a handle (an `obj` local or
  a stack slot) keep their stack slots in a per-fiber *root area* owned by the
  run, and copy their `obj` and 64-bit integer locals there before every
  instruction that may collect or give the turn away. Plus the same
  run-level roots as the interpreter. The criterion is per function, so it
  survives a hot swap. Real-time code is compiled without any of it.
- **Scan**: conservative. A word is a root if it is exactly a live handle. A
  false match only keeps an object longer.
- **Safety net**: a handle is `generation << 32 | slot + 1`; freeing a slot
  raises its generation, so a stale handle is `fault: invalid object handle`
  and never reads the new occupant. A slot at the last generation is retired.
  Generations start at 1, so small integers are never handles.
- A root an engine forgot would show as that fault. `RAVUM_GC_STRESS=1`
  collects at every allocating instruction to force it.

No new `unsafe` rule: the collector adds one dereference of the host pointer,
under the invariant already used for host calls.

## What is not reclaimed, or differs

- Values still named by a dead local of a live frame, or by stale bytes of a
  live stack slot, until overwritten. Bounded by the frame size.
- Garbage made since the last collection (up to about the live size, at least
  1 MiB). The object table keeps its peak length.
- Within one instruction nothing is collected: an instruction that needs more
  than the remaining headroom faults even if garbage exists.
- Drop timing differs from the published build; dropping a heap value is not
  observable. Host handles keep their explicit drop (DEC-1220-1).
- The byte count stays an estimate (container capacity is counted at each
  collection, not at each growth).
