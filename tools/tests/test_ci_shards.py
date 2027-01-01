"""The CI test shards must run every workspace package exactly once.

Run with: python -m unittest discover -s tools/tests -v
"""

from __future__ import annotations

import json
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
            name
            for shard in test_shards.SHARDS
            if shard != test_shards.CLI_ENGINES
            for name in test_shards.shard_packages(shard)
        ]
        self.assertEqual(sorted(sharded), sorted(test_shards.workspace_packages()))
        self.assertEqual(len(sharded), len(set(sharded)))

    def test_the_cli_split_runs_every_cli_target_exactly_once(self) -> None:
        selected = []
        for shard in ("cli", test_shards.CLI_ENGINES):
            argv = test_shards.cargo_argv(shard)
            self.assertEqual(argv[2:4], ["-p", "ravum-lang-cli"])
            flags = argv[4:-2]
            if shard == "cli":
                self.assertEqual(flags.pop(0), "--bins")
            self.assertEqual(set(flags[::2]), {"--test"})
            selected += flags[1::2]
        files = (REPO / "crates" / "ravum-lang-cli" / "tests").glob("*.rs")
        self.assertEqual(sorted(selected), sorted(path.stem for path in files))

    def test_a_cli_target_the_split_would_skip_is_refused(self) -> None:
        metadata = {"packages": [{"name": "ravum-lang-cli", "targets": [{"name": "x", "kind": ["lib"]}]}]}
        with mock.patch.object(test_shards, "cargo_output", return_value=json.dumps(metadata)):
            with self.assertRaises(SystemExit):
                test_shards.cargo_argv("cli")

    def test_every_shard_is_serialized_and_unfiltered(self) -> None:
        for shard in test_shards.SHARDS:
            argv = test_shards.cargo_argv(shard)
            self.assertEqual(argv[-2:], ["--", "--test-threads=1"])
        for shard in ("codegen", "rest"):
            self.assertEqual(set(test_shards.cargo_argv(shard)[2:-2:2]), {"-p"})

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

    def test_linux_shards_keep_all_targets_and_filter_nothing(self) -> None:
        for shard in test_shards.MACOS_SHARDS:
            argv = test_shards.linux_argv(shard)
            self.assertEqual(argv[-3:], ["--all-targets", "--", "--test-threads=2"])
            self.assertEqual(set(argv[2:-3:2]), {"-p"})
        text = (REPO / ".github" / "workflows" / "linux-qual.yml").read_text(encoding="utf-8")
        for required in (
            "shard: [native, rest]",
            "run: python tools/ci/test_shards.py run-linux ${{ matrix.shard }}",
            "run: python tools/ci/test_shards.py check-linux",
            "shard: [syntax, sema-ui, sema-rest]",
            "python3 tools/ci/test_shards.py run-miri ${{ matrix.shard }}",
        ):
            self.assertIn(required, text)
        self.assertEqual(test_shards.MIRI_SHARDS, ("syntax", "sema-ui", "sema-rest"))

    def test_miri_sema_shards_are_complements(self) -> None:
        [(ui, _)] = test_shards.miri_commands("sema-ui")
        [(rest, _)] = test_shards.miri_commands("sema-rest")
        common = ui[: ui.index("--") + 1]
        skips = ["--skip", "loader::", "--skip",
                 "own::tests::own_facts_are_identical_to_the_append_accumulation",
                 "--skip", "own::parallel_tests::repository_corpus_checks_identically",
                 "--skip", "own::parallel_tests::facts_and_binding_identities_are_the_same",
                 "--skip", "own::parallel_tests::errors_keep_their_order_and_the_file_budget",
                 "--skip", "own::parallel_tests::reused_bodies_are_skipped_alike"]
        self.assertEqual(common[-4:], ["-p", "ravum-lang-sema", "--lib", "--"])
        self.assertEqual(ui, [*common, "ui_runtime::", *skips])
        self.assertEqual(rest, [*common, "--skip", "ui_runtime::", *skips])
        syntax, fuzz = test_shards.miri_commands("syntax")
        self.assertEqual(syntax[0][-8:], [
            "--skip", "hostile_100k_tokens", "--skip", "hostile_deep_nesting",
            "--skip", "too_large_token_stream",
            "--skip", "corpus_is_idempotent_and_meaning_preserving"])
        self.assertEqual(fuzz[0][-3:], ["ravum-lang-sema", "--test", "fuzz_check"])
        self.assertEqual(fuzz[1], {"RAVUM_FUZZ_ITERS": "3"})

    def test_every_aggregate_gate_fails_unless_every_needed_job_succeeded(self) -> None:
        single = ('test "$RESULT" = "success"',)
        for workflow, job_id, name, needs, checks in (
            ("macos-qual.yml", "workspace-tests", "Workspace tests (macOS arm64, stable 1.95.0)",
             "[workspace-shards]", ("RESULT: ${{ needs.workspace-shards.result }}", *single)),
            ("linux-qual.yml", "workspace-tests", "Workspace tests (Linux, stable 1.95.0)",
             "[workspace-shards]", ("RESULT: ${{ needs.workspace-shards.result }}", *single)),
            ("linux-qual.yml", "miri", "Miri (nightly, syntax + sema)",
             "[miri-shards]", ("RESULT: ${{ needs.miri-shards.result }}", *single)),
            ("mvp.yml", "mvp", None, "[mvp-checks, mvp-tests]",
             ("RESULTS: ${{ join(needs.*.result, ' ') }}", 'test "$RESULTS" = "success success"')),
        ):
            with self.subTest(workflow=workflow, job=job_id):
                text = (REPO / ".github" / "workflows" / workflow).read_text(encoding="utf-8")
                job = re.search(rf"^  {job_id}:\n((?:(?:    .*)?\n)+)", text, re.MULTILINE)
                self.assertIsNotNone(job)
                lines = [line.strip() for line in job.group(1).splitlines()]
                for required in (f"needs: {needs}", "if: always()", *checks):
                    self.assertIn(required, lines)
                if name:
                    self.assertIn(f"name: {name}", lines)
                self.assertNotIn("continue-on-error", job.group(1))

    def test_the_impact_planner_shards_every_dedicated_package_as_heavy(self) -> None:
        planner = (REPO / "tools" / "impact" / "impact.mjs").read_text(encoding="utf-8")
        declared = re.search(r"HEAVY_TEST_PACKAGES = Object\.freeze\(\[(.*?)\]\)", planner)
        self.assertIsNotNone(declared)
        heavy = set(re.findall(r"'([^']+)'", declared.group(1)))
        self.assertLessEqual(set(test_shards.DEDICATED.values()), heavy)
        self.assertLessEqual(heavy, set(test_shards.workspace_packages()))


if __name__ == "__main__":
    unittest.main()
