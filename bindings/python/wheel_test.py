"""Install and exercise the final wheel with Bazel's Python."""

import platform
import subprocess
import sys
import tempfile
from pathlib import Path

from installer import install
from installer.destinations import SchemeDictionaryDestination
from installer.sources import WheelFile
from python.runfiles import runfiles


def main() -> None:
    files = runfiles.Create()
    if files is None:
        raise RuntimeError("Bazel runfiles are required to test a wheel")
    paths: list[Path] = []
    for name in sys.argv[1:]:
        path = files.Rlocation(name)
        if path is None:
            raise FileNotFoundError(f"Wheel test runfile not found: {name}")
        paths.append(Path(path).absolute())
    wheel, test, example = paths
    with tempfile.TemporaryDirectory(prefix="xrack-wheel-") as temporary:
        root = Path(temporary)
        site = root / "site-packages"
        script_kind = "posix"
        if sys.platform == "win32":
            script_kind = "win-arm64" if platform.machine().lower() == "arm64" else "win-amd64"
        destination = SchemeDictionaryDestination(
            {
                "purelib": str(site),
                "platlib": str(site),
                "scripts": str(root / "scripts"),
                "headers": str(root / "include"),
                "data": str(root),
            },
            interpreter=sys.executable,
            script_kind=script_kind,
        )
        with WheelFile.open(wheel) as source:
            install(source, destination, {})
        subprocess.run(
            [
                sys.executable,
                "-I",
                "-c",
                "import runpy, sys; site, test, example = sys.argv[1:]; "
                "sys.path.insert(0, site); sys.argv[:] = [test, example]; "
                "runpy.run_path(test, run_name='__main__')",
                str(site),
                str(test),
                str(example),
            ],
            cwd=root,
            check=True,
            timeout=60,
        )


if __name__ == "__main__":
    main()
