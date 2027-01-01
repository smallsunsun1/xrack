"""Check the push selection without requiring Bazel or a GitHub event."""

import unittest
from pathlib import Path
from unittest.mock import Mock, patch

import main_checks

from main_checks import (
    GROUPS,
    MAX_FANOUT,
    REQUIRED,
    select_tests,
    batches_for,
)
from target_graph import TargetGraph


class SelectionTests(unittest.TestCase):
    def setUp(self) -> None:
        self.graph = TargetGraph(b"<query/>")
        for name in GROUPS:
            self.graph.inputs[f"//tests:ci_{name}"] = set()
        self.game = "//crates/xrack-game:game_test"
        self.targets = {f"//tests:test{i}" for i in range(MAX_FANOUT + 2)}
        self.graph.tests = REQUIRED | self.targets | {self.game}
        self.graph.inputs["//tests:ci_core"] = self.graph.tests.copy()
        self.graph.inputs["//tests:test1"] = {"//tests:fixture.rs"}

    def test_large_changes_keep_direct_and_domain_tests(self) -> None:
        with patch.object(
            self.graph, "affected_tests", return_value=list(self.targets)
        ):
            selected, deferred = select_tests(
                self.graph, ["tests/fixture.rs", "crates/xrack-game/src/app.rs"]
            )
        self.assertEqual(set(selected), REQUIRED | {self.game, "//tests:test1"})
        self.assertEqual(deferred, len(self.targets) - 1)

    def test_small_changes_use_graph_and_exclude_other_suites(self) -> None:
        with patch.object(
            self.graph,
            "affected_tests",
            return_value=["//tests:test0", "//tests:gpu_test"],
        ):
            selected, deferred = select_tests(self.graph, ["example.xr"])
        self.assertEqual(set(selected), REQUIRED | {"//tests:test0"})
        self.assertEqual(deferred, 0)

    def test_media_runs_once_with_protocols_enabled(self) -> None:
        host = sorted(REQUIRED)
        batches = batches_for(
            host,
            [
                "tests/media/media_player_test.rs",
                "bazel/media.bazelrc",
                "crates/xrack-media/src/decoder.rs",
            ],
        )
        self.assertEqual(
            batches, [host, ["--config=media", "//tests:ci_media", "//tests:ci_voice"]]
        )
        self.assertEqual(
            batches_for(host, ["crates/xrack-lsp/vscode/media/icon.png"]), [host]
        )
        self.assertEqual(batches_for(host, None), [host])

    def test_host_failure_still_runs_media_checks_and_fails_the_job(self) -> None:
        with (
            patch("sys.argv", ["main_checks.py", "--before", "base", "--run"]),
            patch.object(TargetGraph, "load", return_value=self.graph),
            patch.object(
                main_checks, "changed_files", return_value=["tests/media/new.rs"]
            ),
            patch.object(
                main_checks, "select_tests", return_value=(sorted(REQUIRED), 0)
            ),
            patch.object(
                main_checks.subprocess,
                "run",
                side_effect=[Mock(returncode=1), Mock(returncode=0)],
            ) as run,
            patch("builtins.print"),
        ):
            with self.assertRaisesRegex(SystemExit, "1 of 2 batches"):
                main_checks.main()
        host, media = [call.args[0] for call in run.call_args_list]
        self.assertNotIn("--config=media", host)
        self.assertTrue(REQUIRED.issubset(host))
        self.assertIn("--config=media", media)
        self.assertIn("//tests:ci_media", media)

    def test_missing_base_and_missing_mandatory_test(self) -> None:
        self.assertEqual(set(select_tests(self.graph, None)[0]), self.graph.tests)
        self.graph.tests.remove(next(iter(REQUIRED)))
        with self.assertRaises(ValueError):
            select_tests(self.graph, [])

    def test_main_and_nightly_run_distinct_stages(self) -> None:
        workflow = (
            Path(__file__).resolve().parents[2] / ".github/workflows/ci.yml"
        ).read_text()
        self.assertIn("tools/ci/main_checks.py --before", workflow)
        for job in ["compiler", "runtime"]:
            definition = workflow.split(f"\n  {job}:\n", 1)[1].split("    if:", 1)[1]
            condition = " ".join(definition.splitlines()[:2])
            self.assertNotIn("!= 'schedule'", condition)
            self.assertIn("!= 'push'", condition)
        self.assertIn("uses: ./.github/workflows/build-python.yml", workflow)
