#!/usr/bin/env python3
"""Build, smoke-test, and verify a relocatable XRack C++ SDK archive."""

import argparse
from dataclasses import dataclass
import hashlib
import json
import os
from pathlib import Path
import re
import shutil
import subprocess
import tarfile
import tempfile
import tomllib
from typing import Any

from compiler_bundles import hosts, lsp_runtime_dlls
from native_packaging import (
    BAZEL_OPTIONS,
    ROOT,
    cargo_licenses,
    output,
    rust_library_licenses,
)


ABI_VERSION = 1
CPP = ROOT / "bindings" / "cpp"
UI = ROOT / "crates" / "xrack" / "ui"


@dataclass(frozen=True)
class SdkLayout:
    system: str
    compiler: str
    bazel_library: str
    library: str
    import_library: str = ""

    @property
    def lsp(self) -> str:
        return "xrack-lsp" + Path(self.compiler).suffix


def layout_for(target: str) -> SdkLayout:
    if target not in hosts():
        raise ValueError(f"Unsupported XRack C++ SDK target: {target}")
    if target.endswith("-apple-darwin"):
        return SdkLayout(
            "Darwin", "xrackc", "libxrack_cpp_runtime.dylib", "lib/libxrack_cpp.dylib"
        )
    if target.endswith("-pc-windows-msvc"):
        return SdkLayout(
            "Windows",
            "xrackc.exe",
            "xrack_cpp_runtime.dll",
            "bin/xrack_cpp_runtime.dll",
            "lib/xrack_cpp_runtime.lib",
        )
    return SdkLayout(
        "Linux", "xrackc", "libxrack_cpp_runtime.so", "lib/libxrack_cpp_runtime.so"
    )


def version() -> str:
    with (ROOT / "Cargo.toml").open("rb") as manifest:
        value: str = tomllib.load(manifest)["workspace"]["package"]["version"]
    if not re.fullmatch(r"[0-9]+\.[0-9]+\.[0-9]+(?:[-+][0-9A-Za-z.+-]+)?", value):
        raise RuntimeError(f"Invalid workspace version {value!r}")
    return value


def archive_name(sdk_version: str, target: str) -> str:
    return f"xrack-cpp-sdk-{sdk_version}-{target}"


def copy(source: Path, root: Path, relative: str) -> None:
    target = root / relative
    target.parent.mkdir(parents=True, exist_ok=True)
    shutil.copy2(source, target)


