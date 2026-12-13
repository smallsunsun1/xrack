"""Stage declared module inputs and write a deterministic, device-ready tar."""

import argparse
from pathlib import Path
import shutil
import subprocess
import sys
import tarfile
import tempfile


def bundle(
    compiler: Path, ui: Path, sources: list[Path], assets: list[Path], out: Path
) -> None:
    with tempfile.TemporaryDirectory() as directory:
        base = Path(directory)
        source = base / "src"
        output = base / "compiled"
        options = ["--restrict-assets", "--restrict-sources"]
        for kind, files in (("", [ui]), ("--source", sources), ("--asset", assets)):
            for path in files:
                relative = path.relative_to(ui.parent)
                if ".." in relative.parts:
                    raise ValueError(f"Live inputs must be under {ui.parent}: {path}")
                staged = source / relative
                staged.parent.mkdir(parents=True, exist_ok=True)
                shutil.copyfile(path, staged)
                if kind:
                    options.extend((kind, str(relative)))
        # Keep references in diagnostics relative to the application package.
        result = subprocess.run(
            [
                str(compiler.resolve()),
                "--emit",
                "runtime-bundle",
                "--bundle-root",
                ".",
                *options,
                ui.name,
                "-o",
                str(output),
            ],
            cwd=source,
            stderr=subprocess.PIPE,
            text=True,
            check=False,
        )
        # xrackc canonicalizes runtime bundle paths. Point diagnostics back to
        # the declared input instead of the ephemeral tree in this action.
        for path in [ui, *sources, *assets]:
            staged_path = source / path.relative_to(ui.parent)
            result.stderr = result.stderr.replace(str(staged_path.resolve()), str(path))
        sys.stderr.write(result.stderr)
        result.check_returncode()
        with tarfile.open(out, "w", format=tarfile.PAX_FORMAT) as archive:
            for path in sorted(output.rglob("*")):
                if not path.is_file() or path.name == ".xrack-runtime-bundle":
                    continue
                entry = tarfile.TarInfo(path.relative_to(output).as_posix())
                entry.size = path.stat().st_size
                entry.mode = 0o600
                with path.open("rb") as stream:
                    archive.addfile(entry, stream)


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--compiler", type=Path, required=True)
    parser.add_argument("--ui", type=Path, required=True)
    parser.add_argument("--out", type=Path, required=True)
    parser.add_argument("--source", type=Path, action="append", default=[])
    parser.add_argument("--asset", type=Path, action="append", default=[])
    args = parser.parse_args()
    try:
        bundle(args.compiler, args.ui, args.source, args.asset, args.out)
    except subprocess.CalledProcessError as error:
        parser.exit(error.returncode)
    except (OSError, ValueError) as error:
        parser.exit(1, f"{error}\n")


if __name__ == "__main__":
    main()
