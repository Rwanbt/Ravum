import sys
import tempfile
import unittest
from unittest.mock import patch

import ci_loop
import devloop


class Validation(unittest.TestCase):
    def test_overlap_and_pending(self):
        def stamp(n):
            return f"2026-12-28T00:00:{n:02}Z"

        def run(event, start, end):
            return dict(id=start, path="test.yml", event=event, created_at=stamp(start),
                        conclusion="success", jobs=[dict(name="check", created_at=stamp(start),
                        started_at=stamp(start + 2), completed_at=stamp(end), conclusion="success")])

        push = run("push", 0, 20)
        pull = run("pull_request", 3, 10)
        sample = dict(pr=1, head="abc", runs=[push, pull])
        result = ci_loop.report(sample)
        self.assertEqual(result["common"], ["test.yml"])
        self.assertEqual(result["combined"]["wall_s"], 20)
        self.assertEqual(result["combined"]["first"]["elapsed_s"], 10)
        self.assertEqual(result["pull_request"]["wall_s"], 7)
        self.assertEqual(result["combined"]["latest"]["queue_s"], 2)
        pull["conclusion"] = None
        self.assertIsNone(ci_loop.report(sample)["combined"]["wall_s"])
        with self.assertRaises(ValueError):
            ci_loop.report(dict(sample, runs=[push]))

    def test_builds_and_dispatch(self):
        for selector, expected in [("jit-1k-debug", ["debug"]), ("reload-debug", ["release"]),
                                   ("artifact-1k-debug", ["release"]), ("lsp", ["release"]),
                                   ("jit-1k", ["release", "debug"]), ("", ["release", "debug"])]:
            with self.subTest(selector=selector), tempfile.TemporaryDirectory() as tmp, (
                patch.object(sys, "argv", ["devloop", "--only", selector, "--lock", tmp + "/lock"])
            ), patch.object(devloop, "Run") as factory, patch.object(devloop.subprocess, "run") as cargo:
                harness = factory.return_value
                harness.work = tmp + "/unused"
                self.assertEqual(devloop.main(), 0)
                self.assertEqual(["release" if "--release" in call.args[0] else "debug"
                                  for call in cargo.call_args_list], expected)
                names = [call.args[0] for call in harness.guarded.call_args_list]
                self.assertTrue(names)
                self.assertEqual(names, [name for name, _, _ in devloop.selected_slices(harness, "")
                                         if selector in name])
