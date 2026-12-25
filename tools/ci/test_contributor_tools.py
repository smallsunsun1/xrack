"""Exercise generators against the live checkout without editing it."""

from pathlib import Path
import subprocess
import sys
import unittest

ROOT = Path(__file__).resolve().parents[2]


class ContributorTemplates(unittest.TestCase):
    def test_generator_insertion_points_are_current(self) -> None:
        for kind, name, evidence in [
            (
                "control",
                "ContributorTestPicker",
                "tests/ui/parity/contrib_contributor_test_picker.xr",
            ),
            (
                "pass",
                "ContributorTestFold",
                "tests/mlir/cases/contributor_test_fold.xr",
            ),
            ("builtin", "ContributorTestSquare", "expressions/functions.rs"),
            ("game-system", "ContributorTestClock", "contributor_test_clock.rs"),
        ]:
            with self.subTest(kind=kind):
                result = subprocess.run(
                    [
                        sys.executable,
                        "tools/dev/xrack_dev.py",
                        "new",
                        kind,
                        name,
                        "--dry-run",
                    ],
                    cwd=ROOT,
                    text=True,
                    capture_output=True,
                    check=False,
                )
                self.assertEqual(result.returncode, 0, result.stderr)
                self.assertIn(evidence, result.stdout)
                self.assertIn("bazel test", result.stdout)

    def test_contributor_links_resolve(self) -> None:
        import re

        for page in [
            ROOT / "CONTRIBUTING.md",
            *(ROOT / "docs/contributing").glob("*.md"),
        ]:
            for link in re.findall(r"\]\(([^)]+)\)", page.read_text(encoding="utf-8")):
                if "://" not in link:
                    target = page.parent / link.split("#", 1)[0]
                    self.assertTrue(target.exists(), f"{page.name} links to {link}")
