"""Build and snapshot a mobile app from one specific Bazel invocation."""

from __future__ import annotations

import hashlib
import json
import os
from pathlib import Path
import re
import shutil
import subprocess
import sys
import tempfile
import time
from typing import Any, Callable
from urllib.parse import urlsplit
from urllib.request import url2pathname


class RunError(Exception):
    """An actionable build or device diagnostic."""


def target_path(label: str) -> Path:
    match = re.fullmatch(r"//([^:\s]*):([^/:\s]+)", label)
    if not match or "\\" in label or match[2] in {".", "..", "all", "*"}:
        raise RunError(
            f"Expected one application label such as //:android_app, got {label!r}"
        )
    package = match[1]
    if package and any(part in {"", ".", ".."} for part in package.split("/")):
        raise RunError(f"Invalid Bazel package in {label!r}")
    return Path(package) / match[2]


def snapshot_package(report: Path, target: str, output: Path) -> str:
    """Copy only the requested target's default output, even with concurrent builds."""
    name = target_path(target).as_posix() + output.suffix
    groups: dict[str, dict[str, Any]] = {}
    pending: list[str] = []
    with report.open(encoding="utf-8") as stream:
        for line in stream:
            event = json.loads(line)
            key = event.get("id", {})
            if "namedSet" in key:
                groups[key["namedSet"]["id"]] = event["namedSetOfFiles"]
            completion = key.get("targetCompleted", {})
            if completion.get("label") == target and not completion.get("aspect"):
                result = event.get("completed", {})
                if result.get("success"):
                    for group in result.get("outputGroup", []):
                        if group["name"] == "default":
                            pending.extend(
                                entry["id"] for entry in group.get("fileSets", [])
                            )
    visited: set[str] = set()
    packages: set[tuple[str, str]] = set()
    while pending:
        index = pending.pop()
        if index in visited:
            continue
        visited.add(index)
        group = groups.get(index)
        if group is None:
            raise RunError("The Bazel build report has an incomplete output group")
        pending.extend(entry["id"] for entry in group.get("fileSets", []))
        for item in group.get("files", []):
            if item.get("name") == name:
                packages.add((item.get("uri", ""), item.get("digest", "")))
    if len(packages) != 1:
        raise RunError(
            f"Expected one {name} in the default outputs of {target}, found {len(packages)}"
        )
    uri, digest = packages.pop()
    path = urlsplit(uri)
    if (
        path.scheme != "file"
        or path.netloc
        or not re.fullmatch(r"[a-fA-F0-9]{64}", digest)
    ):
        raise RunError(f"Bazel did not report a local file and SHA-256 for {name}")
    shutil.copyfile(Path(url2pathname(path.path)), output)
    with output.open("rb") as stream:
        actual = hashlib.file_digest(stream, "sha256").hexdigest()
    if actual != digest.lower():
        raise RunError(
            f"{name} changed after the build. Run again to deploy a consistent package."
        )
    return actual


def build(
    workspace: Path,
    target: str,
    config: str,
    flags: list[str],
    output: Path,
    bundle: str | None = None,
) -> str:
    report = output.with_suffix(".jsonl")
    bazel = os.environ.get("BAZEL_REAL") or shutil.which("bazel")
    if not bazel:
        raise RunError("The mobile build needs the Bazel launcher on PATH")
    result = subprocess.run(
        [
            bazel,
            "build",
            *flags,
            # The UI archive is identical for both devices. Reuse the host
            # analysis and action cache when both watchers see the same save.
            *([] if output.suffix == ".tar" else ["--config=" + config]),
            "--repo_env=CARGO_BAZEL_ISOLATED=false",
            "--remote_download_outputs=all",
            "--build_event_json_file=" + str(report),
            target,
            *([bundle] if bundle else []),
        ],
        cwd=workspace,
        check=False,
    )
    if result.returncode:
        # Bazel has already printed the source diagnostics. Do not echo
        # user-supplied build flags or transient paths in a second traceback.
        raise RunError(f"Bazel could not build {target} (exit {result.returncode})")
    digest = snapshot_package(report, target, output)
    if bundle:
        snapshot_package(report, bundle, output.with_suffix(".tar"))
    return digest


# Skip generated trees and editor output, including Bazel's convenience links.
_SKIP = {
    ".git",
    ".tools",
    ".xrack-tools",
    ".idea",
    ".vscode",
    "node_modules",
    "target",
    "__pycache__",
}
Stamp = dict[Path, tuple[int, int, int]]


