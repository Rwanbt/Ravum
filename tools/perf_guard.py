#!/usr/bin/env python3
"""Performance regression guard for CI (Linux).

`check` compares deterministic figures of a `ravum-lang` binary with
`benchmarks/perf-guard/reference.json`, exactly: any difference fails, in either
direction, so that a gain cannot be given back under a stale reference.

* witness programs: bytes of generated Rust, presence of the optional runtime
  blocks, `rustc` invocations of `check`, a first build and an unchanged build;
* rejected programs: diagnostic codes, lines and number of notes;
* `watch --backend jit` over scripted edits: bodies reused and checked,
  functions recompiled and reused, `rustc` invocations.

`update` rewrites the reference; commit the diff with the change that causes it.

`time` measures two builds on the same machine, alternated, and writes the
`summary.csv` pairs read by `tools/timings_gate.py --devloop`. It only fails when
a command fails: no time threshold is defined here.
"""

from __future__ import annotations

import argparse
import csv
import json
import math
import os
import queue
import re
import shlex
import shutil
import statistics
import subprocess
import sys
import tempfile
import threading
import time
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
CORPUS = ROOT / "benchmarks" / "perf-guard"
REFERENCE = CORPUS / "reference.json"

# Optional runtime blocks of the generated Rust, by one definition of each. A
# block that no witness contains fails the run: a renamed definition must not
# read as "absent everywhere".
RUNTIME_BLOCKS = {
    "network": "pub fn rv_net_listen(",
    "http": "pub fn rv_http_get(",
    "ui_queue": "pub struct UiQueue",
}

# (step, text to replace, replacement), applied in order to watch/src/main.rv.
EDITS = (
    ("body", "return 1;", "return 2;"),
    ("comment", "return 2;", "// unchanged behaviour\n    return 2;"),
    ("refused", "return x * x;", "return y;"),
    ("repaired", "return y;", "return x * x;"),
    ("signature", "fn offset() -> i64 effects()", "fn offset() -> i64 effects(alloc)"),
)

COMMAND_TIMEOUT_S = 300
WATCH_TIMEOUT_S = 60
TIME_SAMPLES = 20
TIME_PAIRS = 2
TIMED = (("minimal", "build"), ("collections", "build"), ("collections", "check"))


class GuardError(Exception):
    """A measurement could not be taken: never read as a pass."""


def run(command: list[str], cwd: Path, env: dict[str, str] | None = None) -> subprocess.CompletedProcess:
    try:
        return subprocess.run(
            command, cwd=cwd, env=env, capture_output=True, text=True,
            timeout=COMMAND_TIMEOUT_S, check=False,
        )
    except (OSError, subprocess.TimeoutExpired) as error:
        raise GuardError(f"{shlex.join(command)}: {error}") from None


def succeed(command: list[str], cwd: Path, env: dict[str, str] | None = None) -> str:
    result = run(command, cwd, env)
    if result.returncode != 0:
        raise GuardError(
            f"{shlex.join(command)} exited {result.returncode}: {(result.stderr or result.stdout)[-2000:]}"
        )
    return result.stdout


class RustcCounter:
    """A `RAVUM_RUSTC` wrapper that logs one line per invocation."""

    def __init__(self, work: Path):
        rustc = shutil.which(os.environ.get("RAVUM_RUSTC", "rustc"))
        if rustc is None:
            raise GuardError("rustc was not found")
        self.log = work / "rustc.log"
        wrapper = work / "rustc-counter"
        wrapper.write_text(
            f'#!/bin/sh\necho "$*" >> {shlex.quote(str(self.log))}\nexec {shlex.quote(rustc)} "$@"\n',
            encoding="utf-8",
        )
        wrapper.chmod(0o755)
        self.env = {**os.environ, "RAVUM_RUSTC": str(wrapper)}
        self.env.pop("RAVUM_INCREMENTAL", None)
        self.env.pop("RAVUM_WATCH_TIMINGS", None)

    def take(self) -> dict[str, int]:
        """Invocations since the previous call: compilations and queries."""
        lines = self.log.read_text(encoding="utf-8").splitlines() if self.log.exists() else []
        self.log.unlink(missing_ok=True)
        compiles = sum(1 for line in lines if " -o " in f" {line} ")
        return {"compile": compiles, "query": len(lines) - compiles}


def packages(directory: Path) -> list[Path]:
    found = sorted(path for path in directory.iterdir() if (path / "ravum.toml").is_file()) if directory.is_dir() else []
    if not found:
        raise GuardError(f"no witness package in {directory}")
    return found


def copy_package(source: Path, work: Path, name: str) -> Path:
    return Path(shutil.copytree(source, work / name, ignore=shutil.ignore_patterns(".ravum", "ravum.lock")))


