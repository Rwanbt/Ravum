"""Contrats de `tools/unsafe_audit.py` (confinement D7).

Ces tests figent la propriété qui pourrait être « élargie » pour faire passer un
build : les quatre crates du langage restent en `forbid(unsafe_code)`, le CLI
garde son `deny` et un seul module audité peut porter `allow(unsafe_code)`.
"""

from __future__ import annotations

import contextlib
import io
import shutil
import sys
import tempfile
import unittest
from pathlib import Path

REPO = Path(__file__).resolve().parent.parent.parent
sys.path.insert(0, str(REPO / "tools"))

import unsafe_audit  # noqa: E402

ROOTS = {
    "crates/ravum-lang-syntax/src/lib.rs": "#![forbid(unsafe_code)]\npub mod ast;\n",
    "crates/ravum-lang-sema/src/lib.rs": "#![forbid(unsafe_code)]\npub mod check;\n",
    "crates/ravum-lang-codegen/src/lib.rs": "#![forbid(unsafe_code)]\nuse x;\n",
    "crates/ravum-lang-lsp/src/lib.rs": "#![forbid(unsafe_code)]\npub mod server;\n",
    "crates/ravum-lang-cli/src/main.rs": "#![deny(unsafe_code)]\nfn main() {}\n",
}

WATCH = (
    '#[cfg(windows)]\n#[allow(unsafe_code)]\nmod signal {\n'
    '    unsafe extern "system" { fn f(); }\n}\n'
    '#[cfg(not(windows))]\n#[allow(unsafe_code)]\nmod signal {\n'
    '    unsafe extern "C" { fn g(); }\n}\n'
)


def sources(**overrides: str) -> dict[str, str]:
    document = dict(ROOTS)
    document["crates/ravum-lang-cli/src/commands/watch.rs"] = WATCH
    document.update(overrides)
    return document


class AuditTest(unittest.TestCase):
    def test_the_current_inventory_passes(self):
        self.assertEqual(unsafe_audit.audit(sources()), [])

    def test_a_missing_crate_attribute_fails(self):
        broken = sources()
        broken["crates/ravum-lang-sema/src/lib.rs"] = "pub mod check;\n"
        problems = unsafe_audit.audit(broken)
        self.assertTrue(any("forbid(unsafe_code)" in problem for problem in problems))

    def test_a_blanket_allow_fails(self):
        broken = sources()
        broken["crates/ravum-lang-sema/src/lib.rs"] = "#![forbid(unsafe_code)]\n#![allow(unsafe_code)]\n"
        problems = unsafe_audit.audit(broken)
        self.assertTrue(any("crate-level" in problem for problem in problems))

    def test_an_unlisted_local_allow_fails(self):
        broken = sources()
        broken["crates/ravum-lang-cli/src/main.rs"] = (
            "#![deny(unsafe_code)]\n#[allow(unsafe_code)]\nfn helper() {}\nfn main() {}\n"
        )
        problems = unsafe_audit.audit(broken)
        self.assertTrue(any("main.rs" in problem and "expected 0" in problem for problem in problems))

    def test_a_second_allow_in_watch_is_refused(self):
        broken = sources()
        broken["crates/ravum-lang-cli/src/commands/watch.rs"] = WATCH + '#[allow(unsafe_code)]\nmod other {}\n'
        problems = unsafe_audit.audit(broken)
        self.assertTrue(any("found 3" in problem for problem in problems))

    def test_an_allow_on_the_wrong_item_fails(self):
        broken = sources()
        broken["crates/ravum-lang-cli/src/commands/watch.rs"] = (
            '#[cfg(windows)]\n#[allow(unsafe_code)]\nmod not_a_signal {\n    unsafe extern "system" { fn f(); }\n}\n'
            '#[cfg(not(windows))]\n#[allow(unsafe_code)]\nmod signal {\n    unsafe extern "C" { fn g(); }\n}\n'
        )
        problems = unsafe_audit.audit(broken)
        self.assertTrue(any("must annotate the signal module" in problem for problem in problems))

    def test_a_missing_root_file_fails(self):
        broken = sources()
        del broken["crates/ravum-lang-lsp/src/lib.rs"]
        problems = unsafe_audit.audit(broken)
        self.assertTrue(any("lsp/src/lib.rs" in problem for problem in problems))

