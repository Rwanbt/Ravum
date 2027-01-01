# Heap collection pauses and long-run memory

```bash
cargo build --release -p ravum-lang-cli
cargo build --release -p ravum-lang-ir --example gc_run
python3 benchmarks/gc/gc_longrun.py            # --quick for a smoke test
```

Linux only (`/proc`, `wait4`). `RAVUM_GC_LOG=1` makes either engine print one
line per collection on stderr; without it a collection tests one flag. A pause
is the time inside `Heap::collect`: the time an engine spends gathering its
roots is not in it. The native publication path has no such collector.
