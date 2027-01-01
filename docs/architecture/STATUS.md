# Status

Updated 1 January 2027. Figures and limits are in the [README](../../README.md);
this page says what exists. The previous, much longer version is
[archived](../archive/STATUS-2026-12-25.md).

Ravum has two separate lines of work. Do not mix their figures.

## Language (`crates/ravum-lang-*`)

| Part | State |
|---|---|
| Parser, names, types, effects, ownership | Implemented for the documented subset |
| Native builds | Implemented, through generated Rust and `rustc` |
| IR, JIT (Cranelift), interpreter | Implemented; some programs are refused by the IR |
| Hot reload, native (`watch --reload`) | Implemented, with state migration |
| Hot reload, JIT (`watch --backend jit`) | Implemented; state is kept for DSP blocks only. State with `String` or `Vec` is a prototype in the Rust API, not in the command line |
| `rt` and `det` profiles | Implemented; `rt` is not a hard real-time guarantee |
| Contracts | Checked at run time |
| Language server, formatter, linter, docs | Implemented |
| Incremental checking | In the language server and `watch`; `check` starts from zero |
| Test reuse | Whole project only, when every test is pure and nothing changed (Unix, never in CI) |
| Formal proof, TLS, package registry, self-hosting | Not done |

## Rust tools (other `crates/ravum-*`)

Analysis daemon, hot patching of Rust functions, transactional Git publication
for several agents, audio test host and a bounded verification ledger. They are
demonstrators, tested but never run on an external project corpus.

## Decisions

ADR-001, 003, 010 and 017 are accepted; the other ADRs are proposals. Gates are
in the [gate matrix](../roadmap/CORE-1.0-GATE-MATRIX.md). There is no tag, no
release and no external audit. Progress of the 0.1 plan is in the
[archive index](../archive/README.md).
