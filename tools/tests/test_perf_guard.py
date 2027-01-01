"""Tests of tools/perf_guard.py, without a Rust build."""

import copy
import json
import sys
import tempfile
import unittest
from pathlib import Path
from unittest import mock

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))

import perf_guard  # noqa: E402
import timings_gate  # noqa: E402

REFERENCE = json.loads(perf_guard.REFERENCE.read_text(encoding="utf-8"))
ACCEPTED = [
    "[ravum] change detected",
    "[ravum] check: 1 bodies reused, 2 checked",
    "[ravum] jit: 2 recompiled (offset, check), 1 reused (front 2.7 ms, jit 7.2 ms)",
    "[ravum] check() -> value i64 38",
]


class Differences(unittest.TestCase):
    def changed(self, edit):
        measured = copy.deepcopy(REFERENCE)
        edit(measured)
        return perf_guard.differences(REFERENCE, measured)

    def test_identical_figures_pass(self):
        self.assertEqual(self.changed(lambda m: None), [])

    def test_growth_and_shrink_both_fail(self):
        for delta in (1, -1):
            def edit(m, delta=delta):
                m["witnesses"]["minimal"]["generated_rust_bytes"] += delta
            found = self.changed(edit)
            self.assertEqual(len(found), 1)
            self.assertIn(f"({delta:+d})", found[0])

    def test_runtime_block_back_in_a_program_fails(self):
        def edit(m):
            m["witnesses"]["minimal"]["runtime_blocks"]["network"] = True
        self.assertIn("network: false -> true", self.changed(edit)[0])

    def test_lost_reuse_and_extra_rustc_call_fail(self):
        def edit(m):
            m["watch_jit"]["comment"]["bodies_reused"] = 0
            m["witnesses"]["compute"]["rustc_unchanged_build"]["compile"] += 1
        self.assertEqual(len(self.changed(edit)), 2)

    def test_missing_and_extra_entries_fail(self):
        def edit(m):
            del m["witnesses"]["ui"]
            m["diagnostics"]["new"] = []
        found = "\n".join(self.changed(edit))
        self.assertIn("not measured", found)
        self.assertIn("not in the reference", found)


class FailClosed(unittest.TestCase):
    def test_parse_step(self):
        step = perf_guard.parse_step(ACCEPTED)
        self.assertEqual(step["jit_recompiled"], ["check", "offset"])
        self.assertEqual((step["bodies_reused"], step["bodies_checked"]), (1, 2))

    def test_reworded_counters_are_an_error(self):
        for index in (1, 2):
            with self.assertRaises(perf_guard.GuardError):
                perf_guard.parse_step(ACCEPTED[:index] + ACCEPTED[index + 1:])

    def test_missing_reference_and_failing_binary(self):
        with mock.patch("builtins.print"):
            self.assertEqual(perf_guard.main(["check", "--bin", "/bin/false", "--reference", "/nonexistent"]), 2)
            self.assertEqual(perf_guard.main(["check", "--bin", "/bin/false"]), 2)

    def test_check_exit_codes(self):
        with mock.patch.object(perf_guard, "measure", return_value=REFERENCE), mock.patch("builtins.print"):
            self.assertEqual(perf_guard.main(["check", "--bin", "x"]), 0)
        with mock.patch.object(perf_guard, "measure", return_value={}), mock.patch("builtins.print"):
            self.assertEqual(perf_guard.main(["check", "--bin", "x"]), 1)


class Times(unittest.TestCase):
    def compare(self, candidate):
        with tempfile.TemporaryDirectory() as directory:
            base, head = Path(directory, "base.csv"), Path(directory, "head.csv")
            perf_guard.write_summary(base, {("minimal", "build"): [100.0] * 20})
            perf_guard.write_summary(head, {("minimal", "build"): [candidate] * 20})
            warnings: list[str] = []
            return timings_gate.evaluate_devloop([(base, head)] * 2, warnings), warnings

    def test_summaries_are_read_by_the_devloop_gate(self):
        violations, warnings = self.compare(100.0)
        self.assertEqual(violations, [])
        self.assertIn("non-qualifying", warnings[0])
        self.assertEqual(len(self.compare(200.0)[0]), 1)


if __name__ == "__main__":
    unittest.main()