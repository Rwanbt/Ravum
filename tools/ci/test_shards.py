#!/usr/bin/env python3
"""Split the serialized workspace test suite across CI jobs.

`rest` is computed from the workspace members, never listed: a new crate lands
in it without anyone editing this file.

Usage: python tools/ci/test_shards.py run <shard>
"""

from __future__ import annotations

import subprocess
import sys
import tomllib
from pathlib import Path

REPO = Path(__file__).resolve().parents[2]
REST = "rest"
# The two packages that dominate the suite's wall time get a job each.
DEDICATED = {"codegen": "ravum-lang-codegen", "cli": "ravum-lang-cli"}
SHARDS = (*DEDICATED, REST)


def read_toml(path: Path) -> dict:
    with path.open("rb") as handle:
        return tomllib.load(handle)


def workspace_packages() -> list[str]:
    members = read_toml(REPO / "Cargo.toml")["workspace"]["members"]
    return [read_toml(REPO / member / "Cargo.toml")["package"]["name"] for member in members]


def shard_packages(shard: str) -> list[str]:
    packages = workspace_packages()
    if shard == REST:
        return [name for name in packages if name not in DEDICATED.values()]
    return [DEDICATED[shard]]


def cargo_argv(shard: str) -> list[str]:
    selection = [arg for name in shard_packages(shard) for arg in ("-p", name)]
    return ["cargo", "test", *selection, "--", "--test-threads=1"]


def main(argv: list[str]) -> int:
    if len(argv) != 2 or argv[0] != "run" or argv[1] not in SHARDS:
        print(f"usage: test_shards.py run {{{'|'.join(SHARDS)}}}", file=sys.stderr)
        return 2
    command = cargo_argv(argv[1])
    print(" ".join(command), flush=True)
    return subprocess.run(command, cwd=REPO, check=False).returncode


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