def sources(roots: list[Path], screenshot: Path | None) -> Stamp:
    stamp: Stamp = {}

    def record(path: Path) -> None:
        if (
            path == screenshot
            or path.name
            in {"MODULE.bazel.lock", "rust-project.json", "compile_commands.json"}
            or path.name.endswith(("~", ".swp", ".tmp", ".log"))
        ):
            return
        try:
            info = path.stat()
        except FileNotFoundError:
            return  # atomic saves can rename a file during a scan
        stamp[path] = (info.st_ino, info.st_size, info.st_mtime_ns)

    for root in roots:
        if not root.is_dir():
            record(root)
            continue
        for directory, folders, files in os.walk(root):
            folders[:] = [
                item
                for item in folders
                if item not in _SKIP and not item.startswith("bazel-")
            ]
            for name in files:
                record(Path(directory) / name)
    return stamp


def wait_for_save(read: Callable[[], Stamp], previous: Stamp) -> Stamp:
    while True:
        current = read()
        if current != previous:
            time.sleep(0.25)
            if current == read():
                return current
        time.sleep(0.3)


def native_inputs(stamp: Stamp) -> Stamp:
    return {
        path: value
        for path, value in stamp.items()
        if path.name in {"BUILD", "WORKSPACE", ".bazelrc", ".bazelversion"}
        or path.suffix
        in {
            ".rs",
            ".bzl",
            ".bazel",
            ".toml",
            ".lock",
            ".kt",
            ".swift",
            ".plist",
            ".xml",
            ".c",
            ".cc",
            ".h",
        }
    }


def live_bundle_label(target: str, config: str) -> str:
    package, name = target.split(":")
    prefix = "android_" if config.startswith("android") else "ios_"
    if not name.startswith(prefix) or not name.endswith("_live"):
        raise RunError(f"Expected a mobile live target such as //:{prefix}app_live")
    return f"{package}:{name.removeprefix(prefix)}_bundle"


def run_builds(
    workspace: Path,
    target: str,
    config: str,
    flags: list[str],
    install: Callable[[Path], None],
    watch: list[Path],
    screenshot: Path | None,
    reload_ui: Callable[[Path], None] | None = None,
) -> None:
    def read() -> Stamp:
        return sources(watch, screenshot)

    before = read()
    last_installed = None
    host_sources: Stamp | None = None
    last_bundle = None
    bundle = live_bundle_label(target, config) if reload_ui else None
    while True:
        only_ui = bundle is not None and host_sources == native_inputs(before)
        label = bundle if only_ui and bundle else target
        mode = "on the host" if only_ui else f"with --config={config}"
        print(f"Building {label} {mode}", flush=True)
        try:
            with tempfile.TemporaryDirectory(prefix="xrack-run-") as directory:
                output = Path(directory) / (
                    "app.apk" if config.startswith("android") else "app.ipa"
                )
                if only_ui:
                    output = output.with_suffix(".tar")
                digest = build(
                    workspace, label, config, flags, output, None if only_ui else bundle
                )
                if watch and before != read():
                    print(
                        "Sources changed during the build. Skipping this package.",
                        flush=True,
                    )
                elif bundle and reload_ui and (only_ui or digest == last_installed):
                    payload = output.with_suffix(".tar")
                    with payload.open("rb") as stream:
                        bundle_digest = hashlib.file_digest(
                            stream, "sha256"
                        ).hexdigest()
                    if bundle_digest != last_bundle:
                        reload_ui(payload)
                        last_bundle = bundle_digest
                    else:
                        print("UI bundle unchanged.", flush=True)
                    host_sources = native_inputs(before)
                elif digest == last_installed and not bundle:
                    print("Package unchanged. Keeping the running app.", flush=True)
                else:
                    # If installation succeeds but launch fails, the previous
                    # executable is no longer guaranteed to be on the device.
                    last_installed = None
                    host_sources = None
                    install(output)
                    last_installed = digest
                    if bundle:
                        host_sources = native_inputs(before)
                        with output.with_suffix(".tar").open("rb") as stream:
                            last_bundle = hashlib.file_digest(
                                stream, "sha256"
                            ).hexdigest()
        except (RunError, subprocess.SubprocessError, OSError) as error:
            if not watch:
                raise
            print(f"Run failed: {error}", file=sys.stderr, flush=True)
        if not watch:
            return
        print("Watching for changes. Ctrl+C stops the watcher.", flush=True)
        before = wait_for_save(read, before)
