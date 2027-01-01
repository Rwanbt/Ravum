#!/usr/bin/env python3
"""Heap collection pauses and long-run memory of the two engines that collect.

    python3 benchmarks/gc/gc_longrun.py          # after the builds in README.md

`churn`: one run that allocates a short-lived String per iteration while
keeping a live set, in the JIT and in the interpreter (`RAVUM_GC_LOG=1`).
`reload`: one `watch --backend jit` host replaced many times, RSS sampled.
A pause is the time inside `Heap::collect`; gathering the roots is not in it.
"""

import argparse
import json
import math
import os
import queue
import re
import shutil
import subprocess
import tempfile
import threading
import time
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
TARGET = Path(os.environ.get("CARGO_TARGET_DIR", ROOT / "target")) / "release"
LINE = re.compile(r"gc: pause_us=(\d+) live_bytes=(\d+) live_objects=(\d+) slots=(\d+)")


def program(iterations: int, live: int) -> str:
    return f"""use std::io;

fn main() -> () effects(io, alloc) {{
    let mut keep: Vec<String> = Vec::new();
    for k in 0..{live} {{
        keep.push(k.to_string());
    }}
    let mut total: i64 = 0;
    for i in 0..{iterations} {{
        let s: String = i.to_string();
        total += s.len() as i64;
    }}
    total += keep.len() as i64;
    io::println(total.to_string().as_str());
}}
"""


def package(work: Path, source: str) -> Path:
    (work / "src").mkdir(parents=True, exist_ok=True)
    (work / "ravum.toml").write_text(
        '[package]\nname = "gcrun"\nversion = "0.1.0"\nedition = "core-1.0"\n')
    (work / "src" / "main.rv").write_text(source)
    return work


def pct(values: list, p: int):
    ordered = sorted(values)
    return ordered[max(0, math.ceil(p * len(ordered) / 100) - 1)] if ordered else None


def churn(work: Path, engine: str, iterations: int, live: int) -> dict:
    pkg = package(work / "churn", program(iterations, live))
    if engine == "jit":
        cmd = [str(TARGET / "ravum-lang"), "watch", str(pkg), "--backend", "jit",
               "--entry", "main", "--max-rebuilds", "0"]
    else:
        cmd = [str(TARGET / "examples" / "gc_run"), str(pkg / "src" / "main.rv")]
    with tempfile.TemporaryFile("w+") as out, tempfile.TemporaryFile("w+") as err:
        start = time.perf_counter()
        child = subprocess.Popen(cmd, stdout=out, stderr=err, env=dict(os.environ, RAVUM_GC_LOG="1"))
        _, status, usage = os.wait4(child.pid, 0)
        wall = time.perf_counter() - start
        out.seek(0)
        err.seek(0)
        text, log = out.read(), LINE.findall(err.read())
    pauses = [int(m[0]) for m in log]
    expected = sum(len(str(i)) for i in range(iterations)) + live
    return {
        "scenario": "churn", "engine": engine, "iterations": iterations, "live_strings": live,
        "ok": status == 0 and str(expected) in text.split(), "wall_s": round(wall, 2),
        "peak_rss_mb": round(usage.ru_maxrss / 1024, 1), "collections": len(pauses),
        "pause_p50_us": pct(pauses, 50), "pause_p95_us": pct(pauses, 95),
        "pause_p99_us": pct(pauses, 99), "pause_max_us": max(pauses, default=None),
        "pause_total_ms": round(sum(pauses) / 1000, 1),
        "live_mb_max": round(max((int(m[1]) for m in log), default=0) / 2**20, 2),
        "slots_max": max((int(m[3]) for m in log), default=0),
        "tail": "" if status == 0 else text[-300:],
    }


def rss_mb(pid: int, key: str = "VmRSS") -> float:
    for line in Path(f"/proc/{pid}/status").read_text().splitlines():
        if line.startswith(key):
            return round(int(line.split()[1]) / 1024, 1)
    return 0.0


def reload(work: Path, replacements: int, every: int):
    source = program(20000, 1000)
    pkg = package(work / "reload", source)
    path = pkg / "src" / "main.rv"
    child = subprocess.Popen(
        [str(TARGET / "ravum-lang"), "watch", str(pkg), "--backend", "jit", "--entry", "main"],
        stdout=subprocess.PIPE, stderr=subprocess.DEVNULL, text=True)
    lines: queue.Queue = queue.Queue()

    def read():
        for line in child.stdout:
            lines.put(line)

    threading.Thread(target=read, daemon=True).start()

    def result():
        while "main() ->" not in lines.get(timeout=60):
            pass

    rows = []
    try:
        result()
        for n in range(1, replacements + 1):
            # A new constant each time: the function is recompiled, never reused.
            tmp = path.with_suffix(".tmp")
            tmp.write_text(source.replace("total += keep.len() as i64;",
                                          f"total += keep.len() as i64 + {n};"))
            os.replace(tmp, path)
            result()
            if n == 1 or n % every == 0:
                rows.append({"scenario": "reload", "replacements": n, "rss_mb": rss_mb(child.pid),
                             "peak_rss_mb": rss_mb(child.pid, "VmHWM")})
    finally:
        child.kill()
        child.wait()
    return rows


def main() -> None:
    ap = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    ap.add_argument("--out", default=str(ROOT / "target" / "gc-longrun.jsonl"))
    ap.add_argument("--replacements", type=int, default=2000)
    ap.add_argument("--quick", action="store_true", help="smoke test only")
    a = ap.parse_args()
    iterations = [100_000] if a.quick else [100_000, 1_000_000, 10_000_000]
    live_sets = [0] if a.quick else [0, 10_000, 100_000, 1_000_000]
    work = Path(tempfile.mkdtemp(prefix="rv-gc-"))
    rows = []
    try:
        print("load before", os.getloadavg(), flush=True)
        for engine in ("jit", "interp"):
            for n in iterations:
                rows.append(churn(work, engine, n, 0))
                print(json.dumps(rows[-1]), flush=True)
            for live in live_sets[1:]:
                rows.append(churn(work, engine, iterations[-1], live))
                print(json.dumps(rows[-1]), flush=True)
        for row in reload(work, 20 if a.quick else a.replacements, 10 if a.quick else 100):
            rows.append(row)
            print(json.dumps(row), flush=True)
        print("load after", os.getloadavg(), flush=True)
    finally:
        shutil.rmtree(work, ignore_errors=True)
        Path(a.out).parent.mkdir(parents=True, exist_ok=True)
        Path(a.out).write_text("".join(json.dumps(r) + "\n" for r in rows))


if __name__ == "__main__":
    main()
