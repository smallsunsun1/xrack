"""Create a separate Bazel application that uses this XRack checkout."""

from __future__ import annotations

import argparse
import json
import os
import re
import shutil
import tempfile
from dataclasses import dataclass
from pathlib import Path

SOURCE = Path(__file__).resolve().parents[2]
TEMPLATE = SOURCE / "templates/mobile"
TEMPLATES = ("counter", "profile", "permissions", "media", "game")
PATCHES = (
    "llvm_mobile_platforms.patch",
    "bindgen_apple_sdk.patch",
    "bindgen_libclang_runtime.patch",
    "bindgen_toolchain_headers.patch",
    "bindgen_windows_imports.patch",
    "hermetic_android_ndk_repo_cache.patch",
    "rules_android_bundletool_runtime.patch",
    "rules_android_ndk_16k.patch",
    "rules_apple_macos_linking.patch",
    "rules_rust_transitive_crate_patches.patch",
    "rust_llvm_msvc_linker.patch",
)


@dataclass(frozen=True)
class App:
    name: str = "XRack Starter"
    app_id: str = "dev.xrack.starter"
    version: str = "0.1.0"
    build_number: int = 1
    icon: Path = SOURCE / "bazel/mobile/launcher.svg"
    icon_background: str = "#1C1C40"

    def validate(self) -> None:
        if not self.name.strip() or re.search(r"[/\\:\x00-\x1f]", self.name):
            raise ValueError(
                "Use a nonempty display name without path separators or control characters."
            )
        if not re.fullmatch(
            r"[A-Za-z][A-Za-z0-9]*(?:\.[A-Za-z][A-Za-z0-9]*)+", self.app_id
        ):
            raise ValueError(
                "Use a shared reverse-DNS app ID, for example com.example.notes."
            )
        if not re.fullmatch(r"[0-9]+\.[0-9]+\.[0-9]+", self.version):
            raise ValueError("Use a three-part app version, for example 1.0.0.")
        if not 1 <= self.build_number <= 2_100_000_000:
            raise ValueError("Use a build number between 1 and 2100000000.")
        if not re.fullmatch(r"#[0-9a-fA-F]{6}", self.icon_background):
            raise ValueError("Use #RRGGBB for the icon background.")
        if self.icon.suffix.lower() not in (".svg", ".png") or not self.icon.is_file():
            raise ValueError(f"Expected a PNG or SVG icon file at {self.icon}")


