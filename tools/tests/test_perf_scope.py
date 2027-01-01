"""Tests of tools/perf_scope.py and of the workflow that uses it."""

import itertools
import os
import posixpath
import re
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path
from unittest import mock

REPO = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(REPO / "tools"))

import perf_scope  # noqa: E402

WORKFLOW = (REPO / ".github" / "workflows" / "perf-regression.yml").read_text(encoding="utf-8")
ZERO = "0" * 40


class Ignorable(unittest.TestCase):
    def test_documentation_only(self):
        for path in ("docs/adr/ADR-001.md", "docs/a/b.png", "README.md", "AGENTS.md"):
            self.assertTrue(perf_scope.ignorable(path), path)

    def test_everything_else_is_verified(self):
        for path in (
            "crates/ravum-lang-cli/src/main.rs", "crates/x/README.md", "Cargo.toml", "Cargo.lock",
            "rust-toolchain.toml", ".cargo/config.toml", "build.rs", "spec/language/stdlib.md",
            "benchmarks/perf-guard/README.md", "benchmarks/perf-guard/reference.json",
            "tools/perf_scope.py", ".github/workflows/perf-regression.yml", "skills/ravum/SKILL.md",
            "docsx/a.md", "LICENSE-MIT", "unknown",
        ):
            self.assertFalse(perf_scope.ignorable(path), path)

    def test_no_compiled_include_reads_an_ignorable_path(self):
        include = re.compile(r'(?:include(?:_str|_bytes)?!\s*\(|#\[path\s*=)\s*"([^"{}\\]+)"')
        seen = 0
        for source in (REPO / "crates").rglob("*.rs"):
            relative = source.relative_to(REPO)
            for target in include.findall(source.read_text(encoding="utf-8")):
                if target.startswith("/"):
                    continue
                seen += 1
                resolved = posixpath.normpath(posixpath.join(relative.parent.as_posix(), target))
                self.assertFalse(perf_scope.ignorable(resolved), f"{relative}: {resolved}")
        self.assertGreater(seen, 0)


class Decide(unittest.TestCase):
    def setUp(self):
        directory = tempfile.TemporaryDirectory()
        self.addCleanup(directory.cleanup)
        self.addCleanup(os.chdir, os.getcwd())
        os.chdir(directory.name)
        self.git("init", "-q")
        self.base = self.commit({"crates/a.rs": "fn a() {}\n"})

    def git(self, *args):
        return subprocess.run(
            ["git", "-c", "user.name=t", "-c", "user.email=t@t", "-c", "commit.gpgsign=false", *args],
            check=True, capture_output=True, text=True,
        ).stdout.strip()

    def commit(self, files):
        for name, text in files.items():
            Path(name).parent.mkdir(parents=True, exist_ok=True)
            Path(name).write_text(text, encoding="utf-8")
        self.git("add", "-A")
        self.git("commit", "-q", "--allow-empty", "-m", "c")
        return self.git("rev-parse", "HEAD")

    def needed(self, base, event="pull_request"):
        return perf_scope.decide(event, base, "HEAD")[0]

    def test_documentation_change_is_skipped(self):
        self.commit({"docs/a b é.md": "x", "README.md": "x"})
        for event in perf_scope.COMPARED_EVENTS:
            self.assertFalse(self.needed(self.base, event))

    def test_mixed_change_is_verified(self):
        self.commit({"docs/a.md": "x", "crates/a.rs": "fn b() {}\n"})
        self.assertTrue(self.needed(self.base))

    def test_source_moved_into_docs_is_verified(self):
        Path("docs").mkdir()
        self.git("mv", "crates/a.rs", "docs/a.rs")
        self.commit({})
        self.assertTrue(self.needed(self.base))

    def test_doubt_is_verified(self):
        self.commit({"docs/a.md": "x"})
        self.assertTrue(self.needed(""))
        self.assertTrue(self.needed(ZERO, "push"))
        self.assertTrue(self.needed("1" * 40))
        self.assertTrue(self.needed("HEAD"))
        self.assertTrue(self.needed(self.base, "workflow_dispatch"))
        with mock.patch.object(perf_scope.subprocess, "run", side_effect=OSError("no git")):
            self.assertTrue(self.needed(self.base))

    def test_answer_is_written_for_the_workflow(self):
        self.commit({"docs/a.md": "x"})
        with mock.patch.dict(os.environ, {"GITHUB_OUTPUT": "out"}), mock.patch("builtins.print"):
            perf_scope.main(["decide", "--event", "push", "--base", self.base, "--head", "HEAD"])
        self.assertEqual(Path("out").read_text(encoding="utf-8"), "needed=false\n")


class Gate(unittest.TestCase):
    def test_truth_table(self):
        results = ("success", "failure", "cancelled", "skipped", "")
        for detection, needed, figures in itertools.product(results, ("true", "false", ""), results):
            expected = figures == "success" or (detection, needed, figures) == ("success", "false", "skipped")
            self.assertEqual(perf_scope.gate(detection, needed, figures), expected, (detection, needed, figures))

    def test_exit_codes(self):
        with mock.patch("builtins.print"):
            for figures, code in (("success", 0), ("failure", 1)):
                argv = ["gate", "--detection", "success", "--needed", "true", "--figures", figures]
                self.assertEqual(perf_scope.main(argv), code)


class Workflow(unittest.TestCase):
    def job(self, name):
        return re.search(rf"^  {name}:\n((?:    .*\n|\n)+)", WORKFLOW, re.MULTILINE)[1]

    def test_triggers_are_not_filtered_by_path(self):
        self.assertNotRegex(WORKFLOW, r"(?m)^\s+paths(-ignore)?:")
        self.assertIn("\n  pull_request:\n  workflow_dispatch:\n", WORKFLOW)

    def test_required_job_always_reports(self):
        job = self.job("perf-guard")
        self.assertIn("    name: perf-guard\n", job)
        self.assertIn("    if: always()\n", job)
        self.assertIn("    needs: [changes, figures]\n", job)
        self.assertNotIn("times", job)
        self.assertNotIn("continue-on-error", job)

    def test_figures_is_skipped_only_on_an_explicit_no(self):
        self.assertIn("if: ${{ !cancelled() && needs.changes.outputs.needed != 'false' }}", self.job("figures"))


if __name__ == "__main__":
    unittest.main()