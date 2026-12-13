"""Transfer XRack runtime bundles over the device's local development channel."""

from __future__ import annotations

from dataclasses import dataclass
from pathlib import Path, PurePosixPath
import re
import secrets
import shlex
import shutil
import subprocess
import tarfile
import time

from build_loop import RunError


def validate_bundle(archive: tarfile.TarFile) -> None:
    files: set[str] = set()
    for item in archive:
        path = PurePosixPath(item.name)
        if (
            not item.isfile()
            or path.is_absolute()
            or ".." in path.parts
            or "\\" in item.name
            or item.name != str(path)
            or item.name in files
            or not (
                item.name in ("ui.mlir", "ui.json")
                or item.name.startswith("XRackResources.bundle/")
            )
        ):
            raise RunError(f"Invalid live bundle member {item.name!r}")
        files.add(item.name)
    if not {"ui.mlir", "ui.json"}.issubset(files):
        raise RunError("Missing MLIR or interface in the mobile live bundle")


@dataclass
class LiveDevice:
    """Only a separately identified development app can receive updates."""

    device: str
    app_id: str
    adb: str | None = None
    cache: Path | None = None

    def android(self, script: str, package: Path | None = None) -> str:
        if not self.adb:
            raise RunError("Missing ADB for Android live session")
        arguments = [
            self.adb,
            "-s",
            self.device,
            "shell",
            "-T",
            "run-as " + self.app_id + " sh -c " + shlex.quote(script),
        ]
        if package:
            with package.open("rb") as data:
                result = subprocess.run(
                    arguments, stdin=data, capture_output=True, timeout=120
                )
        else:
            result = subprocess.run(
                arguments, stdin=subprocess.DEVNULL, capture_output=True, timeout=15
            )
        if result.returncode:
            raise RunError(
                (result.stderr + result.stdout).decode(errors="replace").strip()
                or "run-as failed"
            )
        return result.stdout.decode(errors="replace").strip()

    def stage(self, package: Path, initial: bool) -> str:
        if not re.fullmatch(r"[a-zA-Z0-9_.-]+\.live", self.app_id):
            raise RunError(
                "Live deployment requires an app with a separate .live identifier"
            )
        token = secrets.token_hex(16)
        name = "current" if initial else "request"
        with tarfile.open(package, "r:") as archive:
            validate_bundle(archive)
            if self.cache:
                directory = self.cache / token
                directory.mkdir(parents=True)
                for item in archive:
                    output = directory / item.name
                    output.parent.mkdir(parents=True, exist_ok=True)
                    source = archive.extractfile(item)
                    if source is None:
                        raise RunError(f"Cannot read {item.name}")
                    with source, output.open("xb") as destination:
                        shutil.copyfileobj(source, destination)
                if initial:
                    (self.cache / "request").unlink(missing_ok=True)
                temporary = directory / "pending"
                temporary.write_text(token, encoding="ascii")
                temporary.replace(self.cache / name)
            else:
                reset = ": > request;" if initial else ""
                self.android(
                    f"set -e; mkdir -p cache/xrack-live; cd cache/xrack-live; mkdir {token}; "
                    f"tar -xf - -C {token}; {reset} printf %s {token} > {token}/pending; "
                    f"mv {token}/pending {name}",
                    package,
                )
        return token

    def reply(self) -> str:
        if self.cache:
            try:
                return (self.cache / "response").read_text(encoding="utf-8")
            except FileNotFoundError:
                return ""
        return self.android(
            "cd cache/xrack-live && if test -f response; then cat response; fi"
        )

    def reload(self, package: Path) -> None:
        started = time.monotonic()
        token = self.stage(package, initial=False)
        while time.monotonic() - started < 30:
            generation, _, status = self.reply().partition("\n")
            if generation == token:
                if status != "ok":
                    raise RunError(f"UI rejected the update: {status}")
                print(
                    f"Reloaded {self.app_id} in place in {time.monotonic() - started:.2f}s",
                    flush=True,
                )
                return
            time.sleep(0.1)
        raise RunError(
            f"No response from {self.app_id}. Return to the app or restart the live command."
        )
