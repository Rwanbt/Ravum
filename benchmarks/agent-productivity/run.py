#!/usr/bin/env python3
"""G2 harness: agent productivity, Ravum vs Rust. Protocol: PROTOCOL.md."""
import argparse, contextlib, fcntl, hashlib, json, math, os, pathlib, random, re, resource, shlex, shutil
import socket, statistics, subprocess, sys, tempfile, time

HERE = pathlib.Path(__file__).resolve().parent
REPO = HERE.parents[1]
MAX_CYCLES, MAX_WALL_S, MAX_TOKENS, CASE_TIMEOUT_S, BUILD_TIMEOUT_S = 6, 900, 300_000, 10, 180
LANGS = {"ravum": (".rv", "src/main.rv"), "rust": (".rs", "src/main.rs")}
DOC_PACK = ["docs/guide/GETTING-STARTED.md", "spec/language/stdlib.md",
            "skills/ravum/SKILL.md", "skills/ravum/references/errors.md"]
COMPACT_PACK = ["benchmarks/agent-productivity/ravum-notes.md"]
CONDITIONS = {"ravum-nodoc": ("ravum", []), "ravum-compact": ("ravum", COMPACT_PACK),
              "ravum-doc": ("ravum", DOC_PACK), "rust": ("rust", [])}


def sandbox(cmd, work, ro=(), writable=False):
    """Allow-list root: system directories, the Rust toolchain and `ro`, all read-only; `work` is
    the only host directory that can be writable. No home, repository, tasks or network."""
    bwrap = shutil.which("bwrap")
    if not bwrap:
        sys.exit("bwrap missing: refusing to build or run candidate code without a sandbox")
    cargo_bin = pathlib.Path(os.environ.get("CARGO_HOME", pathlib.Path.home() / ".cargo")) / "bin"
    rustup = pathlib.Path(os.environ.get("RUSTUP_HOME", pathlib.Path.home() / ".rustup"))
    channel = re.search(r'channel\s*=\s*"([^"]+)"', (REPO / "rust-toolchain.toml").read_text())[1]
    # `env -i`: bwrap stays as PID 1 inside, and its environment is readable there.
    argv = ["/usr/bin/env", "-i", bwrap, "--unshare-all", "--die-with-parent", "--new-session", "--clearenv"]
    for path in ("/usr", "/bin", "/sbin", "/lib", "/lib64", "/etc"):
        argv += ["--ro-bind-try", path, path]
    argv += ["--proc", "/proc", "--dev", "/dev"]
    for path in (cargo_bin, rustup, *ro):
        argv += ["--ro-bind", str(path), str(path)]
    argv += ["--bind" if writable else "--ro-bind", str(work), str(work), "--remount-ro", "/"]
    env = {"PATH": f"{cargo_bin}:/usr/bin:/bin", "HOME": work, "TMPDIR": work, "CARGO_HOME": work / "cargo-home",
           "RUSTUP_HOME": rustup, "RUSTUP_TOOLCHAIN": channel, "CARGO_BUILD_JOBS": "4"}
    for key, value in env.items():
        argv += ["--setenv", key, str(value)]
    return [*argv, "--chdir", str(work), "--", *cmd]


def check_outside(ws, tasks_dir):
    for forbidden in (REPO, tasks_dir):
        if ws.resolve().is_relative_to(forbidden):
            sys.exit(f"workspace {ws} must be outside {forbidden}")


def prepare(args, task, lang, docs, ws):
    check_outside(ws, args.tasks)
    shutil.copytree(args.tasks / task / lang / "start", ws, dirs_exist_ok=True)
    meta = json.loads((args.tasks / task / "task.json").read_text())
    text = (args.tasks / task / "task.md").read_text() + "\nExamples (arguments -> stdout):\n"
    for case in meta["visible"]:
        text += f"- {shlex.join(case['args'])!r} -> {case['stdout']!r}\n"
    (ws / "TASK.md").write_text(text)
    for rel in docs:
        (ws / "reference-docs").mkdir(exist_ok=True)
        shutil.copy(REPO / rel, ws / "reference-docs" / pathlib.Path(rel).name)
    return meta, text


