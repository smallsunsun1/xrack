"""Run the ADB downloaded by the pinned Bazel Android SDK."""

import os
import subprocess
import sys
from pathlib import Path

from python.runfiles import runfiles


def main() -> None:
    files = runfiles.Create()
    if files is None or len(sys.argv) < 2:
        raise SystemExit("Run ADB with bazel run //bazel:adb -- <arguments>")
    location = files.Rlocation(sys.argv[1])
    if location is None:
        raise SystemExit("The Bazel Android SDK did not provide ADB")
    adb = str(Path(location).resolve(strict=True))
    args = [adb, *sys.argv[2:]]
    if os.name == "nt":
        # Wait for ADB so the Windows Bazel launcher returns its status
        # and keeps the extracted runfiles alive through process exit.
        result = subprocess.run(args, check=False)
        if result.returncode > 255:
            print(
                f"ADB failed with Windows status {result.returncode:#x}",
                file=sys.stderr,
            )
        raise SystemExit(result.returncode)
    os.execv(adb, args)


if __name__ == "__main__":
    main()
