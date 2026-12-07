"""Create a separate Bazel application that uses this XRack checkout."""

from __future__ import annotations

import argparse
import json
import shutil
from pathlib import Path

SOURCE = Path(__file__).resolve().parent.parent
TEMPLATE = SOURCE / "tools" / "mobile_app_template"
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


def initialize(destination: Path, *, media: bool = False) -> None:
    destination.mkdir(parents=True, exist_ok=False)
    shutil.copyfile(TEMPLATE / ".gitignore.in", destination / ".gitignore")
    build = (TEMPLATE / "BUILD.bazel.in").read_text(encoding="utf-8")
    bazelrc = (TEMPLATE / ".bazelrc.in").read_text(encoding="utf-8")
    media_options = ""
    if media:
        media_options = (
            '    android_permissions = ["android.permission.INTERNET"],\n'
            '    compile_data = ["sample.mp4"],\n'
        )
        bazelrc += "\nbuild --config=mobile-media\n"
        shutil.copyfile(TEMPLATE / "media_main.rs.in", destination / "main.rs")
        shutil.copyfile(SOURCE / "examples/video/mobile.xr", destination / "main.xr")
        shutil.copyfile(
            SOURCE / "crates/xrack-media/tests/sync.mp4", destination / "sample.mp4"
        )
    else:
        for name in ("main.rs", "main.xr"):
            shutil.copyfile(TEMPLATE / (name + ".in"), destination / name)
    (destination / "BUILD.bazel").write_text(
        build.replace("@APP_MEDIA_OPTIONS@\n", media_options), encoding="utf-8"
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
    parser.add_argument(
        "--media", action="store_true", help="start with the mobile MediaPlayer example"
    )
    args = parser.parse_args()
    destination = args.directory.expanduser().resolve()
    try:
        initialize(destination, media=args.media)
    except OSError as error:
        parser.exit(1, f"{error}\n")
    print(destination)


if __name__ == "__main__":
    main()
