# GC pauses, long-run memory and `watch` edit latency (2026-12-27)

> **Indicative measurements, not qualifying.** One run each on a shared, loaded
> machine (load average 2.6 to 7.3). No gate is declared. Status: `TESTED`.

- Base: `dev` `daf6e082` plus the change delivered with this report.
- Ryzen 7 2700 (16 logical CPUs), 32 GB, Linux, release builds.
- Data: `benchmarks/gc/run-2026-12-27.jsonl`,
  `benchmarks/devloop/poll-2026-12-27/`.

```bash
cargo build --release -p ravum-lang-cli
cargo build --release -p ravum-lang-ir --example gc_run
python3 benchmarks/gc/gc_longrun.py --replacements 2000
RAVUM_WATCH_TIMINGS=1 python3 benchmarks/devloop/devloop.py \
  --only jit-ledger-release --allow-load
```

## 1. Collection pauses (`RAVUM_GC_LOG=1`)

10⁷ iterations, each allocating one short-lived `String`, with a live set.
A pause is the time inside `Heap::collect`; **gathering the roots is not
included**. Pauses in µs.

| Live strings | Engine | Collections | p50 | p99 | max | Counted live MB | Peak RSS MB |
|---|---|---|---|---|---|---|---|
| 0 | JIT | 752 | 284 | 603 | 1044 | <0.01 | 17 |
| 0 | interpreter | 752 | 262 | 440 | 590 | <0.01 | 18 |
| 10 000 | JIT | 753 | 388 | 1147 | 1420 | 0.85 | 18 |
| 10 000 | interpreter | 753 | 397 | 698 | 1210 | 0.85 | 18 |
| 100 000 | JIT | 94 | 3 885 | 7 248 | 7 248 | 8.3 | 33 |
| 100 000 | interpreter | 94 | 4 790 | 10 435 | 10 435 | 8.3 | 29 |
| 1 000 000 | JIT | 16 | 37 443 | 56 938 | 56 938 | 82 | 250 |
| 1 000 000 | interpreter | 16 | 41 410 | 46 939 | 46 939 | 82 | 248 |

- Pauses grow with the live set: about 37 to 48 µs per thousand live strings
  from 100 000 up. A floor of about 0.3 ms remains with nothing live (the sweep
  of the 1 MiB allocated between two collections; inferred, not measured separately). The load range and
  the idle CPU table of section 3 have no committed raw data.
- Peak RSS does not grow with the number of iterations (10⁵, 10⁶, 10⁷:
  17.2 to 17.5 MB).
- Process RSS is up to three times the counted bytes at 10⁶ objects: the
  256 MiB heap limit counts objects, not the process. The object table holds
  about twice as many slots as there are live objects.

## 2. Memory across hot replacements

One `watch --backend jit` host, 2 000 replacements of a function, each run
allocating 20 000 strings: RSS 11.1 MB after 1, 13.4 MB from the 100th to the
2 000th. No growth observed.

## 3. Ledger: save → activation (target p95 ≤ 100 ms)

On `daf6e082` the target is **not met**: p95 133 to 145 ms. The wait for the
100 ms source poll (p95 93 to 97 ms) dominates.

| Scenario (n=100), ms | p50 / p95 at 100 ms poll | p50 / p95 after |
|---|---|---|
| body | 94 / 143 | 51 / 71 |
| comment | 84 / 133 | 51 / 64 |
| shared constant | 106 / 145 | 61 / 80 |
| fix after a refusal | 97 / 131 | 49 / 66 |
| detection of a body edit | 50 / 97 | 15 / 24 |

Maximum of the four activation scenarios after the change: 128 ms (one body
edit, detected after 76 ms).

Stage times after the change, body edit, p50 / p95 ms (`RAVUM_WATCH_TIMINGS=1`):

| Stage | p50 | p95 |
|---|---|---|
| detection (measured by the harness) | 15 | 24 |
| load (read, parse, resolve) | 9 | 11 |
| check | 9 | 13 |
| lower to IR | 12 | 22 |
| publish (compile changed functions) | 3 | 6 |
| adopt | 0.1 | 0.3 |
| run of the entry (after activation) | 2 | 3 |

Lowering is the largest processing stage but does not dominate; making it
incremental is not a small change and was not attempted.

### Change: poll interval follows the scan cost

`watch --backend jit` now waits 100 times the duration of its last source scan,
between 25 and 100 ms, instead of always 100 ms. Idle CPU over 40 s:

| Package | Fixed 100 ms | Adaptive |
|---|---|---|
| Ledger, 5 files | 0.24 % | 0.73 % |
| 41 files | 0.57 % | 1.04 % |
| 151 files | 1.58 % | 1.67 % |

Only packages whose scan is cheap get the shorter wait; large ones stay at
100 ms and keep the previous latency. A save written in place (truncate, then
write) or a multi-file save can be read in an intermediate state. If that state
still compiles, it **is activated and runs** until the next scan; otherwise it is
refused. This predates the change, but at 25 ms a scan is up to about four times
as likely to fall inside such a window. Saving by rename avoids it for one file.

## Added switches

Both are off by default. Off, they cost one environment lookup per rebuild
(`RAVUM_WATCH_TIMINGS`) and one flag test per collection (`RAVUM_GC_LOG`,
read when a heap is created).

## Limits and NOT_RUN

- Root gathering time, and therefore the whole pause seen by the program.
- Pauses with maps, arenas or deep object graphs, several threads or fibers.
- Runs longer than a few seconds; 10 000 replacements; a state-carrying entry
  across replacements.
- The other corpora of the G1 baseline, `watch --reload`, the language server,
  Windows and macOS timings.
- The `run` stage is printed after the activation line and is not part of the
  target.
- The native publication path has no collector; nothing was measured there.
