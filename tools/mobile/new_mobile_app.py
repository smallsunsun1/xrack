"""Create a separate Bazel application that uses this XRack checkout."""

from __future__ import annotations

import argparse
import json
import re
import shutil
from dataclasses import dataclass
from pathlib import Path

SOURCE = Path(__file__).resolve().parents[2]
TEMPLATE = Path(__file__).resolve().with_name("templates")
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


def initialize(destination: Path, *, media: bool = False, app: App = App()) -> None:
    app.validate()
    destination.mkdir(parents=True, exist_ok=False)
    shutil.copyfile(TEMPLATE / ".gitignore.in", destination / ".gitignore")
    build = (TEMPLATE / "BUILD.bazel.in").read_text(encoding="utf-8")
    bazelrc = (TEMPLATE / ".bazelrc.in").read_text(encoding="utf-8")
    icon = "app-icon" + app.icon.suffix.lower()
    shutil.copyfile(app.icon, destination / icon)
    title = json.dumps(app.name, ensure_ascii=False)
    media_options = ""
    if media:
        media_options = (
            '    android_permissions = ["android.permission.INTERNET"],\n'
            '    compile_data = ["sample.mp4"],\n'
        )
        bazelrc += "\nbuild --config=mobile-media\n"
        shutil.copyfile(TEMPLATE / "media_main.rs.in", destination / "main.rs")
        ui = (SOURCE / "examples/video/mobile.xr").read_text(encoding="utf-8")
        ui = ui.replace('"XRack Mobile Video"', title, 1)
        shutil.copyfile(
            SOURCE / "crates/xrack-media/tests/sync.mp4", destination / "sample.mp4"
        )
    else:
        shutil.copyfile(TEMPLATE / "main.rs.in", destination / "main.rs")
        ui = (TEMPLATE / "main.xr.in").read_text(encoding="utf-8")
        ui = ui.replace("@APP_NAME@", title)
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


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("directory", type=Path, help="path to a new project directory")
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
    parser.add_argument(
        "--media", action="store_true", help="start with the mobile MediaPlayer example"
    )
    options = vars(parser.parse_args())
    destination = options.pop("directory").expanduser().resolve()
    media = options.pop("media")
    try:
        initialize(destination, media=media, app=App(**options))
    except (OSError, ValueError) as error:
        parser.exit(1, f"{error}\n")
    print(destination)


if __name__ == "__main__":
    main()
