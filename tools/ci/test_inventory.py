#!/usr/bin/env python3
"""Check direct membership of every first-party Bazel test, including manual tests."""

from __future__ import annotations

from collections import defaultdict
from collections.abc import Iterable
from pathlib import Path
import subprocess
import sys
import xml.etree.ElementTree as ET

ROOT = Path(__file__).resolve().parents[2]
QUERY = 'kind(".*_test rule", //...) union kind("test_suite rule", //tests:*)'
# Suites exercised outside the ordinary host job. Keep the reason visible.
SPECIAL = {
    "device": "iOS simulator or Android device, explicit device run",
    "desktop_manual": "interactive Python host and native windows",
    "packaging": "release and VSIX jobs run these targets separately",
    "performance": "macOS runs CPU cases and builds the hardware-only harnesses",
}


def bazel_test_roots(root: Path) -> set[str]:
    """Bazel-only test crates live below Cargo's automatic test entry points."""
    return {
        f"//{source.parents[2].relative_to(root).as_posix()}:tests/bazel/{source.name}"
        for source in root.glob("crates/*/tests/bazel/*.rs")
    }


def audit(data: bytes, workflow: str, roots: Iterable[str] = ()) -> list[str]:
    missing = set(roots)
    groups: dict[str, list[str]] = defaultdict(list)
    tests: set[str] = set()
    errors: list[str] = []
    labels = set(
        " ".join(line.partition("#")[0] for line in workflow.splitlines()).split()
    )
    for rule in ET.fromstring(data).findall("rule"):
        label = rule.attrib["name"]
        if rule.attrib["class"] != "test_suite":
            tests.add(label)
            # A source may build both live and generated tests. Merely adding
            # it to another rule's data or support files does not execute it.
            missing.difference_update(
                item.attrib["value"]
                for item in rule.findall("./label[@name='crate_root']")
            )
            continue
        if not label.startswith("//tests:ci_"):
            continue
        name = label.removeprefix("//tests:ci_")
        members = rule.findall("./list[@name='tests']/label")
        if not members:
            errors.append(f"{label} must list explicit test targets")
        if name not in SPECIAL and label not in labels:
            errors.append(f"{label} has no CI job or documented exception")
        for member in members:
            target = member.attrib["value"]
            groups[target].append(name)
            if name in ("packaging", "performance") and target not in labels:
                errors.append(f"{target} must be listed directly in its workflow")

    errors.extend(
        f"{source} needs a Bazel test crate_root" for source in sorted(missing)
    )
    if not tests:
        errors.append("no tests discovered")
    for key in sorted(tests | groups.keys()):
        if key not in tests:
            errors.append(f"{key} is not a first-party leaf test")
        elif key not in groups:
            errors.append(f"{key} needs a suite in tests/ci_suites.bzl")
        elif len(groups[key]) != 1:
            errors.append(f"{key} belongs to multiple suites: {groups[key]}")
    return errors


def main() -> int:
    data = subprocess.check_output(
        [
            "bazel",
            "query",
            "--lockfile_mode=off",
            "--output=xml",
            "--noimplicit_deps",
            "--notool_deps",
            QUERY,
        ],
        cwd=ROOT,
    )
    workflow = "\n".join(
        (ROOT / ".github/workflows" / filename).read_text(encoding="utf-8")
        for filename in ("ci.yml", "ci-host.yml", "build-python.yml")
    )
    errors = audit(data, workflow, bazel_test_roots(ROOT))
    if errors:
        print("\n".join(errors), file=sys.stderr)
        return 1
    total = sum(
        r.attrib["class"] != "test_suite" for r in ET.fromstring(data).findall("rule")
    )
    print(f"Classified {total} test targets with no duplicates")
    return 0


if __name__ == "__main__":
    sys.exit(main())