def grade(args, task, lang, ws, cases):
    """Rebuild from the pristine start plus the candidate sources only, then run cases."""
    ext = LANGS[lang][0]
    out = {"build_ok": False, "build_s": 0.0, "test_s": 0.0, "failed": len(cases), "cases": len(cases)}
    with tempfile.TemporaryDirectory(prefix="g2-grade-") as tmp:
        work = pathlib.Path(tmp).resolve()
        root = work / "pkg"
        check_outside(root, args.tasks)
        shutil.copytree(args.tasks / task / lang / "start", root)
        shutil.rmtree(root / "src")
        for src in (ws / "src").rglob("*" + ext):
            if src.is_symlink() or not src.resolve().is_relative_to(ws.resolve()):
                out["diagnostics"] = "rejected: symlinked source"
                return out
            dst = root / src.relative_to(ws)
            dst.parent.mkdir(parents=True, exist_ok=True)
            shutil.copy(src, dst)
        if lang == "ravum":
            cmd, binary = [str(args.ravum_bin), "build", str(root)], root / ".ravum/bin/task"
        else:
            cmd = ["cargo", "build", "--offline", "-q", "--manifest-path", str(root / "Cargo.toml"),
                   "--target-dir", str(root / "target")]
            binary = root / "target/debug/task"
        start = time.monotonic()
        try:
            ro = [args.ravum_bin] if lang == "ravum" else []
            built = subprocess.run(sandbox(cmd, work, ro, writable=True), capture_output=True,
                                   text=True, timeout=BUILD_TIMEOUT_S)
        except subprocess.TimeoutExpired:
            out.update(build_s=time.monotonic() - start, diagnostics="build timeout")
            return out
        out["build_s"] = time.monotonic() - start
        out["diagnostics"] = (built.stdout + built.stderr).replace(str(root), ".")[-6000:]
        if built.returncode != 0:
            return out
        out["build_ok"], failures = True, []
        start = time.monotonic()
        for case in cases:
            try:
                res = subprocess.run(sandbox([str(binary), *case["args"]], work),
                                     capture_output=True, text=True, errors="replace",
                                     timeout=CASE_TIMEOUT_S)
                got, code = res.stdout, res.returncode
            except subprocess.TimeoutExpired:
                got, code = "<timeout>", None
            if got != case["stdout"] or code != case["exit"]:
                failures.append(f"args {case['args']}: expected {case['stdout']!r} exit {case['exit']}, "
                                f"got {got[:400]!r} exit {code}")
        out.update(test_s=time.monotonic() - start, failed=len(failures), failures=failures)
    return out


def apply_reply(ws, lang, text):
    ext = LANGS[lang][0]
    written = 0
    for name, body in re.findall(r"FILE:\s*(\S+)\s*\n```[^\n]*\n(.*?)^```", text, re.S | re.M):
        path = (ws / name).resolve()
        if path.suffix == ext and path.is_relative_to((ws / "src").resolve()):
            path.parent.mkdir(parents=True, exist_ok=True)
            path.write_text(body)
            written += 1
    return written


def ask(args, request):
    start = time.monotonic()
    res = subprocess.run(shlex.split(args.runner), input=json.dumps(request), capture_output=True,
                         text=True, timeout=MAX_WALL_S, cwd=HERE)
    if res.returncode != 0:
        raise RuntimeError(f"runner failed: {res.stderr[-1000:]}")
    return json.loads(res.stdout), time.monotonic() - start


def children_cpu_s():
    u = resource.getrusage(resource.RUSAGE_CHILDREN)
    return u.ru_utime + u.ru_stime


@contextlib.contextmanager
def machine_lock(waited):
    """Shared hold of the machine lock named by G2_LOCK, if any; the wait is added to waited[0]."""
    path = os.environ.get("G2_LOCK")
    if not path:
        yield
        return
    with open(path) as handle:
        start = time.monotonic()
        fcntl.flock(handle, fcntl.LOCK_SH)
        waited[0] += time.monotonic() - start
        yield


