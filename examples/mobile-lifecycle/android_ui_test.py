"""Check that the .xr lifecycle drives a refresh in a standalone app."""

import argparse
from pathlib import Path

from examples.android.uiautomator import Device

PACKAGE = "dev.xrack.mobile_lifecycle"
ACTIVITY = f"{PACKAGE}/dev.xrack.platform.XRackActivity"


def verify(device: Device) -> None:
    device.call("shell", "am", "force-stop", PACKAGE)
    device.call("shell", "am", "start", "-W", "-n", ACTIVITY)
    device.find("Scene: Active")
    device.find("Page refreshes: 0")
    process = device.call("shell", "pidof", PACKAGE)
    device.call("shell", "input", "keyevent", "KEYCODE_HOME")
    device.wait_activity_stopped(ACTIVITY)
    device.call(
        "shell", "am", "start", "-W", "--activity-reorder-to-front", "-n", ACTIVITY
    )
    assert device.call("shell", "pidof", PACKAGE) == process
    device.find("Scene: Active")
    device.find("Scene observed inactive")
    device.find("Page refreshes: 1")
    print("PASS Android AOT page refreshes after the application returns", flush=True)


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--adb", type=Path, required=True)
    parser.add_argument("--serial", required=True)
    parser.add_argument("--apk", type=Path, required=True)
    args = parser.parse_args()
    device = Device(args.adb, args.serial)
    device.call("install", "-r", str(args.apk.resolve()))
    try:
        verify(device)
    finally:
        device.call("shell", "am", "force-stop", PACKAGE)
        device.call("shell", "rm", "-f", device.dump)


if __name__ == "__main__":
    main()
