# Three-engine parity: `run-fail` and stderr (2026-12-22)

Branch `test/parity-run-fail`, Linux x86_64, rustc 1.95.0. Local measure only:

```
cargo test -p ravum-lang-cli --test three_engine_parity -- --ignored --exact parity --nocapture
```

Compared per case: exit code, stdout, whole stderr, files written. Every case
prints one bucket: `SAME`, `DIVERGENCE`, `NO-RESULT`, `EXPECTATION` (the
publication misses `case.json`), `PUBLICATION` or `REFUSED`.

## Result

| | lowered | same | `run-fail` among lowered | refused |
|---|---|---|---|---|
| before the fixes | 187 | 183 | 21 | 5 |
| after, with 4 new cases | 192 | 192 | 26 | 4 (`extern`) |

## Differences found

| Cases | Cause | Fix |
|---|---|---|
| `result-error`, `file-store-missing-key`, `file-store-key-traversal` | IR: `Err` from `main` exited 0 | `main` wrapper ends with exit 1 |
| `never-return-run` (refused) | IR: a `!` call did not end its block | lowered as unreachable after the call |
| `division-by-zero` | publication used rustc's text, against EXPR-3.2 | prelude rewords rustc's arithmetic panics |

The same prelude fix covers remainder and shifts. New cases:
`remainder-by-zero`, `shift-out-of-range`, `shift-right-out-of-range`,
`panic-keeps-own-text`; `division-by-zero` now requires the exact text.

## What the harness renders itself

- No command runs a program through the IR and exits with its status, so for
  an engine the harness maps a panic to exit 1 and appends
  `RunOutcome::render()` (the text `watch --backend jit` shows).
- `run` writes `running: …` (and `profile det: seed=0`) on stderr before the
  program starts (`commands/run.rs`). Exactly those lines are removed; any
  other preamble fails the case. Engine children must write nothing to stderr
  directly.

Panics carry no source location in any engine, except the located
`assert`/`assert_eq` messages, compared as text.
