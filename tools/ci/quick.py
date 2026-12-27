"""Inexpensive checks shared by main pushes and the release candidate entry point."""

import subprocess
import sys

from check_boundaries import ROOT, module_layout, rust_sources


def main() -> None:
    errors = module_layout(rust_sources())
    if errors:
        sys.exit("\n".join(errors))
    subprocess.run([sys.executable, "tools/release/version.py", "check"], cwd=ROOT, check=True)
    subprocess.run([sys.executable, "tools/ci/host_types.py"], cwd=ROOT, check=True)
    subprocess.run(
        [sys.executable, "-m", "unittest", "discover", "-s", "tools/ci"],
        cwd=ROOT,
        check=True,
    )


if __name__ == "__main__":
    main()
