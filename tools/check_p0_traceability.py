#!/usr/bin/env python3
"""Check P0 row coverage only; this does not qualify any invariant."""

import argparse
import re
from collections import Counter
from pathlib import Path


ROOT = Path(__file__).resolve().parents[1]
CHARTER = ROOT / "docs/architecture/PROJECT_INVARIANTS.md"


def coverage_errors(charter: str, matrix: str) -> list[str]:
    expected = Counter(re.findall(r"^- \*\*(P0-[A-Z])\*\*", charter, re.M))
    actual = Counter(re.findall(r"^\|\s*(P0-[A-Z])\s*\|", matrix, re.M))
    if not expected or any(n != 1 for n in expected.values()):
        return ["charte P0 vide ou identifiants dupliqués"]
    return [
        *[f"P0 absent : {key}" for key in sorted(expected.keys() - actual.keys())],
        *[f"P0 inconnu : {key}" for key in sorted(actual.keys() - expected.keys())],
        *[f"P0 dupliqué : {key}" for key, n in sorted(actual.items()) if n > 1],
    ]


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("matrix", type=Path)
    args = parser.parse_args()
    errors = coverage_errors(
        CHARTER.read_text(encoding="utf-8"), args.matrix.read_text(encoding="utf-8")
    )
    for error in errors:
        print(error)
    if not errors:
        print("Couverture des lignes P0 complète ; aucune qualification implicite.")
    return int(bool(errors))


if __name__ == "__main__":
    raise SystemExit(main())
