![Ravum](https://raw.githubusercontent.com/Rwanbt/Ravum/main/assets/ravum-banner.jpg)

# Ravum

[Français](README_fr.md)

**Ravum is an experimental universal programming language, designed for continuous
development.**

Its ambition: to reduce the total time between an idea and verified, working
software, whether the code is written by a human or by an AI. The program is
analysed, compiled, checked and updated while it is being written, without giving
up native performance, memory safety or real time.

> **Status: experimental research project.** There is no release, no stability
> promise and no external audit. Do not use it in production.

## The vision

Today, writing, compiling, testing, proving and deploying are separate steps.
Ravum aims to make them one continuous flow, in one language, from web services
to audio processing.

| Goal | Where the research stands |
|---|---|
| **Continuous development** | Diagnostics while editing, targeted compilation, hot reload with state migration |
| **Native performance, no mandatory garbage collector** | Native binaries through `rustc`, a JIT for development |
| **Memory safety by default** | Ownership and borrows checked, unsafe code isolated and inventoried |
| **Honest contracts and proofs** | Contracts checked at run time; general proof still to be built |
| **Built for humans and AI** | Structured diagnostics, agent productivity measured against Rust |
| **Real time** | `rt` profile and audio test bench; no hard guarantee |
| **Universality** | Native, WASI, HTTP, SQLite and audio explored; mobile, embedded and GPU to come |
| **Low resource use** | Aim: stay fluid on a 16 GB machine; still to be qualified |
| **Total time to verified software** | The goal that guides the others; gain not yet demonstrated |

The [project charter](docs/architecture/PROJECT_INVARIANTS.md) (in French)
details these goals.

## Research results

- **Hot reload that does not lose updates.** A new version is adopted between
  two calls, never during one. If the state type changed, a `migrate` function
  converts it. A version that fails to compile, to migrate or to start is
  refused and the old one keeps running with its state. An event that makes
  `step` panic is replayed on the previous version, or kept until the next fix.
  This holds while the host process lives; outside effects may repeat.
  ([rules](spec/language/reload.md))
- **A real-time profile.** `--profile rt` statically refuses allocation,
  blocking calls, recursion, unchecked panics and call chains above a stack
  budget, for audio callbacks. It does not bound loops and is not a hard
  real-time guarantee.
  ([effects](spec/language/effects.md))
- **Three engines compared with each other.** Native (through `rustc`), JIT
  (Cranelift) and a reference interpreter run the same programs and must agree.
- **Deterministic runs.** `--profile det` picks the thread order from a seed
  and uses a virtual clock. It can also record the inputs of a run and replay
  them.
- **Rules tied to tests.** The specification numbers its rules, and a tool lists
  each testable rule missing from the feature table, which links to the tests.

## Example

[`examples-dogfood/counter-reload`](examples-dogfood/counter-reload) counts
lines and words read from standard input:

```rust
struct State { lines: i64, words: i64 }

fn init() -> State { State { lines: 0, words: 0 } }

fn step(state: State, line: String) -> State {
    let mut words = state.words;
    for w in line.split(" ") {
        if !w.is_empty() { words += 1; }
    }
    State { lines: state.lines + 1, words: words }
}

fn main() {}
```

```bash
ravum-lang watch --reload examples-dogfood/counter-reload
```

Type some lines, edit `step`, save: the new code runs with the old counters.

## Quick start

Linux x86-64 is the main target. You need Rust `1.95.0` (`rustup` reads
`rust-toolchain.toml`).
`rustc` is also needed at run time: native builds go through it.

```bash
cargo build -p ravum-lang-cli --bin ravum-lang
./target/debug/ravum-lang doctor
./target/debug/ravum-lang run examples/hello
```

Then read [Write a service](docs/guide/WRITE-A-SERVICE.md) (in French, checked in
CI). [Install](docs/release/INSTALL.md) covers Windows and user installation;
platform coverage is in the [matrix](docs/qualification/PLATFORMS-MATRIX.md).

## Measured state

| What | Result | Where |
|---|---|---|
| Workspace tests | 3,089 passed, 0 failed, 33 ignored | `110d5802`, Linux |
| Conformance corpus, with native builds | 956 passed, 0 failed, 2 skipped (Windows only) | `110d5802`, Linux |
| Three-engine agreement | 205 of 205 programs; 3 more refused by the IR | `c08800e` |
| Save to activation, JIT, sample application | p95 71 ms for a function body | [report](docs/archive/reports/G5-1-GC-PAUSES-AND-WATCH-LATENCY-2026-12-27.md) |
| Small local AI model, 8 tasks | 54/80 in Ravum (55/80 with notes on the language), **64/80 in Rust** | [report](benchmarks/agent-productivity/results/campaign-local-B.md) |

Timings come from one shared desktop machine and are indicative. The last row is
a negative result: on those tasks Ravum was behind Rust, in success and in cost.
A [later campaign](benchmarks/agent-productivity/results/campaign-local-C/REPORT.md)
on six other tasks could not conclude on cost.

## Limits

- Contracts are checked at run time. There is no general proof engine.
- `test` reuses results only when every test is pure and nothing changed; it does
  not select the tests affected by an edit.
- No TLS, signal handling, closures, traits or package registry.
- JIT hot reload keeps state only for audio (DSP) blocks, without `String` or
  `Vec`. Native hot reload accepts both.

The full list is in [KNOWN-LIMITATIONS.md](KNOWN-LIMITATIONS.md) and
[`unsupported.md`](spec/language/unsupported.md).

## Repository

| Path | Contents |
|---|---|
| `crates/ravum-lang-*` | The language: parser, checker, code generation, IR, JIT, CLI, LSP |
| other `crates/ravum-*` | A separate experiment: continuous development tools for existing Rust code |
| `spec/language/` | Language specification (draft, in French) |
| `conformance/` | Programs that must be accepted or refused |
| `examples/`, `examples-dogfood/`, `packages/` | Programs and packages |
| `benchmarks/`, `evidence/` | Protocols and raw results |
| [`docs/`](docs/README.md) | Guides, architecture, qualification, archive |

```text
.rv -> parse -> resolve -> types -> effects -> ownership -> Rust -> rustc -> native
                                                         \-> IR -> JIT or interpreter
```

## Contributing

Bug reports with a small program are welcome. See [CONTRIBUTING.md](CONTRIBUTING.md)
and [SECURITY.md](SECURITY.md).

## License

[MIT](LICENSE-MIT) or [Apache-2.0](LICENSE-APACHE), at your choice. Programs
written in Ravum do not inherit the license of the compiler.
