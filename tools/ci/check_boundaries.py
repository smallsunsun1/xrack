#!/usr/bin/env python3
"""Report paths which pull execution and UI tests into normal code generation."""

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
FORBIDDEN = {
    ECS: [SYNTAX, RUNTIME, GAME],
    GAME: [
        "//crates/xrack-renderer-wgpu:xrack_renderer_wgpu",
        "//crates/xrack-platform-winit:xrack_platform_winit",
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
        "//crates/xrack-testing:xrack_testing",
        "//crates/xrack-interpreter:xrack_interpreter",
        "//crates/xrack-layout:xrack_layout",
        "//crates/xrack-platform-winit:xrack_platform_winit",
        "//crates/xrack-renderer-wgpu:xrack_renderer_wgpu",
    ],
}


def violations() -> list[str]:
    query = " union ".join(
        f"(deps({source}) intersect set({' '.join(blocked)}))"
        for source, blocked in FORBIDDEN.items()
    )
    output = subprocess.check_output(
        [
            "bazel",
            "query",
            "--lockfile_mode=update",
            "--noimplicit_deps",
            "--notool_deps",
            query,
        ],
        text=True,
        cwd=ROOT,
    )
    bad = output.splitlines()
    # The desktop facade uses select() for optional media backends. Check
    # its default configuration without loading every platform's SDK.
    desktop = subprocess.check_output(
        [
            "bazel",
            "cquery",
            "--lockfile_mode=update",
            "--noimplicit_deps",
            'filter("^//crates/xrack-(ecs|game|macros):", deps(//crates/xrack:xrack))',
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
    return bad


if __name__ == "__main__":
    bad = violations()
    if bad:
        sys.exit(
            "Forbidden dependency in core, runtime, game or generation driver: "
            + ", ".join(bad)
        )
    print("Checked core, runtime, game and code generation dependencies")
