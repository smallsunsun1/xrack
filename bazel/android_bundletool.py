"""Run bundletool with the AAPT2 and ADB from the pinned Android SDK."""

import os
import sys
from pathlib import Path

from python.runfiles import runfiles


def main() -> None:
    files = runfiles.Create()
    if files is None or len(sys.argv) < 4:
        raise SystemExit(
            "Run bundletool with bazel run //bazel:bundletool -- <arguments>"
        )

    tools: list[str] = []
    for name, resource in zip(("bundletool", "aapt2", "adb"), sys.argv[1:4]):
        location = files.Rlocation(resource)
        if not location:
            raise SystemExit(f"The Bazel Android toolchain did not provide {name}")
        tools.append(str(Path(location).absolute()))

    bundletool, aapt2, adb = tools
    arguments = sys.argv[4:]
    if arguments:
        command = arguments[0]
        flags = {argument.split("=", 1)[0] for argument in arguments[1:]}
        if command == "build-apks" and "--aapt2" not in flags:
            arguments.append(f"--aapt2={aapt2}")
        uses_adb = command in ("get-device-spec", "install-apks") or (
            command == "build-apks" and "--connected-device" in flags
        )
        if uses_adb and "--adb" not in flags:
            arguments.append(f"--adb={adb}")

    os.execve(bundletool, [bundletool, *arguments], {**os.environ, **files.EnvVars()})


if __name__ == "__main__":
    main()
