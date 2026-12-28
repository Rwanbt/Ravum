"""The CI test shards must run every workspace package exactly once.

Run with: python -m unittest discover -s tools/tests -v
"""

from __future__ import annotations

import re
import sys
import unittest
from pathlib import Path
from unittest import mock

REPO = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(REPO / "tools" / "ci"))

import test_shards  # noqa: E402

WORKFLOWS = ("mvp.yml", "mvp-impact.yml")


class CiShardTests(unittest.TestCase):
    def test_shards_partition_the_workspace(self) -> None:
        sharded = [
            name for shard in test_shards.SHARDS for name in test_shards.shard_packages(shard)
        ]
        self.assertEqual(sorted(sharded), sorted(test_shards.workspace_packages()))
        self.assertEqual(len(sharded), len(set(sharded)))

    def test_every_shard_is_serialized_and_unfiltered(self) -> None:
        for shard in test_shards.SHARDS:
            argv = test_shards.cargo_argv(shard)
            self.assertEqual(argv[-2:], ["--", "--test-threads=1"])
            self.assertEqual(set(argv[2:-2:2]), {"-p"})

    def test_each_workflow_runs_every_shard(self) -> None:
        for name in WORKFLOWS:
            text = (REPO / ".github" / "workflows" / name).read_text(encoding="utf-8")
            matrices = re.findall(r"^\s*shard: \[(.*)\]\s*$", text, re.MULTILINE)
            self.assertEqual(len(matrices), 1, name)
            self.assertEqual(
                tuple(part.strip() for part in matrices[0].split(",")), test_shards.SHARDS, name
            )
            self.assertIn("python tools/ci/test_shards.py run ${{ matrix.shard }}", text, name)

    def test_macos_shards_partition_the_workspace_and_filter_nothing(self) -> None:
        self.assertEqual(test_shards.macos_problems(), [])
        for shard in test_shards.MACOS_SHARDS:
            argv = test_shards.macos_argv(shard)
            self.assertEqual(argv[-2:], ["--", "--test-threads=2"])
            self.assertEqual(set(argv[2:-2:2]), {"-p"})

    def test_a_forgotten_package_is_reported(self) -> None:
        with mock.patch.object(test_shards, "macos_packages", return_value=[]):
            self.assertIn("missing", test_shards.macos_problems()[0])

    def test_the_macos_workflow_runs_every_shard(self) -> None:
        text = (REPO / ".github" / "workflows" / "macos-qual.yml").read_text(encoding="utf-8")
        matrices = re.findall(r"^\s*shard: \[(.*)\]\s*$", text, re.MULTILINE)
        self.assertEqual(len(matrices), 1)
        self.assertEqual(
            tuple(part.strip() for part in matrices[0].split(",")), test_shards.MACOS_SHARDS
        )
        self.assertIn("python tools/ci/test_shards.py run-macos ${{ matrix.shard }}", text)
        self.assertIn("python tools/ci/test_shards.py check-macos", text)

    def test_the_macos_aggregate_gate_fails_unless_every_shard_succeeded(self) -> None:
        text = (REPO / ".github" / "workflows" / "macos-qual.yml").read_text(encoding="utf-8")
        job = re.search(r"^  workspace-tests:\n((?:(?:    .*)?\n)+)", text, re.MULTILINE)
        self.assertIsNotNone(job)
        lines = [line.strip() for line in job.group(1).splitlines()]
        for required in (
            "name: Workspace tests (macOS arm64, stable 1.95.0)",
            "needs: [workspace-shards]",
            "if: always()",
            "RESULT: ${{ needs.workspace-shards.result }}",
            'test "$RESULT" = "success"',
        ):
            self.assertIn(required, lines)
        self.assertNotIn("continue-on-error", text)

    def test_the_impact_planner_shards_every_dedicated_package_as_heavy(self) -> None:
        planner = (REPO / "tools" / "impact" / "impact.mjs").read_text(encoding="utf-8")
        declared = re.search(r"HEAVY_TEST_PACKAGES = Object\.freeze\(\[(.*?)\]\)", planner)
        self.assertIsNotNone(declared)
        heavy = set(re.findall(r"'([^']+)'", declared.group(1)))
        self.assertLessEqual(set(test_shards.DEDICATED.values()), heavy)
        self.assertLessEqual(heavy, set(test_shards.workspace_packages()))


if __name__ == "__main__":
    unittest.main()
