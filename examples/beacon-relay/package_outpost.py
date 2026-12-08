"""Archive Outpost Traverse and the assets it loads beside its executable."""

from __future__ import annotations

import argparse
import shutil
import stat
from pathlib import Path
from zipfile import ZIP_DEFLATED, ZipFile, ZipInfo


def add_file(archive: ZipFile, source: Path, member: str, mode: int) -> None:
    info = ZipInfo(member)
    info.create_system = 3
    info.external_attr = (stat.S_IFREG | mode) << 16
    info.compress_type = ZIP_DEFLATED
    with source.open("rb") as data, archive.open(info, "w") as target:
        shutil.copyfileobj(data, target)


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--executable", type=Path, required=True)
    parser.add_argument("--assets", type=Path, nargs=2, required=True)
    parser.add_argument("--output", type=Path, required=True)
    args = parser.parse_args()
    executable: Path = args.executable
    assets: list[Path] = args.assets
    output: Path = args.output
    if {asset.name for asset in assets} != {"ridge.gltf", "basin.gltf"}:
        parser.error("expected the ridge.gltf and basin.gltf sector assets")

    with ZipFile(output, "w") as archive:
        add_file(archive, executable, executable.name, 0o755)
        for asset in sorted(assets, key=lambda path: path.name):
            add_file(archive, asset, f"sector-assets/{asset.name}", 0o644)


if __name__ == "__main__":
    main()
