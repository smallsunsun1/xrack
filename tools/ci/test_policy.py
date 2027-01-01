"""Offline failures that must be detected before a green CI run."""

import json
from pathlib import Path
from tempfile import TemporaryDirectory
import unittest

from check_boundaries import module_layout
import performance
from test_inventory import audit, bazel_test_roots


class PolicyTests(unittest.TestCase):
    def test_parent_modules_use_directory_entry_points(self) -> None:
        sources = {
            Path(p)
            for p in [
                "src/lib.rs",
                "src/ui/mod.rs",
                "src/ui/form.rs",
                "src/ui/theme/mod.rs",
                "src/ui/theme/colors.rs",
                "tools/benchmark.rs",
            ]
        }
        self.assertEqual(module_layout(sources), [])
        sources.update(
            {
                Path("src/ui.rs"),
                Path("src/ui/theme.rs"),
                Path("src/render.rs"),
                Path("src/render/batch/mod.rs"),
            }
        )
        self.assertEqual(
            module_layout(sources),
            [
                "Move src/render.rs to src/render/mod.rs",
                "Move src/ui/theme.rs to src/ui/theme/mod.rs",
                "Move src/ui.rs to src/ui/mod.rs",
            ],
        )

    def test_inventory_requires_a_single_explicit_owner(self) -> None:
        test = '<rule class="rust_test" name="//demo:test"/>'

        def group(name: str) -> str:
            return f'<rule class="test_suite" name="//tests:ci_{name}"><list name="tests"><label value="//demo:test"/></list></rule>'

        def run(groups: str) -> list[str]:
            return audit(
                f"<query>{test}{groups}</query>".encode(),
                "//tests:ci_core //tests:ci_hosts",
            )

        self.assertFalse(run(group("core")))
        self.assertIn("needs a suite", run("")[0])
        self.assertIn("multiple suites", run(group("core") + group("hosts"))[0])
        self.assertIn("no CI job", run(group("forgotten"))[0])

    def test_bazel_only_tests_require_an_executable_root(self) -> None:
        with TemporaryDirectory() as folder:
            tree = Path(folder)
            package = tree / "crates/studio/tests"
            (package / "bazel").mkdir(parents=True)
            (package / "cargo.rs").touch()
            (package / "bazel/app.rs").touch()
            roots = bazel_test_roots(tree)
        source = "//crates/studio:tests/bazel/app.rs"
        self.assertEqual(roots, {source})
        xml = f"""
            <query>
              <rule class="rust_test" name="//crates/studio:app">
                <label name="crate_root" value="{source}"/>
              </rule>
              <rule class="test_suite" name="//tests:ci_hosts">
                <list name="tests"><label value="//crates/studio:app"/></list>
              </rule>
            </query>"""
        self.assertEqual(audit(xml.encode(), "//tests:ci_hosts", roots), [])
        self.assertEqual(
            audit(
                xml.replace("crate_root", "data").encode(), "//tests:ci_hosts", roots
            ),
            [f"{source} needs a Bazel test crate_root"],
        )

    def test_empty_or_partial_filters_are_not_success(self) -> None:
        lookups = "\n".join(
            f"{name} 1.0 ns/op"
            for name in ["node_id", "Button", "SceneView3D", "custom_256"]
        )
        frames = "\n".join(
            json.dumps({"mode": m, "backend": b})
            for m in performance.MODES
            for b in ("aot", "interpreter")
        )
        self.assertEqual(len(performance.extract_logs(frames, lookups)["table"]), 4)
        with self.assertRaises(ValueError):
            performance.extract_logs("running 0 tests", lookups)
        with self.assertRaises(ValueError):
            performance.extract_logs(frames, "running 0 tests")
        with self.assertRaises(ValueError):
            performance.extract_logs(frames + "\n" + frames, lookups)
