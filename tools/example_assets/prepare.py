"""Materialize pinned assets for local editing without replacing local changes."""

from __future__ import annotations

import hashlib
import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile

from python.runfiles import runfiles


def restore(destination: Path, inventory: Path, sources: list[Path]) -> None:
    entries = json.loads(inventory.read_text(encoding="utf-8"))["assets"]
    destination.mkdir(parents=True, exist_ok=True)
    if destination.is_symlink():
        raise ValueError(f"refusing to write into a symlink: {destination}")
    for source in sources:
        target = destination / source.name
        digest = entries[source.name]["sha256"]
        if target.is_symlink():
            raise ValueError(f"refusing to replace a symlink: {target}")
        if target.is_file():
            if hashlib.sha256(target.read_bytes()).hexdigest() != digest:
                raise ValueError(
                    f"{target} differs from the pinned asset. Move it aside to restore."
                )
            continue
        data = source.read_bytes()
        if hashlib.sha256(data).hexdigest() != digest:
            raise ValueError(f"asset checksum mismatch: {source.name}")
        # Publish a complete file without overwriting a concurrent editor save.
        with tempfile.TemporaryDirectory(dir=destination) as tmp:
            temp = Path(tmp) / "asset"
            temp.write_bytes(data)
            try:
                os.link(temp, target)
            except FileExistsError:
                if (
                    target.is_symlink()
                    or hashlib.sha256(target.read_bytes()).hexdigest() != digest
                ):
                    raise


def main() -> int:
    files = runfiles.Create()
    if not files:
        raise ValueError("missing Bazel runfiles")

    def locate(name: str) -> Path:
        path = files.Rlocation(name)
        if not path:
            raise FileNotFoundError(name)
        return Path(path)

    end = sys.argv.index("--")
    entry, inventory, executable, *sources = sys.argv[1:end]
    workspace = os.environ.get("BUILD_WORKSPACE_DIRECTORY")
    if not workspace:
        raise ValueError("use bazel run from the source checkout")
    source = Path(workspace) / entry
    if executable == "-" or not os.environ.get("XRACK_LIVE_FILE"):
        restore(
            source.parent / "assets", locate(inventory), [locate(p) for p in sources]
        )
    if executable == "-":
        print(f"Verified {len(sources)} assets for {entry}")
        return 0
    os.environ.setdefault("XRACK_LIVE_FILE", str(source))
    command = [str(locate(executable)), *sys.argv[end + 1 :]]
    if os.name == "nt":
        return subprocess.call(command)
    os.execv(command[0], command)


if __name__ == "__main__":
    try:
        sys.exit(main())
    except (OSError, KeyError, ValueError) as error:
        sys.exit(str(error))
