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