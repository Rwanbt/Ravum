"""Run from the checkout root; output must be a new directory."""
import hashlib
import json
from pathlib import Path
import statistics
import subprocess
import sys
import timeit

from delta import compare, require


def encode(value):
    return json.dumps(value, separators=(",", ":"), ensure_ascii=False).encode()


def capture(cli, folder, name, source):
    package = folder / name
    path = package / "src/main.rv"
    path.write_bytes(source.encode())
    proc = subprocess.run([cli, "check", str(path.relative_to(folder)), "--json"], cwd=folder,
                          capture_output=True, timeout=30)
    (folder / "full.json").write_bytes(proc.stdout)
    report = json.loads(proc.stdout)
    require(proc.returncode == report["exit_code"] and not proc.stderr)
    require(report["target"] == {"path": str(path.relative_to(folder)), "kind": "file"})
    require(path.read_bytes() == source.encode() and report["summary"]["files"] == 1)
    return report


def study(cli, output, name, versions):
    root = output / name
    for side, source in zip(("before", "after"), versions, strict=True):
        folder = root / side
        (folder / name / "src").mkdir(parents=True)
        capture(cli, folder, name, source)
    paths = [root / side / "full.json" for side in ("before", "after")]
    before, after = [json.loads(p.read_bytes()) for p in paths]
    view = compare(before, after)
    view["sources"] = [hashlib.sha256(s.encode()).hexdigest() for s in versions]
    view["full"] = [str(p.relative_to(root)) for p in paths]
    payload = encode(view)
    (root / "delta.json").write_bytes(payload)
    times = timeit.repeat(lambda: compare(before, after), number=1000, repeat=9)
    print(name, *(p.stat().st_size for p in paths), len(encode(after["diagnostics"])),
          len(payload), round(statistics.median(times) * 1000, 2))


def main(cli, output):
    output.mkdir()
    hello = Path("examples/hello/src/main.rv").read_text()
    fib = Path("examples/fib/src/main.rv").read_text()
    bad = hello.replace('io::println("hello, ravum");', 'missing();')
    duplicate = bad.replace("missing();", "missing(); missing();")
    broken = fib.replace("i += 1;", "first(); second();")
    print("case before_B after_B after_diagnostics_B delta_B compare_us")
    study(cli, output / "introduce", "hello", (hello, bad))
    study(cli, output / "duplicate", "hello", (duplicate, bad))
    study(cli, output / "shift", "fib", (broken, "\n" + broken))
    study(cli, output / "edit", "fib", (broken, broken.replace("second()", "third()")))
    study(cli, output / "repair", "fib", (broken, fib))


if __name__ == "__main__":
    main(Path(sys.argv[1]).resolve(), Path(sys.argv[2]))