def run_one(args, task, condition, rep):
    lang, docs = CONDITIONS[condition]
    ext, main = LANGS[lang]
    rec = {"task": task, "condition": condition, "rep": rep, "success": False, "cycles": 0,
           "model_calls": 0, "tool_calls": 0, "model_s": 0.0, "build_s": 0.0, "test_s": 0.0,
           "first_valid_s": None, "verified_s": None, "usage": {}, "prompt_bytes": 0,
           "cost_usd": None, "stop": "max_cycles"}
    hidden = json.loads((args.tasks / task / "hidden.json").read_text())
    start, cpu, waited = time.monotonic(), children_cpu_s(), [0.0]
    with tempfile.TemporaryDirectory(prefix="g2-ws-") as tmp:
        ws = pathlib.Path(tmp)
        meta, statement = prepare(args, task, lang, docs, ws)
        system = (f"You are editing a small {'Ravum (.rv)' if lang == 'ravum' else 'Rust (.rs)'} program. "
                  "Reply with every file you change, complete, as a line 'FILE: <path>' followed by a "
                  "fenced code block. No new dependencies.")
        user = statement + "".join(f"\nFILE: {main}\n```\n{(ws / main).read_text()}```\n")
        if docs:
            user += "".join(f"\n--- {p.name} ---\n{p.read_text()}" for p in sorted((ws / "reference-docs").iterdir()))
        messages = [{"role": "system", "content": system}, {"role": "user", "content": user}]
        tokens = 0
        for cycle in range(1, MAX_CYCLES + 1):
            rec["prompt_bytes"] += sum(len(m["content"].encode()) for m in messages)
            with machine_lock(waited):
                reply, spent = ask(args, {"messages": messages, "meta": {
                    "task": task, "condition": condition, "lang": lang, "cycle": cycle, "rep": rep}})
            rec.update(cycles=cycle, model_calls=cycle, model_s=rec["model_s"] + spent,
                       runner=reply.get("runner"))
            for key, value in (reply.get("usage") or {}).items():
                if value is not None:
                    rec["usage"][key] = rec["usage"].get(key, 0) + value
                    tokens += value if key in ("input", "output") else 0
            apply_reply(ws, lang, reply["text"])
            with machine_lock(waited):
                seen = grade(args, task, lang, ws, meta["visible"])
            rec["build_s"] += seen["build_s"]
            rec["test_s"] += seen["test_s"]
            if seen["build_ok"] and seen["failed"] == 0:
                rec.update(first_valid_s=time.monotonic() - start - waited[0], stop="visible_pass")
                break
            if tokens >= MAX_TOKENS or time.monotonic() - start - waited[0] >= MAX_WALL_S:
                rec["stop"] = "budget"
                break
            feedback = seen.get("diagnostics", "") if not seen["build_ok"] else "\n".join(seen["failures"])
            messages += [{"role": "assistant", "content": reply["text"]},
                         {"role": "user", "content": "The build or an example failed:\n" + feedback}]
        with machine_lock(waited):
            final = grade(args, task, lang, ws, meta["visible"] + hidden)
        rec.update(success=final["build_ok"] and final["failed"] == 0,
                   residual_failed_cases=final["failed"], total_cases=final["cases"])
        if rec["success"]:
            rec["verified_s"] = time.monotonic() - start - waited[0]
    rec["total_s"] = time.monotonic() - start - waited[0]
    rec["lock_wait_s"] = waited[0]
    rec["cpu_s"] = children_cpu_s() - cpu
    # High-water mark over all children so far in this process: an upper bound, not a per-run value.
    rec["children_maxrss_kib_hwm"] = resource.getrusage(resource.RUSAGE_CHILDREN).ru_maxrss
    return rec


def environment(args):
    def cmd(*c):
        return subprocess.run(c, capture_output=True, text=True, cwd=REPO).stdout.strip()
    digest = hashlib.sha256()
    for f in sorted(HERE.rglob("*")):
        if f.is_file() and f.relative_to(HERE).parts[0] != "results" and "__pycache__" not in f.parts:
            digest.update(str(f.relative_to(HERE)).encode() + b"\0" + f.read_bytes())
    ravum = hashlib.sha256(args.ravum_bin.read_bytes()).hexdigest()
    return {"git_sha": cmd("git", "rev-parse", "HEAD"), "harness_sha256": digest.hexdigest(),
            "ravum_bin_sha256": ravum, "rustc": cmd("rustc", "-V"), "platform": sys.platform,
            "kernel": os.uname().release, "cpus": os.cpu_count()}


def tasks_list(args):
    return sorted(p.name for p in args.tasks.iterdir() if (p / "task.json").is_file())


