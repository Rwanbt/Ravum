#!/usr/bin/env python3
"""Write the reference package of the `check` time measurements.

    python3 benchmarks/check-100k/generate.py <lines: 1k|10k|100k> <directory>

The output depends on the size only. The bodies are repetitive on purpose: it
measures loading and checking volume, not the cost of any construct.
"""

import sys
from pathlib import Path

# size: (modules, functions per module); a function is 12 lines.
SIZES = {"1k": (4, 21), "10k": (20, 42), "100k": (100, 77)}

FUNCTION = """pub fn f{m}_{i}(x: i64, n: i64) -> i64 {{
    let mut acc = x;
    for k in 0..n {{
        acc = acc + k;
    }}
    if acc > 10 {{
        acc = acc - 1;
    }}
    let mut t = String::from("k");
    t.push_str("v");
    acc
}}
"""


def write(path: Path, text: str) -> None:
    path.write_text(text, encoding="utf-8", newline="\n")


def main() -> int:
    if len(sys.argv) != 3 or sys.argv[1] not in SIZES:
        print(__doc__, file=sys.stderr)
        return 2
    modules, functions = SIZES[sys.argv[1]]
    root = Path(sys.argv[2])
    (root / "src").mkdir(parents=True, exist_ok=True)
    write(root / "ravum.toml",
          '[package]\nname = "big"\nversion = "0.1.0"\nedition = "core-1.0"\n')
    for m in range(modules):
        write(root / "src" / f"m{m}.rv",
              "".join(FUNCTION.format(m=m, i=i) for i in range(functions)))
    write(root / "src" / "main.rv",
          "".join(f"mod m{m};\n" for m in range(modules))
          + "fn main() {\n    let r = m0::f0_0(1, 2);\n}\n")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
