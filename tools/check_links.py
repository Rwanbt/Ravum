#!/usr/bin/env python3
"""Check that every relative link in tracked Markdown files points to a file.

External URLs and `#anchors` are not checked. Code blocks and inline code are
skipped. Exit code 1 lists each broken link as `file:line: target`.
"""
from pathlib import Path
import re
import subprocess
import sys
from urllib.parse import unquote

ROOT = Path(__file__).resolve().parents[1]
LINK = re.compile(r"\]\(<?([^)\s>#]*)(?:#[^)\s]*)?>?(?:\s+\"[^\"]*\")?\)")
# Verbatim transcript of documents written for other directories.
VERBATIM = {"docs/archive/reviews/2026-11-08-consolidation.md"}


def broken_links(text, base, root):
    fence = None
    for number, line in enumerate(text.splitlines(), 1):
        mark = re.match(r"\s*(```+|~~~+)", line)
        if mark:
            if fence is None:
                fence = mark.group(1)[:3]
            elif mark.group(1).startswith(fence):
                fence = None
            continue
        if fence:
            continue
        for target in LINK.findall(re.sub(r"`[^`]*`", "", line)):
            if not target or re.match(r"[a-zA-Z][a-zA-Z0-9+.-]*:", target):
                continue
            target = unquote(target)
            path = root / target.lstrip("/") if target.startswith("/") else base / target
            if not path.exists():
                yield number, target


def main():
    listed = subprocess.run(
        ["git", "ls-files", "-z", "*.md"], cwd=ROOT, check=True, capture_output=True
    ).stdout.decode("utf-8")
    names = [name for name in listed.split("\0") if name]
    if not names:
        print("No Markdown file found: nothing was checked.")
        return 1
    failures = 0
    for name in names:
        if name in VERBATIM:
            continue
        path = ROOT / name
        for number, target in broken_links(path.read_text(encoding="utf-8"), path.parent, ROOT):
            print(f"{name}:{number}: {target}")
            failures += 1
    print(f"{len(names)} Markdown files, {failures} broken relative link(s).")
    return 1 if failures else 0


if __name__ == "__main__":
    sys.exit(main())