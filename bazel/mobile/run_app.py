"""Build, install and launch an XRack app. Run on the host, without a platform config."""

from __future__ import annotations

import argparse
from dataclasses import dataclass
import hashlib
import json
import os
from pathlib import Path
import plistlib
import re
import secrets
import subprocess
import sys
import tempfile
import time
from collections.abc import Callable

from python.runfiles import runfiles

from build_loop import RunError, run_builds, target_path
from live_device import LiveDevice


@dataclass(frozen=True)
class Device:
    identifier: str
    name: str
    state: str
    runtime: str = ""

    def description(self) -> str:
        runtime = f" (iOS {self.runtime})" if self.runtime else ""
        return f"{self.identifier}  {self.name}{runtime}  {self.state}"


def android_devices(output: str) -> list[Device]:
    devices: list[Device] = []
    for line in output.splitlines():
        fields = line.split()
        if len(fields) < 2 or line.startswith(("List of devices", "*")):
            continue
        model = next((s[6:] for s in fields[2:] if s.startswith("model:")), "")
        devices.append(Device(fields[0], model.replace("_", " "), fields[1]))
    return devices


def simulators(output: str) -> list[Device]:
    devices: list[Device] = []
    for runtime, entries in json.loads(output)["devices"].items():
        # Newer runtimes may carry a hardware suffix after the OS version.
        match = re.search(r"\.iOS-([0-9]+(?:-[0-9]+)*)", runtime)
        if not match:
            continue
        for item in entries:
            if item.get("isAvailable", True):
                devices.append(
                    Device(
                        item["udid"],
                        item["name"],
                        item["state"],
                        match[1].replace("-", "."),
                    )
                )
    return devices


def choose(devices: list[Device], requested: str, runtime: str = "") -> Device:
    candidates = [
        device for device in devices if not runtime or device.runtime == runtime
    ]
    if requested:
        exact = [device for device in candidates if device.identifier == requested]
        candidates = exact or [
            device
            for device in candidates
            if device.runtime and device.name == requested
        ]
    else:
        candidates = [
            device
            for device in candidates
            if device.state in ("device", "Booted", "Shutdown")
        ]
        active = [device for device in candidates if device.state != "Shutdown"]
        if active:
            candidates = active
    if len(candidates) != 1:
        listed = "\n".join(device.description() for device in candidates or devices)
        raise RunError(
            f"Expected one device, found {len(candidates)}. Select a device with --device ID.\n{listed}"
        )
    selected = candidates[0]
    if selected.state not in ("device", "Booted", "Shutdown"):
        raise RunError(f"Device is not ready: {selected.description()}")
    return selected


def android_config(abis: str) -> str:
    for abi in abis.strip().split(","):
        if abi == "arm64-v8a":
            return "android"
        if abi == "x86_64":
            return "android-x86_64"
    raise RunError(f"Expected Android arm64-v8a or x86_64, got {abis.strip()!r}")


def wait_for_android(call: Callable[..., str], serial: str) -> None:
    """ADB can accept commands before Android's package service has started."""
    deadline = time.monotonic() + 180
    while call("shell", "getprop", "sys.boot_completed").strip() != "1":
        if time.monotonic() >= deadline:
            raise RunError(f"Android did not finish booting on {serial} within 180s")
        time.sleep(1)


def launcher(badging: str) -> tuple[str, str]:
    package = re.search(r"^package: name='([\w.]+)'", badging, re.MULTILINE)
    activity = re.search(
        r"^launchable-activity: name='([\w.$]+)'", badging, re.MULTILINE
    )
    if not package or not activity:
        raise RunError("The APK needs an exported MAIN/LAUNCHER activity")
    return package[1], activity[1]


def command(*args: str, timeout: int = 45, env: dict[str, str] | None = None) -> str:
    result = subprocess.run(
        args, capture_output=True, text=True, timeout=timeout, env=env
    )
    if result.returncode:
        raise RunError(
            (result.stderr + result.stdout).strip()
            or f"{args[0]} exited with {result.returncode}"
        )
    return result.stdout.strip()


def tool(name: str) -> str:
    files = runfiles.Create()
    location = files.Rlocation(name) if files and name else None
    if not location or not Path(location).is_file():
        raise RunError(f"Missing Android tool in Bazel runfiles: {name}")
    return str(Path(location).absolute())


