#!/usr/bin/env python3
"""Package a trusted Cargo player using XRack's Kotlin activity and pinned Bazel tools."""

import argparse
import json
import os
from pathlib import Path
import platform
import re
import shutil
import subprocess
import tempfile
import zipfile

ROOT = Path(__file__).resolve().parents[3]
BUILD = """
load("@rules_cc//cc:defs.bzl", "cc_import")
load("@rules_android//android:rules.bzl", "android_application", "android_binary")

cc_import(name = "player", shared_library = "libproject_game.so")
android_binary(
    name = "game",
    manifest = "AndroidManifest.xml",
    manifest_values = {"applicationId": "@APP_ID@", "xrackNativeLibrary": "project_game"},
    tags = ["manual"],
    target_compatible_with = ["@platforms//os:android"],
    deps = [":player", "//platforms/android:native_host"],
)
android_application(
    name = "game_bundle",
    bundle_config_file = "//platforms/android:BundleConfig.pb.json",
    manifest = "AndroidManifest.xml",
    manifest_values = {"applicationId": "@APP_ID@", "xrackNativeLibrary": "project_game"},
    tags = ["manual"],
    target_compatible_with = ["@platforms//os:android"],
    deps = [":player", "//platforms/android:native_host"],
)
"""


def bazel(*args: str) -> str:
    return subprocess.check_output(["bazel", *args], cwd=ROOT, text=True).strip()


def android_tools() -> dict[str, str]:
    host = {"Darwin": "darwin", "Linux": "linux"}[platform.system()]
    label = f"@androidndk//:toolchain_{host}_aarch64-linux-android"
    target = re.search(
        r'\btoolchain = "([^"]+)"', bazel("query", "--output=build", label)
    )
    if target is None:
        raise RuntimeError("Cannot resolve the pinned Android toolchain")
    paths = bazel(
        "cquery", "--config=android", f"deps({target[1]})", "--output=files"
    ).splitlines()
    base = Path(bazel("info", "output_base"))

    def tool(suffix: str) -> str:
        (item,) = [p for p in paths if p.endswith("/bin/" + suffix)]
        binary = base / item
        if not binary.is_file():
            raise RuntimeError(f"Missing Android tool {suffix}")
        return str(binary)

    cc = tool("aarch64-linux-android26-clang")
    return {
        "CC_aarch64_linux_android": cc,
        "CXX_aarch64_linux_android": tool("aarch64-linux-android26-clang++"),
        "AR_aarch64_linux_android": tool("llvm-ar"),
        "CARGO_TARGET_AARCH64_LINUX_ANDROID_LINKER": cc,
    }


def package(library: Path, output: Path, app_id: str, bundle: bool) -> None:
    if not re.fullmatch(r"[a-z][a-z0-9_]*(?:\.[a-z][a-z0-9_]*)+", app_id):
        raise ValueError("Choose a reverse-domain Android application ID")
    if output.exists():
        raise FileExistsError(output)
    meta = json.loads((library / "library.json").read_bytes())
    name = meta["library"]
    if (
        meta["target"] != "aarch64-linux-android"
        or meta["entry"] != "android_main"
        or not re.fullmatch(r"lib[A-Za-z0-9_]+\.so", name)
    ):
        raise ValueError("Expected an arm64 Cargo Android export")
    values = {
        "PACKAGE": app_id,
        "VERSION": "1.0",
        "BUILD_NUMBER": "1",
        "APP_NAME": app_id.rsplit(".", 1)[1],
        "NATIVE_LIBRARY": "project_game",
    }
    text = (ROOT / "bazel/mobile/AndroidManifest.xml.in").read_text()
    text = re.sub(r"@XRACK_([A-Z_]+)@", lambda m: values.get(m[1], ""), text)
    with tempfile.TemporaryDirectory(
        dir=Path(__file__).parent, prefix="cargo_player_"
    ) as tmp:
        stage = Path(tmp).resolve()
        folder = stage.relative_to(ROOT).as_posix()
        (stage / "BUILD.bazel").write_text(BUILD.replace("@APP_ID@", app_id))
        (stage / "AndroidManifest.xml").write_text(text)
        shutil.copyfile(library / name, stage / "libproject_game.so")
        target = f"//{folder}:" + ("game_bundle" if bundle else "game")
        bazel("build", "--config=android", "--jobs=4", target)
        files = bazel(
            "cquery", "--config=android", target, "--output=files"
        ).splitlines()
        suffix = ".aab" if bundle else ".apk"
        (artifact,) = [
            f
            for f in files
            if f.endswith(suffix) and not f.endswith(("-unsigned.apk", "_unsigned.apk"))
        ]
        path = Path(bazel("info", "execution_root")) / artifact
        with zipfile.ZipFile(path) as archive:
            prefix = "base/" if bundle else ""
            if (
                prefix + "lib/arm64-v8a/libproject_game.so" not in archive.namelist()
                or not any(p.endswith("classes.dex") for p in archive.namelist())
            ):
                raise ValueError(
                    "The package is missing the game library or Kotlin host"
                )
        with path.open("rb") as source, output.open("xb") as dest:
            shutil.copyfileobj(source, dest)


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("project", type=Path)
    parser.add_argument("--studio", type=Path, required=True)
    parser.add_argument("--application-id", required=True)
    parser.add_argument("--output", type=Path, required=True)
    parser.add_argument("--trust", action="store_true", required=True)
    parser.add_argument("--release", action="store_true")
    parser.add_argument("--offline", action="store_true")
    parser.add_argument("--locked", action="store_true")
    args = parser.parse_args()
    if args.output.suffix not in {".aab", ".apk"} or args.output.exists():
        parser.error("Specify a new .apk or .aab destination")
    with tempfile.TemporaryDirectory() as tmp:
        export = Path(tmp) / "library"
        cmd = [
            str(args.studio.resolve()),
            "cargo",
            "export",
            str(args.project.resolve()),
            "--trust",
            "--platform",
            "android",
            "--output",
            str(export),
        ]
        for flag in ["offline", "release", "locked"]:
            if getattr(args, flag):
                cmd.append("--" + flag)
        subprocess.run(cmd, env={**os.environ, **android_tools()}, check=True)
        package(export, args.output, args.application_id, args.output.suffix == ".aab")


if __name__ == "__main__":
    main()
