"""Offline failures that must be detected before a green CI run."""

import json
import unittest

import performance
from test_inventory import audit


class PolicyTests(unittest.TestCase):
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