PROBE = """
import json, socket, sys
def ok(action):
    try:
        action()
        return True
    except OSError:
        return False
port, inside, reads, writes = json.loads(sys.argv[1])
print(json.dumps({
    "inside_write": ok(lambda: open(inside, "w").write("x")),
    "network": ok(lambda: socket.create_connection(("127.0.0.1", port), 2)),
    "read": [p for p in reads if ok(lambda: open(p, "rb").read(1))],
    "written": [p for p in writes if ok(lambda: open(p, "w").write("x"))],
}))
"""


def selftest(args):
    """The sandbox must refuse outside reads and writes and the network, and still allow the work dir."""
    with tempfile.TemporaryDirectory(prefix="g2-self-") as tmp, \
            tempfile.TemporaryDirectory(prefix="g2-outside-") as outside, \
            socket.create_server(("127.0.0.1", 0)) as server:
        work, outside = pathlib.Path(tmp).resolve(), pathlib.Path(outside).resolve()
        (outside / "secret").write_text("secret")
        hidden = [p for p in args.tasks.rglob("*")
                  if p.is_file() and (p.name == "hidden.json" or "reference" in p.parts)]
        reads = [str(p) for p in [outside / "secret", REPO / "Cargo.toml", *hidden]]
        stray = [outside / "stray", HERE / "stray", pathlib.Path.home() / ".g2-stray",
                 pathlib.Path("/usr/g2-stray"), pathlib.Path("/etc/g2-stray"), pathlib.Path("/g2-stray")]
        for writable in (True, False):
            probe = json.dumps([server.getsockname()[1], str(work / "inside"), reads, [str(p) for p in stray]])
            res = subprocess.run(sandbox(["/usr/bin/python3", "-c", PROBE, probe], work, writable=writable),
                                 capture_output=True, text=True, timeout=CASE_TIMEOUT_S)
            want = {"inside_write": writable, "network": False, "read": [], "written": []}
            got = json.loads(res.stdout) if res.returncode == 0 else res.stderr
            escaped = [str(p) for p in stray if p.exists()]
            if not hidden or got != want or escaped:
                sys.exit(f"sandbox self-test FAILED (writable={writable}): {got} escaped={escaped}")
        os.environ["G2_CANARY"] = "host-secret"
        res = subprocess.run(sandbox(["/usr/bin/cat", "/proc/1/environ"], work),
                             capture_output=True, text=True, timeout=CASE_TIMEOUT_S)
        del os.environ["G2_CANARY"]
        if res.returncode != 0 or res.stdout:
            sys.exit("sandbox self-test FAILED: the host environment is readable inside")
    print(f"OK  sandbox: {len(reads)} outside reads, {len(stray)} outside writes, the network "
          "and the host environment refused")


def cmd_verify(args):
    selftest(args)
    bad = 0
    for task in tasks_list(args):
        meta = json.loads((args.tasks / task / "task.json").read_text())
        cases = meta["visible"] + json.loads((args.tasks / task / "hidden.json").read_text())
        for lang in LANGS:
            for kind, want in (("start", False), ("reference", True)):
                with tempfile.TemporaryDirectory(prefix="g2-verify-") as tmp:
                    ws = pathlib.Path(tmp)
                    shutil.copytree(args.tasks / task / lang / kind / "src", ws / "src")
                    res = grade(args, task, lang, ws, cases)
                passed = res["build_ok"] and res["failed"] == 0
                ok = passed == want
                bad += not ok
                print(f"{'OK ' if ok else 'BAD'} {task} {lang} {kind}: build={res['build_ok']} "
                      f"failed={res['failed']}/{res['cases']}")
                if not ok:
                    print(res.get("diagnostics"), *res.get("failures", []), sep="\n")
        mutants = args.tasks / task / "mutants.json"
        for mutant in json.loads(mutants.read_text()) if mutants.is_file() else []:
            for lang, (_, main) in LANGS.items():
                old, new = mutant[lang]
                text = (args.tasks / task / lang / "reference" / main).read_text()
                with tempfile.TemporaryDirectory(prefix="g2-verify-") as tmp:
                    ws = pathlib.Path(tmp)
                    (ws / "src").mkdir()
                    (ws / main).write_text(text.replace(old, new))
                    res = grade(args, task, lang, ws, meta["visible"])
                ok = old in text and res["build_ok"] and res["failed"] > 0
                bad += not ok
                print(f"{'OK ' if ok else 'BAD'} {task} {lang} mutant '{mutant['rule']}': build="
                      f"{res['build_ok']} visible failed={res['failed']}/{res['cases']}")
                if not res["build_ok"]:
                    print(res.get("diagnostics"))
    return 1 if bad else 0


