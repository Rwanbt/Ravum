#!/usr/bin/env python3
"""G1 development-loop harness: edit -> diagnostic / artifact / activation / rollback.

One command (from the repository root):

    python3 benchmarks/devloop/devloop.py

It builds the required `ravum-lang` binaries under a shared `flock`,
then measures each group under an exclusive `flock` (one group is one slice,
far below 30 minutes). A group whose foreign CPU use exceeds --max-foreign
cores is retried once, then kept in the raw data as REJECTED_LOAD and left out
of the summary. No dependency outside the standard library.

Outputs in --out: raw.jsonl (one row per observation), summary.csv, meta.json.
"""

from __future__ import annotations

import argparse
import csv
import datetime
import fcntl
import json
import math
import os
import platform
import queue
import random
import resource
import shutil
import signal
import subprocess
import sys
import tempfile
import threading
import time
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
SCALE = {"1k": (35, 5), "5k": (150, 6), "36k": (150, 48)}
LEDGER_REF = "origin/ravum-app-ledger"
STRICT_FOREIGN = 1.0
TICK = os.sysconf("SC_CLK_TCK")
WAIT = 300.0

NOT_RUN = {
    "per-stage loop timings (snapshot, resolve, typeck, effects, ownership, contracts, invalidation, IR, validation)":
        "watch reports only `front` and `jit`; needs product instrumentation (`check --timings` is cold only and has no contracts/IR phase)",
    "explicit cancellation of obsolete work": "no cancellation signal is observable; only rapid bursts and candidate withdrawal",
    "falsely invalidated functions (exact list)": "the loop prints counts of re-checked bodies, not their names",
    "local network service / stateful UI / concurrent corpora": "not written in this first baseline",
    "rich state under the JIT (Vec<String> in State)": "refused by design today; measured natively with `watch --reload`",
    "accepted state migration (`migrate`) latency": "correctness covered by cli tests; no latency scenario yet",
    "DSP state continuity verified numerically across a hot edit": "only the watch summary line is read",
    "1.1 prototypes (mid-run replacement)": "no prototype on this SHA",
    "native hot swap --backend rustc --run restart downtime": "not in this first baseline",
    "real audio device": "no hardware used; DSP block driven by the watch test signal",
    "Windows / macOS": "Linux host only",
    "cache size on disk": "the JIT keeps no on-disk cache; native artifact size only",
}


def sh(*cmd: str, cwd: Path = ROOT) -> str:
    return subprocess.run(cmd, cwd=cwd, capture_output=True, text=True, check=False).stdout.strip()


def pct(values: list[float], p: int) -> float:
    ordered = sorted(values)
    return ordered[max(0, math.ceil(p * len(ordered) / 100) - 1)]


def proc_usage(pid: int) -> dict:
    try:
        fields = Path(f"/proc/{pid}/stat").read_text().rsplit(")", 1)[1].split()
        status = dict(
            line.split(":", 1) for line in Path(f"/proc/{pid}/status").read_text().splitlines()
        )
        return {
            "cpu_s": (int(fields[11]) + int(fields[12]) + int(fields[13]) + int(fields[14])) / TICK,
            "rss_kb": int(status["VmRSS"].split()[0]),
            "peak_kb": int(status["VmHWM"].split()[0]),
        }
    except (OSError, KeyError, IndexError):
        return {"cpu_s": 0.0, "rss_kb": 0, "peak_kb": 0}


def busy_seconds() -> float:
    f = [int(x) for x in Path("/proc/stat").read_text().split("\n", 1)[0].split()[1:9]]
    return (sum(f) - f[3] - f[4]) / TICK


def own_seconds() -> float:
    total = 0.0
    for who in (resource.RUSAGE_SELF, resource.RUSAGE_CHILDREN):
        u = resource.getrusage(who)
        total += u.ru_utime + u.ru_stime
    return total


class Host:
    """A long-running `ravum-lang` process whose output lines are timestamped."""

    def __init__(self, cmd: list[str], cwd: Path):
        self.started = time.perf_counter()
        self.p = subprocess.Popen(
            cmd, cwd=cwd, stdin=subprocess.PIPE, stdout=subprocess.PIPE,
            stderr=subprocess.STDOUT, text=True, bufsize=1, start_new_session=True,
        )
        self.q: queue.Queue = queue.Queue()
        self.detected: float | None = None
        threading.Thread(target=self._read, daemon=True).start()

    def _read(self) -> None:
        for line in self.p.stdout:
            self.q.put((time.perf_counter(), line.rstrip("\n")))

    def until(self, *needles: str, timeout: float = WAIT) -> tuple[float, str, list[str]]:
        deadline = time.perf_counter() + timeout
        seen: list[str] = []
        while True:
            try:
                at, line = self.q.get(timeout=max(0.01, deadline - time.perf_counter()))
            except queue.Empty:
                raise TimeoutError(f"no {needles} in {seen[-8:]}") from None
            seen.append(line)
            if "change detected" in line and self.detected is None:
                self.detected = at
            if any(n in line for n in needles):
                return at, line, seen
            if time.perf_counter() > deadline:
                raise TimeoutError(f"no {needles} in {seen[-8:]}")

    def usage(self) -> dict:
        return proc_usage(self.p.pid)

    def stop(self) -> None:
        if self.p.poll() is None:
            try:
                os.killpg(self.p.pid, signal.SIGKILL)
            except ProcessLookupError:
                pass
        self.p.wait()


