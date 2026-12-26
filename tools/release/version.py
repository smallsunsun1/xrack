#!/usr/bin/env python3
"""Synchronize stable XRack release inputs without touching third-party versions."""

import argparse
import json
import os
from pathlib import Path
import re
import subprocess
import tomllib

from compiler_bundles import ROOT, workspace_version
from publish_crates import BOOTSTRAP_CRATES

VERSION = r"(?:0|[1-9]\d*)\.(?:0|[1-9]\d*)\.(?:0|[1-9]\d*)"
VSCODE = "crates/xrack-lsp/vscode"
# These separate workspaces resolve XRack through local paths.
CARGO_LOCKS = (
    Path("Cargo.lock"),
    Path("examples/emberwatch/Cargo.lock"),
    Path("examples/game-plugin/Cargo.lock"),
    Path("benchmarks/runtime/bevy/Cargo.lock"),
)
# Match release fields, not example application versions or historical notes.
DEPENDENCY = r'(?m)^xrack(?:c)?(?:-[\w-]+)?\s*=\s*(?:\{[^}\n]*?\bversion\s*=\s*)?"=?'
BAZEL = r'(?m)^\s*version\s*=\s*"'
DOCS = r'(?:xrack(?:-build|-testing)? = (?:\{ version = )?"=|--version |^version=|dev\.xrack\.\w+ |xrack-|XRack |(?:such as \x60|git tag -a |git push origin )v|These instructions use XRack \x60)'


def patterns(root: Path) -> dict[Path, list[str]]:
    rules: dict[Path, list[str]] = {}

    def add(path: str, prefix: str) -> None:
        rules.setdefault(root / path, []).append(prefix)

    add("Cargo.toml", r'(?m)^\[workspace\.package\]\s+version = "')
    add("MODULE.bazel", r'module\(name = "xrack", version = "')
    add("bindings/python/BUILD.bazel", BAZEL)
    add(
        "crates/xrack-game-editor/app/package_macos.sh",
        r"<key>CFBundleShortVersionString</key><string>",
    )
    # These two launchers participate in the Studio host protocol.
    for launcher in ("game-editor", "ironwood"):
        add(f"examples/{launcher}/BUILD.bazel", BAZEL)
    add(f"{VSCODE}/package.json", r'(?m)^  "version": "')
    add(f"{VSCODE}/package-lock.json", r'(?m)^  "version": "')
    add(
        f"{VSCODE}/package-lock.json",
        r'(?m)^    "": \{\s+"name": "xrack",\s+"version": "',
    )
    add("templates/python/requirements.txt", r"^xrack==")
    add("docs/release.md", r"(?m)^## XRack ")
    add("docs/release.md", r"(?:version\.py set |check --tag v|check-tag v)")
    for glob in (
        "Cargo.toml",
        "crates/*/Cargo.toml",
        "bundles/*/*/Cargo.toml",
        "examples/*/Cargo.toml",
        "examples/game-plugin/*/Cargo.toml",
        "templates/*/Cargo.toml",
    ):
        for file in sorted(root.glob(glob)):
            text = file.read_text(encoding="utf-8")
            if re.search(DEPENDENCY, text):
                add(str(file.relative_to(root)), DEPENDENCY)
    for app in ("desktop-notes", "inspection-workbench", "cargo-consumer"):
        add(f"examples/{app}/Cargo.toml", r'(?m)^version = "')
    for file in sorted(root.glob("crates/*/BUILD.bazel")):
        if re.search(BAZEL, file.read_text(encoding="utf-8")):
            add(str(file.relative_to(root)), BAZEL)
    for path in (
        "README.md",
        "docs/cargo.md",
        "docs/testing/README.md",
        "docs/mobile-sdk.md",
        "bindings/python/README.md",
        f"{VSCODE}/README.md",
        "examples/desktop-notes/README.md",
        "examples/inspection-workbench/README.md",
    ):
        add(path, "(?m)" + DOCS)
    for file in sorted(root.glob("examples/mobile-*/README.md")):
        if re.search(r"--version " + VERSION, file.read_text(encoding="utf-8")):
            add(str(file.relative_to(root)), r"--version ")
    return rules


