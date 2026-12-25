"""Keep framework comparisons separate from runnable XRack regressions."""

from pathlib import Path
import re
import subprocess
import unittest

ROOT = Path(__file__).resolve().parents[2]


class RegressionLayout(unittest.TestCase):
    def test_regressions_have_a_domain_and_no_benchmark_drivers(self) -> None:
        paths = (
            subprocess.check_output(
                [
                    "git",
                    "ls-files",
                    "-z",
                    "--cached",
                    "--others",
                    "--exclude-standard",
                    "--",
                    "tests",
                ],
                cwd=ROOT,
            )
            .decode()
            .split("\0")
        )
        for path in filter(None, paths):
            source = ROOT / path
            if not source.is_file():
                continue
            with self.subTest(path=path):
                if source.parent == ROOT / "tests":
                    self.assertIn(
                        source.name, {"BUILD.bazel", "ci_suites.bzl", "README.md"}
                    )
                self.assertNotIn(source.suffix.lower(), {".qml", ".slint"})
                self.assertNotRegex(source.stem, r"(^|_)bench(mark)?($|_)")
                if source.suffix == ".rs":
                    self.assertNotRegex(
                        source.read_text(encoding="utf-8"),
                        r"(?m)^\s*fn benchmark_\w+\(",
                    )
                if source.suffix in {".cpp", ".cc", ".h", ".mm", ".txt"}:
                    self.assertNotRegex(
                        source.read_text(encoding="utf-8"),
                        r"(?m)^\s*(?:#\s*include\s*[<\"]Q[A-Zt]|find_package\(\s*(?:Qt[56]?|Slint)\b)",
                    )

    def test_navigation_points_to_checked_in_sources(self) -> None:
        pages = [
            ROOT / "docs/README.md",
            ROOT / "tests/README.md",
            ROOT / "benchmarks/README.md",
            *(ROOT / "docs/testing").glob("*.md"),
            *(ROOT / "docs/benchmarks").glob("*.md"),
        ]
        for page in pages:
            for link in re.findall(
                r"\]\(([^)\n ]+)\)", page.read_text(encoding="utf-8")
            ):
                if "://" in link or link.startswith("#"):
                    continue
                self.assertTrue(
                    (page.parent / link.split("#", 1)[0]).exists(),
                    f"{page.relative_to(ROOT)} links to {link}",
                )
