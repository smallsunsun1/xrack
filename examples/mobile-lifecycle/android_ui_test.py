"""Check that the .xr lifecycle drives a refresh in a standalone app."""

import argparse
from pathlib import Path

from examples.android.uiautomator import Device

PACKAGE = "dev.xrack.mobile_lifecycle"
ACTIVITY = f"{PACKAGE}/dev.xrack.platform.XRackActivity"


def return_to_app(device: Device, process: str, mode: str) -> None:
    device.call("shell", "input", "keyevent", "KEYCODE_HOME")
    device.wait_activity_stopped(ACTIVITY)
    device.call("shell", "cmd", "power", "set-mode", mode)
    device.call(
        "shell", "am", "start", "-W", "--activity-reorder-to-front", "-n", ACTIVITY
    )
    assert device.call("shell", "pidof", PACKAGE) == process
    device.find("Scene: Active")


def verify(device: Device) -> None:
    device.call("shell", "am", "force-stop", PACKAGE)
    device.call("shell", "dumpsys", "battery", "unplug")
    device.call("shell", "cmd", "power", "set-mode", "0")
    device.call("shell", "am", "start", "-W", "-n", ACTIVITY)
    device.find("Scene: Active")
    device.find("Page refreshes: 0")
    device.find("Power watch: 1 started, 0 stopped")
    device.find("Power policy: Normal")
    process = device.call("shell", "pidof", PACKAGE)
    return_to_app(device, process, "1")
    device.find("Scene observed inactive")
    device.find("Page refreshes: 1")
    device.find("Power watch: 2 started, 1 stopped")
    device.find("Power policy: Saving")
    device.tap("Stop power watch")
    device.find("Power watch: 2 started, 2 stopped")
    return_to_app(device, process, "0")
    device.find("Page refreshes: 2")
    device.find("Power watch off")
    device.find("Power watch: 2 started, 2 stopped")


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--adb", type=Path, required=True)
    parser.add_argument("--serial", required=True)
    parser.add_argument("--apk", type=Path, required=True)
    args = parser.parse_args()
    if not args.serial.startswith("emulator-"):
        parser.error("The power policy test requires a dedicated Android emulator.")
    device = Device(args.adb, args.serial)
    original = device.call("shell", "settings", "get", "global", "low_power")
    device.call("install", "-r", str(args.apk.resolve()))
    try:
        verify(device)
    finally:
        device.call("shell", "am", "force-stop", PACKAGE)
        device.call(
            "shell", "cmd", "power", "set-mode", "1" if original == "1" else "0"
        )
        device.call("shell", "dumpsys", "battery", "reset")
        device.call("shell", "rm", "-f", device.dump)


if __name__ == "__main__":
    main()
