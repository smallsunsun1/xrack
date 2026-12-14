#!/usr/bin/env python3
"""Export first-party C/C++ and Objective-C compile actions."""

from __future__ import annotations

import argparse
import json
import os
from pathlib import Path
import subprocess
from functools import cache
from typing import Any


ROOT = Path(__file__).resolve().parents[2]
MLIR_TARGETS = "//mlir/..."
MEDIA_TARGETS = ("//crates/xrack-media:audio_device", "//crates/xrack-media:native_payload")
SUFFIXES = {".c", ".cc", ".cpp", ".cxx", ".C", ".m", ".mm"}


def bazel(*args):
    return subprocess.check_output(["bazel", *args], cwd=ROOT, text=True)


def expand_arguments(action):
    response_files = {
        file["execPath"]: file["arguments"] for file in action.get("paramFiles", [])
    }
    return [
        value
        for arg in action["arguments"]
        for value in (
            response_files.get(arg[1:], [arg]) if arg.startswith("@") else [arg]
        )
    ]


@cache
def xcode_developer_dir(execution_root: Path, version: str | None) -> str:
    if version:
        # Bazel can use its bundled locator without materializing a separate
        # xcode-locator-bin repository in the action's execution root.
        locators = sorted((execution_root / "external").glob("*/xcode-locator-bin"))
        locators.append(execution_root.parents[1] / "install/xcode-locator")
        for locator in locators:
            if not locator.is_file() or not os.access(locator, os.X_OK):
                continue
            locations = subprocess.check_output([str(locator), "-v"], text=True)
            for line in locations.splitlines():
                fields = line.split(":", maxsplit=2)
                if len(fields) == 3 and version in [fields[0], *fields[1].split(",")]:
                    return fields[2]
        raise SystemExit(f"Bazel's Xcode locator did not find Xcode {version}.")
    return (
        os.environ.get("DEVELOPER_DIR")
        or subprocess.check_output(["/usr/bin/xcode-select", "-p"], text=True).strip()
    )


def macos_driver(
    args: list[str], action: dict[str, Any], execution_root: Path
) -> list[str]:
    if Path(args[0]).name not in {"wrapped_clang", "wrapped_clang_pp"}:
        return args
    env = {item["key"]: item["value"] for item in action["environmentVariables"]}
    developer_dir = env.get("DEVELOPER_DIR") or xcode_developer_dir(
        execution_root, env.get("XCODE_VERSION_OVERRIDE")
    )
    xcrun_env = {**os.environ, "DEVELOPER_DIR": developer_dir}
    sdk = env.get("APPLE_SDK_PLATFORM", "macosx").lower() + env.get(
        "APPLE_SDK_VERSION_OVERRIDE", ""
    )
    sdk_root = (
        env.get("SDKROOT")
        or subprocess.check_output(
            ["/usr/bin/xcrun", "--sdk", sdk, "--show-sdk-path"],
            env=xcrun_env,
            text=True,
        ).strip()
    )
    replacements = {
        "__BAZEL_XCODE_SDKROOT__": sdk_root,
        "__BAZEL_XCODE_DEVELOPER_DIR__": developer_dir,
        "__BAZEL_EXECUTION_ROOT__": str(execution_root),
    }
    for i, arg in enumerate(args):
        for old, new in replacements.items():
            arg = arg.replace(old, new)
        args[i] = arg
    driver = "clang++" if Path(args[0]).name == "wrapped_clang_pp" else "clang"
    args[0] = subprocess.check_output(
        ["/usr/bin/xcrun", "--find", driver],
        env=xcrun_env,
        text=True,
    ).strip()
    return args


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument(
        "--append-target",
        action="append",
        metavar="LABEL",
        help="Update entries for this target while retaining the existing database",
    )
    parser.add_argument(
        "--config",
        action="append",
        metavar="NAME",
        help="Build with a Bazel configuration",
    )
    options = parser.parse_args()
    targets = options.append_target or (MLIR_TARGETS, *MEDIA_TARGETS)
    config = [f"--config={name}" for name in options.config or []]
    if not options.append_target and not config:
        config.append("--config=media")
    subprocess.run(["bazel", "build", *config, *targets], cwd=ROOT, check=True)
    execution_root = Path(bazel("info", "execution_root").strip())
    query = f'mnemonic("CppCompile|ObjcCompile", deps({" + ".join(targets)}))'
    graph = json.loads(bazel("aquery", *config, query, "--output=jsonproto", "--include_param_files"))
    commands = {}
    for action in graph.get("actions", []):
        args = expand_arguments(action)
        sources = [
            arg for arg in args[1:]
            if not arg.startswith("-") and Path(arg).suffix in SUFFIXES
            and (execution_root / arg).is_file()
        ]
        if not sources:
            continue
        source = (execution_root / sources[-1]).resolve()
        if not source.is_relative_to(ROOT) and not sources[-1].startswith("bazel-out/"):
            continue
        args = macos_driver(args, action, execution_root)
        commands[str(source)] = {
            "directory": str(execution_root),
            "file": str(source),
            "arguments": args,
        }
    if not commands:
        raise SystemExit("Bazel did not report any XRack C/C++ compile actions")
    result = ROOT / "compile_commands.json"
    if options.append_target and result.exists():
        previous = {entry["file"]: entry for entry in json.loads(result.read_text())}
        previous.update(commands)
        commands = previous
    temporary = result.with_suffix(".json.tmp")
    temporary.write_text(json.dumps([commands[key] for key in sorted(commands)], indent=2) + "\n")
    temporary.replace(result)
    print(f"Wrote {len(commands)} compile commands to {result}")


if __name__ == "__main__":
    main()
