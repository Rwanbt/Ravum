#!/usr/bin/env python3
"""Scope and verdict of the required `perf-guard` check.

`decide` writes `needed=false` only when every path changed between two commits
is known to be unable to alter a figure of `tools/perf_guard.py`. Anything else,
including an error, an unknown event or an empty diff, is `needed=true`.

`gate` is the aggregated verdict of the workflow.
"""

from __future__ import annotations

import argparse
import os
import subprocess
import sys

COMPARED_EVENTS = ("pull_request", "push")


def ignorable(path: str) -> bool:
    """A safe list, not a list of what to verify: a new kind of file is verified."""
    if path.startswith("docs/"):
        return True
    # Root only: other `.md` files can be witnesses, specification or sources.
    return "/" not in path and path.endswith(".md")


def changed_paths(base: str, head: str) -> list[str]:
    # --no-renames: a source file moved into docs/ must still list its old path.
    output = subprocess.run(
        ["git", "diff", "--name-only", "--no-renames", "-z", base, head, "--"],
        capture_output=True, check=True, timeout=120,
    ).stdout
    return [path.decode("utf-8", "surrogateescape") for path in output.split(b"\0") if path]


def decide(event: str, base: str, head: str) -> tuple[bool, str]:
    if event not in COMPARED_EVENTS:
        return True, f"event {event!r} is not compared"
    if not base or not head or set(base) == {"0"}:
        return True, "no base commit"
    try:
        paths = changed_paths(base, head)
    except (OSError, subprocess.SubprocessError) as error:
        return True, f"git diff failed: {error}"
    if not paths:
        return True, "empty diff"
    for path in paths:
        if not ignorable(path):
            return True, f"{path!r} can alter a figure"
    return False, f"{len(paths)} changed path(s), all ignorable"


def gate(detection: str, needed: str, figures: str) -> bool:
    """Job results as given by `needs.<job>.result`."""
    if figures == "success":
        return True
    return detection == "success" and needed == "false" and figures == "skipped"


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description="Scope and verdict of perf-guard.")
    commands = parser.add_subparsers(dest="command", required=True)
    command = commands.add_parser("decide")
    command.add_argument("--event", required=True)
    command.add_argument("--base", required=True)
    command.add_argument("--head", required=True)
    command = commands.add_parser("gate")
    command.add_argument("--detection", required=True)
    command.add_argument("--needed", required=True)
    command.add_argument("--figures", required=True)
    args = parser.parse_args(argv)

    if args.command == "gate":
        passed = gate(args.detection, args.needed, args.figures)
        print(f"perf-guard: {'PASS' if passed else 'FAIL'} — detection={args.detection!r} "
              f"needed={args.needed!r} figures={args.figures!r}")
        return 0 if passed else 1

    needed, reason = decide(args.event, args.base, args.head)
    answer = f"needed={'true' if needed else 'false'}"
    print(f"perf_scope: {answer} ({reason})")
    if output := os.environ.get("GITHUB_OUTPUT"):
        with open(output, "a", encoding="utf-8") as handle:
            handle.write(answer + "\n")
    return 0


if __name__ == "__main__":
    sys.exit(main())