def updates(root: Path, version: str) -> dict[Path, str]:
    changes: dict[Path, str] = {}
    for path, rules in patterns(root).items():
        original = text = path.read_bytes().decode("utf-8")
        for prefix in rules:
            text, count = re.subn(
                prefix + "(" + VERSION + r")(?![\d.])",
                lambda m: m.group()[: m.start(1) - m.start()] + version,
                text,
            )
            if not count:
                raise ValueError(
                    f"{path.relative_to(root)}: missing stable release field"
                )
        if text != original:
            changes[path] = text
    return changes


def lock_errors(root: Path, version: str) -> list[str]:
    errors = []
    for lock in CARGO_LOCKS:
        cargo = tomllib.loads((root / lock).read_text(encoding="utf-8"))
        for package in cargo["package"]:
            if (
                "source" not in package
                and package["name"].startswith("xrack")
                and package["version"] != version
            ):
                errors.append(
                    f"{lock.as_posix()}: {package['name']} {package['version']}"
                )
    bazel = json.loads((root / "Cargo.Bazel.lock").read_text(encoding="utf-8"))
    for key in bazel["workspace_members"]:
        if key.startswith("xrack") and not key.endswith(f" {version}"):
            errors.append(f"Cargo.Bazel.lock: {key}")
    return errors


def main() -> None:
    cli = argparse.ArgumentParser(description=__doc__)
    commands = cli.add_subparsers(dest="command", required=True)
    commands.add_parser("check").add_argument("--tag")
    commands.add_parser("set").add_argument("version")
    package = commands.add_parser(
        "package", help="verify the source-only bootstrap set"
    )
    package.add_argument("--allow-dirty", action="store_true")
    package.add_argument(
        "--no-verify",
        action="store_true",
        help="skip compilation in a local archive check",
    )
    args = cli.parse_args()
    version = args.version if args.command == "set" else workspace_version()
    if not re.fullmatch(VERSION, version):
        cli.error("expected a stable version such as 0.15.0")
    if args.command == "check" and args.tag and args.tag != f"v{version}":
        cli.error(f"{args.tag} does not match workspace version {version}")
    changes = updates(ROOT, version)
    if args.command == "set":
        for path, text in changes.items():
            path.write_bytes(text.encode("utf-8"))
        for lock in CARGO_LOCKS:
            subprocess.run(
                ["cargo", "update", "--workspace"], cwd=ROOT / lock.parent, check=True
            )
        env = dict(
            os.environ, CARGO_BAZEL_REPIN="workspace", CARGO_BAZEL_REPIN_ONLY="crates"
        )
        subprocess.run(
            [
                "bazel",
                "query",
                "--lockfile_mode=update",
                "--repo_env=CARGO_BAZEL_ISOLATED=false",
                # The root version also affects the local Python tool extension.
                "@crates//:tokio + @xrack_python_tools//tools/ruff",
            ],
            cwd=ROOT,
            env=env,
            check=True,
        )
        changes = updates(ROOT, version)
    errors = [str(p.relative_to(ROOT)) for p in changes] + lock_errors(ROOT, version)
    if errors:
        cli.error(f"expected {version} throughout the release:\n" + "\n".join(errors))
    print(f"XRack {version} release inputs agree", flush=True)
    if args.command == "package":
        command = ["cargo", "package", "--locked"]
        if args.allow_dirty:
            command.append("--allow-dirty")
        if args.no_verify:
            command.append("--no-verify")
        for name in BOOTSTRAP_CRATES:
            command.extend(["-p", name])
        subprocess.run(command, cwd=ROOT, check=True)


if __name__ == "__main__":
    main()