def copy_licenses(sdk: Path, external: Path, target: str) -> None:
    llvm = external / "llvm++llvm+llvm-project"
    native = [
        (ROOT / "LICENSE-APACHE", "LICENSE-APACHE"),
        (ROOT / "LICENSE-MIT", "LICENSE-MIT"),
        (
            ROOT / "crates/xrack-renderer-wgpu/src/items/LICENSE-X11-RGB",
            "licenses/LICENSE-X11-RGB",
        ),
        (ROOT / "crates/xrack-pdf/LICENSE-PDF-ASSETS", "licenses/LICENSE-PDF-ASSETS"),
        (llvm / "llvm" / "LICENSE.TXT", "licenses/llvm.txt"),
        (llvm / "mlir" / "LICENSE.TXT", "licenses/mlir.txt"),
        (llvm / "compiler-rt" / "LICENSE.TXT", "licenses/compiler-rt.txt"),
        (external / "zlib-ng+" / "LICENSE.md", "licenses/zlib-ng.md"),
        (external / "zstd+" / "LICENSE", "licenses/zstd.txt"),
    ]
    if not target.endswith("-apple-darwin"):
        for runtime in ("libcxx", "libcxxabi", "libunwind"):
            native.append((llvm / runtime / "LICENSE.TXT", f"licenses/{runtime}.txt"))
    for source, relative in (*native, *rust_library_licenses(ROOT)):
        copy(source, sdk, relative)
    for source, relative in cargo_licenses(
        target,
        ("xrack-compiler", "xrack-interpreter", "xrack-lsp", "xrack-platform-winit"),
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


def check_linux_dependencies(library: Path, env: dict[str, str]) -> None:
    dependencies = subprocess.check_output(("ldd", library), env=env, text=True)
    for line in dependencies.splitlines():
        name, separator, location = line.strip().partition(" => ")
        if separator and not location.startswith(
            ("/lib/", "/lib64/", "/usr/lib/", "/usr/lib64/")
        ):
            raise RuntimeError(
                f"{library.name}: unexpected runtime dependency {name} => {location}"
            )


def stage_sdk(sdk: Path, bazel_bin: Path, external: Path, target: str) -> None:
    layout = layout_for(target)
    compiler = sdk / "bin" / layout.compiler
    copy(
        bazel_bin / "crates/xrack-compiler" / layout.compiler,
        sdk,
        f"bin/{layout.compiler}",
    )
    lsp = bazel_bin / "crates/xrack-lsp" / layout.lsp
    copy(lsp, sdk, f"bin/{layout.lsp}")
    for dll in lsp_runtime_dlls(target):
        copy(lsp.parent / dll, sdk, f"bin/{dll}")
    copy(bazel_bin / "bazel/allocator/mimalloc.txt", sdk, "licenses/mimalloc.txt")
    if output(compiler, "--version").split()[-1] != version():
        raise RuntimeError("The packaged compiler differs from the workspace version")

    library = sdk / layout.library
    build_libraries = bazel_bin / "bindings/c"
    copy(build_libraries / layout.bazel_library, sdk, layout.library)
    if layout.import_library:
        copy(
            build_libraries / f"{layout.bazel_library}.lib", sdk, layout.import_library
        )
    if layout.system == "Darwin":
        check_native_dependencies(compiler)
        check_native_dependencies(sdk / "bin" / layout.lsp)
        library.chmod(0o755)
        install_name = f"@rpath/{library.name}"
        subprocess.run(("install_name_tool", "-id", install_name, library), check=True)
        subprocess.run(("codesign", "--force", "--sign", "-", library), check=True)
        check_native_dependencies(library, install_name)

    shutil.copytree(ROOT / "bindings/c/include", sdk / "include")
    shutil.copytree(CPP / "include", sdk / "include", dirs_exist_ok=True)
    shutil.copytree(UI, sdk / "share/xrack/ui")
    copy(CPP / "generate.py", sdk, "share/xrack/generate.py")
    copy(CPP / "README.md", sdk, "README.md")
    cmake_dir = sdk / "lib/cmake/XRack"
    cmake_dir.mkdir(parents=True, exist_ok=True)
    config = (ROOT / "bindings/sdk/cpp/cmake/XRackConfig.cmake.in").read_text(
        encoding="utf-8"
    )
    for key, value in (
        ("SYSTEM", layout.system),
        ("TARGET", target),
        ("COMPILER", layout.compiler),
        ("LIBRARY", layout.library),
        ("IMPORT_LIBRARY", layout.import_library),
    ):
        config = config.replace(f"@XRACK_{key}@", value)
    (cmake_dir / "XRackConfig.cmake").write_text(config, encoding="utf-8")
    template = ROOT / "bindings/sdk/cpp/cmake/XRackConfigVersion.cmake.in"
    (cmake_dir / "XRackConfigVersion.cmake").write_text(
        template.read_text(encoding="utf-8").replace("@XRACK_VERSION@", version()),
        encoding="utf-8",
    )
    shutil.copytree(ROOT / "tests/cpp/consumer", sdk / "examples/consumer")
    copy(ROOT / "bindings/host_probe.xr", sdk, "examples/consumer/host_probe.xr")
    copy_licenses(sdk, external, target)
    metadata = {
        "version": version(),
        "target": target,
        "abi_version": ABI_VERSION,
        "source_commit": output("git", "rev-parse", "HEAD"),
    }
    (sdk / "xrack-sdk.json").write_text(
        json.dumps(metadata, indent=2) + "\n", encoding="utf-8"
    )


def smoke(archive: Path, target: str, window: bool) -> None:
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
        layout = layout_for(target)
        # Test native consumers against the SDK's architecture even on Windows
        # installations whose default Visual Studio target is x64.
        configure: tuple[str, ...] = ()
        env = os.environ.copy()
        if layout.system == "Windows":
            env.pop("CMAKE_GENERATOR", None)
            env.pop("CMAKE_GENERATOR_PLATFORM", None)
            configure = ("-A", "ARM64" if target.startswith("aarch64-") else "x64")
        elif layout.system == "Darwin":
            configure = ("-DCMAKE_OSX_ARCHITECTURES=arm64",)
        for variable in ("XRACK_IMPORT_PATH", "LD_LIBRARY_PATH", "DYLD_LIBRARY_PATH"):
            env.pop(variable, None)
        if layout.system == "Linux":
            check_linux_dependencies(relocated / layout.library, env)
        subprocess.run(
            (
                "cmake",
                "-S",
                app,
                "-B",
                build,
                f"-DCMAKE_PREFIX_PATH={relocated}",
                "-DCMAKE_BUILD_TYPE=Release",
                *configure,
            ),
            cwd=location,
            env=env,
            check=True,
        )
        build_command = ("cmake", "--build", build, "--config", "Release")
        subprocess.run(build_command, cwd=location, env=env, check=True)
        subprocess.run(
            ("ctest", "--test-dir", build, "-C", "Release", "--output-on-failure"),
            cwd=location,
            env=env,
            check=True,
        )
        generated = build / "xrack/canvas_consumer/canvas_probe.mlir"
        # xrackc preserves unchanged outputs. A comment can leave the MLIR
        # identical, even when MSBuild ran the custom command successfully.
        # Mutate only the temporary installed module, never the entry point.
        marker = "XRackCanvasDependencyProbe"
        canvas = relocated / "share/xrack/ui/canvas.xr"
        updated, count = re.subn(
            r"(export\s+component\s+Canvas\s+inherits\s+\w+\s*\{)",
            lambda match: f'{match[0]}\n    accessible-name: "{marker}";',
            canvas.read_text(encoding="utf-8"),
        )
        if count != 1 or marker in generated.read_text(encoding="utf-8"):
            raise RuntimeError("Expected one unmodified Canvas component in the SDK")
        canvas.write_text(updated, encoding="utf-8")
        subprocess.run(
            (*build_command, "--target", "canvas_consumer"),
            cwd=location,
            env=env,
            check=True,
        )
        if marker not in generated.read_text(encoding="utf-8"):
            raise RuntimeError("CMake did not propagate the changed Canvas import into MLIR")
        subprocess.run(
            ("ctest", "--test-dir", build, "-C", "Release", "-R", "^xrack_sdk_canvas$",
             "--no-tests=error", "--output-on-failure"),
            cwd=location,
            env=env,
            check=True,
        )
        if window:
            subprocess.run(
                (*build_command, "--target", "check_sdk_window"),
                cwd=location,
                env=env,
                check=True,
                timeout=30,
            )
            if layout.system == "Darwin":
                subprocess.run(
                    (*build_command, "--target", "check_sdk_embedded"),
                    cwd=location,
                    env=env,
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
    layout_for(host)
    bazel = shutil.which("bazel")
    if bazel is None:
        raise RuntimeError("Bazel was not found on PATH")
    bazel = str(Path(bazel).absolute())
    options = ("-c", "opt", *BAZEL_OPTIONS)
    subprocess.run(
        (
            bazel,
            "build",
            *options,
            "//:xrackc",
            "//crates/xrack-lsp",
            "//bazel/allocator:notice",
            "//bindings/c:xrack_cpp_runtime",
        ),
        cwd=ROOT,
        check=True,
    )
    bazel_bin = Path(output(bazel, "info", *options, "bazel-bin"))
    external = Path(output(bazel, "info", *options, "output_base")) / "external"
    build_archive(bazel_bin, external, output_dir, window, host)


def build_archive(
    bazel_bin: Path, external: Path, output_dir: Path, window: bool, target: str
) -> None:
    output_dir = output_dir.resolve()
    output_dir.mkdir(parents=True, exist_ok=True)
    name = archive_name(version(), target)
    with tempfile.TemporaryDirectory(dir=output_dir) as directory:
        staging = Path(directory)
        sdk = staging / name
        stage_sdk(sdk, bazel_bin, external, target)
        archive = staging / f"{name}.tar.gz"
        with tarfile.open(archive, "w:gz") as bundle:
            bundle.add(sdk, arcname=name)
        smoke(archive, target, window)
        checksum = staging / f"{archive.name}.sha256"
        checksum.write_text(
            f"{file_checksum(archive)}  {archive.name}\n", encoding="ascii"
        )
        archive.replace(output_dir / archive.name)
        checksum.replace(output_dir / checksum.name)
    print(output_dir / f"{name}.tar.gz")


def verify(artifacts: Path, tag: str, commit: str, target: str) -> None:
    if tag != f"v{version()}" or not re.fullmatch(r"v[0-9]+\.[0-9]+\.[0-9]+", tag):
        raise RuntimeError(f"Expected stable SDK tag v{version()}, got {tag}")
    layout = layout_for(target)
    name = archive_name(version(), target)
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
        required = [
            f"bin/{layout.compiler}",
            f"bin/{layout.lsp}",
            layout.library,
            "include/xrack/host.h",
            "include/xrack/host_ios.h",
            "include/xrack/host.hpp",
            "lib/cmake/XRack/XRackConfig.cmake",
            "lib/cmake/XRack/XRackConfigVersion.cmake",
            "share/xrack/generate.py",
            "examples/consumer/canvas.cpp",
            "examples/consumer/canvas_probe.xr",
            "examples/consumer/CMakeLists.txt",
            "examples/consumer/embedded_macos.mm",
            "examples/consumer/host_probe.xr",
            "examples/consumer/main.cpp",
        ]
        if layout.import_library:
            required.append(layout.import_library)
        required.extend(
            f"share/xrack/ui/{path.relative_to(UI).as_posix()}"
            for path in UI.rglob("*.xr")
        )
        for path in required:
            if not bundle.getmember(f"{name}/{path}").isfile():
                raise RuntimeError(f"Invalid SDK entry {path}")
    if metadata != {
        "version": version(),
        "target": target,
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
    release.add_argument(
        "--target",
        action="append",
        choices=hosts(),
        help="verify the named SDK target, repeatable",
    )
    args = parser.parse_args()
    if args.command == "build":
        build(args.output, args.window)
    else:
        for target in args.target or hosts():
            verify(args.artifacts, args.tag, args.commit, target)


if __name__ == "__main__":
    main()
