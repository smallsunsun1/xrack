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


def initialize(destination: Path) -> None:
    destination.mkdir(parents=True, exist_ok=False)
    for name in ("BUILD.bazel", "main.rs", "main.xr", ".bazelrc", ".gitignore"):
        shutil.copyfile(TEMPLATE / (name + ".in"), destination / name)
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


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("directory", type=Path, help="path to a new project directory")
    args = parser.parse_args()
    destination = args.directory.expanduser().resolve()
    try:
        initialize(destination)
    except OSError as error:
        parser.exit(1, f"{error}\n")
    print(destination)


if __name__ == "__main__":
    main()
