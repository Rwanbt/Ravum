<!-- Ravum repository banner -->
![Ravum — Universal language for continuous development](https://raw.githubusercontent.com/Rwanbt/Ravum/main/assets/ravum-banner.jpg)

# Ravum

<p align="center">
  <a href="README_fr.md"><img src="https://img.shields.io/badge/Fran%C3%A7ais-2f81f7?style=for-the-badge" alt="Lire en français"></a>
</p>

**Ravum** is an experimental universal programming language and continuous
development environment. It is designed to shorten the path from a source edit —
human or AI-generated — to a verified, running program through incremental
analysis, targeted compilation and fail-closed preview.

> **Project status — Core 1.0 DRAFT.** A compiler, CLI and language server exist
> and support a documented subset. There is no stable release, no external audit
> and no production-readiness claim. ADR-001, 003, 010 and 017 are accepted by
> the maintainer; the other ADRs remain proposals.

## Overview

Ravum is built around nine working invariants: fluidity, performance, memory
safety, honest verification, native AI feedback, real-time profiles,
universality, resource sobriety and end-to-end productivity. They are engineering
requirements, not marketing claims. The full set is maintained in
[`docs/architecture/PROJECT_INVARIANTS.md`](docs/architecture/PROJECT_INVARIANTS.md).

The repository currently contains an experimental Core 1.0 language
implementation and a separate Rust platform. The language is the long-term
target; the platform is an experimental strategy for applying the same
continuous-development ideas to existing Rust code.

## Status

| Component | Current state |
|---|---|
| Language | Core 1.0 **DRAFT** subset; compiler and CLI implemented under `crates/ravum-lang-*` |
| Toolchain | `check`, `build`, `run`, `watch`, `test`, `fmt`, `lint`, `doc`, `cache`, `lsp`, `doctor` |
| Targets | Native binaries; `wasm32-wasip1` through Node.js WASI |
| Conformance (`592b4b8`) | 919 PASS / 0 FAIL / 2 SKIP (921 cases); `build_verified: true` |
| Workspace tests (`592b4b8`) | 2,802 passed / 0 failed / 24 ignored |
| Three-engine parity (`c08800e`) | 205/205 lowered programs agree; 3 explicit IR refusals |
| Coverage | The 100 % product-code target is **not met** (see the [gate matrix](docs/roadmap/CORE-1.0-GATE-MATRIX.md)) |
| Edit latency (`1959cf1`) | LSP `didChange` p95 3.9 / 23.5 / 79.7 ms at 1k / 5k / 36k lines ([report](docs/reports/T10-2026-12-23.md)) |
| Release | No tag, no release, no signed artifact and no external audit |

> The figures were measured on one Linux x86_64 reference machine with
> `rustc 1.95.0`, at the cited commit; they are not portable guarantees.
> Reproduce them with the commands in [Development](#development).

## Quick start

Prerequisites: Rust `1.95.0` (pinned by `rust-toolchain.toml`), `rustc` on
`PATH`, and Node.js only for the WASI target or the editor/browser harnesses.

```bash
cargo build -p ravum-lang-cli --bin ravum-lang
./target/debug/ravum-lang doctor
./target/debug/ravum-lang run examples/hello
```

On Windows the binary is `target\debug\ravum-lang.exe`. A successful run prints
`hello, ravum`.

## Install

From a source checkout, into your user profile (no administrator rights):

```bash
bash scripts/install.sh        # Linux; prefix ~/.local/share/ravum
pwsh -File scripts/install.ps1 # Windows
```

`rustc` stays required at run time of the toolchain. See
[`INSTALL.md`](docs/release/INSTALL.md), then follow
[Write a service](docs/guide/WRITE-A-SERVICE.md) (in French) and read the
[known limitations](KNOWN-LIMITATIONS.md).

## Toolchain

### Compiler pipeline

```text
.rv → loader/parser → name resolution → type checking → effects
    → ownership and borrow checking → trap checks → CheckedProgram
    → emit.rs → Rust → rustc 1.95.0
```

The compiler emits Rust and delegates object generation to `rustc`. There is no
hidden interpreter and no fallback that reports success when a stage is
unavailable.

### Command-line interface

```text
ravum-lang init <dir> [--lib] [--force]
ravum-lang check [PATH] [--json|--sarif] [--profile core|pure|rt|det] [--rt-entry FN] [--locked] [--timings]
ravum-lang build [PATH] [--release] [--target TRIPLE] [--emit-rust FILE] [--emit-ir] [--rt-entry FN] [--timings] [--json]
ravum-lang run   [PATH] [--json] [--target TRIPLE] [--profile det [--seed N] [--record|--replay FILE]] [-- ARGS...]
ravum-lang watch [PATH] [--run|--reload] [--release]
ravum-lang watch [PATH] --backend jit [--entry NAME]
ravum-lang test  [PATH] [--filter TEXT] [--json] [--profile det [--seeds N]]
ravum-lang fmt   [PATH] [--check]
ravum-lang lint  [PATH] [--deny CODE]... [--json]
ravum-lang doc   [PATH] [--out DIR]
ravum-lang cache status|clean [PATH]
ravum-lang lsp
ravum-lang doctor [--json]
ravum-lang help [COMMAND]
```

Paths default to the current directory. A directory must contain `ravum.toml`;
a single `.rv` file is checked as a standalone program. `check`, `build`, `lint`,
`test`, `run` and `doctor` accept `--json`; `check` also emits SARIF. `ravum-lang help` is
the reference for all options.

### Language server

`ravum-lang lsp` implements LSP 3.17 over stdio: diagnostics, hover, definition,
references, rename, completion, document symbols and formatting. The client is
covered by integration tests and by the VS Code extension in
[`tools/vscode-ravum`](tools/vscode-ravum).

### Targets and FFI

Native binaries are the default; `wasm32-wasip1` builds run through Node.js WASI.
The C FFI is deliberately small: only a documented scalar ABI is accepted.
`i128` and `u128` are rejected by both the verifier and the backend. Functions
that unwind, call `longjmp`, raise a signal or terminate the process are outside
the contract and remain the caller's responsibility.

## Conformance status

The `check → build` contract is measured by the conformance run: at `592b4b8`,
919 PASS / 0 FAIL / 2 SKIP and `build_verified: true`.

`build_verified` covers the build dimension only. The corpus is bounded and does
not prove that no unknown form exists; it is not a formal proof. The
`--verify-build` command, its perimeter and its limits are documented in
[`CONFORMANCE-BUILD-CONTRACT.md`](docs/qualification/CONFORMANCE-BUILD-CONTRACT.md).

## Current limitations

- **Coverage.** The 100 % product-code objective is not met.
- **No release-grade guarantees.** There is no stable CLI, JSON or LSP contract,
  no signed artifact, no external audit and no Go/No-Go decision.
- **Verification is bounded.** Contracts and invariants are checked at run time;
  the proof ledger covers explicitly enumerated finite domains. There is no
  general Ravum proof engine and no general `PROVED`.
- **The `rt` profile is experimental.** It does not certify real time. It refuses
  recursion and bounds the stack to 256 KiB per call chain (an estimate), but
  does not guarantee termination: the host must bound the time of each call. The
  `init` and `migrate` functions of a DSP block are not checked under `rt`.
- **Network code is basic.** Lines and exact reads are limited to 16 MiB;
  configurable timeouts are deferred to a later version; there is no TLS.
- **Hot reload is limited.** `watch --reload` and `watch --backend jit` preserve
  state for a documented subset ([`reload.md`](spec/language/reload.md)); there
  is no stable patch ABI.
- **Performance is machine-specific.** No hard real-time guarantee is claimed.

## Repository layout

| Path | Contents |
|---|---|
| `crates/ravum-lang-*` | Core 1.0 compiler: syntax, semantic analysis, effects, ownership, codegen, LSP and CLI |
| `crates/ravum-*` | Rust platform: daemon, coordinator, patch host, snapshots, DSP harness, proof ledger, full-stack core |
| `conformance/` | Positive and negative `.rv` cases |
| `spec/language/` | Normative Core 1.0 DRAFT: grammar, ABI, features, core machine |
| `tools/` | Coverage, mutation, registry, MUST, timing and evidence gates |
| `docs/` | Architecture, gate matrix, production readiness, RFCs, qualification reports |
| `examples/` | Compilable `.rv` programs and packages |
| `scripts/` | Smoke, demo, timing and evidence scripts |
| `apps/ravum-todo` | Full-stack reference application used by the Rust platform |
| `.github/workflows/` | Linux/macOS qualification, MVP, coverage, performance, reproducibility, VS Code and conformance CI |

## Architecture

Ravum has two separate implementation lines:

- **Core 1.0 language** (`crates/ravum-lang-*`): parser, resolver, type checker,
  effect profiles, ownership analysis, trap checks, Rust code generation, CLI and
  LSP. This is the path toward a native Ravum toolchain.
- **Rust platform** (`crates/ravum-*`): snapshots, incremental analysis, a
  persistent daemon, transactional Git publication, patch ABI and DSP block
  handling for Rust code. It is useful on its own and serves as a baseline for
  the language work.

The platform is the **F** experimental strategy. A native Ravum backend is the
conditional **D** target; the decision belongs to gate M5 and depends on
reproducible measurements of edit-to-preview time, resource use, enforcement of
guarantees and maintenance cost.

## Development

```bash
cargo fmt --all -- --check
cargo clippy --workspace --all-targets --jobs 2 -- -D warnings
cargo deny check
cargo test --workspace --all-targets -- --test-threads=2
cargo run -p ravum-conformance -- run --verify-build
```

The conformance command exits 0 when the corpus and the `check → build`
dimension are both green; a `SKIP` is reported separately and is never counted
as a pass. Focused checks are also available per crate, for example:

```bash
cargo test -p ravum-lang-sema
cargo test -p ravum-lang-codegen
```

The `mvp` CI job checks formatting, runs Clippy with warnings denied, validates
the supply-chain policy with `cargo-deny`, builds the workspace, runs the test
suite, executes the M1–M4 demos and runs the browser E2E suite. The conformance
job runs the `check → build` corpus. Dependencies and GitHub Actions are updated
weekly by Dependabot; `CODEOWNERS` defines the review ownership.

## Contributing

Development follows a short-lived branch workflow:

1. Branch from `dev`.
2. Keep the change focused and include tests for new behavior and refusals.
3. Run formatting, Clippy with warnings denied, `cargo deny check`, the relevant
   tests and, when applicable, the conformance corpus.
4. Add the user-visible change to [`CHANGELOG.md`](CHANGELOG.md).
5. Open a pull request against `dev`. The required `mvp` check must pass.

`main` is the default branch and the documentation reference. `dev` is the
integration branch. Long-lived branches are `main` and `dev`; work branches are
deleted after merge.

Tests, conformance cases, assertions and thresholds are part of the contract.
Do not delete, skip or weaken them to obtain a green result. Report failures with
the command, SHA, toolchain and platform that produced them. Automated
contributions are welcome under the same review rules.

See [CONTRIBUTING.md](CONTRIBUTING.md) for the full process and
[AGENTS.md](AGENTS.md) for the rules that apply to AI agents.

## Quality gates

| Status | Gates |
|---|---|
| `PASS` | T0, T3, T5, T7 |
| `PASS (V1)` | T13, T16, T18, T19 |
| `PASS (V2)` | T1, T2, T6, T8, T9, T17 |
| `PASS (V3)` | T14, T15 |
| `PARTIAL` | T4 (no external audit), T10, T11 |
| `BLOCKED` | T12 (Go/No-Go) |

`PASS (Vn)` gates were passed by maintainer decision on `TESTED` evidence,
without external audit.

The canonical register is the
[gate matrix](docs/roadmap/CORE-1.0-GATE-MATRIX.md); the gap plan is
[production readiness](docs/roadmap/PRODUCTION-READINESS.md).

## Roadmap

| Track | Next milestone |
|---|---|
| Core 1.0 language | Decide the open `rt` and network points; T12 (Go/No-Go) |
| Rust platform | Complete the MVP-0d external corpus; add state migration and a stable patch ABI for DSP |
| Quality | Close T10 and the remaining product-coverage gap |
| Distribution | Produce signed artifacts and verify provenance (T11) |

No delivery date is promised. The target is a documented, fail-closed Core 1.0
subset, not a claim that arbitrary programs are safe or verified.

## Documentation

- [Write a service (tutorial, checked in CI)](docs/guide/WRITE-A-SERVICE.md)
- [Known limitations](KNOWN-LIMITATIONS.md)
- [Getting started with Core 1.0 DRAFT](docs/guide/GETTING-STARTED.md) (dated record)
- [Project invariants](docs/architecture/PROJECT_INVARIANTS.md)
- [Core 1.0 gate matrix](docs/roadmap/CORE-1.0-GATE-MATRIX.md)
- [Threat model: trusted base and known holes](docs/security/THREAT_MODEL.md)
- [Production readiness and gap plan](docs/roadmap/PRODUCTION-READINESS.md)
- [Latest qualification report](docs/reports/T10-2026-12-23.md)
- [RFC index](docs/rfc/README.md)
- [Original ADR register](docs/adr/README.md) — 001, 003, 010, 017 accepted; the rest proposed
- [MVP-0a/0b/0c integration](docs/mvp/INTEGRATION-0abc.md)
- [MVP-0d report](docs/mvp/MVP-0d-REPORT.md)
- [Contributing](CONTRIBUTING.md)
- [AI agent mandate](AGENTS.md)

## License

**MIT OR Apache-2.0**, at the recipient's choice. See
[LICENSE-MIT](LICENSE-MIT) and [LICENSE-APACHE](LICENSE-APACHE). This dual
license covers original contributions whose authors hold the rights; third-party
components, texts and assets remain under their own licenses. Programs written
with Ravum do not automatically inherit the compiler's license merely by using
the language or the toolchain.