def write(path: Path, text: str) -> float:
    tmp = path.with_suffix(".tmp")
    tmp.write_text(text, encoding="utf-8")
    t0 = time.perf_counter()
    os.replace(tmp, path)
    return t0


def number_after(line: str, marker: str) -> float | None:
    if marker not in line:
        return None
    return float(line.split(marker, 1)[1].split()[0].strip("(),"))


class Run:
    def __init__(self, args):
        self.a = args
        self.out = Path(args.out).resolve()
        self.out.mkdir(parents=True, exist_ok=True)
        self.work = Path(tempfile.mkdtemp(prefix="devloop-"))
        self.rows: list[dict] = []
        self.rng = random.Random(args.seed)
        target = Path(os.environ.get("CARGO_TARGET_DIR", ROOT / "target"))
        self.bins = {p: target / p / "ravum-lang" for p in ("release", "debug")}

    def n(self, full: int) -> int:
        return min(full, 3) if self.a.quick else full

    def row(self, **kw) -> None:
        self.rows.append(kw)

    # ---- corpora -----------------------------------------------------------
    def scale(self, size: str) -> Path:
        out = self.work / f"scale-{size}"
        modules, fns = SCALE[size]
        sh(sys.executable, "tools/gen_scale_corpus.py", "--modules", str(modules),
           "--fns", str(fns), "--out", str(out))
        return out

    def ledger(self) -> Path:
        dest = self.work / "ledger-src"
        shutil.rmtree(dest, ignore_errors=True)
        dest.mkdir()
        archive = subprocess.run(["git", "archive", LEDGER_REF, "apps/ledger"], cwd=ROOT,
                                 capture_output=True, check=True).stdout
        subprocess.run(["tar", "x", "-C", str(dest)], input=archive, check=True)
        app = dest / "apps" / "ledger"
        with (app / "src" / "main.rv").open("a", encoding="utf-8") as f:
            f.write('\nfn check() effects(io, alloc, thread, panic, fs) {\n'
                    f'    match run("{app}/sample.journal") {{\n'
                    '        Ok(_over) => {}\n        Err(e) => io::eprintln(&e.message),\n    }\n}\n')
        return app

    # ---- one edit on a watch --backend jit host ----------------------------
    def edit(self, host: Host, path: Path, text: str, ctx: dict, scenario: str,
             expect: str | None = None, contains: str | None = None,
             done: tuple = ("() ->", "samples, peak"), record: bool = True) -> dict:
        time.sleep(self.rng.uniform(0.0, 0.1))  # sample the 100 ms poll phase
        before = host.usage()
        t0 = write(path, text)
        host.detected = None
        at, line, seen = host.until("[ravum] jit:", "rejected by the checker",
                                    "[ravum] refused", "not supported", "internal lowering",
                                    "no function")
        row = dict(ctx, scenario=scenario, wall_ms=(at - t0) * 1e3)
        if host.detected is not None:
            row["detect_ms"] = (host.detected - t0) * 1e3
        for s in seen:
            if "[ravum] check:" in s:
                words = s.split("check:", 1)[1].split()
                row["bodies_reused"], row["bodies_checked"] = int(words[0]), int(words[3])
        if "[ravum] jit:" in line:
            row["outcome"] = "activated"
            row["jit_line"] = line[:200]
            words = line.split("jit:", 1)[1].split()
            row["recompiled"] = int(words[0])
            row["reused"] = int(line.rsplit(" reused", 1)[0].rsplit(" ", 1)[1])
            row["front_ms"] = number_after(line, "(front ")
            row["jit_ms"] = number_after(line, "jit ")  if "(front" not in line else float(
                line.split(", jit ", 1)[1].split()[0])
            at2, result, output = host.until(*done)
            row["observed_ms"] = (at2 - t0) * 1e3
            if expect is not None:
                row["divergence"] = int(expect not in output)
            if contains is not None:
                row["divergence"] = int(not any(contains in s for s in output))
            row["output"] = "\n".join(s for s in output if not s.startswith("[ravum]"))[-400:]
            row["result_line"] = result
            if os.environ.get("RAVUM_WATCH_TIMINGS") == "1":
                _, times, _ = host.until("timings_ms:", timeout=5)
                for item in times.split("timings_ms:", 1)[1].split():
                    name, value = item.split("=")
                    row[f"stage_{name}_ms"] = float(value)
        else:
            row["outcome"] = "rejected"
            # drain the diagnostic lines that follow
            time.sleep(0.05)
            while not host.q.empty():
                seen.append(host.q.get()[1])
            row["detail"] = " | ".join(seen[-4:])[:400]
        after = host.usage()
        row.update(cpu_ms=(after["cpu_s"] - before["cpu_s"]) * 1e3,
                   rss_kb=after["rss_kb"], peak_rss_kb=after["peak_kb"])
        if record:
            self.rows.append(row)
        return row

    def start_jit(self, profile: str, pkg: Path, ctx: dict, entry: str | None,
                  done: tuple = ("() ->", "samples, peak"), record: bool = True):
        cmd = [str(self.bins[profile]), "watch", str(pkg), "--backend", "jit"]
        if entry:
            cmd += ["--entry", entry]
        host = Host(cmd, self.work)
        at, line, _ = host.until("functions compiled", "rejected", "refused", "not supported")
        if "functions compiled" not in line:
            host.stop()
            raise RuntimeError(line)
        at2, _, output = host.until(*done)
        if record:
            self.row(**ctx, scenario="host_start_cold", outcome="activated",
                     wall_ms=(at - host.started) * 1e3, observed_ms=(at2 - host.started) * 1e3,
                     recompiled=int(line.split("jit:", 1)[1].split()[0]),
                     peak_rss_kb=host.usage()["peak_kb"])
        printed = [s for s in output if not s.startswith("[ravum]")]
        return host, printed

    def failure(self, ctx: dict, scenario: str, error: Exception) -> None:
        self.row(**ctx, scenario=scenario, outcome="HARNESS_FAIL", detail=str(error)[:600])

    # ---- groups ------------------------------------------------------------
    def jit_scale(self, size: str, profile: str) -> None:
        ctx = {"group": "jit", "corpus": f"scale-{size}", "profile": profile}
        pkg = self.scale(size)
        modules, fns = SCALE[size]
        mid, last = modules // 2, modules - 1
        path, tail = pkg / "src" / f"m{mid}.rv", pkg / "src" / f"m{last}.rv"
        base, tbase = path.read_text(), tail.read_text()
        ret = "    return item.a + item.b + previous;"
        head = f"pub fn f{mid}_0(x: i32) -> i32 {{"
        assert ret in base and head in base
        host, printed = self.start_jit(profile, pkg, ctx, None)
        value = int(printed[-1])
        n = self.n(100 if size != "36k" else 40)
        same = str(value)

        def plus(k: int) -> str:
            return str(value + k)

        def pair(name, make, path=path, base=base, expect_edit=None, count=n):
            for i in range(count):
                k = i % 97 + 1
                expected = expect_edit(k) if expect_edit else same
                self.edit(host, path, make(i, k), ctx, name, expect=expected)
                self.edit(host, path, base, ctx, name + "_revert", expect=same)

        try:
            for i in range(3):  # warm-up, not recorded
                self.edit(host, path, base + f"// warm {i}\n", ctx, "warmup", record=False)
                self.edit(host, path, base, ctx, "warmup", record=False)
            pair("comment", lambda i, k: base + f"// note {i}\n")
            pair("literal", lambda i, k: base.replace(ret, ret[:-1] + f" + {k};"), expect_edit=plus)
            pair("body", lambda i, k: base.replace(
                ret, f"    let extra = {k};\n    if extra > 0 {{\n        return item.a + item.b + previous + extra;\n    }}\n{ret}"),
                expect_edit=plus)
            pair("add_remove_fn", lambda i, k: base + f"\npub fn extra_{i}(x: i32) -> i32 {{ return x + {k}; }}\n")
            pair("add_called_fn", lambda i, k: base.replace(ret, ret[:-1] + f" + bump{i}();")
                 + f"\nfn bump{i}() -> i32 {{ return {k}; }}\n", expect_edit=plus)
            # signature of a reachable function, caller in the same file
            sig_old = f"pub fn f{last}_1(x: i32) -> i32 {{"
            call_old = f"f{last}_1(x)"
            if sig_old in tbase and call_old in tbase:
                pair("signature", lambda i, k: tbase.replace(sig_old, f"pub fn f{last}_1(x: i32, extra: i32) -> i32 {{")
                     .replace(call_old, f"f{last}_1(x, {k})")
                     .replace(f"let value = f{last}_0(x) + 1;", f"let value = f{last}_0(x) + 1 + extra;"),
                     path=tail, base=tbase, expect_edit=plus)
            lit = f"Item{mid} {{ a: x, b: {mid} }}"
            pair("type_field", lambda i, k: base.replace("b: i32 }", "b: i32, c: i32 }", 1)
                 .replace(lit, f"Item{mid} {{ a: x, b: {mid}, c: {k} }}")
                 .replace(ret, ret[:-1] + " + item.c;"), expect_edit=plus)
            pair("generic_fn", lambda i, k: base.replace(ret, ret[:-1] + f" + pick({k}, 0);")
                 + "\nfn pick<T>(a: T, b: T) -> T { drop(b); a }\n", expect_edit=plus)
            pair("contract", lambda i, k: base.replace(head, f"pub fn f{mid}_0(x: i32) -> i32\n    ensures result > -{k}\n{{"))
            pair("effect_decl", lambda i, k: base.replace(head, f"pub fn f{mid}_0(x: i32) -> i32 effects(alloc) {{")
                 + f"// {i}\n", count=self.n(20))
            for i in range(n):
                self.edit(host, path, base.replace(ret, f"    return item.a + missing_{i};"), ctx, "invalid_diagnostic")
                self.edit(host, path, base.replace(ret, ret[:-1] + f" + {i % 97 + 1};"), ctx, "invalid_then_fixed",
                          expect=plus(i % 97 + 1))
                self.edit(host, path, base, ctx, "invalid_then_fixed_revert", expect=same)
            self.burst(host, path, base, ret, value, ctx)
        except Exception as error:  # keep the rows already measured
            self.failure(ctx, "jit_scale", error)
        finally:
            host.stop()
        path.write_text(base)
        self.restarts(profile, pkg, ctx, None)

    def restarts(self, profile, pkg, ctx, entry) -> None:
        try:
            self.start_jit(profile, pkg, ctx, entry, record=False)[0].stop()  # warm-up
        except Exception as error:
            self.failure(ctx, "host_start_cold", error)
        for _ in range(self.n(20)):
            try:
                host, _ = self.start_jit(profile, pkg, ctx, entry)
                host.stop()
            except Exception as error:
                self.failure(ctx, "host_start_cold", error)

    def burst(self, host, path, base, ret, value, ctx) -> None:
        """5 saves 10 ms apart; the last one must end up active."""
        for i in range(self.n(30)):
            time.sleep(self.rng.uniform(0.0, 0.1))
            finals = [i % 50 * 5 + j + 1 for j in range(5)]
            for k in finals:
                t0 = write(path, base.replace(ret, ret[:-1] + f" + {k};"))
                time.sleep(0.01)
            wanted = str(value + finals[-1])
            activations, lost = 0, 0
            row = dict(ctx, scenario="rapid_burst_5x10ms", outcome="activated")
            try:
                while True:
                    at, line, _ = host.until("[ravum] jit:", timeout=30)
                    activations += 1
                    _, _, output = host.until("() ->", timeout=30)
                    if wanted in output:
                        break
                row["wall_ms"] = (at - t0) * 1e3
            except TimeoutError:
                lost = 1
            row.update(activations=activations, lost_update=lost)
            self.rows.append(row)
            self.edit(host, path, base, ctx, "burst_revert", expect=str(value), record=False)

    def jit_ledger(self, profile: str) -> None:
        ctx = {"group": "jit", "corpus": "ledger", "profile": profile}
        app = self.ledger()
        money = app / "src" / "money.rv"
        base = money.read_text()
        host, printed = self.start_jit(profile, app, ctx, "check")
        n = self.n(100)
        dot = "s.push('.');"
        expected = (app / "sample.expected").read_text().splitlines()[1]
        try:
            for i in range(n):
                self.edit(host, money, base.replace(dot, "s.push(',');"), ctx, "body", contains=",75")
                self.edit(host, money, base, ctx, "body_revert", expect=expected)
            for i in range(n):
                self.edit(host, money, base + f"// note {i}\n", ctx, "comment", expect=expected)
            for i in range(n):
                self.edit(host, money, base.replace("DECIMALS: usize = 2;", "DECIMALS: usize = 3;") if i % 2 == 0 else base,
                          ctx, "const_shared", expect=expected)
            money.write_text(base)
            for i in range(n):
                self.edit(host, money, base.replace(dot, f"s.push(missing_{i});"), ctx, "invalid_diagnostic")
                self.edit(host, money, base + f"// fixed {i}\n", ctx, "invalid_then_fixed", expect=expected)
        except Exception as error:
            self.failure(ctx, "jit_ledger", error)
        finally:
            host.stop()
        self.restarts(profile, app, ctx, "check")

    def jit_dependency(self, profile: str) -> None:
        ctx = {"group": "jit", "corpus": "package-demo", "profile": profile}
        demo = self.work / "package-demo"
        shutil.rmtree(demo, ignore_errors=True)
        shutil.copytree(ROOT / "examples" / "package-demo", demo)
        lib = next((demo / "util" / "src").glob("*.rv"))
        base = lib.read_text()
        try:
            host, _ = self.start_jit(profile, demo / "app", ctx, None)
            try:
                for i in range(self.n(100)):
                    self.edit(host, lib, base.replace("x * 2", "x * 3"), ctx, "dependency_body", expect="63")
                    self.edit(host, lib, base, ctx, "dependency_body_revert", expect="42")
            finally:
                host.stop()
        except Exception as error:
            self.failure(ctx, "dependency_body", error)

    def jit_dsp(self, profile: str) -> None:
        ctx = {"group": "jit", "corpus": "dsp-state", "profile": profile}
        pkg = self.work / "dsp"
        (pkg / "src").mkdir(parents=True, exist_ok=True)
        (pkg / "ravum.toml").write_text('[package]\nname = "dsp"\nversion = "0.1.0"\nedition = "core-1.0"\n')
        src = pkg / "src" / "main.rv"
        base = (
            "struct State { z1: f32, z2: f32 }\n\n"
            "fn init() -> State effects() {\n    return State { z1: 0.0, z2: 0.0 };\n}\n\n"
            "fn coefficient() -> f32 effects() {\n    return 0.8;\n}\n\n"
            "fn process_sample(state: &mut State, input: f32) -> f32 effects() {\n"
            "    state.z1 = coefficient() * state.z1 + 0.2f32 * input;\n    return state.z1;\n}\n\n"
            "fn main() {}\n")
        wider = base.replace("z2: f32 }", "z2: f32, z3: f32 }").replace("z2: 0.0 };", "z2: 0.0, z3: 0.0 };")
        src.write_text(base)
        try:
            host, _ = self.start_jit(profile, pkg, ctx, None)
        except Exception as error:
            self.failure(ctx, "dsp_start", error)
            return
        try:
            for i in range(self.n(100)):
                self.edit(host, src, base.replace("return 0.8;", f"return 0.{70 + i % 20};"), ctx, "dsp_coefficient")
                self.edit(host, src, base, ctx, "dsp_coefficient_revert")
            for i in range(self.n(100)):
                self.edit(host, src, wider + f"// {i}\n", ctx, "schema_change_refused")
                self.edit(host, src, base + f"// {i}\n", ctx, "schema_change_reverted")
            # a candidate that traps on its first sample must be rolled back
            trap = base.replace("    state.z1 =", "    panic(\"boom\");\n    state.z1 =").replace(
                "input: f32) -> f32 effects()", "input: f32) -> f32 effects(panic)")
            for i in range(self.n(100)):
                row = self.edit(host, src, trap + f"// {i}\n", ctx, "crashing_candidate_rollback",
                                done=("rolled back", "samples, peak"), record=False)
                if "samples, peak" in row.get("result_line", ""):
                    at, line, _ = host.until("rolled back", "change detected", timeout=2)
                    row["result_line"] = line
                row["rolled_back"] = int("rolled back" in row.get("result_line", ""))
                self.rows.append(row)
                self.edit(host, src, base + f"// r{i}\n", ctx, "after_rollback")
        except Exception as error:
            self.failure(ctx, "jit_dsp", error)
        finally:
            host.stop()

    def reload_rich(self, release: bool) -> None:
        """Native `watch --reload`, rich state: edit -> applied; state checked at exit."""
        profile = "release" if release else "debug"
        ctx = {"group": "reload", "corpus": "rich-state", "profile": f"rustc-{profile}"}
        pkg = self.work / f"reload-{profile}"
        (pkg / "src").mkdir(parents=True, exist_ok=True)
        (pkg / "ravum.toml").write_text('[package]\nname = "rich"\nversion = "0.1.0"\nedition = "core-1.0"\n')
        src = pkg / "src" / "main.rv"
        base = (ROOT / "conformance/cases/types/reload-contract-accepted/src/main.rv").read_text()
        src.write_text(base)
        cmd = [str(self.bins["release"]), "watch", "--reload", str(pkg)] + (["--release"] if release else [])
        host = Host(cmd, self.work)
        sent = 0

        def event():
            nonlocal sent
            host.p.stdin.write(f"e{sent}\n")
            host.p.stdin.flush()
            sent += 1

        try:
            at, _, _ = host.until("reload: started")
            self.row(**ctx, scenario="host_start_cold", outcome="activated", wall_ms=(at - host.started) * 1e3)
            for i in range(self.n(30)):
                for scenario, text in (
                    ("body", base.replace('String::from("ok")', f'String::from("ok{i}")')),
                    ("invalid_diagnostic", base.replace('String::from("ok")', f"missing_{i}")),
                ):
                    event()
                    time.sleep(self.rng.uniform(0.2, 0.3))
                    t0 = write(src, text)
                    at, line, _ = host.until("reload: applied", "reload: refused")
                    self.row(**ctx, scenario=scenario, wall_ms=(at - t0) * 1e3,
                             outcome="activated" if "applied" in line else "rejected", detail=line,
                             rss_kb=host.usage()["rss_kb"])
            for i in range(self.n(10)):
                event()
                time.sleep(0.25)
                widened = base.replace("struct State { count: i64,", "struct State { added: i64, count: i64,")
                t0 = write(src, widened.replace("State { count:", "State { added: 0, count:") + f"// {i}\n")
                at, line, _ = host.until("reload: applied", "reload: refused")
                self.row(**ctx, scenario="schema_without_migration", wall_ms=(at - t0) * 1e3,
                         outcome="activated" if "applied" in line else "rejected", detail=line[:300])
            time.sleep(0.5)
            host.p.stdin.close()
            _, line, _ = host.until("reload: final state")
            count = line.split("final state {", 1)[1].split(";", 1)[0]  # first field: count
            self.row(**ctx, scenario="state_preserved_at_exit", outcome="checked", events_sent=sent,
                     state_count=count, lost_update=int(count != str(sent)), detail=line[:300])
        except Exception as error:
            self.failure(ctx, "reload_rich", error)
        finally:
            host.stop()

    def lsp(self, size: str) -> None:
        """Real stdio LSP: didChange -> publishDiagnostics (transport included)."""
        ctx = {"group": "lsp", "corpus": f"scale-{size}", "profile": "release"}
        pkg = self.scale(size)
        path = pkg / "src" / "main.rv"
        original = path.read_text()
        p = subprocess.Popen([str(self.bins["release"]), "lsp"], stdin=subprocess.PIPE,
                             stdout=subprocess.PIPE, stderr=subprocess.DEVNULL)

        def send(msg):
            body = json.dumps(dict(msg, jsonrpc="2.0")).encode()
            p.stdin.write(b"Content-Length: %d\r\n\r\n" % len(body) + body)
            p.stdin.flush()

        def recv(method):
            while True:
                length = 0
                while (header := p.stdout.readline()) not in (b"\r\n", b""):
                    if header.lower().startswith(b"content-length:"):
                        length = int(header.split(b":")[1])
                if not length:
                    raise RuntimeError("lsp closed")
                msg = json.loads(p.stdout.read(length))
                if msg.get("method") == method or ("id" in msg and method is None):
                    return msg

        try:
            uri = path.as_uri()
            send({"id": 1, "method": "initialize", "params": {"rootUri": pkg.as_uri(), "capabilities": {}}})
            recv(None)
            send({"method": "initialized", "params": {}})
            started = time.perf_counter()
            send({"method": "textDocument/didOpen", "params": {"textDocument": {
                "uri": uri, "languageId": "ravum", "version": 1, "text": original}}})
            bad = original.replace("    io::println", "    let probe: i32 = missing;\n    io::println")
            # didOpen of a clean package may publish nothing: the first error/fix pair warms up.
            version, warm = 1, 3
            for i in range(self.n(100) + warm):
                for scenario, text in (("error_introduced", bad.replace("missing", f"missing_{i}")),
                                       ("error_fixed", original)):
                    version += 1
                    before = proc_usage(p.pid)
                    t0 = time.perf_counter()
                    send({"method": "textDocument/didChange", "params": {
                        "textDocument": {"uri": uri, "version": version},
                        "contentChanges": [{"text": text}]}})
                    while True:
                        msg = recv("textDocument/publishDiagnostics")
                        errors = [d for d in msg["params"]["diagnostics"] if d.get("severity") == 1]
                        if msg["params"]["uri"].endswith("main.rv") and bool(errors) == (text != original):
                            break
                    elapsed = (time.perf_counter() - t0) * 1e3
                    use = proc_usage(p.pid)
                    if i >= warm:
                        self.row(**ctx, scenario=scenario, outcome="diagnostic", wall_ms=elapsed,
                                 cpu_ms=(use["cpu_s"] - before["cpu_s"]) * 1e3,
                                 rss_kb=use["rss_kb"], peak_rss_kb=use["peak_kb"])
            del started
        except Exception as error:
            self.failure(ctx, "lsp", error)
        finally:
            p.kill()
            p.wait()

    def cold_and_artifact(self, size: str, profile: str) -> None:
        """Cold `check` phases, then edit -> native artifact with `build`."""
        ctx = {"group": "artifact", "corpus": f"scale-{size}" if size != "ledger" else size,
               "profile": profile}
        pkg = self.ledger() if size == "ledger" else self.scale(size)
        binary = str(self.bins["release"])
        for i in range(self.n(30)):
            t0 = time.perf_counter()
            done = subprocess.run([binary, "check", str(pkg), "--json", "--timings"], capture_output=True, text=True)
            wall = (time.perf_counter() - t0) * 1e3
            report = json.loads(done.stdout)
            self.row(**dict(ctx, profile="release"), scenario="check_cold_process", outcome=report["status"],
                     wall_ms=wall, phases=report["timings"])
        path = pkg / "src" / ("money.rv" if size == "ledger" else f"m{SCALE[size][0] // 2}.rv")
        base = path.read_text()
        flags = ["--release"] if profile == "release" else []
        repeats = self.n(5 if size == "36k" else 20)
        for i in range(repeats + 1):
            path.write_text(base + f"\npub fn extra_{i}(x: i32) -> i32 {{ return x + {i}; }}\n")
            t0 = time.perf_counter()
            done = subprocess.run([binary, "build", str(pkg), *flags], capture_output=True, text=True)
            wall = (time.perf_counter() - t0) * 1e3
            artifacts = [p for p in pkg.rglob("*") if p.is_file() and os.access(p, os.X_OK)]
            self.row(**ctx, scenario="build_first" if i == 0 else "build_after_edit",
                     outcome="ok" if done.returncode == 0 else "failed", wall_ms=wall,
                     artifact_bytes=max((p.stat().st_size for p in artifacts), default=0),
                     output_dir_bytes=sum(p.stat().st_size for p in pkg.rglob("*") if p.is_file()),
                     detail="" if done.returncode == 0 else done.stderr[-300:])

    # ---- protocol ----------------------------------------------------------
    def guarded(self, name: str, work) -> None:
        for attempt in (1, 2):
            with open(self.a.lock, "a") as lock:
                fcntl.flock(lock, fcntl.LOCK_EX)
                if not self.a.allow_load:
                    self.wait_idle(180)
                first = len(self.rows)
                load = os.getloadavg()[0]
                t0, busy0, own0 = time.perf_counter(), busy_seconds(), own_seconds()
                work()
                wall = time.perf_counter() - t0
                foreign = max(0.0, (busy_seconds() - busy0 - (own_seconds() - own0)) / wall)
                fcntl.flock(lock, fcntl.LOCK_UN)
            rejected = foreign > self.a.max_foreign and not self.a.allow_load
            for row in self.rows[first:]:
                row.update(slice=name, attempt=attempt, foreign_cores=round(foreign, 2), load1_before=load,
                           accepted=not rejected, max_foreign=self.a.max_foreign,
                           qualifying=self.qualifying())
            print(f"{name} attempt {attempt}: {wall:.1f}s foreign={foreign:.2f} cores "
                  f"rows={len(self.rows) - first}{' REJECTED_LOAD' if rejected else ''}", flush=True)
            self.save()
            if not rejected:
                return
            time.sleep(120)

    def wait_idle(self, limit: float) -> None:
        deadline = time.perf_counter() + limit
        while time.perf_counter() < deadline:
            b0 = busy_seconds()
            time.sleep(5)
            if (busy_seconds() - b0) / 5 <= self.a.max_foreign:
                return
        print("warning: machine never idle before the slice", flush=True)

    def qualifying(self) -> bool:
        return not (self.a.quick or self.a.allow_load or self.a.max_foreign > STRICT_FOREIGN)

    def save(self) -> None:
        with (self.out / "raw.jsonl").open("w") as f:
            f.writelines(json.dumps(r, sort_keys=True) + "\n" for r in self.rows)
        groups: dict[tuple, list[dict]] = {}
        for r in self.rows:
            if r.get("accepted", True):
                groups.setdefault((r["group"], r["corpus"], r["profile"], r["scenario"]), []).append(r)
        metrics = ("wall_ms", "observed_ms", "front_ms", "jit_ms", "cpu_ms", "detect_ms",
                   *sorted({k for r in self.rows for k in r if k.startswith("stage_")}))
        fields = ["group", "corpus", "profile", "scenario", "outcomes", "metric", "n", "p50", "p95", "p99", "max",
                  "recompiled_max", "reused_min", "bodies_checked_max", "bodies_reused_min",
                  "divergences", "lost_updates", "rolled_back", "peak_rss_mb", "artifact_bytes_max",
                  "foreign_cores_max", "max_foreign", "qualifying"]
        with (self.out / "summary.csv").open("w", newline="") as f:
            w = csv.DictWriter(f, fields)
            w.writeheader()
            for key, rows in groups.items():
                def extreme(k, fn):
                    v = [r[k] for r in rows if r.get(k) is not None]
                    return fn(v) if v else ""
                outcomes = {}
                for r in rows:
                    outcomes[r.get("outcome")] = outcomes.get(r.get("outcome"), 0) + 1
                extra = dict(zip(("group", "corpus", "profile", "scenario"), key))
                extra.update(
                    outcomes=" ".join(f"{k}:{v}" for k, v in outcomes.items()),
                    recompiled_max=extreme("recompiled", max), reused_min=extreme("reused", min),
                    bodies_checked_max=extreme("bodies_checked", max),
                    bodies_reused_min=extreme("bodies_reused", min),
                    divergences=extreme("divergence", sum), lost_updates=extreme("lost_update", sum),
                    rolled_back=extreme("rolled_back", sum), artifact_bytes_max=extreme("artifact_bytes", max))
                peak = extreme("peak_rss_kb", max)
                extra.update(foreign_cores_max=extreme("foreign_cores", max),
                             max_foreign=self.a.max_foreign, qualifying=self.qualifying())
                extra["peak_rss_mb"] = round(peak / 1024, 1) if peak else ""
                wrote = False
                for metric in metrics:
                    v = [r[metric] for r in rows if r.get(metric) is not None]
                    if not v:
                        continue
                    wrote = True
                    w.writerow(dict(extra, metric=metric, n=len(v), p50=round(pct(v, 50), 2),
                                    p95=round(pct(v, 95), 2) if len(v) >= 20 else "",
                                    p99=round(pct(v, 99), 2) if len(v) >= 100 else "",
                                    max=round(max(v), 2)))
                if not wrote:
                    w.writerow(dict(extra, n=len(rows)))

    def meta(self, profiles) -> None:
        cpu = next((l.split(":", 1)[1].strip() for l in Path("/proc/cpuinfo").read_text().splitlines()
                    if l.startswith("model name")), "?")
        governor = Path("/sys/devices/system/cpu/cpu0/cpufreq/scaling_governor")
        (self.out / "meta.json").write_text(json.dumps({
            "date": datetime.datetime.now().astimezone().isoformat(timespec="seconds"),
            "command": "python3 benchmarks/devloop/devloop.py " + " ".join(sys.argv[1:]),
            "sha": sh("git", "rev-parse", "HEAD"),
            "product_tree_dirty": bool(sh("git", "status", "--porcelain", "crates", "Cargo.toml", "Cargo.lock")),
            "ledger_sha": sh("git", "rev-parse", LEDGER_REF),
            "rustc": sh("rustc", "--version"), "rustflags": os.environ.get("RUSTFLAGS", ""),
            "cargo_build_jobs": os.environ.get("CARGO_BUILD_JOBS", ""),
            "cpu": cpu, "logical_cpus": os.cpu_count(), "os": platform.platform(),
            "mem_kb": int(Path("/proc/meminfo").read_text().split()[1]),
            "governor": governor.read_text().strip() if governor.exists() else "unknown",
            "tmpdir": tempfile.gettempdir(), "seed": self.a.seed, "quick": self.a.quick,
            "max_foreign_cores": self.a.max_foreign, "load_check": not self.a.allow_load,
            "strict_max_foreign_cores": STRICT_FOREIGN, "qualifying": self.qualifying(),
            "binaries": {k: v.stat().st_size for k, v in self.bins.items() if k in profiles and v.exists()},
            "not_run": NOT_RUN,
        }, indent=2) + "\n")