def cmd_campaign(args):
    selftest(args)
    conditions = args.conditions.split(",")
    plan = [(t, c, r) for t in tasks_list(args) for c in conditions for r in range(args.reps)]
    random.Random(args.seed).shuffle(plan)
    args.out.parent.mkdir(parents=True, exist_ok=True)
    with args.out.open("x") as out:
        out.write(json.dumps({"header": {**environment(args), "seed": args.seed, "reps": args.reps,
                                         "conditions": conditions, "runner": args.runner,
                                         "model_label": args.model_label,
                                         "planned_runs": len(plan)}}) + "\n")
        for task, condition, rep in plan:
            try:
                rec = run_one(args, task, condition, rep)
            except Exception as exc:  # infrastructure failure: recorded, never silently retried
                rec = {"task": task, "condition": condition, "rep": rep, "infra_error": str(exc)}
            out.write(json.dumps(rec) + "\n")
            out.flush()
            print(task, condition, rep, rec.get("success", rec.get("infra_error")))
    return 0


def wilson(k, n):
    if n == 0:
        return (None, None)
    z, p = 1.96, k / n
    mid = p + z * z / (2 * n)
    half = z * math.sqrt(p * (1 - p) / n + z * z / (4 * n * n))
    return (round((mid - half) / (1 + z * z / n), 3), round((mid + half) / (1 + z * z / n), 3))


def cost_per_success(cells, metric):
    """Geometric mean over tasks of (metric summed over all runs / successes); failures stay in the cost."""
    logs = []
    for cell in cells:
        values = [r.get(metric, r["usage"].get(metric)) for r in cell]
        wins = sum(r["success"] for r in cell)
        if not wins or any(v is None for v in values) or sum(values) <= 0:
            return None
        logs.append(math.log(sum(values) / wins))
    return math.exp(sum(logs) / len(logs)) if logs else None


def compare(runs, base, other):
    """Paired by task; 95 % bootstrap interval, runs resampled inside each task x condition cell."""
    tasks = sorted({r["task"] for r in runs})
    cells = {(t, c): [r for r in runs if r["task"] == t and r["condition"] == c and "infra_error" not in r]
             for t in tasks for c in (base, other)}
    if not all(cells.values()):
        return
    rng = random.Random(0)
    for metric in ("input", "output", "total_s", "cycles"):
        def ratio(pick):
            a = cost_per_success([pick(cells[t, base]) for t in tasks], metric)
            b = cost_per_success([pick(cells[t, other]) for t in tasks], metric)
            return None if a is None or b is None else a / b
        point = ratio(lambda c: c)
        draws = [ratio(lambda c: rng.choices(c, k=len(c))) for _ in range(5000)]
        if point is None or any(d is None for d in draws):
            print(f"{base}/{other} {metric}: NA (missing values or a task without success)")
            continue
        draws.sort()
        print(f"{base}/{other} {metric} per success: {point:.3f} ci95=[{draws[125]:.3f},{draws[4874]:.3f}]")


def pooled(runs, condition):
    """Secondary, defined as soon as one run succeeds: all cost, failures included, per success."""
    mine = [r for r in runs if r["condition"] == condition and "infra_error" not in r]
    wins = sum(r["success"] for r in mine)
    line = f"pooled {condition}: success {wins}/{len(mine)} wilson95={wilson(wins, len(mine))}"
    for metric in ("input", "output", "total_s", "cycles"):
        values = [r.get(metric, r["usage"].get(metric)) for r in mine]
        line += f" {metric}/success=" + ("NA" if not wins or any(v is None for v in values)
                                         else f"{sum(values) / wins:.1f}")
    print(line)


def rate_difference(runs, base, other):
    """Secondary: success-rate difference, mean over tasks, runs resampled inside each cell."""
    tasks = sorted({r["task"] for r in runs})
    cells = [[[int(r["success"]) for r in runs if r["task"] == t and r["condition"] == c
               and "infra_error" not in r] for c in (base, other)] for t in tasks]
    if not all(a and b for a, b in cells):
        return

    def diff(pick):
        return sum(statistics.fmean(pick(a)) - statistics.fmean(pick(b)) for a, b in cells) / len(cells)
    rng = random.Random(0)
    draws = sorted(diff(lambda c: rng.choices(c, k=len(c))) for _ in range(5000))
    print(f"{base}-{other} success rate: {diff(lambda c: c):+.3f} ci95=[{draws[125]:+.3f},{draws[4874]:+.3f}]")


