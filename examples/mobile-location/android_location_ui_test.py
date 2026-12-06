"""Check location authorization, updates, and foreground cancellation on Android."""

from __future__ import annotations

import argparse
import re
from pathlib import Path

from examples.android.uiautomator import Device

PACKAGE: str = "dev.xrack.mobile_location"
ACTIVITY: str = f"{PACKAGE}/dev.xrack.platform.XRackActivity"
COARSE: str = "android.permission.ACCESS_COARSE_LOCATION"
FINE: str = "android.permission.ACCESS_FINE_LOCATION"
MOCK_LOCATION: str = "android:mock_location"
SHELL_PACKAGE: str = "com.android.shell"


def launch_without_access(device: Device) -> None:
    for permission in (FINE, COARSE):
        device.call("shell", "pm", "revoke", PACKAGE, permission)
        device.call(
            "shell",
            "pm",
            "clear-permission-flags",
            PACKAGE,
            permission,
            "user-set",
            "user-fixed",
        )
    device.call("shell", "am", "start", "-W", "-n", ACTIVITY)
    device.find("Request location access")


def check_fix(device: Device, *, precise: bool) -> None:
    device.tap("Request location access")
    device.tap("Precise" if precise else "Approximate")
    device.tap("While using the app")
    device.find("Location access granted")

    permissions = device.call("shell", "dumpsys", "package", PACKAGE)
    assert re.search(rf"{re.escape(COARSE)}: granted=true", permissions)
    assert re.search(rf"{re.escape(FINE)}: granted={str(precise).lower()}", permissions)

    inject(device, 37.332, -122.031)
    device.tap("Get location")
    inject(device, 37.332, -122.031)
    device.find("Location received")
    if precise:
        device.find("37.332000, -122.031000")


def inject(device: Device, latitude: float, longitude: float) -> None:
    device.call(
        "shell",
        "cmd",
        "location",
        "providers",
        "set-test-provider-location",
        "fused",
        "--location",
        f"{latitude},{longitude}",
        "--accuracy",
        "5",
    )


def check_tracking(device: Device) -> None:
    device.tap("Track location")
    device.find("Tracking location")
    inject(device, 37.334, -122.03)
    device.find("37.334000, -122.030000")
    inject(device, 37.336, -122.027)
    device.find("37.336000, -122.027000")
    device.tap("Stop tracking")
    device.find("Location tracking stopped")
    inject(device, 37.339, -122.023)
    device.find("37.336000, -122.027000")

    device.tap("Track location")
    device.find("Tracking location")
    device.call("shell", "input", "keyevent", "KEYCODE_HOME")
    device.call("shell", "am", "start", "-W", "-n", ACTIVITY)
    device.find("Location request stopped when the app left the foreground.")
    device.find("Track location")


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--adb", required=True, type=Path)
    parser.add_argument("--apk", required=True, type=Path)
    parser.add_argument("--serial", required=True)
    args = parser.parse_args()
    if not args.serial.startswith("emulator-"):
        parser.error("this test requires an Android emulator to inject coordinates")
    device = Device(args.adb, args.serial)
    if int(device.call("shell", "getprop", "ro.build.version.sdk")) < 31:
        parser.error(
            "the precise and approximate permission choices require API 31 or newer"
        )
    device.call("install", "-r", str(args.apk.resolve()))
    appops = ("shell", "cmd", "appops")
    providers = ("shell", "cmd", "location", "providers")
    previous = device.call(*appops, "get", SHELL_PACKAGE, MOCK_LOCATION)
    operation = re.search(r"MOCK_LOCATION: (\w+)", previous)
    mode = operation[1] if operation is not None else "default"
    device.call(*appops, "set", SHELL_PACKAGE, MOCK_LOCATION, "allow")
    try:
        device.call(*providers, "add-test-provider", "fused")
        try:
            device.call(*providers, "set-test-provider-enabled", "fused", "true")
            launch_without_access(device)
            device.tap("Request location access")
            device.tap("Don't allow", "Don’t allow")
            device.find("Location access is unavailable")
            check_fix(device, precise=True)
            check_tracking(device)

            launch_without_access(device)
            check_fix(device, precise=False)
        finally:
            device.call(*providers, "remove-test-provider", "fused")
    finally:
        device.call(*appops, "set", SHELL_PACKAGE, MOCK_LOCATION, mode)
        device.call("shell", "am", "force-stop", PACKAGE)
        device.call("shell", "rm", "-f", device.dump)


if __name__ == "__main__":
    main()
