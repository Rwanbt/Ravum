# Source line of panics (2026-12-30)

Branch `feat/panic-locations`. Linux x86_64, rustc 1.95.0. Local measures.

```
panic: index out of bounds: the len is 1 but the index is 4
  --> src/util.rv:4
```

The `panic: <message>` line keeps its exact bytes. The second line is the same
in the published program, the interpreter and the JIT. It is the line where the
operation starts; for a method call, the line of the method name. In
`ravum-lang test` it follows `panicked:`; `--json` gets an optional
`location` field per test (additive, DIAG-7.3).

## Open question for the maintainer

EXPR-3.7, EXPR-11.1 and STD-8.4 fix the message line and the exit code; STD-8.1
forbids a stack trace. None mentions a further line. This was read as permitted,
and the spec and the conformance corpus are unchanged. To decide: is this line
normative (then: a rule and a conformance case), or tool output without contract?

## How

- Published: `rustc` already records the generated place of each panic. Each run
  of items ends with a constant holding its `// rv:` markers as distances from
  itself, read only by the panic hook. It holds in one file or one per module.
- Interpreter and JIT: a side table per IR function, neither serialized nor
  compared. An edit that only moves a function recompiles nothing.

## Cost, against the same tree without the change

| | before | after |
|---|---|---|
| `minimal`, cold debug build (median of 15) | 400 ms | 430 ms |
| 400 functions, 5 kLoC, cold debug build (median of 7) | 809 ms | 834 ms |
| same, `--release` build (median of 3) | 3053 ms | 3042 ms |
| same, run, debug / release (median of 8) | 3581 / 239.7 ms | 3498 / 237.6 ms |
| same, JIT compilation (median of 9) | 1666 ms | 1646 ms |
| `minimal`, stripped, debug / release | 436 328 / 386 040 B | 448 264 / 390 216 B |
| 400 functions, stripped, debug / release | 744 640 / 489 920 B | 772 144 / 508 664 B |

The machine was shared (load about 7): small time differences are not
conclusive. Generated Rust grows by about 3 kB per program, the runtime part;
the perf-guard reference is updated for it.

No instruction is added to arithmetic, indexing or `unwrap`. Runtime helpers
that can panic (`substring`, `split`, `Arena::new`/`insert`, `task::spawn`,
`std::ui`) receive their call place as a hidden argument.

## Without a line

`assert`/`assert_eq` (already in the message), deadlock, replay divergence,
an unbalanced UI tree at exit, a non-UTF-8 argument, panics inside Rust's
`std` that do not report their caller. DSP blocks have no panic hook.
