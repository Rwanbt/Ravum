#!/usr/bin/env python3
"""Split the serialized workspace test suite across CI jobs.

`rest` is computed from the workspace members, never listed: a new crate lands
in it without anyone editing this file.

The Windows CLI package is split again by integration test target: `cli-engines`
runs the listed ones, `cli` every other one, computed from cargo's own list.

The macOS and Linux jobs share a two-shard layout. `check-macos` and
`check-linux` fail if it would not run what `cargo test --workspace` runs.

The Miri shards are complements by construction: one runs the sema tests matching
a filter, the other skips that same filter.

Usage: python tools/ci/test_shards.py run <shard>
       python tools/ci/test_shards.py run-macos <shard>
       python tools/ci/test_shards.py run-linux <shard>
       python tools/ci/test_shards.py run-miri <shard>
       python tools/ci/test_shards.py check-macos
       python tools/ci/test_shards.py check-linux
"""

from __future__ import annotations

import json
import os
import subprocess
import sys
import tomllib
from pathlib import Path

REPO = Path(__file__).resolve().parents[2]
REST = "rest"
# The two packages that dominate the suite's wall time get a job each.
DEDICATED = {"codegen": "ravum-lang-codegen", "cli": "ravum-lang-cli"}
CLI_ENGINES = "cli-engines"
# The slowest CLI test targets on the Windows runner, about half of the package.
CLI_ENGINE_TESTS = (
    "det_net_threads",
    "det_run",
    "hot_reload",
    "http_notes",
    "ir_handles_rustc",
    "ir_tasks_rustc",
)
SHARDS = (*DEDICATED, CLI_ENGINES, REST)
# ravum-cli and ravum-store are there for their dependency features: without
# them `check-macos` finds crates built differently from the whole workspace.
MACOS_DEDICATED = {
    "native": ("ravum-lang-jit", "ravum-lang-codegen", "ravum-cli", "ravum-store"),
}
MACOS_SHARDS = (*MACOS_DEDICATED, REST)

# What Miri leaves out: two <2 s timing assertions, the 300k-token hostile input
# (hours under Miri), the corpus-tree walk, the filesystem loader, the OwnFacts
# equivalence over 207 packages and the large thread-count comparisons. The
# workspace job runs them natively.
MIRI_SYNTAX_SKIPS = (
    "hostile_100k_tokens",
    "hostile_deep_nesting",
    "too_large_token_stream",
    "corpus_is_idempotent_and_meaning_preserving",
)
MIRI_SEMA_SKIPS = (
    "loader::",
    "own::tests::own_facts_are_identical_to_the_append_accumulation",
    # Thread-count comparisons: each takes over 25 minutes under Miri.
    "own::parallel_tests::repository_corpus_checks_identically",
    "own::parallel_tests::facts_and_binding_identities_are_the_same",
    "own::parallel_tests::errors_keep_their_order_and_the_file_budget",
    "own::parallel_tests::reused_bodies_are_skipped_alike",
)
# About half of the sema Miri time.
MIRI_SEMA_FILTER = "ui_runtime::"
MIRI_SHARDS = ("syntax", "sema-ui", "sema-rest")


def read_toml(path: Path) -> dict:
    with path.open("rb") as handle:
        return tomllib.load(handle)


def workspace_packages() -> list[str]:
    members = read_toml(REPO / "Cargo.toml")["workspace"]["members"]
    return [read_toml(REPO / member / "Cargo.toml")["package"]["name"] for member in members]


def shard_packages(shard: str) -> list[str]:
    if shard == CLI_ENGINES:
        return [DEDICATED["cli"]]
    packages = workspace_packages()
    if shard == REST:
        return [name for name in packages if name not in DEDICATED.values()]
    return [DEDICATED[shard]]


