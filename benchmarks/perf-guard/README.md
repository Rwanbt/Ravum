# Performance regression guard

Run by `.github/workflows/perf-regression.yml`. Linux only.

## When it runs, and the required check

The workflow starts on every pull request and on every push to `main` and `dev`.
`tools/perf_scope.py` skips the figures only when every changed path is under
`docs/` or is a `.md` file at the repository root; an error, a missing base or
any other path runs them. Extend that list only for paths that can never alter a
figure.

`perf-guard` is the single check to require in branch protection: it is green
when the figures passed, or when detection succeeded with nothing to verify.
The times job is not part of it.
## Deterministic figures (fails the job)

```bash
cargo build -p ravum-lang-cli --bin ravum-lang
python3 tools/perf_guard.py check --bin target/debug/ravum-lang
```

`reference.json` is compared exactly, in both directions: a lower figure also
fails, so that the gain cannot be given back under an old reference. After an
intended change, run the same command with `update` instead of `check`, commit
the diff and explain it in the PR. Never update only to turn the job green.

| Sources | Figures |
|---|---|
| `witnesses/` (frozen copies: do not edit to move a figure) | Generated Rust bytes, optional runtime blocks, `rustc` invocations of `check`, first build, unchanged build |
| `diagnostics/` (rejected programs) | Codes, lines, number of notes |
| `watch/` and the edits in `perf_guard.py` | Bodies reused and checked, functions recompiled and reused, `rustc` invocations of `watch --backend jit` |

The reference records current behaviour, not a target. For example an unchanged
build still invokes `rustc` once.

## Times (informational)

`perf_guard.py time` alternates a base and a head binary on one machine (two
pairs of 20 samples) and `tools/timings_gate.py --devloop` applies its existing
rule: p95 more than 10 % above the base in every pair. No threshold is ratified,
so the workflow ignores that verdict; read the job summary and annotations.
The samples come from this script, not from `benchmarks/devloop/devloop.py`, and
are marked non-qualifying.

## Not detected

- Time regressions that keep every figure: a slower checker, JIT, generated
  program or `rustc` flag change (only the informational job can show them).
- Watch latency, LSP, `watch --reload`, `watch` with the `rustc` backend.
- Growth of generated code for constructs absent from the witnesses, library
  packages, tests mode, `--release`, DSP blocks, wasm.
- Run time, memory, binary size.
- Diagnostic wording (only the number of notes).
- CI duration of this repository (`benchmarks/devloop/ci_loop.py`, by hand).
- Windows and macOS.