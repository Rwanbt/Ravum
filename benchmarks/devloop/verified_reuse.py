"""Linux dry-run only: no API to return cached bytes or skip a build."""
import fcntl
import hashlib
import json
import os
from pathlib import Path
import resource
import subprocess
import sys
import tempfile
import threading
import time

ROOT = Path(__file__).resolve().parents[2]
CLI = ROOT / "target/release/ravum-lang"
TARGET = "x86_64-unknown-linux-gnu"
FILES = ("ravum.toml", "ravum.lock", "src/main.rv")
PINS = {
    "hello": "99c256370b96e22b41aa9a0f3d2cb414ef6be3b21559a65158fa63ebec13f024",
    "fib": "f4abf11d95cea322103d7d0f976e83b036c310162ba66b8701ce0c9255387f5e",
}
ENV = {"PATH": "/rust/bin:/usr/bin", "LANG": "C", "HOME": "/empty", "TMPDIR": "/tmp"}
ACTION = ("/cli", "build", "/pkg")
CLOCK = time.perf_counter_ns


def sha(data):
    return hashlib.sha256(data).hexdigest()


def identity(parts):
    return sha(json.dumps(parts, sort_keys=True, separators=(",", ":")).encode())


def snapshot(root, name):
    expected = {*FILES, "src"}
    if root.is_symlink() or {str(p.relative_to(root)) for p in root.rglob("*")} != expected:
        raise ValueError("unexpected project layout")
    if any((root / p).is_symlink() for p in expected):
        raise ValueError("symlink")
    data = []
    for path in FILES:
        file = root / path
        if not file.is_file() or file.stat().st_size > 65536:
            raise ValueError("unexpected file")
        data.append(file.read_bytes())
    if sha(b"".join(hashlib.sha256(b).digest() for b in data)) != PINS[name]:
        raise ValueError("fixture changed")
    return data


def tools(rust):
    # Observed subset, NOT an attestation of the transitive loader closure.
    host = rust / "lib/rustlib" / TARGET
    lib = Path("/usr/lib/x86_64-linux-gnu")
    paths = [CLI, rust / "bin/rustc", host / "bin/rust-lld",
             Path("/usr/bin/bwrap"), Path("/usr/bin/gcc"), Path("/usr/bin/ld"),
             Path("/usr/libexec/gcc/x86_64-linux-gnu/15/collect2"),
             Path("/usr/libexec/gcc/x86_64-linux-gnu/15/liblto_plugin.so"),
             *sorted((rust / "lib").glob("*.so*")), *sorted((host / "lib").glob("*")),
             *sorted((host / "bin/gcc-ld").glob("*")),
             *(lib / p for p in ("libc.so.6", "libgcc_s.so.1", "Scrt1.o", "crti.o", "crtn.o"))]
    items = []
    for path in paths:
        with path.open("rb") as stream:
            digest = hashlib.file_digest(stream, "sha256").hexdigest()
        label = "cli" if path == CLI else str(path.relative_to(rust) if path.is_relative_to(rust) else path)
        items.append((label, digest))
    return identity(items)


def build(rust, name, data, stats):
    with tempfile.TemporaryDirectory(dir="/dev/shm") as tmp:
        pkg = Path(tmp) / "pkg"
        (pkg / "src").mkdir(parents=True)
        for rel, blob in zip(FILES, data, strict=True):
            (pkg / rel).write_bytes(blob)
        out = Path(tmp) / "out"
        out.mkdir()
        (pkg / ".ravum").mkdir()
        cmd = ["/usr/bin/bwrap", "--unshare-all", "--die-with-parent", "--new-session",
               "--ro-bind", "/usr", "/usr", "--symlink", "usr/lib", "/lib",
               "--symlink", "usr/lib64", "/lib64", "--symlink", "usr/bin", "/bin",
               "--symlink", "/usr/bin/gcc", "/etc/alternatives/cc",
               "--ro-bind", rust, "/rust", "--ro-bind", CLI, "/cli",
               "--proc", "/proc", "--dev", "/dev", "--tmpfs", "/tmp",
               "--ro-bind", pkg, "/pkg", "--bind", out, "/pkg/.ravum",
               "--chdir", "/", "--clearenv"]
        for key, value in ENV.items():
            cmd.extend(["--setenv", key, value])
        cmd.extend(["/usr/bin/time", "-f", "%M %U %S", "-o", "/pkg/.ravum/usage"])
        proc = subprocess.run([*cmd, *ACTION], env={}, stdin=subprocess.DEVNULL,
                              capture_output=True, timeout=20, check=True)
        rss, user, system = (out / "usage").read_text().split()
        stats.update(native_kib=int(rss), native_cpu_s=float(user)+float(system))
        paths = ["gen/main.rs", "bin/" + name + ".build.json", "bin/" + name, "bin/" + name + ".verdict.json"]
        blobs = []
        for rel in paths:
            path = out / rel
            if path.is_symlink() or not path.is_file() or not path.stat().st_size:
                raise ValueError("bad output")
            blobs.append(path.read_bytes())
        return (proc.stdout, proc.stderr, *blobs)