def cli_test_targets() -> list[str]:
    metadata = json.loads(cargo_output("metadata", "--locked", "--no-deps", "--format-version", "1"))
    package = next(p for p in metadata["packages"] if p["name"] == DEDICATED["cli"])
    # `--bins --test ...` would silently drop a library, its doctests, an example
    # or a bench: refuse to split until this script selects them.
    other = sorted(
        t["name"] for t in package["targets"] if t["kind"] not in (["bin"], ["test"], ["custom-build"])
    )
    if other:
        raise SystemExit(f"{DEDICATED['cli']} has targets the CLI split would not run: {other}")
    tests = sorted(t["name"] for t in package["targets"] if t["kind"] == ["test"] and t["test"])
    stale = sorted(set(CLI_ENGINE_TESTS) - set(tests))
    if stale:
        raise SystemExit(f"CLI_ENGINE_TESTS names targets that do not exist: {stale}")
    return tests


def cargo_argv(shard: str) -> list[str]:
    selection = [arg for name in shard_packages(shard) for arg in ("-p", name)]
    if shard in ("cli", CLI_ENGINES):
        engines = shard == CLI_ENGINES
        targets = [t for t in cli_test_targets() if (t in CLI_ENGINE_TESTS) == engines]
        selection += ([] if engines else ["--bins"]) + [a for t in targets for a in ("--test", t)]
    return ["cargo", "test", *selection, "--", "--test-threads=1"]


def macos_packages(shard: str) -> list[str]:
    if shard != REST:
        return list(MACOS_DEDICATED[shard])
    dedicated = {name for names in MACOS_DEDICATED.values() for name in names}
    return [name for name in workspace_packages() if name not in dedicated]


def macos_argv(shard: str) -> list[str]:
    selection = [arg for name in macos_packages(shard) for arg in ("-p", name)]
    return ["cargo", "test", *selection, "--", "--test-threads=2"]


def linux_argv(shard: str) -> list[str]:
    selection = [arg for name in macos_packages(shard) for arg in ("-p", name)]
    return ["cargo", "test", *selection, "--all-targets", "--", "--test-threads=2"]


def miri_commands(shard: str) -> list[tuple[list[str], dict[str, str]]]:
    def test(package: str, *args: str) -> list[str]:
        return ["cargo", "+nightly", "miri", "test", "-p", package, *args]

    def skip(names: tuple[str, ...]) -> list[str]:
        return [arg for name in names for arg in ("--skip", name)]

    if shard == "syntax":
        return [
            (test("ravum-lang-syntax", "--lib", "--", *skip(MIRI_SYNTAX_SKIPS)), {}),
            (test("ravum-lang-sema", "--test", "fuzz_check"), {"RAVUM_FUZZ_ITERS": "3"}),
        ]
    selection = [MIRI_SEMA_FILTER] if shard == "sema-ui" else ["--skip", MIRI_SEMA_FILTER]
    return [(test("ravum-lang-sema", "--lib", "--", *selection, *skip(MIRI_SEMA_SKIPS)), {})]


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
    if argv in (["check-macos"], ["check-linux"]):
        problems = macos_problems()
        for problem in problems:
            print(problem, file=sys.stderr)
        if not problems:
            print("the two shards cover every workspace package once, with the same features")
        return 1 if problems else 0
    if len(argv) == 2 and argv[0] == "run-miri" and argv[1] in MIRI_SHARDS:
        for command, env in miri_commands(argv[1]):
            print(" ".join(command), flush=True)
            code = subprocess.run(command, cwd=REPO, check=False, env={**os.environ, **env}).returncode
            if code:
                return code
        return 0
    layouts = {
        "run": (SHARDS, cargo_argv),
        "run-macos": (MACOS_SHARDS, macos_argv),
        "run-linux": (MACOS_SHARDS, linux_argv),
    }
    if len(argv) != 2 or argv[0] not in layouts or argv[1] not in layouts[argv[0]][0]:
        print(
            f"usage: test_shards.py run {{{'|'.join(SHARDS)}}}"
            f" | run-macos|run-linux {{{'|'.join(MACOS_SHARDS)}}}"
            f" | run-miri {{{'|'.join(MIRI_SHARDS)}}} | check-macos | check-linux",
            file=sys.stderr,
        )
        return 2
    command = layouts[argv[0]][1](argv[1])
    print(" ".join(command), flush=True)
    return subprocess.run(command, cwd=REPO, check=False).returncode


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