def save_screenshot(path: Path, image: bytes) -> None:
    if not image.startswith(b"\x89PNG\r\n\x1a\n"):
        raise RunError("The device did not return a PNG screenshot")
    path.parent.mkdir(parents=True, exist_ok=True)
    with tempfile.NamedTemporaryFile(
        dir=path.parent, delete=False, suffix=".tmp"
    ) as stream:
        stream.write(image)
    temporary = Path(stream.name)
    try:
        temporary.replace(path)
    finally:
        temporary.unlink(missing_ok=True)
    print(f"Screenshot saved to {path}", flush=True)


def first_frame(app_id: str, device: str, pid: str, started: float) -> None:
    elapsed = time.monotonic() - started
    print(
        f"First frame submitted by {app_id} on {device} (PID {pid}, observed after {elapsed:.2f}s)",
        flush=True,
    )


@dataclass
class Android:
    adb: str
    aapt2: str
    serial: str
    live: LiveDevice | None = None

    def call(self, *args: str, timeout: int = 45) -> str:
        return command(self.adb, "-s", self.serial, *args, timeout=timeout)

    def install(
        self, package: Path, capture: Path | None, *, live: bool = False
    ) -> None:
        # The hermetic SDK's aapt2 launcher resolves its binary via RUNFILES_DIR.
        # Keep this environment scoped to aapt2, away from nested Bazel builds.
        files = runfiles.Create()
        env = {**os.environ, **files.EnvVars()} if files else None
        app_id, activity = launcher(
            command(self.aapt2, "dump", "badging", str(package), env=env)
        )
        if live and not app_id.endswith(".live"):
            raise RunError("Refusing to install a non-development APK in live mode")
        result = self.call("install", "-r", str(package), timeout=180)
        if "Success" not in result.splitlines():
            raise RunError(f"Android installation failed: {result}")
        if live:
            self.live = LiveDevice(self.serial, app_id, adb=self.adb)
            self.live.stage(package.with_suffix(".tar"), initial=True)
        token = secrets.token_hex(16)
        started = time.monotonic()
        result = self.call(
            "shell",
            "am",
            "start",
            "-W",
            "-S",
            "--es",
            "dev.xrack.launchToken",
            token,
            "-n",
            f"{app_id}/{activity}",
        )
        if not re.search(r"^Status:\s*ok\s*$", result, re.MULTILINE):
            raise RunError(f"Android launch failed: {result}")
        while True:
            try:
                pid = self.call("shell", "pidof", app_id)
            except RunError as error:
                raise RunError(f"{app_id} exited at startup: {error}") from error
            if not pid.isdecimal():
                raise RunError(
                    f"Expected one Android process for {app_id}, got {pid!r}"
                )
            log = self.call(
                "logcat", "-d", "--pid=" + pid, "-v", "raw", "-s", "XRackFrame:I"
            )
            if token in log.splitlines():
                break
            if time.monotonic() - started > 60:
                raise RunError(f"No XRack frame from {app_id} (PID {pid}) after 60s")
            time.sleep(0.25)
        first_frame(app_id, self.serial, pid, started)
        if capture:
            self.capture(capture)

    def capture(self, output: Path) -> None:
        time.sleep(0.5)
        save_screenshot(
            output,
            subprocess.check_output(
                [self.adb, "-s", self.serial, "exec-out", "screencap", "-p"],
                timeout=30,
            ),
        )


def install_simulator(device: str, app: Path, app_id: str, executable: str) -> None:
    # Reproducible IPAs have fixed timestamps. Simulator's delta installer can
    # then reuse old executable pages even for a new build of the same size.
    if not executable or Path(executable).name != executable:
        raise RunError("Expected an executable name in the app's Info.plist")
    binary = app / executable
    with binary.open("rb") as source:
        expected = hashlib.file_digest(source, "sha256").digest()
    for path in app.rglob("*"):
        if not path.is_symlink() and path.is_file():
            path.touch(exist_ok=True)
    command("xcrun", "simctl", "install", device, str(app), timeout=120)
    installed = Path(
        command("xcrun", "simctl", "get_app_container", device, app_id, "app")
    )
    with (installed / executable).open("rb") as stream:
        if hashlib.file_digest(stream, "sha256").digest() != expected:
            raise RunError(
                f"Simulator retained a different executable for {app_id}. Refusing to launch it."
            )


