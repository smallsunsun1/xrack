"""Build a versioned example pack from reviewed assets. Never upload or edit files."""

from __future__ import annotations

import argparse
import hashlib
import json
import os
from pathlib import Path
import re
import tempfile
import zipfile


def checked(root: Path, name: str, digest: str | None) -> bytes:
    path = root / name
    if not path.resolve().is_relative_to(root.resolve()) or path.is_symlink():
        raise ValueError(f"asset outside the example or symlink: {name}")
    data = path.read_bytes()
    if name.startswith("assets/") and hashlib.sha256(data).hexdigest() != digest:
        raise ValueError(f"unreviewed content: {name}")
    return data


def build(example: Path, output: Path, extensions: set[str]) -> str:
    extensions = {ext.lower() for ext in extensions}
    assets = example / "assets"
    manifest = (assets / "SOURCES.json").read_bytes()
    index = json.loads(manifest)
    entries = index["assets"]
    if index["schema"] != 1 or not entries or "SOURCES.json" in entries:
        raise ValueError("expected a non-empty schema 1 asset inventory")
    # Retain only the inventory while preparing a large collection.
    files: dict[str, str | None] = {
        "assets/SOURCES.json": hashlib.sha256(manifest).hexdigest()
    }
    for document in ["CREDITS.md", "ART.md"]:
        if (example / document).is_file():
            files[document] = None
    if "CREDITS.md" not in files:
        raise ValueError("missing CREDITS.md")
    notices = {
        p["notice"]["local"]: p["notice"]["sha256"]
        for p in index.get("packs", {}).values()
    }
    if legal := index.get("legal_code"):
        notices[legal["file"]] = legal["sha256"]
    for name, digest in notices.items():
        if not re.fullmatch(r"licenses/[\w.-]+\.txt", name):
            raise ValueError(f"invalid license path: {name}")
        files["assets/" + name] = digest
    selected = set()
    for name, entry in entries.items():
        if not re.fullmatch(r"[\w-][\w.-]*", name):
            raise ValueError(f"invalid asset filename: {name}")
        if Path(name).suffix.lower() in extensions:
            selected.add(name)
            files["assets/" + name] = entry["sha256"]
    if not selected:
        raise ValueError("no assets selected")
    unexpected = {
        p.name for p in assets.iterdir() if p.suffix.lower() in extensions
    } - selected
    if unexpected:
        raise ValueError(f"unlisted assets: {sorted(unexpected)}")
    if output.exists():
        raise FileExistsError(output)
    # Validate and compress one file at a time. Never publish a partial ZIP.
    with tempfile.TemporaryDirectory(dir=output.parent) as tmp:
        packed = Path(tmp) / "pack.zip"
        with zipfile.ZipFile(packed, "x") as archive:
            for name, digest in sorted(files.items()):
                # Stable timestamp and permissions, independent of the checkout.
                info = zipfile.ZipInfo(name)
                info.create_system = 3
                info.external_attr = 0o100644 << 16
                archive.writestr(
                    info,
                    checked(example, name, digest),
                    compress_type=zipfile.ZIP_DEFLATED,
                    compresslevel=9,
                )
        with packed.open("rb") as stream:
            checksum = hashlib.file_digest(stream, "sha256").hexdigest()
        os.link(packed, output)
    return checksum


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("example", type=Path)
    parser.add_argument("output", type=Path)
    parser.add_argument("--extensions", nargs="+", default=[".glb", ".png"])
    args = parser.parse_args()
    try:
        print(build(args.example, args.output, set(args.extensions)), args.output)
    except (OSError, KeyError, ValueError) as error:
        parser.error(str(error))


if __name__ == "__main__":
    main()
