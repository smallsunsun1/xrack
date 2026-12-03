#!/usr/bin/env python3
"""Build and archive xrackc for the current host."""

import hashlib
import json
from pathlib import Path
import shutil
import subprocess
import tarfile
import tempfile

import mlir_bundles
import media_bundles


ROOT = Path(__file__).resolve().parents[1]
BAZEL_OPTIONS = (
    "--repo_env=CARGO_BAZEL_ISOLATED=false",
    "--lockfile_mode=error",
)


def output(*args):
    return subprocess.check_output(args, cwd=ROOT, text=True).strip()


def cargo_licenses(host, roots=("xrack-compiler",)):
    metadata = json.loads(subprocess.check_output(
        ("cargo", "metadata", "--locked", "--format-version", "1", "--filter-platform", host),
        cwd=ROOT,
    ))
    packages = {package["id"]: package for package in metadata["packages"]}
    dependencies = {node["id"]: node["deps"] for node in metadata["resolve"]["nodes"]}
    pending = [key for key, package in packages.items() if package["name"] in roots]
    seen = set()
    while pending:
        key = pending.pop()
        if key in seen:
            continue
        seen.add(key)
        pending.extend(
            dep["pkg"] for dep in dependencies[key]
            if any(kind["kind"] is None for kind in dep["dep_kinds"])
        )
        package = packages[key]
        if package["source"] is None and package["name"] != "xrack-painter":
            continue
        directory = Path(package["manifest_path"]).parent
        files = {
            file for file in directory.iterdir()
            if file.is_file() and file.name.lower().startswith(
                ("license", "licence", "copying", "notice", "unlicense")
            )
        }
        if package["license_file"]:
            files.add(directory / package["license_file"])
        name = f'{package["name"]}-{package["version"]}'
        # Some crates omit the license from their crates.io archive. Use the
        # original license from the exact source revision in .cargo_vcs_info.json.
        if not files:
            bundled_licenses = ROOT / "tools" / "licenses" / name
            files.update(file for file in bundled_licenses.glob("LICENSE*") if file.is_file())
        if not files and name in {
            "accesskit-0.25.2",
            "accesskit_consumer-0.39.2",
            "accesskit_macos-0.27.2",
            "accesskit_winit-0.34.2",
        }:
            files.add(ROOT / "tools/licenses/accesskit/LICENSE-APACHE")
        if not files:
            repository = package["repository"]
            if (
                name == "gif-dispose-6.0.0" and package["license"] == "MIT OR Apache-2.0"
                or repository in ("https://github.com/gfx-rs/rspirv", "https://github.com/aclysma/profiling")
                and "Apache-2.0" in (package["license"] or "")
            ):
                files.update((directory / "Cargo.toml.orig", ROOT / "LICENSE-APACHE"))
            if repository == "https://github.com/madsmtm/objc2" and "MIT" in (package["license"] or ""):
                files.update((directory / "Cargo.toml.orig", ROOT / "tools/licenses/objc2/LICENSE-MIT"))
        if not files:
            raise RuntimeError(f"no license files for {name}")
        for file in sorted(files):
            yield file, f"licenses/cargo/{name}/{file.name}"


def main():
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
    dist = ROOT / ".tools" / "dist"
    dist.mkdir(parents=True, exist_ok=True)
    media_bundles.source_archive(external, media_bin_dir, dist / media_bundles.source_asset(version, host))

    llvm = external / "llvm++llvm+llvm-project"
    rust_docs = Path(output("rustc", "--print", "sysroot")) / "share" / "doc" / "rust"
    files = [
        (ROOT / "LICENSE-APACHE", "LICENSE-APACHE"),
        (ROOT / "LICENSE-MIT", "LICENSE-MIT"),
        (llvm / "llvm" / "LICENSE.TXT", "licenses/llvm.txt"),
        (llvm / "mlir" / "LICENSE.TXT", "licenses/mlir.txt"),
        (external / "zlib-ng+" / "LICENSE.md", "licenses/zlib-ng.md"),
        (external / "zstd+" / "LICENSE", "licenses/zstd.txt"),
        (rust_docs / "COPYRIGHT-library.html", "licenses/rust-library.html"),
    ]
    if "darwin" not in host:
        for runtime in ("libcxx", "libcxxabi", "libunwind", "compiler-rt"):
            files.append((llvm / runtime / "LICENSE.TXT", f"licenses/{runtime}.txt"))
    files.extend((path, f"licenses/rust/{path.name}") for path in sorted((rust_docs / "licenses").iterdir()))
    files.extend(cargo_licenses(host))
    archive = dist / f"{name}.tar.gz"
    with tempfile.TemporaryDirectory(dir=dist) as staging:
        staging = Path(staging)
        if "linux" in host:
            # Strip the staged ELF so Cargo can bundle it within the registry limit.
            stripped = staging / exe
            subprocess.run(("strip", "--strip-unneeded", "-o", stripped, compiler), check=True)
            compiler = stripped
        files.insert(0, (compiler, exe))
        files.extend(mlir_bundles.native_inputs(bazel, BAZEL_OPTIONS, bin_dir, host, staging))
        files.extend(media_bundles.native_inputs(media_bin_dir, external, host, staging))
        notice = staging / "media-sources.txt"
        notice.write_text(media_bundles.source_notice(version), encoding="utf-8")
        files.append((notice, "licenses/media/sources.txt"))
        temporary_archive = staging / archive.name
        with tarfile.open(temporary_archive, "w:gz", dereference=True) as bundle:
            for source, relative in files:
                bundle.add(source, arcname=f"{name}/{relative}", recursive=False)
        temporary_archive.replace(archive)
    with archive.open("rb") as bundle:
        checksum = hashlib.file_digest(bundle, "sha256").hexdigest()
    archive.with_suffix(".gz.sha256").write_text(f"{checksum}  {archive.name}\n")
    print(archive)


if __name__ == "__main__":
    main()
