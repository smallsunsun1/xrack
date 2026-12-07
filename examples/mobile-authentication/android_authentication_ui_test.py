"""Check the system device-owner challenge in standalone and embedded XRack apps."""

from __future__ import annotations

import argparse
from pathlib import Path

from examples.android.uiautomator import Device

VERIFY: str = "Verify device owner"
STANDALONE: str = "dev.xrack.device_authentication/dev.xrack.platform.XRackActivity"
EMBEDDED: str = "dev.xrack.sdk.consumer/.EmbeddedActivity"


def await_challenge(device: Device) -> None:
    device.find(
        "Unlock the private note",
        "Confirm your PIN",
        "Verify your PIN",
        "Enter your PIN",
    )


def check_app(device: Device, activity: str, pin: str | None) -> None:
    device.call(
        "shell",
        "am",
        "start",
        "-W",
        "-n",
        activity,
        "--ez",
        "xrack-authentication",
        "true",
    )
    device.find("Locked")
    device.tap(VERIFY)
    if pin is None:
        device.find("Set a device screen lock first")
        device.find(VERIFY)
        return

    await_challenge(device)
    device.call("shell", "input", "keyevent", "KEYCODE_BACK")
    device.find("Verification canceled")
    device.tap(VERIFY)
    await_challenge(device)
    device.call("shell", "input", "text", pin)
    device.call("shell", "input", "keyevent", "KEYCODE_ENTER")
    device.find("Verified")
    device.find("Sample note unlocked")
    device.tap("Lock note")
    device.find("Locked")
    device.find(VERIFY)


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--adb", required=True, type=Path)
    parser.add_argument("--serial", required=True)
    parser.add_argument("--standalone-apk", required=True, type=Path)
    parser.add_argument("--sdk-apk", required=True, type=Path)
    parser.add_argument(
        "--pin", help="PIN already configured on a disposable test emulator"
    )
    args = parser.parse_args()
    device = Device(args.adb, args.serial)
    try:
        for activity, apk in (
            (STANDALONE, args.standalone_apk),
            (EMBEDDED, args.sdk_apk),
        ):
            device.call("install", "-r", str(apk.resolve()))
            device.call("shell", "am", "force-stop", activity.split("/")[0])
            check_app(device, activity, args.pin)
    finally:
        device.call("shell", "rm", "-f", device.dump)
        for activity in (STANDALONE, EMBEDDED):
            device.call("shell", "am", "force-stop", activity.split("/")[0])


if __name__ == "__main__":
    main()