def measure_witness(binary: str, package: Path, counter: RustcCounter) -> dict:
    succeed([binary, "check", "."], package, counter.env)
    figures: dict = {"rustc_check": counter.take()}
    succeed([binary, "build", ".", "--emit-rust", "witness.rs"], package, counter.env)
    figures["rustc_first_build"] = counter.take()
    generated = (package / "witness.rs").read_bytes()
    succeed([binary, "build", ".", "--emit-rust", "witness.rs"], package, counter.env)
    figures["rustc_unchanged_build"] = counter.take()
    if not figures["rustc_first_build"]["compile"]:
        raise GuardError(f"{package.name}: the build did not go through the rustc counter")
    figures["generated_rust_bytes"] = len(generated)
    figures["runtime_blocks"] = {
        block: marker.encode() in generated for block, marker in RUNTIME_BLOCKS.items()
    }
    return figures


def measure_diagnostics(binary: str, package: Path) -> list[dict]:
    result = run([binary, "check", "--json", "."], package)
    try:
        diagnostics = json.loads(result.stdout)["diagnostics"]
        found = [
            {"code": d["code"], "severity": d["severity"], "line": d["line"], "notes": len(d["notes"])}
            for d in diagnostics
        ]
    except (json.JSONDecodeError, KeyError, TypeError):
        raise GuardError(f"{package.name}: unreadable `check --json` output: {result.stdout[:500]}") from None
    if not any(d["severity"] == "error" for d in found):
        raise GuardError(f"{package.name}: a rejected witness was accepted")
    return sorted(found, key=lambda d: (d["line"], d["code"]))


CHECK_LINE = re.compile(r"\[ravum\] check: (\d+) bodies reused, (\d+) checked")
JIT_LINE = re.compile(r"\[ravum\] jit: (\d+) recompiled \((.*)\), (\d+) reused")
JIT_FIRST_LINE = re.compile(r"\[ravum\] jit: (\d+) functions compiled")


def parse_step(lines: list[str]) -> dict:
    """The counters printed by `watch --backend jit` for one saved text."""
    step: dict = {"accepted": not any("previous version kept" in line for line in lines)}
    for line in lines:
        if found := CHECK_LINE.search(line):
            step["bodies_reused"], step["bodies_checked"] = int(found[1]), int(found[2])
        elif found := JIT_FIRST_LINE.search(line):
            step["jit_recompiled"], step["jit_reused"] = int(found[1]), 0
        elif found := JIT_LINE.search(line):
            step["jit_recompiled"] = sorted(found[2].split(", ")) if int(found[1]) else []
            step["jit_reused"] = int(found[3])
    if "bodies_reused" not in step or (step["accepted"] and "jit_reused" not in step):
        raise GuardError("watch printed no reuse counters:\n" + "\n".join(lines))
    return step


def read_step(output: queue.Queue) -> list[str]:
    """Lines up to the end of one rebuild: the entry's result, or a refusal."""
    lines: list[str] = []
    deadline = time.monotonic() + WATCH_TIMEOUT_S
    refused = False
    while True:
        try:
            line = output.get(timeout=max(0.01, deadline - time.monotonic()))
        except queue.Empty:
            raise GuardError("watch timed out:\n" + "\n".join(lines)) from None
        if line is None:
            raise GuardError("watch stopped:\n" + "\n".join(lines))
        lines.append(line)
        if "check() -> " in line:
            return lines
        # A refusal is followed by its diagnostics, one indented line each.
        if refused and line.startswith("  "):
            return lines
        refused = refused or "previous version kept" in line


def publish(path: Path, text: str) -> None:
    temporary = path.with_suffix(".tmp")
    temporary.write_text(text, encoding="utf-8")
    temporary.replace(path)


def measure_watch(binary: str, package: Path, counter: RustcCounter) -> dict:
    source = package / "src" / "main.rv"
    host = subprocess.Popen(
        [binary, "watch", "--backend", "jit", "--entry", "check", "."],
        cwd=package, env=counter.env, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True,
    )
    output: queue.Queue = queue.Queue()

    def pump() -> None:
        for line in host.stdout:
            output.put(line.rstrip("\n"))
        output.put(None)

    reader = threading.Thread(target=pump, daemon=True)
    reader.start()
    try:
        steps = {"first": parse_step(read_step(output))}
        for name, old, new in EDITS:
            text = source.read_text(encoding="utf-8")
            if old not in text:
                raise GuardError(f"watch edit {name!r}: {old!r} is not in the source")
            publish(source, text.replace(old, new, 1))
            steps[name] = parse_step(read_step(output))
    finally:
        host.kill()
        host.wait()
        reader.join()
        host.stdout.close()
    steps["rustc"] = counter.take()
    return steps


def measure(binary: str, corpus: Path = CORPUS) -> dict:
    with tempfile.TemporaryDirectory(prefix="perf-guard-") as directory:
        work = Path(directory)
        counter = RustcCounter(work)
        figures = {
            "witnesses": {
                package.name: measure_witness(binary, copy_package(package, work, package.name), counter)
                for package in packages(corpus / "witnesses")
            },
            "diagnostics": {
                package.name: measure_diagnostics(binary, copy_package(package, work, "rejected-" + package.name))
                for package in packages(corpus / "diagnostics")
            },
            "watch_jit": measure_watch(binary, copy_package(corpus / "watch", work, "watch"), counter),
        }
    for block in RUNTIME_BLOCKS:
        if not any(w["runtime_blocks"][block] for w in figures["witnesses"].values()):
            raise GuardError(f"no witness contains the runtime block {block!r}: check its marker")
    return figures