def initialize(
    destination: Path,
    *,
    template: str = "counter",
    media: bool = False,
    app: App = App(),
    compiler: Path | None = None,
    audio_bindings: Path | None = None,
    mlir_bindings: Path | None = None,
    game: Path | None = None,
) -> None:
    if media:
        if template != "counter":
            raise ValueError("Choose a single application template.")
        template = "media"
    if template not in TEMPLATES:
        raise ValueError(f"Unknown mobile template: {template}")
    if compiler is not None and (
        not compiler.is_file() or not os.access(compiler, os.X_OK)
    ):
        raise ValueError(f"Expected an executable xrackc at {compiler}")
    if audio_bindings is not None and not audio_bindings.is_file():
        raise ValueError("Missing Bazel-generated audio bindings")
    if mlir_bindings is not None and not mlir_bindings.is_file():
        raise ValueError("Missing Bazel-generated MLIR bindings")
    app.validate()
    if template == "game" or game is not None:
        if compiler is None:
            raise ValueError(
                "Game export requires the host xrackc. Run //tools:new_mobile_app."
            )
        if game is not None and template != "counter":
            raise ValueError("Choose either --game or --template.")
        from game_export import export_game

        scenario = (
            game
            if game is not None
            else SOURCE / "templates/switchyard/switchyard.xrtest"
        )
        if destination.exists() or destination.is_symlink():
            raise FileExistsError(destination)
        destination.parent.mkdir(parents=True, exist_ok=True)
        with tempfile.TemporaryDirectory(dir=destination.parent) as staging:
            project = Path(staging) / "app"
            initialize(
                project,
                app=app,
                compiler=compiler,
                audio_bindings=audio_bindings,
                mlir_bindings=mlir_bindings,
            )
            export_game(
                project,
                scenario,
                compiler.resolve(),
                SOURCE,
                app.name if game is None else None,
            )
            if destination.exists() or destination.is_symlink():
                raise FileExistsError(destination)
            project.rename(destination)
        return
    destination.mkdir(parents=True, exist_ok=False)
    shutil.copyfile(TEMPLATE / ".gitignore.in", destination / ".gitignore")
    if compiler is not None or audio_bindings is not None or mlir_bindings is not None:
        local = destination / ".xrack-tools"
        local.mkdir()
        if compiler is not None:
            shutil.copy(compiler, local / "xrackc")
        if mlir_bindings is not None:
            shutil.copyfile(mlir_bindings, local / "c_bindings.rs")
            shutil.copyfile(SOURCE / "mlir/include/xrack-c/Xrack.h", local / "c_api.h")
            shutil.copyfile(SOURCE / "mlir/BUILD.bazel", local / "mlir-build.txt")
            llvm = [
                line
                for line in (SOURCE / "MODULE.bazel").read_text().splitlines()
                if line.startswith("llvm.version(")
            ]
            (local / "llvm-version.txt").write_text("\n".join(llvm))
        if audio_bindings is not None:
            shutil.copyfile(audio_bindings, local / "audio_bindings.rs")
            shutil.copyfile(
                SOURCE / "crates/xrack-media/audio_device.h", local / "audio_device.h"
            )
    build = (TEMPLATE / "BUILD.bazel.in").read_text(encoding="utf-8")
    bazelrc = (TEMPLATE / ".bazelrc.in").read_text(encoding="utf-8")
    icon = "app-icon" + app.icon.suffix.lower()
    shutil.copyfile(app.icon, destination / icon)
    title = json.dumps(app.name, ensure_ascii=False)
    stem = "main" if template == "counter" else template
    media_options = ""
    capabilities = destination / "capabilities.bzl"
    if template == "permissions":
        sample = SOURCE / "examples/mobile-permissions"
        shutil.copyfile(sample / "capabilities.bzl", capabilities)
        shutil.copyfile(sample / "app.rs", destination / "main.rs")
        ui = (sample / "permissions.xr").read_text(encoding="utf-8")
        ui = ui.replace('"XRack Permissions"', title, 1)
    elif template == "media":
        capabilities.write_text('CAPABILITIES = {"internet": True}\n', encoding="utf-8")
        media_options = '    compile_data = ["sample.mp4"],\n'
        bazelrc += "\nbuild --config=mobile-media\n"
        shutil.copyfile(TEMPLATE / "media_main.rs.in", destination / "main.rs")
        ui = (SOURCE / "examples/video/mobile.xr").read_text(encoding="utf-8")
        ui = ui.replace('"XRack Mobile Video"', title, 1)
        shutil.copyfile(
            SOURCE / "crates/xrack-media/tests/sync.mp4", destination / "sample.mp4"
        )
    else:
        capabilities.write_text(
            "# Shared by the AOT and Live UI packages. Add only the services the app uses.\n"
            "CAPABILITIES = {}\n",
            encoding="utf-8",
        )
        shutil.copyfile(TEMPLATE / f"{stem}.rs.in", destination / "main.rs")
        ui = (TEMPLATE / f"{stem}.xr.in").read_text(encoding="utf-8")
        ui = ui.replace("@APP_NAME@", title)
    shutil.copyfile(TEMPLATE / f"{stem}.xrtest.in", destination / "main.xrtest")
    (destination / "main.xr").write_text(ui, encoding="utf-8")
    fields = {
        "@APP_ID@": json.dumps(app.app_id),
        "@APP_ICON@": json.dumps(icon),
        "@APP_ICON_BACKGROUND@": json.dumps(app.icon_background),
        "@APP_NAME@": title,
        "@APP_VERSION@": json.dumps(app.version),
        "@BUILD_NUMBER@": str(app.build_number),
        "@APP_MEDIA_OPTIONS@\n": media_options,
    }
    (destination / "BUILD.bazel").write_text(
        re.sub(
            "|".join(re.escape(key) for key in fields), lambda m: fields[m[0]], build
        ),
        encoding="utf-8",
    )
    (destination / ".bazelrc").write_text(bazelrc, encoding="utf-8")
    editor = destination / ".vscode"
    editor.mkdir()
    (editor / "tasks.json").write_text(
        json.dumps(editor_tasks(), indent=2) + "\n", encoding="utf-8"
    )
    module = (TEMPLATE / "MODULE.bazel.in").read_text(encoding="utf-8")
    (destination / "MODULE.bazel").write_text(
        module.replace("@XRACK_SOURCE@", json.dumps(str(SOURCE), ensure_ascii=False)),
        encoding="utf-8",
    )
    shutil.copyfile(SOURCE / ".bazelversion", destination / ".bazelversion")
    shutil.copyfile(
        SOURCE / "bazel" / "android_downloads.cfg",
        destination / "android_downloads.cfg",
    )
    patches = destination / "patches"
    patches.mkdir()
    (patches / "BUILD.bazel").write_text(
        'exports_files(glob(["*.patch"]))\n', encoding="utf-8"
    )
    for name in PATCHES:
        shutil.copyfile(SOURCE / "bazel" / name, patches / name)

    bazel = destination / "bazel"
    bazel.mkdir()
    (bazel / "BUILD.bazel").write_text(
        'exports_files(glob(["*.patch"]) + ["media.MODULE.bazel", "media.bazelrc"])\n',
        encoding="utf-8",
    )
    source_bazel = SOURCE / "bazel"
    for path in (
        source_bazel / "media.MODULE.bazel",
        source_bazel / "media.bazelrc",
        *source_bazel.glob("ffmpeg_*.patch"),
        *source_bazel.glob("openssl_*.patch"),
    ):
        shutil.copyfile(path, bazel / path.name)


