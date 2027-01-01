"""Generate framework contributions and explain the checks for a local diff."""

import argparse
from dataclasses import dataclass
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
Rules = tuple[tuple[str, tuple[str, ...]], ...]
Reasons = dict[str, list[str]]
VSCODE = "//crates/xrack-lsp/vscode:"
RULES: Rules = (
    (r"crates/xrack-ecs/", ("//crates/xrack-ecs:ecs_test",)),
    (r"crates/xrack-macros/", ("//crates/xrack-ecs:ecs_test", COMPILER, PARITY)),
    (
        r"crates/xrack-lsp/vscode/(?:media/)?preview(?:[.-]|$)",
        (
            VSCODE + "preview_test",
            VSCODE + "preview_queue_test",
            VSCODE + "scene_translation_test",
        ),
    ),
    (
        r"crates/xrack-lsp/vscode/(?:media/)?preview-gamepad",
        (VSCODE + "preview_gamepad_test",),
    ),
    (
        r"crates/xrack-lsp/vscode/(?:media/)?scene-translation",
        (VSCODE + "scene_translation_test", VSCODE + "preview_test"),
    ),
    (r"crates/xrack-platform-winit/src/(?:application/|accessibility)", (INTERACTION,)),
    (
        r"crates/xrack-game-editor/(?:src/desktop/|app/|ui/)",
        (
            "//crates/xrack-game-editor:studio_panel_test",
            "//crates/xrack-game-editor:studio_live_test",
        ),
    ),
    (
        r"(?:crates/xrack-game-editor/src/state_channel|examples/game-editor/secure_state_test)",
        ("//examples/game-editor:secure_state_test",),
    ),
    (
        r"examples/agent-workbench/render_test",
        ("//examples/agent-workbench:workbench_parity_test",),
    ),
    (
        r"examples/ironwood/",
        (
            "//examples/ironwood:simulation_test",
            "//examples/ironwood:simulation_parity_test",
            "//examples/ironwood:interaction_test",
        ),
    ),
    (r"templates/", ("//templates:templates_test", "//templates:project_parity_test")),
    (r"tests/mlir/mlir_pass_test", ("//tests:mlir_pass_test", FILECHECK)),
    (r"tests/web/studio\.cjs$", ("//templates:project_parity_test",)),
    (
        r"tools/ci/(?:BUILD\.bazel|function_|README)|\.github/workflows/ci\.yml$",
        ("//tools/ci:function_length_test",),
    ),
    (r"tools/release/test_vscode\.py$", ("//tools:vscode_vsix_test",)),
    (r"docs/ecs\.md$", ("//crates/xrack-ecs:ecs_test",)),
    (
        r"docs/game-workflows\.md$",
        ("//crates/xrack-game:game_test", "//crates/xrack-game-editor:editor_test"),
    ),
    (
        r"(?:(?:AGENTS|CONTRIBUTING)\.md|docs/(?:contributing/.*|development\.md))$",
        ("//tools/dev:dev_test",),
    ),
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
    ("tests/mlir/(cases/|mlir_filecheck_test)", (FILECHECK, QUERIES)),
    ("tests/(ui/parity/|support/parity_)", (PARITY,)),
    ("tests/compiler/", (COMPILER,)),
    (
        "tests/ui/controls/|tests/support/control_matrix",
        ("//tests:control_states_test",),
    ),
    (
        "tests/ui/interaction/|tests/support/table_workload",
        ("//tests:ui_scenario_test",),
    ),
    ("tests/ui/components/loader", ("//tests:loader_test",)),
    ("tests/ui/components/dynamic_children", ("//tests:dynamic_children_test",)),
    (
        "tests/language/",
        (
            "//tests:expressions_test",
            "//tests:dsl_features_test",
            "//tests:enum_payload_test",
            "//tests:signals_test",
            "//tests:property_ownership_test",
        ),
    ),
    (
        "tests/tooling/",
        (
            "//tests:ui_log_test",
            "//tests:ui_motion_timeline_test",
            "//tests:ui_replay_test",
        ),
    ),
    (
        "tests/declarative_ui/",
        (
            "//tests:declarative_ui_cli_test",
            "//tests:declarative_ui_aot_test",
            "//tests:declarative_mobile_aot_test",
            "//tests:declarative_timeline_aot_test",
        ),
    ),
    ("tests/scene3d/spatial_repeat", ("//tests:spatial_repeat_test",)),
    ("tests/mlir/mlir_lsp", ("//tests:mlir_lsp_test",)),
    ("tests/ui/interaction/ui_interaction_test", (INTERACTION,)),
    (
        r"(?:examples/slots/|tests/ui/components/slots_test|crates/xrack-syntax/src/item_schema/parts\.rs$)",
        ("//tests:slots_test",),
    ),
    ("examples/ios/touch_parity", ("//examples/ios:touch_parity_test",)),
    (
        "examples/agent-workbench/workbench_test",
        ("//examples/agent-workbench:workbench_parity_test",),
    ),
    (
        "examples/mobile-session/library_test",
        ("//examples/mobile-session:library_test",),
    ),
    (
        "tests/game/(game_queries|spatial_queries)|tests/support/query_fixtures",
        (QUERIES,),
    ),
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


# GPU suites are recommendations even on a headless checkout. Only an
# explicit --gpu opts into running them. Graph expansion keeps its own policy.
GPU_RULES: Rules = (
    (
        r"(?:tests/rendering/gpu/|tests/support/control_matrix|crates/xrack-renderer-wgpu/)",
        ("//tests:gpu_test",),
    ),
    ("tests/scene3d/wavefront", ("//tests:wavefront_test",)),
    ("tests/scene3d/spatial_3d", ("//tests:spatial_3d_test",)),
    ("tests/support/(projection|city/)", ("//tests:engine_test",)),
    ("tests/support/gpu_readback", ("//tests:gpu_test", "//tests:scene3d_test")),
    ("tests/rendering/damage/|tests/support/paint", ("//tests:window_damage_test",)),
    ("tests/rendering/canvas/", ("//tests:canvas_clear_test",)),
    ("tests/rendering/transforms/", ("//tests:transform2d_test",)),
    (
        r"(?:tests/scene3d/|crates/xrack-(?:renderer-wgpu|runtime)/src/scene3d/)",
        ("//tests:scene3d_test",),
    ),
    (
        r"(?:tests/(?:game/engine_test|rendering/custom/)|crates/xrack-renderer-wgpu/src/scene3d/(?:world/|render_world/|draw/|extensions))",
        ("//tests:custom_render_test", "//tests:engine_test"),
    ),
    (
        r"crates/xrack-renderer-wgpu/src/scene3d/",
        ("//crates/xrack-renderer-wgpu:texture_budget_test",),
    ),
    (
        r"examples/agent-workbench/",
        ("//examples/agent-workbench:workbench_render_test",),
    ),
    (r"examples/ironwood/", ("//examples/ironwood:gpu_test",)),
    (
        r"(?:crates/xrack-game-editor/(?:src/desktop/|ui/)|examples/game-editor/)",
        ("//examples/game-editor:gpu_test",),
    ),
)


def checks(files: list[str], rules: Rules = RULES) -> Reasons:
    reasons: Reasons = {}
    for path in sorted(set(files)):
        labels = {
            label
            for pattern, targets in rules
            if re.match(pattern, path)
            for label in targets
        }
        for label in sorted(labels):
            reasons.setdefault(label, []).append(path)
    return reasons


@dataclass
class CheckPlan:
    tests: Reasons
    gpu: Reasons
    unmatched: list[str]
    check_length: bool

    @classmethod
    def for_files(cls, files: list[str]) -> "CheckPlan":
        tests = checks(files)
        gpu = checks(files, GPU_RULES)
        covered = {
            p for group in (tests, gpu) for paths in group.values() for p in paths
        }
        return cls(
            tests,
            gpu,
            sorted(set(files) - covered),
            any(
                Path(path).suffix
                in {
                    ".rs",
                    ".c",
                    ".cc",
                    ".cpp",
                    ".cxx",
                    ".h",
                    ".hpp",
                    ".hxx",
                    ".py",
                    ".js",
                    ".mjs",
                    ".cjs",
                }
                for path in files
            ),
        )

    def commands(self, include_gpu: bool) -> list[list[str]]:
        commands: list[list[str]] = []
        if self.check_length:
            commands.append(["bazel", "run", "//tools/ci:function_length"])
        if self.tests:
            commands.append(["bazel", "test", *sorted(self.tests)])
        if self.gpu and include_gpu:
            commands.append(["bazel", "test", *sorted(self.gpu)])
        return commands

    def explain(self, include_gpu: bool) -> None:
        for target, paths in sorted(self.tests.items()):
            print(f"{target} <- {', '.join(paths)}")
        for target, paths in sorted(self.gpu.items()):
            print(f"GPU {target} <- {', '.join(paths)}")
        if self.gpu and not include_gpu:
            print("Use --gpu with a graphics adapter, or run separately")
            print(shlex.join(["bazel", "test", *sorted(self.gpu)]))
        for path in self.unmatched:
            print(f"No focused rule for {path}. Use --graph or review manually.")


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
    check.add_argument(
        "--gpu",
        action="store_true",
        help="Include suggested GPU tests in the execution plan",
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
    plan = CheckPlan.for_files(files)
    if args.graph:
        for target in graph_tests(root, files):
            if target not in plan.gpu:
                plan.tests.setdefault(target, []).append("Bazel reverse dependency")
    plan.explain(args.gpu)
    for command in plan.commands(args.gpu):
        print(shlex.join(command), flush=True)
        if args.run:
            status = subprocess.call(command, cwd=root)
            if status:
                return status
    if not plan.tests and not (args.gpu and plan.gpu):
        print("No tests selected.")
        return 1 if args.run and files else 0
    return 0


if __name__ == "__main__":
    try:
        sys.exit(main())
    except (ValueError, OSError, subprocess.CalledProcessError) as error:
        sys.exit(str(error))