@dataclass
class Apple:
    identifier: str
    physical: bool
    headless: bool
    opened: bool = False
    live: LiveDevice | None = None

    def install(
        self, package: Path, capture: Path | None, *, live: bool = False
    ) -> None:
        directory = package.parent / "unpacked"
        command("/usr/bin/ditto", "-x", "-k", str(package), str(directory), timeout=120)
        apps = list((directory / "Payload").glob("*.app"))
        if len(apps) != 1:
            raise RunError(f"Expected one top-level app in the IPA, found {len(apps)}")
        app = apps[0]
        with (app / "Info.plist").open("rb") as stream:
            info = plistlib.load(stream)
        platform = "iphoneos" if self.physical else "iphonesimulator"
        if info.get("DTPlatformName") != platform:
            raise RunError(
                f"Expected an IPA for {platform}, got {info.get('DTPlatformName')}"
            )
        app_id = info["CFBundleIdentifier"]
        device = self.identifier
        if live and (self.physical or not app_id.endswith(".live")):
            raise RunError("Live mode requires a separate simulator development app")
        if self.physical:
            command(
                "xcrun",
                "devicectl",
                "device",
                "install",
                "app",
                "--device",
                device,
                str(app),
                timeout=180,
            )
            result = command(
                "xcrun",
                "devicectl",
                "device",
                "process",
                "launch",
                "--terminate-existing",
                "--device",
                device,
                app_id,
            )
            print(result, flush=True)
            return
        command("xcrun", "simctl", "bootstatus", device, "-b", timeout=180)
        if not self.headless and not self.opened:
            simulator = (
                Path(command("xcode-select", "-p")) / "Applications/Simulator.app"
            )
            if simulator.is_dir():
                command("open", str(simulator), "--args", "-CurrentDeviceUDID", device)
            else:
                command("open", "devices://device/open?id=" + device)
            self.opened = True
        install_simulator(device, app, app_id, info.get("CFBundleExecutable", ""))
        container = Path(
            command("xcrun", "simctl", "get_app_container", device, app_id, "data")
        )
        if live:
            self.live = LiveDevice(
                device, app_id, cache=container / "Library/Caches/xrack-live"
            )
            self.live.stage(package.with_suffix(".tar"), initial=True)
        tmp = container / "tmp"
        pending = tmp / ".xrack-await-frame"
        token = secrets.token_bytes(16)
        # An atomic rename by the simulator process correlates this specific
        # launch with its PID. A previous install's files cannot signal readiness.
        with tempfile.NamedTemporaryFile(dir=tmp, delete=False) as request:
            request.write(token)
        Path(request.name).replace(pending)
        started = time.monotonic()
        try:
            result = command(
                "xcrun",
                "simctl",
                "launch",
                "--terminate-running-process",
                device,
                app_id,
            )
            pid = result.removeprefix(app_id + ": ").strip()
            if not pid.isdecimal():
                raise RunError(f"Unexpected Simulator launch result: {result}")
            ready = tmp / (".xrack-frame-" + pid)
            while True:
                try:
                    os.kill(int(pid), 0)
                except ProcessLookupError as error:
                    raise RunError(f"{app_id} exited at startup") from error
                if ready.is_file() and ready.read_bytes() == token:
                    ready.unlink()
                    break
                if time.monotonic() - started > 60:
                    raise RunError(
                        f"No XRack frame from {app_id} (PID {pid}) after 60s"
                    )
                time.sleep(0.1)
        finally:
            try:
                if pending.read_bytes() == token:
                    pending.unlink()
            except FileNotFoundError:
                pass
        first_frame(app_id, device, pid, started)
        if capture:
            self.capture(capture)

    def capture(self, output: Path) -> None:
        time.sleep(0.5)
        with tempfile.TemporaryDirectory() as folder:
            image = Path(folder) / "frame.png"
            args = ("xcrun", "simctl", "io", self.identifier, "screenshot")
            try:
                command(*args, "--display=primary", str(image))
            except RunError as error:
                # iPhone Duo requires an explicit port. Single-display iPhones
                # on older runtimes have an LCD but no named primary port.
                if "does not have a 'primary' display port" not in str(error):
                    raise
                command(*args, str(image))
            save_screenshot(output, image.read_bytes())


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__, allow_abbrev=False)
    parser.add_argument("platform", choices=("android", "ios"))
    parser.add_argument(
        "target",
        nargs="?",
        help="Bazel app label, default //:android_app or //:ios_app",
    )
    parser.add_argument("--adb", help=argparse.SUPPRESS)
    parser.add_argument("--aapt2", help=argparse.SUPPRESS)
    parser.add_argument(
        "--list", action="store_true", help="List devices without building the app"
    )
    parser.add_argument(
        "--device", default="", help="ADB serial, simulator UDID or simulator name"
    )
    parser.add_argument(
        "--runtime", default="", help="iOS simulator version such as 18.2"
    )
    parser.add_argument(
        "--headless", action="store_true", help="Do not open the iOS simulator window"
    )
    parser.add_argument(
        "--physical",
        action="store_true",
        help="Use a signed iOS device build and devicectl",
    )
    parser.add_argument(
        "--watch", action="store_true", help="Rebuild and relaunch on source changes"
    )
    parser.add_argument(
        "--watch-path",
        action="append",
        default=[],
        help="Additional source file or directory to watch",
    )
    parser.add_argument(
        "--screenshot",
        type=Path,
        help="Save a PNG after launch on Android or iOS Simulator",
    )
    parser.add_argument(
        "--bazel-arg",
        action="append",
        default=[],
        help="Pass a build option, e.g. --bazel-arg=--config=mobile-media",
    )
    parser.add_argument(
        "--live",
        action="store_true",
        help="Use a development host and reload UI edits in the running process",
    )
    args = parser.parse_intermixed_args()
    if args.live:
        if args.physical:
            parser.error("Live reload on Apple platforms requires a simulator")
        args.watch = True
    android = args.platform == "android"
    if android and (args.physical or args.headless or args.runtime):
        parser.error("--physical, --headless and --runtime are for iOS only")
    if args.physical and (args.runtime or args.screenshot or args.headless):
        parser.error(
            "iOS hardware does not accept --runtime, --screenshot or --headless"
        )
    if args.watch_path and not args.watch:
        parser.error("--watch-path requires --watch")
    if args.screenshot and args.screenshot.suffix.lower() != ".png":
        parser.error("--screenshot requires a PNG path")
    workspace = Path(os.environ.get("BUILD_WORKSPACE_DIRECTORY", os.getcwd()))
    cwd = Path(os.environ.get("BUILD_WORKING_DIRECTORY", workspace))
    capture = (cwd / args.screenshot).resolve() if args.screenshot else None
    target = args.target or f"//:{args.platform}_app" + ("_live" if args.live else "")
    application = target_path(target)
    device: Android | Apple
    if args.physical:
        if args.list:
            print(command("xcrun", "devicectl", "list", "devices"))
            return
        if not args.device:
            parser.error("--physical requires an explicit --device")
        device = Apple(args.device, True, False)
        config = "ios-device"
    else:
        if android:
            adb = tool(args.adb)
            devices = android_devices(command(adb, "devices", "-l"))
        else:
            devices = simulators(
                command("xcrun", "simctl", "list", "devices", "-j", "available")
            )
        if args.list:
            print(
                "\n".join(
                    d.description()
                    for d in devices
                    if not args.runtime or args.runtime == d.runtime
                )
                or "No devices found"
            )
            return
        selected = choose(devices, args.device, args.runtime)
        if android:
            device = Android(adb, tool(args.aapt2), selected.identifier)
            wait_for_android(device.call, selected.identifier)
            config = android_config(
                device.call("shell", "getprop", "ro.product.cpu.abilist")
            )
        else:
            device = Apple(selected.identifier, False, args.headless)
            config = "ios-sim"
    watch: list[Path] = []
    if args.watch:
        watch = [
            workspace / application.parent,
            *((cwd / item).resolve(strict=True) for item in args.watch_path),
        ]

    def reload_ui(package: Path) -> None:
        if device.live is None:
            raise RunError("Missing live application session")
        device.live.reload(package)
        if capture:
            device.capture(capture)

    run_builds(
        workspace,
        target,
        config,
        args.bazel_arg,
        lambda path: device.install(path, capture, live=args.live),
        watch,
        capture,
        reload_ui if args.live else None,
    )


if __name__ == "__main__":
    try:
        main()
    except KeyboardInterrupt:
        sys.exit(130)
    except (RunError, OSError, subprocess.SubprocessError) as error:
        sys.exit(str(error))