def editor_tasks() -> dict[str, object]:
    tasks: list[dict[str, object]] = []
    inputs: list[dict[str, str]] = []
    for platform, hint in [
        ("Android", "ADB serial"),
        ("iOS", "Simulator UDID or name"),
    ]:
        target = platform.lower()
        selector = target + "Device"
        inputs.append(
            {
                "id": selector,
                "type": "promptString",
                "description": f"{hint} (leave empty for automatic selection)",
                "default": "",
            }
        )
        for action in ("List devices", "Run", "Watch", "Live UI"):
            flags = (
                ["--list"]
                if action == "List devices"
                else ["--device=${input:" + selector + "}"]
            )
            watching = action in ("Watch", "Live UI")
            if watching:
                flags.append("--live" if action == "Live UI" else "--watch")
            matcher: dict[str, object] = {
                "owner": "xrack-" + target,
                "source": "xrackc",
                "fileLocation": ["relative", "${workspaceFolder}"],
                "pattern": {
                    "regexp": r"^(.+\.xr):(\d+):(\d+): (.+)$",
                    "file": 1,
                    "line": 2,
                    "column": 3,
                    "message": 4,
                },
            }
            if watching:
                matcher["background"] = {
                    "activeOnStart": True,
                    "beginsPattern": r"^Building //",
                    "endsPattern": r"^Watching for changes\.",
                }
            tasks.append(
                {
                    "label": f"XRack {platform}: {action}",
                    "type": "process",
                    "command": "bazel",
                    "args": ["run", "//:" + target, "--", *flags],
                    "options": {"cwd": "${workspaceFolder}"},
                    "problemMatcher": [] if action == "List devices" else [matcher],
                    "isBackground": watching,
                    "presentation": {"panel": "dedicated", "clear": True},
                }
            )
    return {"version": "2.0.0", "tasks": tasks, "inputs": inputs}


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--audio-bindings", type=Path, help=argparse.SUPPRESS)
    parser.add_argument("--mlir-bindings", type=Path, help=argparse.SUPPRESS)
    parser.add_argument("directory", type=Path, help="path to a new project directory")
    parser.add_argument(
        "--compiler",
        type=Path,
        help="copy a matching host xrackc into the project's ignored tools directory",
    )
    parser.add_argument("--name", default=App.name, help="app display name")
    parser.add_argument(
        "--app-id", default=App.app_id, help="Android application ID and iOS bundle ID"
    )
    parser.add_argument(
        "--version", default=App.version, help="app version in major.minor.patch form"
    )
    parser.add_argument("--build-number", type=int, default=App.build_number)
    parser.add_argument(
        "--icon", type=Path, default=App.icon, help="PNG or SVG launcher foreground"
    )
    parser.add_argument(
        "--icon-background", default=App.icon_background, help="solid #RRGGBB color"
    )
    templates = parser.add_mutually_exclusive_group()
    templates.add_argument(
        "--template",
        choices=TEMPLATES,
        default="counter",
        help="start with a counter, profile, permissions, media or a playable game",
    )
    templates.add_argument(
        "--media",
        dest="template",
        action="store_const",
        const="media",
        help="alias for --template media",
    )
    templates.add_argument(
        "--game",
        type=Path,
        help="package a standalone XRack Window from a trusted .xrtest scenario",
    )
    options = vars(parser.parse_args())
    base = Path(os.environ.get("BUILD_WORKING_DIRECTORY", "."))
    destination = (base / options.pop("directory").expanduser()).resolve()
    options["icon"] = base / options["icon"].expanduser()
    compiler = options.pop("compiler")
    audio_bindings = options.pop("audio_bindings")
    mlir_bindings = options.pop("mlir_bindings")
    template = options.pop("template")
    game = options.pop("game")
    try:
        initialize(
            destination,
            template=template,
            game=(base / game.expanduser()) if game is not None else None,
            app=App(**options),
            compiler=compiler,
            audio_bindings=audio_bindings,
            mlir_bindings=mlir_bindings,
        )
    except (OSError, ValueError) as error:
        parser.exit(1, f"{error}\n")
    print(destination)


if __name__ == "__main__":
    main()
