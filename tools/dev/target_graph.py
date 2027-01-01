"""First-party Bazel edges, including aliases, generated files and all select arms."""

from __future__ import annotations

from collections import defaultdict
from pathlib import Path
import subprocess
import xml.etree.ElementTree as ET


def reachable(edges: dict[str, set[str]], roots: set[str]) -> set[str]:
    seen = set(roots)
    pending = list(roots)
    while pending:
        for dep in edges.get(pending.pop(), set()):
            if dep not in seen:
                seen.add(dep)
                pending.append(dep)
    return seen


class TargetGraph:
    def __init__(self, data: bytes) -> None:
        self.inputs: dict[str, set[str]] = defaultdict(set)
        self.tests: set[str] = set()
        for rule in ET.fromstring(data).findall("rule"):
            label = rule.attrib["name"]
            self.inputs[label].update(
                ref.attrib["name"]
                for ref in rule.findall("rule-input")
                if ref.attrib["name"].startswith("//")
            )
            for output in rule.findall("rule-output"):
                self.inputs[output.attrib["name"]].add(label)
            tags = {
                tag.attrib["value"]
                for tag in rule.findall("./list[@name='tags']/string")
            }
            if rule.attrib["class"].endswith("_test") and not tags.intersection(
                {"manual", "requires-gpu"}
            ):
                self.tests.add(label)

    @classmethod
    def load(cls, root: Path, *, include_tools: bool) -> TargetGraph:
        # Query rule metadata without expanding transitive external repositories.
        flags = [] if include_tools else ["--notool_deps"]
        return cls(
            subprocess.check_output(
                [
                    "bazel",
                    "query",
                    "--noshow_progress",
                    "--lockfile_mode=off",
                    "--noimplicit_deps",
                    *flags,
                    "--output=xml",
                    'kind(".* rule", //...)',
                ],
                cwd=root,
            )
        )

    def dependencies(self, label: str) -> set[str]:
        if label not in self.inputs:
            raise ValueError(f"Missing boundary target {label}")
        return reachable(self.inputs, {label})

    def affected_tests(self, root: Path, files: list[str]) -> list[str]:
        dependents: dict[str, set[str]] = defaultdict(set)
        for rule, deps in self.inputs.items():
            for dep in deps:
                dependents[dep].add(rule)
        seeds: set[str] = set()
        for filename in files:
            file = Path(filename)
            for parent in file.parents:
                if not (root / parent / "BUILD.bazel").is_file():
                    continue
                package = "" if parent == Path(".") else parent.as_posix()
                prefix = f"//{package}:"
                label = prefix + file.relative_to(parent).as_posix()
                if label in dependents:
                    seeds.add(label)
                elif file.name == "BUILD.bazel" or (
                    not (root / file).exists() and package
                ):
                    seeds.update(
                        name for name in self.inputs if name.startswith(prefix)
                    )
                elif file.suffix == ".bzl" or file.name.startswith("MODULE.bazel"):
                    # A macro may affect every package. Rule inputs omit load() edges.
                    return sorted(self.tests)
                break
        return sorted(self.tests & reachable(dependents, seeds))
