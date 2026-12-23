"""Build the relocatable catalog used by Studio, the CLI and the VSIX."""

from __future__ import annotations

import hashlib
import json
import re
import sys
import zipfile
from pathlib import Path
from typing import Any


def valid_path(name: str) -> bool:
    return bool(name) and all(
        re.fullmatch(r"[A-Za-z0-9_][A-Za-z0-9_.+-]*", part) and not part.endswith(".")
        for part in name.split("/")
    )


def index_assets(contents: dict[str, bytes]) -> bytes:
    """Match Studio's manifest for the files shipped by every launcher."""
    manifest: dict[str, Any] = json.loads(contents["assets.json"])
    fingerprints: dict[str, dict[str, int | str]] = {}
    for source in manifest["assets"].values():
        source["inputs"] = sorted(set(source["inputs"]))
        for name in source["inputs"]:
            if name not in contents:
                raise ValueError(f"Missing template asset input {name}")
            if name not in fingerprints:
                data = contents[name]
                fingerprints[name] = {
                    "bytes": len(data),
                    "sha256": hashlib.sha256(data).hexdigest(),
                }
    manifest.pop("source_fingerprints", None)
    if fingerprints:
        manifest["source_fingerprints"] = fingerprints
    return json.dumps(manifest, ensure_ascii=False, sort_keys=True, indent=2).encode(
        "utf-8"
    )


def pack(catalog: Path, inputs: set[str]) -> dict[str, Any]:
    data = json.loads(catalog.read_text(encoding="utf-8"))
    if data["version"] != 1 or not data["templates"]:
        raise ValueError("Expected a nonempty v1 project catalog")
    names: set[str] = set()
    payload: list[str | list[int]] = []
    indices: dict[bytes, int] = {}
    for template in data["templates"]:
        for key in [template["id"], *template.get("aliases", [])]:
            if key in names or not re.fullmatch("[a-z0-9][a-z0-9-]*", key):
                raise ValueError(f"Invalid or repeated template name {key}")
            names.add(key)
        files = template["files"]
        if template["entry"] not in files or len(
            set(k.casefold() for k in files)
        ) != len(files):
            raise ValueError(
                f"Missing entry or duplicate destination in {template['id']}"
            )
        if template["kind"] not in (
            "preview",
            "studio",
            "native",
            "cargo",
            "mobile",
            "python",
        ):
            raise ValueError("Unknown project type")
        replacements = template.pop("replace", {})
        contents: dict[str, bytes] = {}
        for name, source in files.items():
            if not valid_path(name) or not valid_path(source) or source not in inputs:
                raise ValueError(
                    f"Undeclared or invalid template input: {source} -> {name}"
                )
            content = Path(source).read_bytes()
            if name.endswith((".xr", ".xrtest")):
                for old, new in replacements.items():
                    content = content.replace(old.encode(), new.encode())
            if name.endswith(".xrtest"):
                scenario = json.loads(content)
                if scenario["source"] != template["entry"]:
                    raise ValueError(
                        f"Scenario does not reference the template entry: {name}"
                    )
            contents[name] = content
        if template["kind"] == "studio":
            contents["assets.json"] = index_assets(contents)
        for name, content in contents.items():
            if content not in indices:
                indices[content] = len(payload)
                payload.append(
                    list(content)
                    if name.endswith((".png", ".glb", ".wav"))
                    else content.decode("utf-8")
                )
            files[name] = indices[content]
    data["payload"] = payload
    return data


def archive(catalog: Path, name: str, output: Path) -> None:
    data = json.loads(catalog.read_text(encoding="utf-8"))
    template = next(t for t in data["templates"] if t["id"] == name)
    with zipfile.ZipFile(output, "w") as result:
        for path, index in sorted(template["files"].items()):
            content = data["payload"][index]
            info = zipfile.ZipInfo(path)
            info.create_system = 3
            info.external_attr = 0o100644 << 16
            result.writestr(
                info, content if isinstance(content, str) else bytes(content)
            )


def main() -> None:
    if sys.argv[1] == "archive":
        archive(Path(sys.argv[2]), sys.argv[3], Path(sys.argv[4]))
        return
    catalog, output, *sources = sys.argv[1:]
    result = pack(Path(catalog), {Path(source).as_posix() for source in sources})
    Path(output).write_text(
        json.dumps(result, ensure_ascii=False, separators=(",", ":")), encoding="utf-8"
    )


if __name__ == "__main__":
    main()
