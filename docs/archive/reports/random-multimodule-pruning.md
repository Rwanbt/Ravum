# Random multi-module pruning campaign

**Status: TESTED, bounded sample only; not a proof.** This report records a
local `.rv` generator/pruner experiment and its limits. ADR-016 remains
`PROPOSED`; no maturity or conformance claim follows from this campaign.

## Scope and implementation

The integration test deterministically generates Ravum packages containing up
to three files, inline modules, functions, methods, structs, constants,
imports, control flow and deliberately colliding names. It runs `ravum-lang
check --json`, blanks each rejected source line (or its enclosing structural
block), and retries for at most 200 rounds. Accepted packages are run through
the Rust publication path, IR interpreter and JIT. Matching engine outcomes
are compared byte-for-byte; named backend refusals are separate from
process/build crashes (including timeouts) and divergences. A partial campaign
is a test failure, not a pass.

P0-D/P0-H/P0-I are relevant: report outcomes honestly, bound the generator and
pruning loop, and measure the complete edit-to-verified-result loop. This is a
finite generator subset, not an independent proof of Core 1.0 semantics.

## Initial 2,000-program run and correction

The pre-correction run completed 2,000/2,000, but failed with divergences at
seeds **445, 969, 1201 and 1643**. Each generated function used `p` as its
decreasing recursion parameter, while the body generator could also emit
`let mut p = 0; while p < 3 { p = p + 1; }`. That local shadowed and reset the
parameter before a recursive `f(p - 1)` call, so recursion did not decrease.
The interpreter reached its call-depth limit. The Rust executable was killed
after the run timeout; its Unix exit status had no numeric code. The old oracle
recorded that as the ordinary outcome `exit None`, creating a misleading
divergence rather than identifying a non-terminating generated program.

The generator now uses `n`, which is outside the generated local-name pool, as
the immutable recursion parameter and guard. The Rust oracle classifies a
timeout or signal termination as a crash, never as an ordinary exit value.
Existing failure packages are retained under distinct run-specific names
rather than removed or overwritten.

## Corrected campaign

| Measure | Result |
|---|---:|
| Seed interval | 0–1999 |
| Requested / completed | 2,000 / 2,000 |
| Budget / worker threads | 3,600 s / 2 |
| Elapsed | 636.116 s |
| Accepted after pruning | 2,000 |
| Programs run on all three engines | 2,000 |
| Named engine refusals | 0 |
| Crashes / divergences / unprunable | 0 / 0 / 0 |
| Mean generated lines / surviving lines | 114.3235 / 32.733 |
| Mean pruning rounds | 3.526 |
| Mean Rust output lines | 7.24 |

The corrected campaign reported no `EDQUOT`, timeout or other environmental
failure. The earlier four seeds are therefore recorded as generator/oracle
defects, not as findings from the corrected run.

## Reproduction and toolchain

Campaign command (Cargo build parallelism 1; two bounded campaign workers):

```sh
CARGO_BUILD_JOBS=1 CARGO_TARGET_DIR="$PWD/target" \
RAVUM_RANDOM_COUNT=2000 RAVUM_RANDOM_SEED=0 \
RAVUM_RANDOM_BUDGET_SECS=3600 RAVUM_RANDOM_THREADS=2 \
cargo test -p ravum-lang-cli --test random_programs random_programs_campaign \
  --jobs 1 -- --ignored --exact --nocapture
```

- Host: Linux x86_64. CPU model and RAM at campaign time were not captured.
- Toolchain: `rustc 1.95.0 (59807616e 2026-04-14)`, Cargo 1.95.0.
- Campaign source revision recorded by the test: `609cdc47444aff1b863399e82b615362a50b0c22`;
  the worktree was dirty. After the campaign, tests gained assertions that
  smoke and long runs compare at least one program across all three engines,
  and a `1–2` worker clamp with a bound test. The focused random suite and
  Clippy were rerun and passed; the long campaign was not rerun.
- Raw local files (ignored, not versioned):
  `target/random-programs/campaign-2000-fixed.log`,
  `target/random-programs/summary-seed0-count2000.json`, and
  `target/random-programs/summary-campaign-2000-failed.json`.

## Verification

- `cargo fmt --all -- --check` — PASS.
- `cargo clippy -p ravum-lang-cli --all-targets --jobs 1 -- -D warnings` — PASS.
- `cargo test -p ravum-lang-cli --all-targets --jobs 1 -- --test-threads=1` —
  PASS with the test temp directory set to `target/tmp-pruning` through
  `TMPDIR`, `TEMP` and `TMP`. This serial rerun passed the CLI unit and
  integration tests; the long campaign and three LSP latency measurements
  remain explicitly ignored by this command. The post-campaign assertions and
  thread-bound test were then rerun in the focused integration target.
- `cargo test -p ravum-lang-cli --test random_programs --jobs 1 --
  --test-threads=1` — PASS after adding all-three-engine assertions and the
  worker-count bound; 3 passed, 1 long campaign ignored.

The first full CLI test attempt without the redirected temp directory hit
`EDQUOT` in pre-existing tests. That attempt is not counted as a pass. The
serial rerun with the worktree-local temp directory passed; no target cleanup
was performed.

## Source fingerprints

Final delivered test source files (SHA-256):

```text
13f30697c58db27532438b60414d38fedec802436576a061d8ebca3d291bea05  crates/ravum-lang-cli/tests/random_programs.rs
00d19039ed0f62ed7c1a2816c0710a546801576e0bd8951d12239a9755a241bc  crates/ravum-lang-cli/tests/random_programs/gen.rs
1a16d41f128575f96ae501f2ee83ed1bf21b596a2852e66c3427b6ec70ae8fd6  crates/ravum-lang-cli/tests/random_programs/oracle.rs
```

**Limits:** results cover only these fixed seeds, generated forms, compiler
revision, OS and toolchain. Zero observed divergence is not universal
conformance, and Rust is not an independent semantic oracle for constructs
outside this generated subset. No CPU/RAM performance conclusion is claimed.
