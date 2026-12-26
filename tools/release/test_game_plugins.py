"""Verify a trusted XRack example host using only freshly packaged plugins."""

import json
import os
from pathlib import Path
import shutil
import subprocess
from tempfile import TemporaryDirectory
import tomllib

from game_plugins import build, verify

ROOT = Path(__file__).resolve().parents[2]
EXAMPLE = ROOT / "examples/game-plugin"


def main() -> None:
    env = os.environ.copy()
    env.setdefault("CARGO_TARGET_DIR", str(ROOT / ".tools/cargo-build/plugin-consumer"))
    with TemporaryDirectory() as temporary:
        work = Path(temporary).resolve()
        dist = work / "dist"
        dist.mkdir()
        build(dist, EXAMPLE / "Cargo.toml", ["recharge-example", "meter-example"])
        index = verify(dist, work / "vendor")
        module_paths = {
            row["package"]: work / "vendor" / Path(row["archive"]).stem
            for row in index["modules"]
        }
        consumer = EXAMPLE / "consumer"
        shutil.copytree(consumer / "src", work / "src")
        original = tomllib.loads((consumer / "Cargo.toml").read_text(encoding="utf-8"))
        manifest = [
            "[workspace]",
            "[package]",
            'name = "installed-host"',
            'version = "0.1.0"',
            'edition = "2024"',
            "[dependencies]",
        ]
        for name, dependency in original["dependencies"].items():
            package = dependency.get("package", name)
            manifest.append(
                f'{name} = {{ package = "{package}", version = "{dependency["version"]}" }}'
            )
        # Only the unpublished SDK itself is supplied by the main checkout.
        manifest.append("[patch.crates-io]")
        paths = module_paths | {
            name: ROOT / "crates" / name for name in ("xrack-ecs", "xrack-game")
        }
        for name, path in paths.items():
            manifest.append(f"{name} = {{ path = {json.dumps(str(path))} }}")
        (work / "Cargo.toml").write_text("\n".join(manifest) + "\n", encoding="utf-8")
        metadata = json.loads(
            subprocess.check_output(
                ["cargo", "metadata", "--format-version", "1", "--offline"],
                cwd=work,
                env=env,
            )
        )
        for name, path in module_paths.items():
            resolved = [
                Path(row["manifest_path"]).resolve().parent
                for row in metadata["packages"]
                if row["name"] == name
            ]
            if resolved != [path]:
                raise ValueError(f"Wrong plugin source for {name}")
        subprocess.run(
            ["cargo", "run", "--locked", "--offline", "--jobs", "2"],
            cwd=work,
            env=env,
            check=True,
        )


if __name__ == "__main__":
    main()
