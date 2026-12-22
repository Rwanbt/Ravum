#!/usr/bin/env bash
# lang-edit-latency.sh — P0-A edit-to-diagnostic latency of the Ravum language.
#
# Generates three deterministic packages (tools/gen_scale_corpus.py: ~1k, ~5k
# and ~36k lines), then runs the release example `edit_latency` of
# ravum-lang-lsp on each (incremental session, full re-check, in-process LSP
# didChange). Records the 1-minute load average before and after the campaign
# and applies the D8 "machine at rest" criterion (load1 <= 0.25 x logical
# CPUs, both readings). When it does not hold, the figures are informative
# only: the script never prints PASS/FAIL against P0-A.
#
# Usage: scripts/lang-edit-latency.sh [RUNS] [WARMUP] [OUTDIR]
set -euo pipefail

runs="${1:-30}"
warmup="${2:-3}"
root="$(cd "$(dirname "$0")/.." && pwd)"
target="${CARGO_TARGET_DIR:-$root/target}"
out="${3:-$target/lang-edit-latency}"
mkdir -p "$out"

cargo build --release --jobs 2 -p ravum-lang-lsp --example edit_latency >&2
bin="$target/release/examples/edit_latency"

python3 "$root/tools/gen_scale_corpus.py" --preset 1000 --out "$out/scale-1k" >&2
python3 "$root/tools/gen_scale_corpus.py" --preset 5000 --out "$out/scale-5k" >&2
python3 "$root/tools/gen_scale_corpus.py" --modules 150 --fns 48 --out "$out/scale-36k" >&2

cpus="$(nproc)"
load_before="$(cut -d' ' -f1 /proc/loadavg)"
for size in 1k 5k 36k; do
    "$bin" "$out/scale-$size" "$runs" "$warmup" > "$out/scale-$size.json"
done
load_after="$(cut -d' ' -f1 /proc/loadavg)"

rest="$(python3 -c "import sys; c=float(sys.argv[1]); print('true' if max(float(sys.argv[2]), float(sys.argv[3])) <= 0.25*c else 'false')" "$cpus" "$load_before" "$load_after")"

python3 - "$out" "$cpus" "$load_before" "$load_after" "$rest" "$root" <<'PY'
import json, subprocess, sys, platform
out, cpus, before, after, rest, root = sys.argv[1:]
sha = subprocess.run(["git", "-C", root, "rev-parse", "HEAD"], capture_output=True, text=True).stdout.strip()
rustc = subprocess.run(["rustc", "--version"], capture_output=True, text=True).stdout.strip()
report = {
    "sha": sha,
    "rustc": rustc,
    "os": platform.platform(),
    "logical_cpus": int(cpus),
    "load1_before": float(before),
    "load1_after": float(after),
    "d8_machine_at_rest": rest == "true",
    "status": "MEASURED" if rest == "true" else "INFORMATIVE (machine not at rest, D8)",
    "corpora": {s: json.load(open(f"{out}/scale-{s}.json")) for s in ("1k", "5k", "36k")},
}
json.dump(report, open(f"{out}/report.json", "w"), indent=2)
print(json.dumps(report, indent=2))
PY