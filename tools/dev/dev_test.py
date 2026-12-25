"""Safety and selection tests for the contributor commands."""

from pathlib import Path
from tempfile import TemporaryDirectory
import unittest
import io
from contextlib import redirect_stdout
from unittest.mock import patch

from scaffold import Plan, generate
from xrack_dev import (
    CheckPlan,
    main,
    FILECHECK,
    PARITY,
    QUERIES,
    changed,
    checks,
    graph_tests,
)


class DeveloperCommands(unittest.TestCase):
    def test_dry_plan_collisions_and_competing_edits(self) -> None:
        with TemporaryDirectory() as tmp:
            root = Path(tmp).resolve()
            game = root / "crates/xrack-game/src"
            game.mkdir(parents=True)
            lib = game / "lib.rs"
            lib.write_text("pub mod gameplay;\n", encoding="utf-8")
            plan = generate(root, "game-system", "WeatherCycle")
            leaf = game / "weather_cycle.rs"
            self.assertFalse(leaf.exists())
            lib.write_text("// Another edit\npub mod gameplay;\n", encoding="utf-8")
            with self.assertRaises(ValueError):
                plan.apply()
            self.assertFalse(leaf.exists())
            generate(root, "game-system", "WeatherCycle").apply()
            self.assertIn("struct WeatherCycle", leaf.read_text())
            self.assertIn("// Another edit", lib.read_text())
            with self.assertRaises(ValueError):
                generate(root, "game-system", "WeatherCycle")

    def test_invalid_names_and_ambiguous_anchors(self) -> None:
        with TemporaryDirectory() as tmp:
            root = Path(tmp).resolve()
            for name in ["../escape", "8example", "self", "bad-name", ""]:
                with self.assertRaises(ValueError, msg=name):
                    generate(root, "game-system", name)
            file = root / "input"
            file.write_text("match match", encoding="utf-8")
            with self.assertRaises(ValueError):
                Plan(root).insert("input", "match", "change")
            self.assertEqual(file.read_text(), "match match")

    def test_tracked_and_untracked_inputs(self) -> None:
        with patch(
            "subprocess.check_output",
            side_effect=[
                b"mlir/a.cc\x00tests/other file.rs\x00",
                b"tests/mlir/cases/demo.xr\x00",
            ],
        ):
            files = changed(Path("."), "HEAD")
        self.assertIn("tests/other file.rs", files)
        reasons = checks(files)
        self.assertEqual(reasons[FILECHECK], ["mlir/a.cc", "tests/mlir/cases/demo.xr"])
        self.assertIn(QUERIES, reasons)
        self.assertIn(PARITY, reasons)
        self.assertEqual(checks([]), {})

    def test_domain_sources_and_neutral_fixtures_recommend_their_consumers(
        self,
    ) -> None:
        plan = CheckPlan.for_files(
            [
                "tests/ui/components/loader.xr",
                "tests/ui/parity/contrib_example.rs",
                "tests/support/query_fixtures.rs",
                "tests/rendering/damage/paint_nodes.rs",
                "benchmarks/paint_nodes/paint_nodes.rs",
            ]
        )
        self.assertIn("//tests:loader_test", plan.tests)
        self.assertIn(PARITY, plan.tests)
        self.assertIn(QUERIES, plan.tests)
        self.assertIn("//tests:window_damage_test", plan.gpu)
        self.assertEqual(plan.unmatched, ["benchmarks/paint_nodes/paint_nodes.rs"])

    def test_scene_changes_recommend_manual_gpu_checks_without_running_them(
        self,
    ) -> None:
        path = "crates/xrack-renderer-wgpu/src/scene3d/draw/lighting.rs"
        plan = CheckPlan.for_files([path, path])
        self.assertEqual(plan.gpu["//tests:scene3d_test"], [path])
        self.assertIn("//tests:engine_test", plan.gpu)
        self.assertIn("//tests:custom_render_test", plan.gpu)
        self.assertEqual(
            plan.commands(False)[0], ["bazel", "run", "//tools/ci:function_length"]
        )
        self.assertFalse(
            any("//tests:scene3d_test" in cmd for cmd in plan.commands(False))
        )
        self.assertIn("//tests:scene3d_test", plan.commands(True)[-1])
        self.assertEqual(plan.unmatched, [])

    def test_recommendations_for_editor_runtime_and_tools(self) -> None:
        for path, target in [
            (
                "crates/xrack-lsp/vscode/media/preview-client.js",
                "//crates/xrack-lsp/vscode:preview_test",
            ),
            (
                "crates/xrack-platform-winit/src/application/user_events/input.rs",
                "//tests:ui_interaction_test",
            ),
            ("tools/ci/function_length.py", "//tools/ci:function_length_test"),
            ("examples/slots/slots.xr", "//tests:slots_test"),
            ("templates/field-kit/crew.xr", "//templates:project_parity_test"),
            ("crates/xrack-ecs/src/reflect/calls.rs", "//crates/xrack-ecs:ecs_test"),
            (
                "crates/xrack-game-editor/src/desktop/bindings.rs",
                "//crates/xrack-game-editor:studio_live_test",
            ),
            (
                "examples/agent-workbench/render_test.rs",
                "//examples/agent-workbench:workbench_parity_test",
            ),
            ("tests/mlir/mlir_pass_test.rs", "//tests:mlir_pass_test"),
            ("examples/ironwood/lib.rs", "//examples/ironwood:interaction_test"),
        ]:
            with self.subTest(path=path):
                self.assertEqual(checks([path])[target], [path])
        self.assertEqual(
            CheckPlan.for_files(["new-feature.rs"]).unmatched, ["new-feature.rs"]
        )
        self.assertEqual(CheckPlan.for_files([]).commands(True), [])

    def test_run_stops_before_tests_on_policy_failure(self) -> None:
        with TemporaryDirectory() as folder:
            (Path(folder) / "MODULE.bazel").touch()
            with (
                patch.dict("os.environ", {"BUILD_WORKSPACE_DIRECTORY": folder}),
                patch(
                    "sys.argv", ["xrack_dev", "check", "--changed", "--run", "--gpu"]
                ),
                patch(
                    "xrack_dev.changed", return_value=["tests/scene3d/scene3d_test.rs"]
                ),
                patch("subprocess.call", return_value=7) as command,
                redirect_stdout(io.StringIO()),
            ):
                self.assertEqual(main(), 7)
                command.assert_called_once_with(
                    ["bazel", "run", "//tools/ci:function_length"],
                    cwd=Path(folder).resolve(),
                )

    def test_graph_uses_nearest_package_and_omits_manual_targets(self) -> None:
        with TemporaryDirectory() as tmp:
            root = Path(tmp)
            (root / "tools/dev").mkdir(parents=True)
            (root / "tools/dev/BUILD.bazel").touch()
            data = b"""<query>
              <rule class="genrule" name="//tools/dev:generate">
                <rule-input name="//tools/dev:input.py"/>
                <rule-output name="//tools/dev:generated"/>
              </rule>
              <rule class="py_test" name="//tools/dev:dev_test">
                <rule-input name="//tools/dev:generated"/>
              </rule>
              <rule class="py_test" name="//tools/dev:manual_test">
                <list name="tags"><string value="manual"/></list>
                <rule-input name="//tools/dev:generated"/>
              </rule>
            </query>"""
            with patch("subprocess.check_output", return_value=data):
                for source in ["input.py", "deleted.py", "BUILD.bazel"]:
                    self.assertEqual(
                        graph_tests(root, [f"tools/dev/{source}"]),
                        ["//tools/dev:dev_test"],
                    )

    def test_graph_reports_layer_crossing_via_a_generated_file(self) -> None:
        from target_graph import TargetGraph

        graph = TargetGraph(b"""<query>
          <rule class="alias" name="//:root"><rule-input name="//:output"/></rule>
          <rule class="genrule" name="//:gen">
            <rule-input name="//:renderer"/>
            <rule-output name="//:output"/>
          </rule>
        </query>""")
        self.assertIn("//:renderer", graph.dependencies("//:root"))
        with self.assertRaises(ValueError):
            graph.dependencies("//:missing")


if __name__ == "__main__":
    unittest.main()
