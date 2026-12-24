"""Readiness and installation checks for previously exported XRack games."""

from __future__ import annotations

import argparse
import hashlib
import json
import os
from pathlib import Path
import plistlib
import re
import subprocess
import sys
import tempfile
import time
from typing import Any
from zipfile import ZipFile

from python.runfiles import runfiles
from run_app import Android, RunError, android_devices, command, launcher, tool


def ios_hardware(devices: list[dict[str, Any]]) -> list[str]:
    result: list[str] = []
    for device in devices:
        hardware = device.get("hardwareProperties", {})
        link = device.get("connectionProperties", {})
        if (
            hardware.get("platform") == "iOS"
            and hardware.get("reality") == "physical"
            and link.get("tunnelState") in ("connected", "available")
            and link.get("pairingState") == "paired"
        ):
            result.append(device["identifier"])
    return result


def android_hardware(adb: str) -> list[str]:
    devices = android_devices(command(adb, "devices", "-l"))
    result: list[str] = []
    for device in devices:
        if device.state != "device" or device.identifier.startswith("emulator-"):
            continue
        prop = Android(adb, "", device.identifier).call
        if (
            prop("shell", "getprop", "ro.kernel.qemu") == "1"
            or prop("shell", "getprop", "ro.boot.qemu") == "1"
        ):
            continue
        result.append(device.identifier)
    return result


def sha256(file: Path) -> str:
    with file.open("rb") as data:
        return hashlib.file_digest(data, "sha256").hexdigest()


def apple(*args: str) -> dict[str, Any]:
    with tempfile.TemporaryDirectory() as folder:
        result = Path(folder) / "result.json"
        command(
            "xcrun",
            "devicectl",
            *args,
            "--timeout",
            "90",
            "--json-output",
            str(result),
            timeout=100,
        )
        return json.loads(result.read_bytes())["result"]


def selected(
    args: argparse.Namespace, report: dict[str, Any], devices: list[str]
) -> bool:
    report["connected_hardware"] = devices
    if args.device is None:
        return False
    if args.device not in devices:
        raise RunError("Select a connected physical device from the preflight report")
    report["device"] = args.device
    return True


def verify_android(args: argparse.Namespace, report: dict[str, Any]) -> None:
    adb = tool(args.adb)
    files = runfiles.Create()
    env = {**os.environ, **files.EnvVars()} if files else None
    command(tool(args.signer), "verify", str(args.package), env=env)
    report["signed"] = True
    app_id, activity = launcher(
        command(tool(args.aapt2), "dump", "badging", str(args.package), env=env)
    )
    report.update(application=app_id, launcher=activity, sha256=sha256(args.package))
    with ZipFile(args.package) as package:
        abis = sorted(
            {
                p.split("/")[1]
                for p in package.namelist()
                if re.fullmatch("lib/[^/]+/lib[^/]+[.]so", p)
            }
        )
        report["abis"] = abis
        if (
            not abis
            or "classes.dex" not in package.namelist()
            or package.testzip() is not None
        ):
            raise RunError("The APK is incomplete or corrupt")
    if not selected(args, report, android_hardware(adb)):
        return
    phone = Android(adb, tool(args.aapt2), args.device)
    supported = phone.call("shell", "getprop", "ro.product.cpu.abilist").split(",")
    if not set(supported).intersection(abis):
        raise RunError("Device ABI is not packaged")
    if sha256(args.package) != report["sha256"]:
        raise RunError("APK changed during preflight")
    phone.install(args.package, args.screenshot)
    report["first_frame_observed"] = True
    pid = phone.call("shell", "pidof", app_id)
    time.sleep(args.observe)
    if not pid.isdecimal() or phone.call("shell", "pidof", app_id) != pid:
        raise RunError("Game exited or restarted during observation")
    report.update(pid=int(pid), verified=True)