def cmd_report(args):
    rows = [json.loads(line) for line in args.out.read_text().splitlines()]
    header, runs = rows[0]["header"], rows[1:]
    print(f"runs {len(runs)}/{header['planned_runs']}, infra errors {sum('infra_error' in r for r in runs)}")
    for key in sorted({(r["task"], r["condition"]) for r in runs}):
        cell = [r for r in runs if (r["task"], r["condition"]) == key and "infra_error" not in r]
        k = sum(r["success"] for r in cell)
        line = f"{key[0]} {key[1]}: success {k}/{len(cell)} wilson95={wilson(k, len(cell))}"
        for metric in ("cycles", "total_s", "model_s", "build_s", "input", "output"):
            values = [r.get(metric, r["usage"].get(metric)) for r in cell]
            values = [v for v in values if v is not None]
            if len(values) >= 2:
                q = statistics.quantiles(values, n=4, method="inclusive")
                line += f" {metric}={q[1]:.2f}[{q[0]:.2f},{q[2]:.2f}]"
            else:
                line += f" {metric}=" + (f"{values[0]:.2f}" if values else "NA")
        print(line)
    present = {r["condition"] for r in runs}
    for condition in sorted(present):
        pooled(runs, condition)
    for base in ("ravum-doc", "ravum-compact", "ravum-nodoc"):
        if base in present:
            compare(runs, base, "rust")
            rate_difference(runs, base, "rust")
    return 0


def main():
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("--tasks", type=pathlib.Path, default=HERE / "tasks", help="task set (may be private)")
    p.add_argument("--ravum-bin", type=pathlib.Path, default=REPO / "target/debug/ravum-lang")
    sub = p.add_subparsers(dest="cmd", required=True)
    sub.add_parser("selftest", help="the sandbox refuses outside reads, writes and network")
    sub.add_parser("verify", help="start fails and reference passes, for every task")
    c = sub.add_parser("campaign", help="randomised runs with a chat runner")
    c.add_argument("--runner", required=True, help="command reading a JSON request, writing a JSON reply")
    c.add_argument("--conditions", default=",".join(CONDITIONS))
    c.add_argument("--reps", type=int, default=10)
    c.add_argument("--seed", type=int, default=1)
    c.add_argument("--out", type=pathlib.Path, required=True)
    c.add_argument("--model-label", required=True, help="neutral label; keep the real identifier outside the repository")
    r = sub.add_parser("report")
    r.add_argument("out", type=pathlib.Path)
    s = sub.add_parser("prepare", help="session runner: create a workspace for an interactive agent")
    s.add_argument("task")
    s.add_argument("condition", choices=CONDITIONS)
    s.add_argument("dir", type=pathlib.Path)
    g = sub.add_parser("grade", help="session runner: grade a workspace")
    g.add_argument("task")
    g.add_argument("condition", choices=CONDITIONS)
    g.add_argument("dir", type=pathlib.Path)
    args = p.parse_args()
    args.tasks, args.ravum_bin = args.tasks.resolve(), args.ravum_bin.resolve()
    if args.cmd == "selftest":
        return selftest(args)
    if args.cmd == "verify":
        return cmd_verify(args)
    if args.cmd == "campaign":
        return cmd_campaign(args)
    if args.cmd == "report":
        return cmd_report(args)
    lang, docs = CONDITIONS[args.condition]
    if args.cmd == "prepare":
        args.dir.mkdir(parents=True)
        prepare(args, args.task, lang, docs, args.dir)
        print(args.dir)
        return 0
    meta = json.loads((args.tasks / args.task / "task.json").read_text())
    hidden = json.loads((args.tasks / args.task / "hidden.json").read_text())
    res = grade(args, args.task, lang, args.dir, meta["visible"] + hidden)
    ok = res["build_ok"] and res["failed"] == 0
    print(json.dumps({"task": args.task, "condition": args.condition, "success": ok,
                      "residual_failed_cases": res["failed"], "total_cases": res["cases"]}))
    return 0 if ok else 1


if __name__ == "__main__":
    sys.exit(main())
