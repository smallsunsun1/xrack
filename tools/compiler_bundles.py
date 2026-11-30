"""Prepare the host Cargo payloads from Bazel release artifacts."""

import gzip
import hashlib
import json
import lzma
import os
from pathlib import Path, PurePosixPath
import shutil
import subprocess
import tarfile
import tomllib

ROOT = Path(
    os.environ.get("XRACK_RELEASE_SOURCE_ROOT", Path(__file__).resolve().parents[1])
).resolve()


def hosts():
    return sorted(path.parent.name for path in (ROOT / "bundles/compiler").glob("*/Cargo.toml"))


def crate_name(host):
    return f"xrackc-bin-{host}"


def workspace_version():
    with (ROOT / "Cargo.toml").open("rb") as manifest:
        return tomllib.load(manifest)["workspace"]["package"]["version"]


def stage_workspace(destination):
    destination.mkdir()
    for name in ("Cargo.toml", "Cargo.lock", "README.md", "LICENSE-APACHE", "LICENSE-MIT"):
        shutil.copyfile(ROOT / name, destination / name)
    toolchain = ROOT / "rust-toolchain.toml"
    if toolchain.is_file():
        shutil.copyfile(toolchain, destination / toolchain.name)
    for name in ("crates", "bundles", "bindings/python"):
        shutil.copytree(ROOT / name, destination / name)


def verified_archive(archives, version, host):
    stem = f"xrackc-{version}-{host}"
    archive = archives / f"{stem}.tar.gz"
    checksum = archive.with_suffix(".gz.sha256").read_text().split()
    with archive.open("rb") as bundle:
        digest = hashlib.file_digest(bundle, "sha256").hexdigest()
    if checksum != [digest, archive.name]:
        raise ValueError(f"{archive}: invalid release checksum")
    return archive, digest


def archive_members(bundle, archive):
    stem = archive.name.removesuffix(".tar.gz")
    for entry in bundle:
        path = PurePosixPath(entry.name)
        if (
            path.parts[:1] != (stem,)
            or len(path.parts) < 2
            or ".." in path.parts
            or "\\" in entry.name
            or ":" in entry.name
            or not entry.isfile()
        ):
            raise ValueError(f"{archive}: invalid member {entry.name}")
        yield path.relative_to(stem), entry


def extract_compiler(archive, destination):
    executable = "xrackc.exe" if "windows" in archive.name else "xrackc"
    with tarfile.open(archive, "r:gz") as bundle:
        for relative, entry in archive_members(bundle, archive):
            if relative == PurePosixPath(executable):
                output = destination / executable
                with bundle.extractfile(entry) as source, output.open("xb") as target:
                    shutil.copyfileobj(source, target)
                output.chmod(0o755)
                return output
    raise ValueError(f"{archive}: missing {executable}")


def install_bundle(
    workspace: Path, archives: Path, version: str, host: str, source_commit: str
) -> dict[str, str | None]:
    archive, digest = verified_archive(archives, version, host)
    package = workspace / "bundles/compiler" / host
    windows = "windows" in host
    executable = "xrackc.exe" if windows else "xrackc"
    with (workspace / "crates/xrack-build/Cargo.toml").open("rb") as manifest:
        bundled = tomllib.load(manifest).get("features", {}).get("bundled", ())
    supports_xz = "dep:lzma-rust2" in bundled
    payload = "xrackc.xz" if supports_xz else "xrackc.gz"
    arm64_filter = supports_xz and host.startswith("aarch64-") and not windows
    filters = [{"id": lzma.FILTER_LZMA2, "preset": 8}]
    if host.startswith("x86_64-"):
        # Normalize relative branch targets before compressing x86 instructions.
        filters.insert(0, {"id": lzma.FILTER_X86})
    compiler_digest = hashlib.sha256()
    native_tail: bytes | None = None
    found = False
    with tarfile.open(archive, "r:gz") as bundle:
        for relative, entry in archive_members(bundle, archive):
            if relative == PurePosixPath(executable):
                if found or entry.size == 0:
                    raise ValueError(f"{archive}: invalid compiler entry")
                with bundle.extractfile(entry) as source, (package / payload).open("wb") as output:
                    if arm64_filter:
                        # Use XZ Utils for ARM64 BCJ on older Python versions.
                        # The bundled Rust decoder supports the filter.
                        xz = shutil.which("xz")
                        if xz is None:
                            raise RuntimeError(f"XZ Utils 5.4 or later is required to package {host}")
                        contents: bytes = source.read()
                        compiler_digest.update(contents)
                        subprocess.run(
                            (xz, "--threads=1", "--arm64", "--lzma2=preset=8", "--stdout"),
                            input=contents, stdout=output, check=True,
                        )
                    else:
                        writer = (
                            lzma.LZMAFile(output, "wb", filters=filters)
                            if supports_xz
                            else gzip.GzipFile(filename="", mode="wb", fileobj=output, mtime=0)
                        )
                        with writer as compressed:
                            for chunk in iter(lambda: source.read(1024 * 1024), b""):
                                compiler_digest.update(chunk)
                                compressed.write(chunk)
                found = True
            elif relative.as_posix() == "mlir/xrack_mlir_native.lib.xz.tail" and windows:
                native_tail = bundle.extractfile(entry).read()
                (package / "mlir-tail.xz").write_bytes(native_tail)
            elif relative.parts[:1] == ("licenses",) or relative.name in ("LICENSE-APACHE", "LICENSE-MIT"):
                destination = package.joinpath(*relative.parts)
                destination.parent.mkdir(parents=True, exist_ok=True)
                with bundle.extractfile(entry) as source, destination.open("wb") as output:
                    shutil.copyfileobj(source, output)
    if not found:
        raise ValueError(f"{archive}: missing {executable}")

    manifest = package / "Cargo.toml"
    text = manifest.read_text()
    if 'publish = false' not in text or 'path = "../stub.rs"' not in text:
        raise ValueError(f"{manifest}: expected a compiler placeholder")
    manifest.write_text(text.replace("publish = false\n", "").replace('../stub.rs', 'src/lib.rs'))
    (package / "src").mkdir()
    source = f'pub const COMPILER: &[u8] = include_bytes!("../{payload}");\n'
    if windows:
        source += ('pub const MLIR_TAIL: &[u8] = include_bytes!("../mlir-tail.xz");\n'
                   if native_tail else 'pub const MLIR_TAIL: &[u8] = &[];\n')
    (package / "src/lib.rs").write_text(source)
    provenance = {
        "version": version,
        "host": host,
        "source_commit": source_commit,
        "archive_sha256": digest,
        "compiler_sha256": compiler_digest.hexdigest(),
        "mlir_tail_sha256": hashlib.sha256(native_tail).hexdigest() if native_tail else None,
    }
    (package / "release.json").write_text(json.dumps(provenance, sort_keys=True) + "\n")
    return provenance
