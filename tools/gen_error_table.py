#!/usr/bin/env python3
"""Generate `skills/ravum/references/errors.md` from the diagnostic registry.

The registry is `spec/language/diagnostics.md` §3, the same source that
`tools/registry_audit.py` audits. Curated fixes live in
`skills/ravum/references/error_fixes.json`; each listed code has an example
pair `examples/<code>/seen.rv` (must emit the code) and `write.rv` (must pass
`ravum-lang check`). Those pairs are compiled by
`crates/ravum-lang-cli/tests/skill_error_examples.rs`.

Usage: python tools/gen_error_table.py [--check]
`--check` exits 1 when the committed table differs from the generated one.
"""

from __future__ import annotations

import json
import pathlib
import re
import sys

REPO = pathlib.Path(__file__).resolve().parent.parent
REGISTRY_REL = pathlib.Path("spec") / "language" / "diagnostics.md"
SKILL_REFS_REL = pathlib.Path("skills") / "ravum" / "references"
FIXES_REL = SKILL_REFS_REL / "error_fixes.json"
TABLE_REL = SKILL_REFS_REL / "errors.md"
ROW = re.compile(r"^\| `((?:E|W)-[A-Z0-9-]+)` \| ([^|]+) \| (.+) \|\s*$", re.M)

HEADER = """# Diagnostics fréquents et correction

<!-- GÉNÉRÉ par `python tools/gen_error_table.py` : ne pas éditer à la main.
     Source des causes : `spec/language/diagnostics.md` §3 ; corrections :
     `skills/ravum/references/error_fixes.json`. -->

Cherchez le code affiché par `ravum-lang check` (champ `code` en `--json`).
Chaque ligne a un exemple qui émet le code (`seen.rv`) et sa correction
(`write.rv`), compilés en CI par
`crates/ravum-lang-cli/tests/skill_error_examples.rs`. Le registre complet est
`spec/language/diagnostics.md` §3.

| Vu | Cause | Écrire |
|---|---|---|
"""


def registry(repo: pathlib.Path) -> dict[str, tuple[str, str]]:
    text = (repo / REGISTRY_REL).read_text(encoding="utf-8")
    return {code: (phase.strip(), sens.strip()) for code, phase, sens in ROW.findall(text)}


def render(repo: pathlib.Path = REPO) -> str:
    reg = registry(repo)
    fixes = json.loads((repo / FIXES_REL).read_text(encoding="utf-8"))["entries"]
    lines = [HEADER]
    for entry in fixes:
        code = entry["code"]
        if code not in reg:
            raise SystemExit(f"error_fixes.json: {code} absent du registre {REGISTRY_REL}")
        for name in ("seen.rv", "write.rv"):
            if not (repo / SKILL_REFS_REL / "examples" / code / name).is_file():
                raise SystemExit(f"exemple manquant : examples/{code}/{name}")
        phase, sens = reg[code]
        sens = sens.replace("|", "\\|")
        args = " ".join(entry.get("check_args", []))
        seen = f"`{code}` ({phase}{', `' + args + '`' if args else ''})"
        link = f"[exemple](examples/{code}/write.rv)"
        lines.append(f"| {seen} | {sens} | {entry['write']} {link} |\n")
    return "".join(lines)


def main(argv: list[str]) -> int:
    generated = render()
    target = REPO / TABLE_REL
    if "--check" in argv:
        current = target.read_text(encoding="utf-8") if target.exists() else ""
        if current != generated:
            print(f"{TABLE_REL} est périmé : lancez `python tools/gen_error_table.py`", file=sys.stderr)
            return 1
        return 0
    target.write_text(generated, encoding="utf-8")
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))