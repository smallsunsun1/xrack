#!/usr/bin/env python3
"""Build, smoke-test, and verify a relocatable XRack C++ SDK archive."""

import argparse
import hashlib
import json
from pathlib import Path
import re
import shutil
import subprocess
import tarfile
import tempfile
import tomllib
from typing import Any

from package_xrackc import BAZEL_OPTIONS, ROOT, cargo_licenses, output


TARGET = "aarch64-apple-darwin"
ABI_VERSION = 1
CPP = ROOT / "bindings" / "cpp"
LIBRARY = "libxrack_cpp.dylib"


def version() -> str:
    with (ROOT / "Cargo.toml").open("rb") as manifest:
        value: str = tomllib.load(manifest)["workspace"]["package"]["version"]
    if not re.fullmatch(r"[0-9]+\.[0-9]+\.[0-9]+(?:[-+][0-9A-Za-z.+-]+)?", value):
        raise RuntimeError(f"Invalid workspace version {value!r}")
    return value


def archive_name(sdk_version: str) -> str:
    return f"xrack-cpp-sdk-{sdk_version}-{TARGET}"


def copy(source: Path, root: Path, relative: str) -> None:
    target = root / relative
    target.parent.mkdir(parents=True, exist_ok=True)
    shutil.copy2(source, target)


def copy_licenses(sdk: Path, external: Path) -> None:
    llvm = external / "llvm++llvm+llvm-project"
    rust = Path(output("rustc", "--print", "sysroot")) / "share" / "doc" / "rust"
    native = [
        (ROOT / "LICENSE-APACHE", "LICENSE-APACHE"),
        (ROOT / "LICENSE-MIT", "LICENSE-MIT"),
        (
            ROOT / "crates/xrack-renderer-femtovg/src/items/LICENSE-X11-RGB",
            "licenses/LICENSE-X11-RGB",
        ),
        (ROOT / "crates/xrack-pdf/LICENSE-PDF-ASSETS", "licenses/LICENSE-PDF-ASSETS"),
        (llvm / "llvm" / "LICENSE.TXT", "licenses/llvm.txt"),
        (llvm / "mlir" / "LICENSE.TXT", "licenses/mlir.txt"),
        (llvm / "compiler-rt" / "LICENSE.TXT", "licenses/compiler-rt.txt"),
        (external / "zlib-ng+" / "LICENSE.md", "licenses/zlib-ng.md"),
        (external / "zstd+" / "LICENSE", "licenses/zstd.txt"),
        (rust / "COPYRIGHT-library.html", "licenses/rust-library.html"),
    ]
    for source, relative in native:
        copy(source, sdk, relative)
    for source in sorted((rust / "licenses").iterdir()):
        if source.is_file():
            copy(source, sdk, f"licenses/rust/{source.name}")
    for source, relative in cargo_licenses(
        TARGET, ("xrack-compiler", "xrack-interpreter", "xrack-platform-winit")
    ):
        copy(source, sdk, relative)


def check_native_dependencies(binary: Path, own_id: str | None = None) -> None:
    """A consumer should only need the SDK and macOS system libraries."""
    for line in output("otool", "-L", binary).splitlines()[1:]:
        install_name = line.strip().split(" (", 1)[0]
        if install_name != own_id and not install_name.startswith(
            ("/usr/lib/", "/System/Library/")
        ):
            raise RuntimeError(
                f"{binary.name}: unexpected runtime dependency {install_name}"
            )


def stage_sdk(sdk: Path, bazel_bin: Path, external: Path) -> None:
    compiler = sdk / "bin" / "xrackc"
    copy(bazel_bin / "crates/xrack-compiler/xrackc", sdk, "bin/xrackc")
    if output(compiler, "--version").split()[-1] != version():
        raise RuntimeError("The packaged compiler differs from the workspace version")
    check_native_dependencies(compiler)

    library = sdk / "lib" / LIBRARY
    copy(bazel_bin / "bindings/cpp/libxrack_cpp_runtime.dylib", sdk, f"lib/{LIBRARY}")
    library.chmod(0o755)
    install_name = f"@rpath/{LIBRARY}"
    subprocess.run(("install_name_tool", "-id", install_name, library), check=True)
    subprocess.run(("codesign", "--force", "--sign", "-", library), check=True)
    check_native_dependencies(library, install_name)

    shutil.copytree(CPP / "include", sdk / "include")
    copy(CPP / "generate.py", sdk, "share/xrack/generate.py")
    copy(CPP / "README.md", sdk, "README.md")
    copy(CPP / "cmake/XRackConfig.cmake", sdk, "lib/cmake/XRack/XRackConfig.cmake")
    template = CPP / "cmake/XRackConfigVersion.cmake.in"
    (sdk / "lib/cmake/XRack/XRackConfigVersion.cmake").write_text(
        template.read_text(encoding="utf-8").replace("@XRACK_VERSION@", version()),
        encoding="utf-8",
    )
    for file in ("CMakeLists.txt", "main.cpp"):
        copy(CPP / "consumer" / file, sdk, f"examples/consumer/{file}")
    copy(ROOT / "bindings/host_probe.xr", sdk, "examples/consumer/host_probe.xr")
    copy_licenses(sdk, external)
    metadata = {
        "version": version(),
        "target": TARGET,
        "abi_version": ABI_VERSION,
        "source_commit": output("git", "rev-parse", "HEAD"),
    }
    (sdk / "xrack-sdk.json").write_text(
        json.dumps(metadata, indent=2) + "\n", encoding="utf-8"
    )


