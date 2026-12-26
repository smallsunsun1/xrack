"""Pack trusted XRack game libraries and inspect or unpack standard Cargo archives."""

import argparse
import hashlib
import io
import json
from pathlib import Path
import re
import shutil
import subprocess
import tarfile
from tempfile import TemporaryDirectory
import tomllib
from typing import Any

HOST_API = 1
MAX_BYTES = 64 * 1024 * 1024
MAX_FILES = 4096
MODULE = re.compile(r"[A-Za-z0-9_.-]{1,96}")
PACKAGE = re.compile(r"[A-Za-z0-9_-]{1,64}")


def positive(value: object) -> bool:
    return type(value) is int and 0 < value <= 0xFFFFFFFF


def inspect_crate(source: Path, output: Path | None = None) -> dict[str, Any]:
    """Read one crate without invoking Cargo, build scripts or a plugin factory."""
    if source.is_symlink() or source.stat().st_size > MAX_BYTES:
        raise ValueError(f"Invalid archive {source.name}")
    data = source.read_bytes()
    names: set[str] = set()
    manifest = b""
    total = 0
    with tarfile.open(fileobj=io.BytesIO(data), mode="r|gz") as archive:
        for item in archive:
            parts = item.name.split("/")
            if (
                not item.isfile()
                or len(parts) < 2
                or parts[0] != source.stem
                or any(p in ("", ".", "..") or p.rstrip(". ") != p for p in parts)
                or any(c in item.name for c in ("\\", ":", "\0"))
                or item.name.casefold() in names
                or len(names) >= MAX_FILES
                or item.size < 0
                or total + item.size > MAX_BYTES
            ):
                raise ValueError(f"Unsupported archive member {item.name!r}")
            names.add(item.name.casefold())
            total += item.size
            if parts[1:] != ["Cargo.toml"] and output is None:
                continue
            stream = archive.extractfile(item)
            if stream is None:
                raise ValueError("Unreadable file")
            payload = stream.read()
            if len(payload) != item.size:
                raise ValueError("Incomplete file")
            if parts[1:] == ["Cargo.toml"]:
                manifest = payload
            if output is not None:
                dest = output.joinpath(*parts)
                dest.parent.mkdir(parents=True, exist_ok=True)
                with dest.open("xb") as file:
                    file.write(payload)
    cargo = tomllib.loads(manifest.decode())
    pkg = cargo.get("package", {})
    name, version = pkg.get("name", ""), pkg.get("version", "")
    if not PACKAGE.fullmatch(name) or source.name != f"{name}-{version}.crate":
        raise ValueError("Archive name differs from Cargo manifest")
    info = pkg.get("metadata", {}).get("xrack", {})
    module = info.get("module", "")
    schema = info.get("schema", 1)
    requires = info.get("requires", {})
    if (
        not MODULE.fullmatch(module)
        or not positive(schema)
        or not positive(info.get("api"))
        or info["api"] != HOST_API
    ):
        raise ValueError(f"Missing or incompatible XRack module in {source.name}")
    if not isinstance(requires, dict) or any(
        not MODULE.fullmatch(k) or not positive(v) for k, v in requires.items()
    ):
        raise ValueError(f"Invalid dependency declarations in {source.name}")
    lib = cargo.get("lib", {}).get("path", "src/lib.rs")
    if f"{source.stem}/{lib}".casefold() not in names:
        raise ValueError(f"Missing library for {name}")
    return dict(
        package=name,
        version=version,
        archive=source.name,
        module=module,
        api=HOST_API,
        schema=schema,
        requires=requires,
        sha256=hashlib.sha256(data).hexdigest(),
    )


def catalog(folder: Path, output: Path | None = None) -> dict[str, Any]:
    crates = sorted(folder.glob("*.crate"))
    if not 1 <= len(crates) <= 64:
        raise ValueError("Expected between one and 64 plugin crates")
    entries: dict[str, dict[str, Any]] = {}
    packages: set[str] = set()
    for path in crates:
        desc = inspect_crate(path, output)
        if desc["module"] in entries or desc["package"] in packages:
            raise ValueError("Repeated module or package")
        entries[desc["module"]] = desc
        packages.add(desc["package"])
    resolved: list[str] = []
    pending: set[str] = set()

    def visit(module: str) -> None:
        if module in resolved:
            return
        if module in pending:
            raise ValueError(f"Dependency cycle at {module}")
        pending.add(module)
        for dep, schema in sorted(entries[module]["requires"].items()):
            if dep not in entries or entries[dep]["schema"] != schema:
                raise ValueError(f"{module} needs {dep} schema {schema}")
            visit(dep)
        pending.remove(module)
        resolved.append(module)

    for module in sorted(entries):
        visit(module)
    return {"format": 1, "modules": [entries[m] for m in resolved]}


def verify(folder: Path, output: Path | None = None) -> dict[str, Any]:
    index = folder / "plugins.json"
    if index.is_symlink() or index.stat().st_size > 1024 * 1024:
        raise ValueError("Invalid plugin index")
    expected = json.loads(index.read_bytes())
    actual = catalog(folder, output)
    if expected != actual:
        raise ValueError("Plugin index or archive changed")
    return actual


def build(folder: Path, manifest: Path, packages: list[str]) -> None:
    with TemporaryDirectory(prefix="xrack-cargo-") as tmp:
        for package in packages:
            if not PACKAGE.fullmatch(package):
                raise ValueError(f"Invalid Cargo package {package!r}")
            subprocess.run(
                [
                    "cargo",
                    "package",
                    "--offline",
                    "--manifest-path",
                    str(manifest),
                    "-p",
                    package,
                    "--allow-dirty",
                    "--no-verify",
                    "--exclude-lockfile",
                    "--target-dir",
                    tmp,
                ],
                check=True,
            )
        for path in (Path(tmp) / "package").glob("*.crate"):
            shutil.copyfile(path, folder / path.name)
    index = catalog(folder)
    if sorted(e["package"] for e in index["modules"]) != sorted(packages):
        raise ValueError("Cargo package set changed")
    (folder / "plugins.json").write_text(
        json.dumps(index, indent=2, sort_keys=True) + "\n", encoding="utf-8"
    )


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    commands = parser.add_subparsers(dest="operation", required=True)
    pack = commands.add_parser("pack")
    pack.add_argument("--manifest-path", type=Path, required=True)
    pack.add_argument("--package", "-p", action="append", required=True)
    pack.add_argument("--output", type=Path, required=True)
    commands.add_parser("verify").add_argument("folder", type=Path)
    unpack = commands.add_parser("unpack")
    unpack.add_argument("folder", type=Path)
    unpack.add_argument("--output", type=Path, required=True)
    args = parser.parse_args()
    if args.operation == "verify":
        print(json.dumps(verify(args.folder), indent=2))
        return
    dst = args.output.absolute()
    if dst.exists() or dst.is_symlink():
        parser.error("Choose a new output directory")
    dst.parent.mkdir(parents=True, exist_ok=True)
    with TemporaryDirectory(dir=dst.parent) as tmp:
        stage = Path(tmp) / "extensions"
        stage.mkdir()
        if args.operation == "pack":
            build(stage, args.manifest_path, args.package)
        else:
            verify(args.folder, stage)
        stage.rename(dst)
    print(dst)


if __name__ == "__main__":
    main()