def diagnostic_only(manifest):
    # Explain a refusal; never used to authorize reuse.
    fields = json.loads(manifest)
    if type(fields.pop("built_at_unix_ms")) is not int:
        raise ValueError("invalid timestamp")
    return identity(fields)


def fingerprints(blobs):
    return [(len(b), sha(b)) for b in blobs]


class Shadow:
    def __init__(self):
        self.lock = threading.Lock()
        self.entry = None

    def request(self, key, oracle):
        with self.lock:
            old, self.entry = self.entry, None  # failure or interruption invalidates
            match = old is not None and old[0] == key
            if match and fingerprints(old[1]) != old[2]:
                raise ValueError("corruption")
            fresh = oracle()  # unconditional, including matches
            digests = fingerprints(fresh)
            refused = match and old[1] != fresh
            fields = diagnostic_only(fresh[3])
            if not refused:
                self.entry = (key, fresh, digests)
            return match, refused, digests, fields


def worker(name, mode, rust, start):
    rows = []
    session = Shadow()
    for _ in range(2):
        data = snapshot(ROOT / "examples" / name, name)
        image = tools(rust) if mode == "shadow" else None
        key = identity([1, name, PINS[name], TARGET, "debug", "program", ACTION, ENV, image])
        stats = {}
        checked = CLOCK()
        if mode == "shadow":
            match, refused, outputs, fields = session.request(key, lambda: build(rust, name, data, stats))
        else:
            fresh = build(rust, name, data, stats)
            match, refused, outputs, fields = False, False, fingerprints(fresh), diagnostic_only(fresh[3])
            del fresh
        end = CLOCK()
        rows.append(dict(**stats, ms=(end-start)/1e6, pre_ms=(checked-start)/1e6,
                         match=match, refused=refused, fields=fields, image=image, outputs=outputs))
        start = end
    return dict(rows=rows, driver_kib=resource.getrusage(resource.RUSAGE_SELF).ru_maxrss,
                child_kib=resource.getrusage(resource.RUSAGE_CHILDREN).ru_maxrss)


def counters():
    ticks = list(map(int, Path("/proc/stat").read_text().splitlines()[0].split()[1:9]))
    cpu = sum(u.ru_utime + u.ru_stime for u in
              (resource.getrusage(i) for i in (resource.RUSAGE_SELF, resource.RUSAGE_CHILDREN)))
    io = dict(line.split(": ") for line in Path("/proc/self/io").read_text().splitlines())
    return [CLOCK(), sum(ticks)-ticks[3]-ticks[4], cpu, int(io["rchar"]), int(io["wchar"])]


def measure(name, mode, rust):
    before = counters()
    proc = subprocess.run([sys.executable, "-IB", __file__, name, mode, rust, str(CLOCK())],
                          capture_output=True, env={}, timeout=45)
    after = counters()
    if proc.returncode:
        raise RuntimeError(proc.stderr.decode())
    result = json.loads(proc.stdout)
    wall, ticks, cpu, read, written = [a-b for a, b in zip(after, before)]
    hz = os.sysconf("SC_CLK_TCK")
    foreign = max(0, ticks/hz-cpu)/(wall/1e9)
    return dict(result, mode=mode, ns=wall, busy_ticks=ticks, hz=hz, cpu_s=cpu,
                rchar=read, wchar=written, foreign=foreign, accepted=foreign <= 1)


def campaign():
    rust = Path(subprocess.check_output(["rustc", "--print", "sysroot"], text=True).strip())
    if os.uname().sysname != "Linux" or os.uname().machine != "x86_64":
        raise RuntimeError(TARGET)
    reference = {}
    with open("/var/tmp/ravum-devloop.lock", "a") as lock:
        for i in range(20):
            for name in PINS:
                order = ("fresh", "shadow") if i % 2 == 0 else ("shadow", "fresh")
                pair = []
                for mode in order:
                    fcntl.flock(lock, fcntl.LOCK_EX)
                    try:
                        sample = measure(name, mode, rust)
                    finally:
                        fcntl.flock(lock, fcntl.LOCK_UN)
                    for row in sample["rows"]:
                        stable = row["outputs"][:3] + row["outputs"][4:] + [row["fields"]]
                        if stable != reference.setdefault(name, stable):
                            raise ValueError("different outputs across sessions")
                        if row["image"] and row["image"] != reference.setdefault("image", row["image"]):
                            raise ValueError("tool drift")
                    if sample["rows"][1]["match"] != (mode == "shadow"):
                        raise ValueError("unexpected candidate")
                    pair.append(sample)
                print(json.dumps(dict(name=name, index=i, pair=pair)), flush=True)


if __name__ == "__main__":
    if len(sys.argv) == 1:
        campaign()
    else:
        print(json.dumps(worker(sys.argv[1], sys.argv[2], Path(sys.argv[3]), int(sys.argv[4]))))
