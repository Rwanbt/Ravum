"""Paired cold native builds, Linux. See docs/archive/reports/COLD-BUILD-2026-12-28.md."""
import argparse
import csv
import fcntl
import hashlib
import json
import os
import platform
import re
import shutil
import statistics
import subprocess
import tempfile
import time
from pathlib import Path

from devloop import ROOT, STRICT_FOREIGN, busy_seconds, own_seconds

REVS = {"base": "0fc834256cab7e2677a429d6056848cdbd10884d",
        "dev": "af720d9d5a165da535af39c5d5f7871dd8f37d1f"}
LEDGER = "2506c892cfbba8b04038eb5b4b9ef7bf010e0f63"
PAIRS = 8
EXPECTED = {"hello": b"hello, ravum\n", "fib": b"0\n1\n1\n2\n3\n5\n8\n13\n21\n34\n55\n"}
PHASES = "load parse resolve typeck effects own codegen rustc total".split()


def digest(data):
    return hashlib.sha256(data).hexdigest()


def measure(src, compiler):
    with tempfile.TemporaryDirectory(dir=ROOT / "target") as tmp:
        pkg = Path(tmp) / src.name
        shutil.copytree(src, pkg)
        if (pkg / ".ravum").exists():
            raise ValueError("non-empty build cache")
        cpu = own_seconds()
        start = time.perf_counter_ns()
        text = subprocess.check_output([compiler, "build", pkg, "--timings"], text=True)
        wall = (time.perf_counter_ns() - start) / 1e6
        cpu_ms = 1000 * (own_seconds() - cpu)
        phases = {k: float(v) for k, v in re.findall(r"(\w+)=([\d.]+)ms", text)}
        if list(phases) != PHASES:
            raise ValueError("unexpected --timings schema")
        ledger = src.name == "ledger"
        expected = (pkg / "sample.expected").read_bytes() if ledger else EXPECTED[src.name]
        args = [pkg / "sample.journal"] if ledger else []
        run = subprocess.run([pkg / ".ravum/bin" / src.name, *args], capture_output=True, timeout=10)
        if run.returncode != int(ledger) or run.stdout != expected or run.stderr:
            raise ValueError(f"{src.name}: unexpected exit, stdout or stderr")
        return dict(wall_ms=round(wall, 3), cpu_ms=round(cpu_ms, 3),
                    front_ms=round(sum(phases[k] for k in PHASES[:6]), 3),
                    emit_ms=phases["codegen"], rustc_ms=phases["rustc"],
                    other_ms=round(wall - phases["total"], 3),
                    generated_bytes=(pkg / ".ravum/gen/main.rs").stat().st_size,
                    exit=run.returncode, stdout_sha256=digest(run.stdout), stderr_bytes=0)


