"""Validate archived dry-run pairs and print descriptive nearest ranks."""
import json
import math
from pathlib import Path
import sys


def ranks(values):
    seq = sorted(values)
    return [round(seq[math.ceil(q*len(seq))-1], 3) for q in (0.50, 0.95)]


def summarize(path):
    records = [json.loads(line) for line in path.read_text().splitlines()]
    if [(r["index"], r["name"]) for r in records] != [
            (i, n) for i in range(20) for n in ("hello", "fib")]:
        raise ValueError("incomplete campaign")
    images = set()
    for name in ("hello", "fib"):
        pairs = [r["pair"] for r in records if r["name"] == name]
        stable = set()
        for i, pair in enumerate(pairs):
            order = ["fresh", "shadow"][::(-1 if i % 2 else 1)]
            if [s["mode"] for s in pair] != order:
                raise ValueError("order")
            for s in pair:
                load = max(0, s["busy_ticks"]/s["hz"]-s["cpu_s"])/(s["ns"]/1e9)
                if (load <= 1) != s["accepted"] or abs(load-s["foreign"]) > 1e-8:
                    raise ValueError("load")
                a, b = s["rows"]
                shadow = s["mode"] == "shadow"
                if a["match"] or a["refused"] or b["match"] != shadow:
                    raise ValueError("candidate")
                if b["refused"] != (shadow and a["outputs"] != b["outputs"]):
                    raise ValueError("refusal")
                for row in (a, b):
                    if shadow:
                        images.add(row["image"])
                    stable.add(str(row["outputs"][:3]+row["outputs"][4:]+[row["fields"]]))
        if len(stable) != 1 or len(images) != 1 or None in images:
            raise ValueError("drift")
        print(name, "accepted pairs", sum(all(s["accepted"] for s in p) for p in pairs))
        for mode in ("fresh", "shadow"):
            data = [s for p in pairs for s in p if s["mode"] == mode]
            print(mode, "accepted", sum(s["accepted"] for s in data),
                  "refused", sum(s["rows"][1]["refused"] for s in data))
            for key, scale in (("ns", 1e6), ("cpu_s", 1), ("foreign", 1),
                               ("driver_kib", 1024), ("rchar", 1048576), ("wchar", 1048576)):
                print(key, ranks([s[key]/scale for s in data]))
            for i in range(2):
                for key in ("ms", "pre_ms", "native_kib", "native_cpu_s"):
                    print(i+1, key, ranks([s["rows"][i][key] for s in data]))
        print("peak paired driver delta KiB", max(
            sum(s["driver_kib"]*(1 if s["mode"] == "shadow" else -1) for s in pair)
            for pair in pairs))


if __name__ == "__main__":
    summarize(Path(sys.argv[1]))
