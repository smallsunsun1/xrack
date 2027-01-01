#!/usr/bin/env python3
"""Check Rust module layout and dependencies between engine layers."""

import os
from pathlib import Path
import subprocess
import sys
import tomllib

ROOT = Path(__file__).resolve().parents[2]
DRIVER = "//crates/xrack-compiler:xrack_codegen_driver"
CORE = "//crates/xrack-core:xrack_core"
RUNTIME = "//crates/xrack-runtime:xrack_runtime"
SYNTAX = "//crates/xrack-syntax:xrack_syntax"
ECS = "//crates/xrack-ecs:xrack_ecs"
GAME = "//crates/xrack-game:xrack_game"
GAME_EDITOR = "//crates/xrack-game-editor:xrack_game_editor"
STUDIO = "//crates/xrack-game-editor:desktop"
STUDIO_UI = "//crates/xrack-game-editor:studio_ui"
FORBIDDEN = {
    ECS: [SYNTAX, RUNTIME, GAME],
    "//examples/game-editor:rotor": [GAME_EDITOR, STUDIO, STUDIO_UI],
    GAME: [
        GAME_EDITOR,
        STUDIO,
        "//crates/xrack-renderer-wgpu:xrack_renderer_wgpu",
        "//crates/xrack-platform-winit:xrack_platform_winit",
    ],
    "//examples/ironwood:simulate_core": [
        GAME_EDITOR,
        "//crates/xrack-game-editor:headless",
        GAME,  # This variant includes the Studio protocol.
        "//crates/xrack-assets:xrack_assets",
        "//crates/xrack-compiler:xrack_compiler",
        "//crates/xrack-interpreter:xrack_interpreter",
        "//crates/xrack-mlir:xrack_mlir",
        "//crates/xrack-platform-winit:xrack_platform_winit",
        "//crates/xrack-renderer-wgpu:xrack_renderer_wgpu",
    ],
    "//crates/xrack-assets:project_reader": [
        RUNTIME,
        GAME,
        GAME_EDITOR,
        "//crates/xrack-assets:xrack_assets",
        "//crates/xrack-mlir:xrack_mlir",
        "//crates/xrack-renderer-wgpu:xrack_renderer_wgpu",
    ],
    "//examples/ironwood:simulate": [
        "//examples/ironwood:ironwood_ui",
        "//examples/ironwood:ironwood_ui_live",
        "//crates/xrack-platform-winit:xrack_platform_winit",
        "//crates/xrack-renderer-wgpu:xrack_renderer_wgpu",
    ],
    CORE: [SYNTAX, RUNTIME],
    "//tests:table_workload_ui": [
        "//crates/xrack-mlir:xrack_mlir",
        "//crates/xrack-interpreter:xrack_interpreter",
        "//crates/xrack-testing:xrack_testing",
    ],
    RUNTIME: [
        ECS,
        GAME,
        "//crates/xrack-mlir:xrack_mlir",
        "//crates/xrack-parser:xrack_parser",
    ],
    DRIVER: [
        RUNTIME,
        GAME,
        ECS,
        "//crates/xrack-testing:xrack_testing",
        "//crates/xrack-interpreter:xrack_interpreter",
        "//crates/xrack-layout:xrack_layout",
        "//crates/xrack-platform-winit:xrack_platform_winit",
        "//crates/xrack-renderer-wgpu:xrack_renderer_wgpu",
    ],
}


def module_layout(sources: set[Path]) -> list[str]:
    """Check source paths only. Asset directories and standalone leaves are fine."""
    parents = {p.parent for p in sources}
    parents.update(p.parent.parent for p in sources if p.name == "mod.rs")
    return [
        f"Move {source.as_posix()} to {source.with_suffix('').as_posix()}/mod.rs"
        for source in sorted(sources)
        if source.name not in ("main.rs", "lib.rs", "build.rs", "mod.rs")
        and source.with_suffix("") in parents
    ]


def rust_sources() -> set[Path]:
    paths = subprocess.check_output(
        [
            "git",
            "ls-files",
            "-z",
            "--cached",
            "--others",
            "--exclude-standard",
            "--",
            "*.rs",
        ],
        cwd=ROOT,
    )
    files = (Path(os.fsdecode(name)) for name in paths.split(b"\0") if name)
    return {path for path in files if (ROOT / path).is_file()}


def violations() -> list[str]:
    # Check all first-party select arms without loading optional third-party SDKs.
    sys.path.insert(0, str(ROOT / "tools" / "dev"))
    from target_graph import TargetGraph

    graph = TargetGraph.load(ROOT, include_tools=False)
    bad: list[str] = []
    for source, blocked in FORBIDDEN.items():
        for target in sorted(graph.dependencies(source).intersection(blocked)):
            bad.append(f"{source} -> {target}")
    # The desktop facade uses select() for optional media backends. Check
    # its default configuration without loading every platform's SDK.
    desktop = subprocess.check_output(
        [
            "bazel",
            "cquery",
            "--lockfile_mode=off",
            "--noimplicit_deps",
            'filter("rapier3d|^//crates/xrack-runtime:src/'
            "((world|native|node|component|controls|views|items|scene3d/physics)/"
            "|(lib|value|input/document/editor|host/image_playback|scene3d/hierarchy/mod)[.]rs$)"
            "|^//crates/xrack-(assets:src/(live|pool|native/archive/reader)"
            '|scene-import:src/(host|library)|resources:src/lightmap_bake)[.]rs$", '
            f"deps({DRIVER})) union "
            'filter("^//crates/xrack-(ecs|game|macros|game-editor):", deps(//crates/xrack:xrack))'
            ' union filter("^//crates/xrack-game-editor:(desktop|studio_ui|connected_ui)$",'
            f" deps({GAME_EDITOR}) union deps(//examples/ironwood:game_host))",
        ],
        text=True,
        cwd=ROOT,
    )
    bad.extend(desktop.splitlines())
    manifest = ROOT / "crates/xrack-core/Cargo.toml"
    core = tomllib.loads(manifest.read_text(encoding="utf-8"))
    for key in ("dependencies", "build-dependencies"):
        for name, dep in core.get(key, {}).items():
            package = dep.get("package", name) if isinstance(dep, dict) else name
            if package.startswith("xrack-"):
                bad.append(f"xrack-core -> {package} (Cargo {key})")
    facade = tomllib.loads(
        (ROOT / "crates/xrack/Cargo.toml").read_text(encoding="utf-8")
    )
    for name in ("xrack-ecs", "xrack-game"):
        if not facade["dependencies"][name].get("optional"):
            bad.append(f"xrack -> {name} (non-optional Cargo dependency)")
    game_editor = tomllib.loads(
        (ROOT / "crates/xrack-game-editor/Cargo.toml").read_text(encoding="utf-8")
    )
    if "desktop" in game_editor["features"].get("default", []):
        bad.append("xrack-game-editor -> desktop UI enabled by default")
    return bad


if __name__ == "__main__":
    layout = module_layout(rust_sources())
    if layout:
        sys.exit("\n".join(layout))
    bad = violations()
    if bad:
        sys.exit(
            "Forbidden dependency in core, runtime, game or generation driver: "
            + ", ".join(bad)
        )
    print(
        "Checked Rust module layout and core, runtime, game and code generation dependencies"
    )
