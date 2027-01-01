"""Non-qualifying Linux probe: separate exec traces from timed native commands."""
import argparse
import fcntl
import json
import os
import subprocess
import tempfile
import time
from pathlib import Path

from cold_pairs import EXPECTED, LEDGER, digest
from devloop import ROOT, STRICT_FOREIGN, busy_seconds, own_seconds

BASE = "5074314637d703e33e4b434c67719fc4161804ad"


def observe(binary, pkg, action, trace):
    ledger = pkg.name == "ledger"
    runner = action == "test"
    cmd = [binary, action, pkg]
    if action == "build":
        cmd.append("--timings")
    if action == "run" and ledger:
        cmd.extend(["--", pkg / "sample.journal"])
    log = pkg.parent / "exec.log"
    if trace:
        cmd = ["strace", "-f", "-e", "execve", "-o", log, *cmd]
    start = time.perf_counter()
    result = subprocess.run(cmd, capture_output=True, timeout=30)
    wall = round(1000 * (time.perf_counter() - start), 3)
    if result.returncode != int(ledger and action == "run"):
        raise RuntimeError(result)
    if action == "run":
        expected = (pkg / "sample.expected").read_bytes() if ledger else EXPECTED[pkg.name]
        if result.stdout != expected:
            raise ValueError(result)
    cache = pkg / ".ravum"
    exe = cache / "bin" / (pkg.name + ("-tests" if runner else ""))
    generated = cache / "gen" / ("tests.rs" if runner else "main.rs")
    manifest = json.loads(Path(str(exe) + ".build.json").read_text())
    row = dict(action=action, identity=manifest["identity"], exe=digest(exe.read_bytes()),
               generated=digest(generated.read_bytes()), stdout=result.stdout.decode(),
               stderr=result.stderr.decode(), status=result.returncode)
    if trace:
        row["exec"] = [s for s in log.read_text().splitlines() if '/rustc"' in s or '/rust-lld"' in s]
    else:
        row["wall_ms"] = wall
    return row


def sample(binary, source, trace):
    with tempfile.TemporaryDirectory(dir=ROOT / "target") as tmp:
        rev = LEDGER if source == "apps/ledger" else BASE
        archive = subprocess.check_output(["git", "archive", rev, source], cwd=ROOT)
        subprocess.run(["tar", "-xC", tmp], input=archive, check=True)
        pkg = Path(tmp) / source
        start, busy, cpu = time.perf_counter(), busy_seconds(), own_seconds()
        rows = [observe(binary, pkg, action, trace)
                for action in ("build", "build", "run", "build", "test", "test")]
        foreign = max(0, busy_seconds() - busy - (own_seconds() - cpu)) / (time.perf_counter() - start)
        return dict(source=source, trace=trace, foreign=foreign, within_limit=foreign <= STRICT_FOREIGN,
                    rows=rows)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary", type=Path)
    parser.add_argument("lock", type=Path)
    args = parser.parse_args()
    if os.getenv("RAVUM_INCREMENTAL") or os.getenv("RAVUM_RUSTC"):
        parser.error("requires default backend settings")
    (ROOT / "target").mkdir(exist_ok=True)
    with args.lock.open("a") as lock:
        for source in ("examples/hello", "examples/fib", "apps/ledger"):
            for index in range(6):
                fcntl.flock(lock, fcntl.LOCK_EX)
                try:
                    print(json.dumps(sample(args.binary.resolve(), source, index == 0)), flush=True)
                finally:
                    fcntl.flock(lock, fcntl.LOCK_UN)


if __name__ == "__main__":
    main()