class RegistryTest(unittest.TestCase):
    LISTED = "| `crates/x/src/a.rs` | 1 | 0 | 0 |\n"
    ONE = "// unsafe in a comment\n/* unsafe /* nested */ unsafe */\nconst S: &str = r#\"unsafe\"#;\nfn f() { unsafe { g() } }\n"

    def test_the_repository_matches_its_registry(self):
        inventory = (REPO / unsafe_audit.INVENTORY).read_text(encoding="utf-8")
        self.assertEqual(unsafe_audit.audit_registry(unsafe_audit.every_source(REPO), inventory), [])

    def test_a_listed_site_passes_and_text_is_ignored(self):
        self.assertEqual(unsafe_audit.audit_registry({"crates/x/src/a.rs": self.ONE}, self.LISTED), [])

    def test_a_new_unlisted_unsafe_fails_in_any_crate(self):
        for crate in ("ravum-lang-jit", "ravum-lang-ir", "ravum-lang-incr", "ravum-lang-audio", "ravum-patch-host"):
            path = f"crates/{crate}/src/new.rs"
            problems = unsafe_audit.audit_registry({path: "fn f(p: *const u8) { let _ = unsafe { *p }; }\n"}, "")
            self.assertTrue(any(path in problem for problem in problems), crate)

    def test_an_extra_site_a_new_allow_or_a_stale_row_fails(self):
        for content in (self.ONE + "unsafe fn h() {}\n", "#[allow(dead_code, unsafe_code)]\n" + self.ONE, "fn f() {}\n"):
            self.assertTrue(unsafe_audit.audit_registry({"crates/x/src/a.rs": content}, self.LISTED), content)

    def test_a_dropped_crate_lock_fails(self):
        path = "crates/ravum-lang-incr/src/lib.rs"
        problems = unsafe_audit.audit_registry({path: "//! #![forbid(unsafe_code)]\n"}, "")
        self.assertTrue(any("expected crate attribute" in problem for problem in problems))

    def test_an_escaped_quote_char_does_not_hide_what_follows(self):
        source = (
            "fn q(c: char) -> bool { matches!(c, '\\''|'\"') }\n"
            "pub fn f(p: *const u8) -> u8 { unsafe { *p } }\n"
            'const S: &str = "x";\n'
        )
        self.assertEqual(unsafe_audit.count_sites("crates/x/src/a.rs", source)[0], 1)

    def test_a_module_named_target_is_scanned(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            for path in ("crates/x/src/target", "target"):
                (root / path).mkdir(parents=True)
                (root / path / "mod.rs").write_text("unsafe fn f() {}\n", encoding="utf-8")
            self.assertEqual(list(unsafe_audit.every_source(root)), ["crates/x/src/target/mod.rs"])

    def test_main_fails_on_a_new_unsafe_file(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            shutil.copytree(REPO / "crates", root / "crates", ignore=shutil.ignore_patterns("target"))
            for name in ("bench", "fixtures"):
                shutil.copytree(REPO / name, root / name, ignore=shutil.ignore_patterns("target"))
            (root / "docs/ffi").mkdir(parents=True)
            shutil.copy(REPO / unsafe_audit.INVENTORY, root / unsafe_audit.INVENTORY)
            with contextlib.redirect_stdout(io.StringIO()):
                self.assertEqual(unsafe_audit.main(["--root", directory]), 0)
                (root / "crates/ravum-lang-jit/src/sneaky.rs").write_text("unsafe fn f() {}\n", encoding="utf-8")
                self.assertEqual(unsafe_audit.main(["--root", directory]), 1)


if __name__ == "__main__":
    unittest.main()
