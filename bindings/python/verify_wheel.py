"""Validate native XRack Python distributions."""

from __future__ import annotations

import argparse
import io
import shutil
import tomllib
import zipfile
from email import policy
from email.parser import BytesParser
from pathlib import Path

PLATFORMS = (
    "macosx_13_0_arm64",
    "manylinux_2_39_aarch64",
    "manylinux_2_39_x86_64",
    "win_amd64",
    "win_arm64",
)
ABI = "cp311-abi3"


def version(manifest: Path) -> str:
    with manifest.open("rb") as source:
        return str(tomllib.load(source)["workspace"]["package"]["version"])


def verify_ui_modules(archive: zipfile.ZipFile, root: Path) -> None:
    sources = {f"xrack/ui/{path.relative_to(root).as_posix()}": path for path in root.rglob("*.xr")}
    if not sources:
        raise ValueError(f"No XRack UI modules found in {root}")
    packaged = [
        name for name in archive.namelist() if name.startswith("xrack/ui/") and name.endswith(".xr")
    ]
    names = set(packaged)
    if len(names) != len(packaged):
        raise ValueError("Duplicate XRack UI module in wheel")
    if names != sources.keys():
        missing = sorted(sources.keys() - names)
        extra = sorted(names - sources.keys())
        raise ValueError(f"XRack UI module mismatch: missing {missing}, unexpected {extra}")
    for name, source in sources.items():
        if archive.read(name) != source.read_bytes():
            raise ValueError(f"Wheel entry {name!r} differs from {source}")


def verify_wheel(wheel: Path, release_version: str, platform: str, manifest: Path) -> None:
    dist_info = f"xrack-{release_version}.dist-info"
    filename_prefix = f"xrack-{release_version}-{ABI}-"
    if not wheel.name.startswith(filename_prefix):
        raise ValueError(f"{wheel.name} does not target {ABI} for XRack {release_version}")
    filename_platforms = wheel.stem.removeprefix(filename_prefix).split(".")
    if platform not in filename_platforms:
        raise ValueError(f"{wheel.name} does not include the {platform} platform tag")
    parser = BytesParser(policy=policy.default)
    with zipfile.ZipFile(wheel) as archive:
        if bad_file := archive.testzip():
            raise ValueError(f"Corrupt wheel entry {bad_file!r}")
        metadata = parser.parsebytes(archive.read(f"{dist_info}/METADATA"))
        if metadata["Name"] != "xrack" or metadata["Version"] != release_version:
            raise ValueError(f"Unexpected metadata in {wheel.name}")
        wheel_info = parser.parsebytes(archive.read(f"{dist_info}/WHEEL"))
        if wheel_info[
            "Root-Is-Purelib"
        ] != "false" or f"{ABI}-{platform}" not in wheel_info.get_all("Tag", []):
            raise ValueError(f"Missing native platform tag in {wheel.name}")
        ext = "pyd" if platform.startswith("win_") else "so"
        for name in [
            "__init__.py",
            "values.py",
            "stubgen.py",
            "py.typed",
            "_native.pyi",
            f"_native.{ext}",
        ]:
            archive.getinfo(f"xrack/{name}")
        verify_ui_modules(archive, manifest.parent / "crates/xrack/ui")
        for license_name in [
            "LICENSE-APACHE",
            "LICENSE-MIT",
            "LICENSE-XRACK-PAINTER",
            "LICENSE-X11-RGB",
            "LICENSE-PDF-ASSETS",
        ]:
            archive.getinfo(f"{dist_info}/licenses/{license_name}")
        stub = archive.read("xrack/_native.pyi").decode("utf-8")
        declarations = (
            "class Component",
            "class Program",
            "class Brush",
            "class Record",
            "def call_on_ui(",
        )
        if not all(item in stub for item in declarations):
            raise ValueError(f"Missing generated declarations in {wheel.name}")


def verify_linux_cpp_runtime(wheel: Path) -> None:
    from elftools.elf.elffile import ELFFile

    with zipfile.ZipFile(wheel) as archive:
        elf = ELFFile(io.BytesIO(archive.read("xrack/_native.so")))
    needed = [
        entry.needed
        for segment in elf.iter_segments(type="PT_DYNAMIC")
        for entry in segment.iter_tags("DT_NEEDED")
    ]
    shared_runtimes = [
        name
        for name in needed
        if name.startswith(("libc++.so", "libc++abi.so", "libstdc++.so", "libunwind.so"))
    ]
    if shared_runtimes:
        raise ValueError(f"{wheel.name} links shared C++ runtimes: {', '.join(shared_runtimes)}")


def verify_artifact(
    wheel: Path,
    output: Path,
    platform: str,
    manifest: Path,
    raw_wheel: Path | None,
) -> None:
    if raw_wheel is not None:
        verify_linux_cpp_runtime(raw_wheel)
    verify_wheel(wheel, version(manifest), platform, manifest)
    shutil.copyfile(wheel, output)


def verify_release(directory: Path, tag: str, manifest: Path) -> None:
    release_version = version(manifest)
    if tag != f"v{release_version}":
        raise ValueError(f"Tag {tag!r} does not match XRack {release_version}")
    remaining = set(directory.glob("*.whl"))
    for expected in PLATFORMS:
        matching = [
            wheel for wheel in remaining if expected in wheel.stem.rsplit("-", 1)[-1].split(".")
        ]
        if len(matching) != 1:
            raise ValueError(f"Expected exactly one wheel for {expected}")
        wheel = matching[0]
        verify_wheel(wheel, release_version, expected, manifest)
        remaining.remove(wheel)
    if remaining:
        raise ValueError(f"Unexpected wheel files: {sorted(remaining)}")


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    commands = parser.add_subparsers(dest="command", required=True)
    package = commands.add_parser("verify")
    package.add_argument("--wheel", type=Path, required=True)
    package.add_argument("--output", type=Path, required=True)
    package.add_argument("--platform", choices=PLATFORMS, required=True)
    package.add_argument("--manifest", type=Path, required=True)
    package.add_argument("--raw-wheel", type=Path)
    release = commands.add_parser("verify-release")
    release.add_argument("--artifacts", type=Path, required=True)
    release.add_argument("--tag", required=True)
    release.add_argument("--manifest", type=Path, required=True)
    args = parser.parse_args()
    if args.command == "verify":
        verify_artifact(args.wheel, args.output, args.platform, args.manifest, args.raw_wheel)
    else:
        verify_release(args.artifacts, args.tag, args.manifest)


if __name__ == "__main__":
    main()
