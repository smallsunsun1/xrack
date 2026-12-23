"""Generate framework contributions and explain the checks for a local diff."""

import argparse
import os
from pathlib import Path
import re
import shlex
import subprocess
import sys

from scaffold import generate
from target_graph import TargetGraph

PARITY = "//tests:interpreter_parity_test"
COMPILER = "//tests:compiler_test"
INTERACTION = "//tests:ui_interaction_test"
FILECHECK = "//tests:mlir_filecheck_test"
QUERIES = "//tests:game_queries_test"
LSP = "//crates/xrack-lsp:xrack_lsp_test"
LAYOUT = "//crates/xrack-layout:layout_test"
PREVIEW = "//crates/xrack-preview:preview_test"
NATIVE = "//crates/xrack-platform-winit:async_test"
RULES: tuple[tuple[str, tuple[str, ...]], ...] = (
    ("crates/xrack-(syntax|ir|parser)/|grammar/", (COMPILER, LSP, PARITY)),
    ("crates/xrack-lsp/", (LSP,)),
    ("crates/xrack-(codegen|resources|compiler)/", (COMPILER, PARITY)),
    (
        "crates/xrack-interpreter/",
        ("//crates/xrack-interpreter:interpreter_test", PARITY),
    ),
    ("crates/xrack-runtime/", ("//crates/xrack-runtime:property_test", PARITY)),
    ("crates/xrack-layout/", (LAYOUT, INTERACTION, PARITY, PREVIEW, NATIVE)),
    (
        "crates/xrack-testing/",
        ("//crates/xrack-testing:lifecycle_test", INTERACTION, PARITY),
    ),
    ("crates/xrack-renderer-wgpu/", (PREVIEW, INTERACTION)),
    ("crates/xrack-platform-winit/", (NATIVE,)),
    ("crates/xrack-preview/", (PREVIEW,)),
    ("crates/xrack-game/", ("//crates/xrack-game:game_test",)),
    (
        "crates/xrack-game-editor/|examples/game-editor/",
        (
            "//crates/xrack-game-editor:editor_test",
            "//examples/game-editor:studio_test",
        ),
    ),
    (
        "mlir/|crates/xrack-mlir/",
        ("//tests:mlir_pass_test", FILECHECK, QUERIES, PARITY),
    ),
    ("tests/(pass_cases/|mlir_filecheck_test)", (FILECHECK, QUERIES)),
    ("tests/(interpreter_|parity_|contrib_)", (PARITY,)),
    ("tests/compiler_", (COMPILER,)),
    ("tests/ui_interaction_test", (INTERACTION,)),
    ("examples/ios/touch_parity", ("//examples/ios:touch_parity_test",)),
    (
        "examples/agent-workbench/workbench_test",
        ("//examples/agent-workbench:workbench_parity_test",),
    ),
    (
        "examples/mobile-session/library_test",
        ("//examples/mobile-session:library_test",),
    ),
    ("tests/(game_queries|spatial_queries)", (QUERIES,)),
    ("tools/dev/", ("//tools/dev:dev_test",)),
    (r"examples/.*\.xr$", (PARITY,)),
    (r"(MODULE\.bazel|\.bazelrc|bazel/|tests/ci_suites\.bzl)", ("//tests:ci_core",)),
)


def changed(root: Path, base: str) -> list[str]:
    def git(*args: str) -> set[str]:
        return set(
            os.fsdecode(subprocess.check_output(["git", *args], cwd=root)).split("\0")
        ) - {""}

    return sorted(
        git("diff", "--name-only", "--no-renames", "-z", base, "--")
        | git("ls-files", "--others", "--exclude-standard", "-z")
    )


def checks(files: list[str]) -> dict[str, list[str]]:
    reasons: dict[str, list[str]] = {}
    for path in files:
        for pattern, labels in RULES:
            if re.match(pattern, path):
                for label in labels:
                    reasons.setdefault(label, []).append(path)
    return reasons


def graph_tests(root: Path, files: list[str]) -> list[str]:
    return TargetGraph.load(root, include_tools=True).affected_tests(root, files)


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    sub = parser.add_subparsers(dest="command", required=True)
    new = sub.add_parser("new", help="Generate a tested starter in this checkout")
    new.add_argument("kind", choices=["control", "pass", "game-system", "builtin"])
    new.add_argument("name")
    new.add_argument("--dry-run", action="store_true")
    check = sub.add_parser("check", help="Explain or run affected Bazel tests")
    check.add_argument("--changed", action="store_true", required=True)
    check.add_argument("--base", default="HEAD", help="Git revision to compare against")
    check.add_argument(
        "--graph",
        action="store_true",
        help="Also include non-manual reverse test dependencies",
    )
    check.add_argument("--run", action="store_true", help="Execute the listed targets")
    args = parser.parse_args()
    root = Path(os.environ.get("BUILD_WORKSPACE_DIRECTORY", Path.cwd())).resolve()
    if not (root / "MODULE.bazel").is_file():
        parser.error("Run from the XRack repository root")
    if args.command == "new":
        plan = generate(root, args.kind, args.name)
        if not args.dry_run:
            plan.apply()
        for path in plan.after:
            print(("create" if plan.before[path] is None else "edit"), path)
        print("Next:", plan.verify)
        return 0
    if args.base.startswith("-"):
        parser.error("Expected a Git revision")
    files = changed(root, args.base)
    reasons = checks(files)
    if args.graph:
        for target in graph_tests(root, files):
            reasons.setdefault(target, []).append("Bazel reverse dependency")
    covered = {path for paths in reasons.values() for path in paths}
    for target, paths in sorted(reasons.items()):
        print(f"{target} <- {', '.join(paths)}")
    for path in sorted(set(files) - covered):
        print(f"No focused rule for {path}. Use --graph or review manually.")
    if any(re.match(r"tests/gpu_|crates/xrack-renderer-wgpu/", path) for path in files):
        print(
            "GPU checks require a graphics device. Run bazel test //tests:gpu_test separately."
        )
    if not reasons:
        print("No tests selected.")
        return 1 if args.run and files else 0
    command = ["bazel", "test", *sorted(reasons)]
    print(shlex.join(command), flush=True)
    return subprocess.call(command, cwd=root) if args.run else 0


if __name__ == "__main__":
    try:
        sys.exit(main())
    except (ValueError, OSError, subprocess.CalledProcessError) as error:
        sys.exit(str(error))