def sample(src, binaries, lock):
    with lock.open("a") as handle:
        fcntl.flock(handle, fcntl.LOCK_EX)
        for _ in range(12):
            idle = busy_seconds()
            time.sleep(5)
            if (busy_seconds() - idle) / 5 <= STRICT_FOREIGN:
                break
        rows = []
        load = round(os.getloadavg()[0], 2)
        start, busy, cpu = time.perf_counter(), busy_seconds(), own_seconds()
        for i in range(PAIRS):
            order = ("dev", "base") if i % 2 else ("base", "dev")
            for position, key in enumerate(order, 1):
                rows.append(dict(program=src.name, pair=i + 1, position=position, revision=key,
                                 **measure(src, binaries[key])))
        elapsed = time.perf_counter() - start
        foreign = max(0, (busy_seconds() - busy - (own_seconds() - cpu)) / elapsed)
    return rows, load, foreign


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    for arg in ("base", "dev", "lock", "out"):
        parser.add_argument("--" + arg, required=True, type=Path)
    parser.add_argument("--programs", nargs="+", choices=("hello", "fib", "ledger"),
                        default=("hello", "fib", "ledger"))
    args = parser.parse_args()
    binaries = {k: getattr(args, k).resolve(strict=True) for k in REVS}
    hashes = {k: digest(v.read_bytes()) for k, v in binaries.items()}
    if len(set(hashes.values())) != 2 or os.getenv("RAVUM_INCREMENTAL") or os.getenv("RAVUM_RUSTC"):
        raise ValueError("use distinct compilers and the default backend settings")
    args.out.mkdir(parents=True, exist_ok=False)
    meta = dict(revisions=REVS, compiler_sha256=hashes, ledger=LEDGER, pairs=PAIRS, programs=args.programs,
                os=platform.system(), kernel=platform.release(), logical_cpus=os.cpu_count(),
                cpu=re.search(r"model name\s*: (.*)", Path("/proc/cpuinfo").read_text())[1],
                rustc=subprocess.check_output(["rustc", "-V"], text=True).strip(),
                python=platform.python_version(), max_foreign_cores=STRICT_FOREIGN,
                compiler_profile="release", program_profile="debug", qualifying=False)
    (args.out / "meta.json").write_text(json.dumps(meta, indent=2) + "\n")
    with tempfile.TemporaryDirectory() as tmp, (args.out / "raw.jsonl").open("w") as raw:
        for rev, paths in [(REVS["dev"], ["examples/hello", "examples/fib"]), (LEDGER, ["apps/ledger"])]:
            data = subprocess.check_output(["git", "archive", rev, *paths], cwd=ROOT)
            subprocess.run(["tar", "-xC", tmp], input=data, check=True)
        for label in args.programs:
            name = "apps/ledger" if label == "ledger" else "examples/" + label
            for attempt in (1, 2):
                rows, load, foreign = sample(Path(tmp) / name, binaries, args.lock)
                accepted = foreign <= STRICT_FOREIGN
                for row in rows:
                    row.update(attempt=attempt, accepted=accepted, load1_before=load,
                               foreign_cores=round(foreign, 5))
                    print(json.dumps(row), file=raw)
                raw.flush()
                print(name, attempt, round(foreign, 3), accepted, flush=True)
                if accepted:
                    break
    summarize(args.out)


def summarize(folder):
    """Describe all attempts. Rejected slices remain explicitly labelled."""
    rows = [json.loads(line) for line in (folder / "raw.jsonl").read_text().splitlines()]
    metrics = ("wall_ms", "cpu_ms", "front_ms", "emit_ms", "rustc_ms", "other_ms", "generated_bytes")
    with (folder / "summary.csv").open("w", newline="") as summary:
        writer = csv.writer(summary, lineterminator="\n")
        writer.writerow(["program", "attempt", "revision", "n", "accepted", "foreign_cores",
                         "wall_ms_min", "wall_ms_max", *(k + "_median" for k in metrics)])
        for label, attempt in dict.fromkeys((r["program"], r["attempt"]) for r in rows):
            block = [r for r in rows if (r["program"], r["attempt"]) == (label, attempt)]
            order = [(i, pos, rev) for i in range(1, PAIRS + 1)
                     for pos, rev in enumerate(("base", "dev") if i % 2 else ("dev", "base"), 1)]
            if [(r["pair"], r["position"], r["revision"]) for r in block] != order:
                raise ValueError("unpaired or out-of-order observations")
            for key in REVS:
                group = [r for r in block if r["revision"] == key]
                walls = [r["wall_ms"] for r in group]
                medians = [round(statistics.median(r[k] for r in group), 4) for k in metrics]
                writer.writerow([label, attempt, key, len(group), group[0]["accepted"],
                                 group[0]["foreign_cores"], min(walls), max(walls), *medians])
            print(label, attempt, "accepted" if block[0]["accepted"] else "REJECTED_LOAD")
    for label in dict.fromkeys(r["program"] for r in rows):
        group = [r for r in rows if r["program"] == label]
        base, dev = [[r["wall_ms"] for r in group if r["revision"] == k] for k in REVS]
        a, b = map(statistics.median, (base, dev))
        deltas = [x - y for x, y in zip(base, dev)]
        print(f"{label} all attempts (descriptive): {a:.2f} -> {b:.2f} ms, "
              f"{100 * (1 - b / a):.2f}% reduction, median paired saving "
              f"{statistics.median(deltas):.2f} ms, {sum(d > 0 for d in deltas)}/{len(deltas)} faster")


if __name__ == "__main__":
    main()
