#!/usr/bin/env python3
"""Build and archive xrackc for the current host."""

from collections.abc import Iterable
import hashlib
from pathlib import Path
import shutil
import subprocess
import tarfile
import tempfile

import media_bundles
import mlir_bundles
from native_packaging import (
    BAZEL_OPTIONS,
    ROOT,
    cargo_licenses,
    output,
    rust_library_licenses,
)


def strip_compiler(source: Path, destination: Path, host: str) -> None:
    command = ("xcrun", "strip", "-x") if "darwin" in host else ("strip", "--strip-unneeded")
    subprocess.run((*command, "-o", destination, source), check=True)


def write_compiler_archive(
    archive: Path,
    stem: str,
    compiler: Path,
    companions: Iterable[tuple[Path, str]],
) -> None:
    modules = ROOT / "crates/xrack/ui"
    with tarfile.open(archive, "w:gz", dereference=True) as bundle:
        bundle.add(compiler, arcname=f"{stem}/{compiler.name}", recursive=False)
        for source in sorted(modules.rglob("*.xr")):
            relative = source.relative_to(modules).as_posix()
            bundle.add(source, arcname=f"{stem}/share/xrack/ui/{relative}", recursive=False)
        for source, relative in companions:
            bundle.add(source, arcname=f"{stem}/{relative}", recursive=False)


def main(dist: Path = ROOT / ".tools" / "dist") -> None:
    # Resolve the PATH entry explicitly so Windows can use a Bazelisk batch shim.
    bazel = shutil.which("bazel")
    if bazel is None:
        raise SystemExit("Bazel was not found on PATH")
    bazel = Path(bazel).absolute()
    host = next(line.removeprefix("host: ") for line in output("rustc", "-vV").splitlines()
                if line.startswith("host: "))
    subprocess.run((bazel, "build", *BAZEL_OPTIONS, "//:xrackc"), cwd=ROOT, check=True)
    # The LLVM toolchain's validation action treats COFF COMDAT definitions as
    # duplicate symbols. The native Cargo smoke test links the archive on MSVC.
    native_options = ("--norun_validations",) if "windows" in host else ()
    subprocess.run(
        (bazel, "build", *BAZEL_OPTIONS, *native_options, *mlir_bundles.TARGETS),
        cwd=ROOT,
        check=True,
    )
    subprocess.run((bazel, "build", *BAZEL_OPTIONS, *native_options, "--config=media", *media_bundles.TARGETS),
                   cwd=ROOT, check=True)
    bin_dir = Path(output(bazel, "info", *BAZEL_OPTIONS, "bazel-bin"))
    media_bin_dir = Path(output(bazel, "info", *BAZEL_OPTIONS, "--config=media", "bazel-bin"))
    external = Path(output(bazel, "info", *BAZEL_OPTIONS, "output_base")) / "external"
    exe = "xrackc.exe" if "windows" in host else "xrackc"
    compiler = bin_dir / "crates" / "xrack-compiler" / exe
    version = output(compiler, "--version").split()[1]
    name = f"xrackc-{version}-{host}"
    dist.mkdir(parents=True, exist_ok=True)
    media_bundles.source_archive(external, media_bin_dir, dist / media_bundles.source_asset(version, host))

    llvm = external / "llvm++llvm+llvm-project"
    files = [
        (ROOT / "LICENSE-APACHE", "LICENSE-APACHE"),
        (ROOT / "LICENSE-MIT", "LICENSE-MIT"),
        (llvm / "llvm" / "LICENSE.TXT", "licenses/llvm.txt"),
        (llvm / "mlir" / "LICENSE.TXT", "licenses/mlir.txt"),
        (external / "zlib-ng+" / "LICENSE.md", "licenses/zlib-ng.md"),
        (external / "zstd+" / "LICENSE", "licenses/zstd.txt"),
    ]
    if "darwin" not in host:
        for runtime in ("libcxx", "libcxxabi", "libunwind", "compiler-rt"):
            files.append((llvm / runtime / "LICENSE.TXT", f"licenses/{runtime}.txt"))
    files.extend(rust_library_licenses(ROOT))
    files.extend(cargo_licenses(host))
    archive = dist / f"{name}.tar.gz"
    with tempfile.TemporaryDirectory(dir=dist) as staging:
        staging = Path(staging)
        if "linux" in host or "darwin" in host:
            # Remove local symbols from the release copy before Cargo compresses it.
            stripped = staging / exe
            strip_compiler(compiler, stripped, host)
            if output(stripped, "--version").split()[1] != version:
                raise ValueError(f"{stripped}: incorrect stripped compiler version")
            compiler = stripped
        files.extend(mlir_bundles.native_inputs(bazel, BAZEL_OPTIONS, bin_dir, host, staging))
        files.extend(media_bundles.native_inputs(media_bin_dir, external, host, staging))
        notice = staging / "media-sources.txt"
        notice.write_text(media_bundles.source_notice(version), encoding="utf-8")
        files.append((notice, "licenses/media/sources.txt"))
        temporary_archive = staging / archive.name
        write_compiler_archive(temporary_archive, name, compiler, files)
        temporary_archive.replace(archive)
    with archive.open("rb") as bundle:
        checksum = hashlib.file_digest(bundle, "sha256").hexdigest()
    archive.with_suffix(".gz.sha256").write_text(f"{checksum}  {archive.name}\n")
    print(archive)


if __name__ == "__main__":
    main()
