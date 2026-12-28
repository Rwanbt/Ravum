#!/usr/bin/env python3
"""Split the serialized workspace test suite across CI jobs.

`rest` is computed from the workspace members, never listed: a new crate lands
in it without anyone editing this file.

The macOS job has its own two-shard layout, balanced on the durations of the
macOS runner. `check-macos` fails if it would not run what
`cargo test --workspace` runs.

Usage: python tools/ci/test_shards.py run <shard>
       python tools/ci/test_shards.py run-macos <shard>
       python tools/ci/test_shards.py check-macos
"""

from __future__ import annotations

import json
import subprocess
import sys
import tomllib
from pathlib import Path

REPO = Path(__file__).resolve().parents[2]
REST = "rest"
# The two packages that dominate the suite's wall time get a job each.
DEDICATED = {"codegen": "ravum-lang-codegen", "cli": "ravum-lang-cli"}
SHARDS = (*DEDICATED, REST)
# ravum-cli and ravum-store are there for their dependency features: without
# them `check-macos` finds crates built differently from the whole workspace.
MACOS_DEDICATED = {
    "native": ("ravum-lang-jit", "ravum-lang-codegen", "ravum-cli", "ravum-store"),
}
MACOS_SHARDS = (*MACOS_DEDICATED, REST)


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


def macos_packages(shard: str) -> list[str]:
    if shard != REST:
        return list(MACOS_DEDICATED[shard])
    dedicated = {name for names in MACOS_DEDICATED.values() for name in names}
    return [name for name in workspace_packages() if name not in dedicated]


def macos_argv(shard: str) -> list[str]:
    selection = [arg for name in macos_packages(shard) for arg in ("-p", name)]
    return ["cargo", "test", *selection, "--", "--test-threads=2"]


def cargo_output(*args: str) -> str:
    return subprocess.run(
        ["cargo", *args], cwd=REPO, check=True, capture_output=True, text=True
    ).stdout


def resolved_features(*selection: str) -> set[str]:
    tree = cargo_output(
        "tree", "--locked", *selection,
        "-e", "normal,build,dev", "--prefix", "none", "--format", "{p} [{f}]",
    )
    return {line.removesuffix(" (*)") for line in tree.splitlines() if line}


def macos_problems() -> list[str]:
    """Differences between the macOS shards and `cargo test --workspace`."""
    # Cargo's own member list also holds implicit path-dependency members.
    metadata = json.loads(cargo_output("metadata", "--locked", "--no-deps", "--format-version", "1"))
    members = sorted(package["name"] for package in metadata["packages"])
    sharded = sorted(name for shard in MACOS_SHARDS for name in macos_packages(shard))
    if sharded != members:
        return [
            f"not run exactly once: missing {sorted(set(members) - set(sharded))}, "
            f"unknown {sorted(set(sharded) - set(members))}, "
            f"repeated {sorted({n for n in sharded if sharded.count(n) > 1})}"
        ]
    # `-p` unifies features over the selection only: a shard must not build any
    # crate differently from the whole workspace.
    whole = resolved_features("--workspace")
    problems = []
    for shard in MACOS_SHARDS:
        selection = [arg for name in macos_packages(shard) for arg in ("-p", name)]
        for line in sorted(resolved_features(*selection) - whole):
            problems.append(f"shard {shard} resolves other features: {line}")
    return problems


def main(argv: list[str]) -> int:
    if argv == ["check-macos"]:
        problems = macos_problems()
        for problem in problems:
            print(problem, file=sys.stderr)
        if not problems:
            print("the macOS shards cover every workspace package once, with the same features")
        return 1 if problems else 0
    layouts = {"run": (SHARDS, cargo_argv), "run-macos": (MACOS_SHARDS, macos_argv)}
    if len(argv) != 2 or argv[0] not in layouts or argv[1] not in layouts[argv[0]][0]:
        print(
            f"usage: test_shards.py run {{{'|'.join(SHARDS)}}}"
            f" | run-macos {{{'|'.join(MACOS_SHARDS)}}} | check-macos",
            file=sys.stderr,
        )
        return 2
    command = layouts[argv[0]][1](argv[1])
    print(" ".join(command), flush=True)
    return subprocess.run(command, cwd=REPO, check=False).returncode


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
