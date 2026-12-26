"""Prepare the host Cargo payloads from Bazel release artifacts."""

from collections.abc import Iterable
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
    os.environ.get("XRACK_RELEASE_SOURCE_ROOT", Path(__file__).resolve().parents[2])
).resolve()
COMPILER_HEAD_SIZE = 8_900_000
CRATES_IO_SIZE_LIMIT = 10_000_000


def hosts():
    return sorted(path.parent.name for path in (ROOT / "bundles/compiler").glob("*/Cargo.toml"))


def lsp_runtime_dlls(host: str) -> tuple[str, ...]:
    """DLLs deployed beside the Windows language server and preview host."""
    if not host.endswith("-pc-windows-msvc"):
        return ()
    redirect = "mimalloc-redirect-arm64.dll" if host.startswith("aarch64-") else "mimalloc-redirect.dll"
    return ("mimalloc-override.dll", redirect)


def crate_name(host):
    return f"xrackc-bin-{host}"


def compiler_tail_package(workspace: Path, host: str) -> Path | None:
    package = workspace / "bundles/compiler-tail" / host
    if (package / "Cargo.toml").is_file():
        return package
    return None


def compiler_tail_crate_name(host: str) -> str:
    return f"{crate_name(host)}-tail"


def workspace_version(workspace: Path = ROOT) -> str:
    with (workspace / "Cargo.toml").open("rb") as manifest:
        return tomllib.load(manifest)["workspace"]["package"]["version"]


def verify_package_sizes(directory: Path, version: str, packages: Iterable[str]) -> None:
    oversized: list[str] = []
    for name in packages:
        artifact = directory / f"{name}-{version}.crate"
        size = artifact.stat().st_size
        remaining = CRATES_IO_SIZE_LIMIT - size
        print(f"{artifact.name}: {size:,} / {CRATES_IO_SIZE_LIMIT:,} bytes", flush=True)
        if remaining < 0:
            oversized.append(f"{artifact.name} by {-remaining:,} bytes")
    if oversized:
        raise ValueError(f"Exceeds the crates.io limit of {CRATES_IO_SIZE_LIMIT:,} bytes: {', '.join(oversized)}")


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

    tail_package = compiler_tail_package(workspace, host)
    compiler_tail_digest: str | None = None
    if tail_package is not None:
        # Windows compiler crates also carry the existing compressed MLIR tail.
        head_size = COMPILER_HEAD_SIZE - len(native_tail or b"")
        if head_size < 6:
            raise ValueError(f"{archive}: MLIR tail leaves no room for the compiler header")
        with (package / payload).open("r+b") as head:
            head.seek(head_size)
            tail: bytes = head.read()
            if tail:
                head.truncate(head_size)
        (tail_package / "compiler-tail").write_bytes(tail)
        compiler_tail_digest = hashlib.sha256(tail).hexdigest()
        tail_manifest = tail_package / "Cargo.toml"
        tail_text = tail_manifest.read_text()
        if 'publish = false' not in tail_text or 'path = "../stub.rs"' not in tail_text:
            raise ValueError(f"{tail_manifest}: expected a compiler tail placeholder")
        tail_manifest.write_text(tail_text.replace("publish = false\n", "").replace("../stub.rs", "src/lib.rs"))
        (tail_package / "src").mkdir()
        (tail_package / "src/lib.rs").write_text(
            'pub const COMPILER_TAIL: &[u8] = include_bytes!("../compiler-tail");\n'
        )
        if (package / "licenses").is_dir():
            shutil.copytree(package / "licenses", tail_package / "licenses")
        for license_name in ("LICENSE-MIT", "LICENSE-APACHE"):
            if (package / license_name).is_file():
                shutil.copyfile(package / license_name, tail_package / license_name)

    manifest = package / "Cargo.toml"
    text = manifest.read_text()
    if 'publish = false' not in text or 'path = "../stub.rs"' not in text:
        raise ValueError(f"{manifest}: expected a compiler placeholder")
    manifest.write_text(text.replace("publish = false\n", "").replace('../stub.rs', 'src/lib.rs'))
    (package / "src").mkdir()
    source = f'pub const COMPILER: &[u8] = include_bytes!("../{payload}");\n'
    stub = workspace / "bundles/compiler/stub.rs"
    if "pub const UI_MODULES:" in stub.read_text(encoding="utf-8"):
        # Use the staged tag's modules, including their relative import paths.
        ui = package / "ui"
        shutil.copytree(workspace / "crates/xrack/ui", ui)
        source += "pub const UI_MODULES: &[(&str, &[u8])] = &[\n"
        for module in sorted(path for path in ui.rglob("*") if path.is_file()):
            relative = module.relative_to(ui).as_posix()
            name = json.dumps(relative, ensure_ascii=False)
            include = json.dumps(f"../ui/{relative}", ensure_ascii=False)
            source += f"    ({name}, include_bytes!({include})),\n"
        source += "];\n"
    if tail_package is not None:
        tail_module = compiler_tail_crate_name(host).replace("-", "_")
        source += f"pub use {tail_module}::COMPILER_TAIL;\n"
    if windows:
        source += ('pub const MLIR_TAIL: &[u8] = include_bytes!("../mlir-tail.xz");\n'
                   if native_tail else 'pub const MLIR_TAIL: &[u8] = &[];\n')
    (package / "src/lib.rs").write_text(source, encoding="utf-8")
    provenance = {
        "version": version,
        "host": host,
        "source_commit": source_commit,
        "archive_sha256": digest,
        "compiler_sha256": compiler_digest.hexdigest(),
        "mlir_tail_sha256": hashlib.sha256(native_tail).hexdigest() if native_tail else None,
    }
    if tail_package is not None:
        provenance["compiler_tail_sha256"] = compiler_tail_digest
        (tail_package / "release.json").write_text(json.dumps(provenance, sort_keys=True) + "\n")
    (package / "release.json").write_text(json.dumps(provenance, sort_keys=True) + "\n")
    return provenance
