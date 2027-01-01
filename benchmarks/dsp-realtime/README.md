# DSP realtime measures

Raw results of `crates/ravum-lang-cli/tests/dsp_realtime_measures.rs`, one JSON
object per line, durations in nanoseconds. Method, machine and limits:
[`docs/archive/reports/DSP-REALTIME-MEASURES-2026-12-27.md`](../../docs/archive/reports/DSP-REALTIME-MEASURES-2026-12-27.md).

`rest` / `load`: ambient load, or four busy threads sharing two CPUs with the
measured one. `jit` paths are in `rest.jsonl` and `load.jsonl`; native blocks
built with `--release` in `native-release-*`, at `opt-level=0` in
`native-opt0-*`. All results are indicative: the machine was shared.
