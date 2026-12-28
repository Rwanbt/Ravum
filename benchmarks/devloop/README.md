# Development-loop harness (G1)

```bash
python3 benchmarks/devloop/devloop.py                # build, then every slice
python3 benchmarks/devloop/devloop.py --only jit-1k  # one slice
python3 benchmarks/devloop/devloop.py --quick --allow-load   # smoke test, not a measurement
```

Measures, through the real binary: save -> diagnostic or activation -> observed
output (`watch --backend jit`, `watch --reload`, `lsp`), plus cold `check` phases
and save -> native artifact (`build`). `--backend jit` timings include its 100 ms
source poll: each save waits a seeded random 0-100 ms so the phase is sampled.

`debug` / `release` name the profile of the Ravum compiler for `jit`, and the
profile of the produced program for `reload` and `artifact`.

Each slice holds `flock -x` on `--lock` and is rejected (retried once) when other
processes used more than `--max-foreign` cores (default and strict value: 1).
A higher `--max-foreign`, `--allow-load` or `--quick` marks every data file
`qualifying: false`: indicative figures, never compared with ratified thresholds.
A qualifying run needs a quiet machine: no desktop applications or other builds. Outputs: `raw.jsonl`,
`summary.csv` (p95 from 20 samples, p99 from 100), `meta.json` (SHA, hardware,
toolchain, seed, scenarios `NOT_RUN` and why).

The Ledger corpus is read from `origin/ravum-app-ledger` with `git archive` into
a temporary directory, with one added `check()` entry; it never enters `dev`.

Regression control, with two alternated base/candidate runs on one machine:

```bash
python3 tools/timings_gate.py --devloop base1/summary.csv cand1/summary.csv \
                              --devloop base2/summary.csv cand2/summary.csv
```
## Validation latency — priority confirmed 2026-12-28

Minimize edit → validated deliverable, including corrections and waiting, for
both Ravum programs and tooling (P0). No threshold, ADR or gate is ratified.
The local slices above measure parts of a program's loop. The following
measures **compiler repository CI**, not a user's project CI, local editing,
review time, merge readiness or time to a shipped artifact.

From 92bc37a1, Python 3.14.4 and authenticated gh 2.46.0 (GET only):

```bash
python3 benchmarks/devloop/ci_loop.py \
  399@4457774684d7ef76627065138ed302d84247f14a \
  400@be74cad32e791c823b7105ae8b1459de798c2438 \
  401@74e15c236c39b0f457b8cccf187d6cf968472b8d \
  402@460504793f0d89e13dda019c7b05fa87e47b9eb2
TMPDIR=/var/tmp python3 -B -m unittest discover -s benchmarks/devloop
python3 tools/validate_repo_docs.py
```

Bare PR numbers use the current head. One JSON line per head, scoped to
matching head SHA and source branch, not earlier fixes. Assumes one PR per
branch/head. Requires retained Actions runs and macOS logs; truncated
inventories and reruns fail explicitly. Logs stay in memory. An ambiguous
checkout is null. The sample is not an atomic API snapshot.

Seconds from earliest workflow creation per event to first/last finished
non-skipped job (any conclusion); combined uses the earliest creation across
both events and latest finish, **never sums parallel durations**. Queue =
job creation → start, potentially including dependencies; maximum among
started jobs, not additive. Wall time excludes final workflow bookkeeping.
Pending runs yield null wall time. First feedback can be documentation only.

2026-12-28 UTC sample. First, max queue and last refer to PR jobs.
All completed workflows succeeded; #400 mutation was pending at collection.

| PR | First | Max queue | Last PR job (queue + execution) | PR wall | Push wall | Combined | Shared workflow paths |
|---|---:|---:|---|---:|---:|---:|---:|
|399|49|699|macOS workspace 699 + 1996|2695|2743|2743|7|
|400|12|4667|latest mutation shard 2, 458 + 4204|≥4663|1960|≥4666|5|
|401|27|466|macOS workspace 3 + 2250|2254|1704|2256|5|
|402|11|91|macOS workspace 13 + 2089|2103|2388|2388|7|

Linux Miri on push finished last for #399 and #402. In order, macOS checkout
logs show push head → PR synthetic merge → common Git tree (prefixes):

- 44577746 → 5cd5cc24 → 38125261
- be74cad3 → 4d722601 → 95cf870a
- 74e15c23 → 634b1656 → 398d2c00
- 46050479 → de866c12 → de4ac5dd

24 shared workflow paths across four pairs are candidates for investigation,
not 24 interchangeable results. The Actions head SHA alone hides the merge;
even equal trees do not establish equal event inputs, permissions, history
or runner state. No CI reuse or wall-time saving inferred. Investigate macOS
workspace execution and scheduling separately before proposing policy changes.

Local optimization: `--only` builds exactly the compiler profiles consumed
by selected slices. LSP, reload and artifact use release even for debug
programs; JIT uses its named profile. A single-profile selection now requests
one Cargo build instead of two; full runs still request both. Dispatch and
command counts tested with mocks, not a measured runtime speedup.
