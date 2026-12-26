#!/usr/bin/env python3
"""Scripted runner for the pipeline dry run. It is NOT a model: it cheats by reading
the reference solution of the task named in the request. Never use it for results."""
import json, pathlib, sys

req = json.load(sys.stdin)
meta = req["meta"]
# The harness never tells a runner where the tasks are: this one assumes the in-repository set.
root = pathlib.Path(__file__).resolve().parents[1] / "tasks" / meta["task"] / meta["lang"] / "reference"
name = "src/main.rv" if meta["lang"] == "ravum" else "src/main.rs"
body = (root / name).read_text()
if meta["cycle"] == 1:
    body += "\nthis does not compile\n"
print(json.dumps({"text": f"FILE: {name}\n```\n{body}```\n", "usage": None, "runner": "scripted-fake"}))
