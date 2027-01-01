"""Tests of the devloop p95 comparison of tools/timings_gate.py."""

import sys
import tempfile
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))

import timings_gate  # noqa: E402

HEADER = "group,corpus,profile,scenario,metric,p95\n"


class DevloopCompare(unittest.TestCase):
    def setUp(self):
        directory = tempfile.TemporaryDirectory()
        self.addCleanup(directory.cleanup)
        self.root = Path(directory.name)

    def summary(self, name, *values):
        path = self.root / name
        path.write_text(HEADER + "".join(f"jit,c,release,{s},wall_ms,{v}\n" for s, v in values))
        return path

    def pairs(self, first, second):
        base = self.summary("base.csv", ("body", 100))
        return [(base, self.summary("one.csv", ("body", first))),
                (base, self.summary("two.csv", ("body", second)))]

    def test_regression_confirmed_twice_fails(self):
        self.assertEqual(len(timings_gate.evaluate_devloop(self.pairs(111, 120))), 1)

    def test_single_regression_is_not_confirmed(self):
        self.assertEqual(timings_gate.evaluate_devloop(self.pairs(150, 105)), [])

    def test_missing_series_fails(self):
        base = self.summary("base.csv", ("body", 100), ("comment", 100))
        candidate = self.summary("cand.csv", ("body", 100))
        violations = timings_gate.evaluate_devloop([(base, candidate)] * 2)
        self.assertIn("missing", violations[0])

    def test_non_qualifying_input_and_skipped_series_warn(self):
        base = self.summary("base.csv", ("body", 100), ("few", ""))
        candidate = self.summary("cand.csv", ("body", 100), ("new", 5))
        warnings = []
        timings_gate.evaluate_devloop([(base, candidate)] * 2, warnings)
        text = "\n".join(warnings)
        self.assertIn("non-qualifying", text)
        self.assertIn("few/wall_ms: skipped, no p95", text)
        self.assertIn("new/wall_ms: skipped, absent from the base", text)

    def test_one_pair_is_refused(self):
        with self.assertRaises(SystemExit):
            timings_gate.evaluate_devloop(self.pairs(100, 100)[:1])

    def test_summary_without_p95_is_refused(self):
        empty = self.summary("empty.csv", ("body", ""))
        with self.assertRaises(SystemExit):
            timings_gate.evaluate_devloop([(empty, empty)] * 2)


if __name__ == "__main__":
    unittest.main()