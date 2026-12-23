"""Safety and selection tests for the contributor commands."""

from pathlib import Path
from tempfile import TemporaryDirectory
import unittest
from unittest.mock import patch

from scaffold import Plan, generate
from xrack_dev import FILECHECK, PARITY, QUERIES, changed, checks, graph_tests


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
                b"tests/pass_cases/demo.xr\x00",
            ],
        ):
            files = changed(Path("."), "HEAD")
        self.assertIn("tests/other file.rs", files)
        reasons = checks(files)
        self.assertEqual(reasons[FILECHECK], ["mlir/a.cc", "tests/pass_cases/demo.xr"])
        self.assertIn(QUERIES, reasons)
        self.assertIn(PARITY, reasons)
        self.assertEqual(checks([]), {})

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
