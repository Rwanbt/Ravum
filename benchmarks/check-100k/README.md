# `check` on 1k, 10k and 100k lines

Reference package for the time of `ravum-lang check`:

```bash
cargo build --release -p ravum-lang-cli --bin ravum-lang
python3 benchmarks/check-100k/generate.py 100k target/check-100k
target/release/ravum-lang check target/check-100k --timings
```

Sizes: `1k` (1 015 lines), `10k` (10 103), `100k` (92 503). Compare two
builds on the same machine, alternated; no time threshold is defined here.