def flatten(value: object, prefix: str = "") -> dict[str, object]:
    if isinstance(value, dict) and value:
        return {k: v for name, item in value.items() for k, v in flatten(item, f"{prefix}/{name}").items()}
    return {prefix.lstrip("/"): value}


def differences(reference: dict, measured: dict) -> list[str]:
    expected, actual = flatten(reference), flatten(measured)
    found = []
    for name in sorted(set(expected) | set(actual)):
        if name not in actual:
            found.append(f"{name}: in the reference, not measured")
        elif name not in expected:
            found.append(f"{name}: measured, not in the reference")
        elif expected[name] != actual[name] or type(expected[name]) is not type(actual[name]):
            change = f"{name}: {json.dumps(expected[name])} -> {json.dumps(actual[name])}"
            if type(expected[name]) is int and type(actual[name]) is int:
                change += f" ({actual[name] - expected[name]:+d})"
            found.append(change)
    return found


def check(binary: str, reference: Path) -> int:
    try:
        expected = json.loads(reference.read_text(encoding="utf-8"))
    except (OSError, json.JSONDecodeError) as error:
        raise GuardError(f"unreadable reference {reference}: {error}") from None
    found = differences(expected, measure(binary))
    for difference in found:
        print(f"::error::perf guard: {difference}")
    if found:
        print(
            f"perf_guard: FAIL — {len(found)} difference(s). A regression: fix it. "
            "An intended change: `python3 tools/perf_guard.py update --bin <ravum-lang>`, "
            "commit the reference and say why in the PR."
        )
        return 1
    print(f"perf_guard: PASS — {len(flatten(expected))} deterministic figures match")
    return 0


def timed(command: list[str], cwd: Path) -> float:
    started = time.perf_counter()
    succeed(command, cwd)
    return (time.perf_counter() - started) * 1000


def time_once(binary: str, witness: str, command: str, work: Path) -> float:
    package = copy_package(CORPUS / "witnesses" / witness, work, "timed")
    try:
        return timed([binary, command, "."], package)
    finally:
        shutil.rmtree(package)


def write_summary(path: Path, samples: dict[tuple[str, str], list[float]]) -> None:
    with path.open("w", encoding="utf-8", newline="") as handle:
        writer = csv.writer(handle)
        writer.writerow(("group", "corpus", "profile", "scenario", "metric", "p50", "p95", "qualifying"))
        for (witness, command), values in samples.items():
            ordered = sorted(values)
            p95 = ordered[math.ceil(0.95 * len(ordered)) - 1]
            writer.writerow(("perf-guard", witness, "debug", command, "wall_ms",
                             round(statistics.median(ordered), 3), round(p95, 3), False))


def compare_times(base: str, head: str, out: Path, count: int = TIME_SAMPLES) -> int:
    out.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(prefix="perf-guard-time-") as directory:
        for pair in range(1, TIME_PAIRS + 1):
            sides: dict = {"base": {key: [] for key in TIMED}, "head": {key: [] for key in TIMED}}
            binaries = {"base": base, "head": head}
            for index in range(count):
                order = ("base", "head") if index % 2 == 0 else ("head", "base")
                for key in TIMED:
                    for side in order:
                        sides[side][key].append(time_once(binaries[side], *key, Path(directory)))
            for side, samples in sides.items():
                write_summary(out / f"{side}{pair}.csv", samples)
            for witness, command in TIMED:
                before = statistics.median(sides["base"][witness, command])
                after = statistics.median(sides["head"][witness, command])
                print(f"pair {pair}: {command} {witness}: base {before:.1f} ms, head {after:.1f} ms "
                      f"({(after / before - 1) * 100:+.1f} %)")
    return 0


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description="Performance regression guard.")
    commands = parser.add_subparsers(dest="command", required=True)
    for name in ("check", "update"):
        command = commands.add_parser(name)
        command.add_argument("--bin", required=True, type=Path)
        command.add_argument("--reference", type=Path, default=REFERENCE)
    command = commands.add_parser("time")
    command.add_argument("--base", required=True, type=Path)
    command.add_argument("--head", required=True, type=Path)
    command.add_argument("--out", required=True, type=Path)
    args = parser.parse_args(argv)
    try:
        if args.command == "time":
            return compare_times(str(args.base.resolve()), str(args.head.resolve()), args.out)
        binary = str(args.bin.resolve())
        if args.command == "check":
            return check(binary, args.reference)
        args.reference.write_text(json.dumps(measure(binary), indent=2, sort_keys=True) + "\n", encoding="utf-8")
        print(f"perf_guard: wrote {args.reference}")
        return 0
    except GuardError as error:
        print(f"::error::perf guard: {error}")
        return 2


if __name__ == "__main__":
    sys.exit(main())