def verify_ios(args: argparse.Namespace, report: dict[str, Any]) -> None:
    app = args.package
    info = plistlib.loads((app / "Info.plist").read_bytes())
    executable = info["CFBundleExecutable"]
    if not re.fullmatch(r"[\w.-]+", executable) or executable in (".", ".."):
        raise RunError("Invalid application executable")
    binary = app / executable
    if binary.is_symlink():
        raise RunError("Expected a regular game executable")
    build = command("xcrun", "vtool", "-show-build", str(binary))
    if not re.search(r"^\s*platform IOS\s*$", build, re.MULTILINE):
        raise RunError("Expected an iOS device application, not a simulator build")
    app_id = info["CFBundleIdentifier"]
    report.update(
        application=app_id,
        sha256=sha256(binary),
        provisioned=(app / "embedded.mobileprovision").is_file(),
    )
    report["signed"] = (
        subprocess.run(
            ["codesign", "--verify", "--deep", "--strict", str(app)],
            capture_output=True,
        ).returncode
        == 0
    )
    devices = ios_hardware(apple("list", "devices")["devices"])
    if not selected(args, report, devices):
        return
    if not report["signed"] or not report["provisioned"]:
        raise RunError("Physical iOS installation requires a signed, provisioned app")
    if sha256(binary) != report["sha256"]:
        raise RunError("App changed during preflight")
    apple("device", "install", "app", "--device", args.device, str(app))
    launched = apple("device", "process", "launch", "--device", args.device, app_id)
    pid = launched.get("process", {}).get("processIdentifier")
    if not isinstance(pid, int) or pid <= 0:
        raise RunError("Missing launch process identifier")
    time.sleep(args.observe)
    processes = apple("device", "info", "processes", "--device", args.device)[
        "runningProcesses"
    ]
    if not any(p.get("processIdentifier") == pid for p in processes):
        raise RunError("Game exited during observation")
    report.update(pid=pid, verified=True, first_frame_observed=None)


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--signer", required=True)
    parser.add_argument("--adb", required=True)
    parser.add_argument("--aapt2", required=True)
    parser.add_argument("--package", type=Path, required=True)
    parser.add_argument(
        "--device", help="Explicit physical device identifier, requires --install"
    )
    parser.add_argument(
        "--install",
        action="store_true",
        help="Install or update this application and launch it",
    )
    parser.add_argument("--report", type=Path, required=True)
    parser.add_argument(
        "--observe", type=int, default=5, choices=range(1, 121), metavar="SECONDS"
    )
    parser.add_argument("--screenshot", type=Path)
    args = parser.parse_args()
    if args.install != bool(args.device):
        parser.error("Use --install and --device together")
    root = Path(os.environ.get("BUILD_WORKING_DIRECTORY", os.getcwd()))
    args.package = (root / args.package).resolve(strict=True)
    args.report = root / args.report
    if args.screenshot:
        args.screenshot = root / args.screenshot
        if (
            not args.install
            or args.package.suffix != ".apk"
            or args.screenshot.suffix != ".png"
            or args.screenshot.exists()
            or args.screenshot.resolve() == args.report.resolve()
        ):
            parser.error("Choose a new PNG path for an Android installation")
    report: dict[str, Any] = {
        "verified": False,
        "mode": "install" if args.install else "preflight",
    }
    with args.report.open("x", encoding="utf-8") as out:
        try:
            if args.package.suffix == ".apk":
                verify_android(args, report)
            elif args.package.suffix == ".app":
                verify_ios(args, report)
            else:
                raise RunError("Expected an APK or an unpacked device .app")
            report["preflight_complete"] = True
        except (
            RunError,
            OSError,
            ValueError,
            KeyError,
            subprocess.SubprocessError,
        ) as exc:
            report["error"] = str(exc)
        finally:
            json.dump(report, out, indent=2)
    print(json.dumps(report))
    if report.get("error") or (args.install and not report["verified"]):
        sys.exit(1)


if __name__ == "__main__":
    main()