def selected_slices(run, only):
    slices = [(f"jit-{s}-release", "release", lambda s=s: run.jit_scale(s, "release")) for s in SCALE]
    slices += [("jit-1k-debug", "debug", lambda: run.jit_scale("1k", "debug"))]
    slices += [(f"jit-ledger-{p}", p, lambda p=p: run.jit_ledger(p)) for p in ("release", "debug")]
    slices += [("jit-dependency", "release", lambda: run.jit_dependency("release")),
               ("jit-dsp", "release", lambda: run.jit_dsp("release")),
               ("reload-debug", "release", lambda: run.reload_rich(False)),
               ("reload-release", "release", lambda: run.reload_rich(True))]
    slices += [(f"lsp-{s}", "release", lambda s=s: run.lsp(s)) for s in SCALE]
    slices += [(f"artifact-{s}-{p}", "release", lambda s=s, p=p: run.cold_and_artifact(s, p))
               for s in ("ledger", "1k", "5k", "36k") for p in ("debug", "release")]
    return [item for item in slices if not only or only in item[0]]


def main() -> int:
    ap = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    ap.add_argument("--out", default=str(ROOT / "target" / "devloop"))
    ap.add_argument("--lock", default=str(Path(tempfile.gettempdir()) / "ravum-devloop.lock"))
    ap.add_argument("--seed", type=int, default=1)
    ap.add_argument("--quick", action="store_true", help="3 repetitions, smoke test only")
    ap.add_argument("--no-build", action="store_true")
    ap.add_argument("--allow-load", action="store_true", help="do not reject loaded slices")
    ap.add_argument("--max-foreign", type=float, default=STRICT_FOREIGN,
                    help="foreign busy cores tolerated; any other value makes the run non-qualifying")
    ap.add_argument("--only", help="run slices whose name contains this text")
    a = ap.parse_args()
    Path(a.lock).parent.mkdir(parents=True, exist_ok=True)
    run = Run(a)
    slices = selected_slices(run, a.only)
    profiles = {profile for _, profile, _ in slices}
    try:
        if not slices:
            ap.error("--only matched no slices")
        if not a.no_build:
            with open(a.lock, "a") as lock:
                fcntl.flock(lock, fcntl.LOCK_SH)
                for profile in sorted(profiles, reverse=True):
                    flags = ["--release"] if profile == "release" else []
                    subprocess.run(["cargo", "build", "-p", "ravum-lang-cli", *flags], cwd=ROOT, check=True)
        run.meta(profiles)
        for name, _, work in slices:
            run.guarded(name, work)
    finally:
        shutil.rmtree(run.work, ignore_errors=True)
    failures = [r for r in run.rows if r.get("outcome") == "HARNESS_FAIL"]
    for r in failures:
        print("HARNESS_FAIL", r["corpus"], r["scenario"], r["detail"])
    print(f"wrote {run.out}")
    return 1 if failures else 0


if __name__ == "__main__":
    sys.exit(main())