def smoke(archive: Path, window: bool) -> None:
    with tempfile.TemporaryDirectory(prefix="xrack-cpp-consumer-") as directory:
        location = Path(directory)
        with tarfile.open(archive, "r:gz") as bundle:
            bundle.extractall(location, filter="data")
        sdk = location / archive.name.removesuffix(".tar.gz")
        # Move the files to exercise relative package and library paths.
        relocated = location / "XRack SDK"
        sdk.rename(relocated)
        app = location / "Standalone consumer"
        shutil.copytree(relocated / "examples/consumer", app)
        build = location / "build"
        subprocess.run(
            (
                "cmake",
                "-S",
                app,
                "-B",
                build,
                f"-DCMAKE_PREFIX_PATH={relocated}",
                "-DCMAKE_BUILD_TYPE=Release",
                "-DCMAKE_OSX_ARCHITECTURES=arm64",
            ),
            cwd=location,
            check=True,
        )
        subprocess.run(("cmake", "--build", build), cwd=location, check=True)
        subprocess.run(
            ("ctest", "--test-dir", build, "--output-on-failure"),
            cwd=location,
            check=True,
        )
        if window:
            subprocess.run(
                (
                    build / "sdk_consumer",
                    build / "xrack/sdk_consumer/host_probe.mlir",
                    "--window",
                ),
                cwd=location,
                check=True,
                timeout=30,
            )


def file_checksum(path: Path) -> str:
    with path.open("rb") as stream:
        return hashlib.file_digest(stream, "sha256").hexdigest()


def build(output_dir: Path, window: bool) -> None:
    host = next(
        line.removeprefix("host: ")
        for line in output("rustc", "-vV").splitlines()
        if line.startswith("host: ")
    )
    if host != TARGET:
        raise RuntimeError(f"The C++ SDK build requires {TARGET}, found {host}")
    options = ("-c", "opt", *BAZEL_OPTIONS)
    subprocess.run(
        ("bazel", "build", *options, "//:xrackc", "//bindings/cpp:xrack_cpp_runtime"),
        cwd=ROOT,
        check=True,
    )
    bazel_bin = Path(output("bazel", "info", *options, "bazel-bin"))
    external = Path(output("bazel", "info", *options, "output_base")) / "external"
    build_archive(bazel_bin, external, output_dir, window)


def build_archive(
    bazel_bin: Path, external: Path, output_dir: Path, window: bool
) -> None:
    output_dir = output_dir.resolve()
    output_dir.mkdir(parents=True, exist_ok=True)
    name = archive_name(version())
    with tempfile.TemporaryDirectory(dir=output_dir) as directory:
        staging = Path(directory)
        sdk = staging / name
        stage_sdk(sdk, bazel_bin, external)
        archive = staging / f"{name}.tar.gz"
        with tarfile.open(archive, "w:gz") as bundle:
            bundle.add(sdk, arcname=name)
        smoke(archive, window)
        checksum = staging / f"{archive.name}.sha256"
        checksum.write_text(
            f"{file_checksum(archive)}  {archive.name}\n", encoding="ascii"
        )
        archive.replace(output_dir / archive.name)
        checksum.replace(output_dir / checksum.name)
    print(output_dir / f"{name}.tar.gz")


def verify(artifacts: Path, tag: str, commit: str) -> None:
    if tag != f"v{version()}" or not re.fullmatch(r"v[0-9]+\.[0-9]+\.[0-9]+", tag):
        raise RuntimeError(f"Expected stable SDK tag v{version()}, got {tag}")
    name = archive_name(version())
    archive = artifacts / f"{name}.tar.gz"
    checksum = archive.with_suffix(".gz.sha256").read_text(encoding="ascii").split()
    if checksum != [file_checksum(archive), archive.name]:
        raise RuntimeError(f"Invalid checksum for {archive.name}")
    with tarfile.open(archive, "r:gz") as bundle:
        stream = bundle.extractfile(f"{name}/xrack-sdk.json")
        if stream is None:
            raise RuntimeError("Missing SDK metadata")
        with stream:
            metadata: dict[str, Any] = json.load(stream)
        for path in (
            "bin/xrackc",
            f"lib/{LIBRARY}",
            "include/xrack/host.h",
            "lib/cmake/XRack/XRackConfig.cmake",
        ):
            if not bundle.getmember(f"{name}/{path}").isfile():
                raise RuntimeError(f"Invalid SDK entry {path}")
    if metadata != {
        "version": version(),
        "target": TARGET,
        "abi_version": ABI_VERSION,
        "source_commit": commit,
    }:
        raise RuntimeError("SDK archive metadata does not match the selected release")
    print(archive)


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    commands = parser.add_subparsers(dest="command", required=True)
    package = commands.add_parser("build")
    package.add_argument("--output", type=Path, default=ROOT / ".tools" / "cpp-dist")
    package.add_argument(
        "--window", action="store_true", help="also run the native window smoke"
    )
    release = commands.add_parser("verify")
    release.add_argument("--artifacts", type=Path, required=True)
    release.add_argument("--tag", required=True)
    release.add_argument("--commit", required=True)
    args = parser.parse_args()
    if args.command == "build":
        build(args.output, args.window)
    else:
        verify(args.artifacts, args.tag, args.commit)


if __name__ == "__main__":
    main()
