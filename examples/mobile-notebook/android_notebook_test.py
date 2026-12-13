"""Exercise persistent recovery on a dedicated Android emulator with a fresh Notebook install."""

import argparse
from pathlib import Path

from examples.android.uiautomator import Device

PACKAGE = "dev.xrack.mobile_notebook"
ACTIVITY = f"{PACKAGE}/dev.xrack.platform.XRackActivity"


def restart(device: Device, status: str) -> None:
    device.call("shell", "am", "force-stop", PACKAGE)
    device.call("shell", "am", "start", "-W", "-n", ACTIVITY)
    device.find(status)


def edit(device: Device, text: str) -> None:
    device.tap("Draft")
    device.wait_keyboard_visible(True)
    device.call("shell", "input", "keyevent", "KEYCODE_MOVE_END")
    device.call("shell", "input", "text", text)
    device.find("Recovery copy saved")
    device.find("Unsaved changes")


def verify(device: Device) -> None:
    restart(device, "New draft")
    edit(device, "123")
    restart(device, "Unsaved edits recovered")
    device.find("123")
    device.tap("Save draft")
    device.find("Draft saved")
    restart(device, "Draft restored")
    device.find("123")

    rotation = device.call("shell", "wm", "user-rotation").split()
    try:
        device.call("shell", "wm", "user-rotation", "lock", "1")
        edit(device, "4")
        device.find("Save draft")
        restart(device, "Unsaved edits recovered")
        device.find("1234")
        device.tap("Draft")
        device.wait_keyboard_visible(True)
        _, save_y = device.find("Save draft")
        _, discard_y = device.find("Discard edits")
        if abs(save_y - discard_y) > 2:
            raise AssertionError("The landscape toolbar did not fit on one line")
        device.tap("Discard edits")
        device.find("Edits discarded")
    finally:
        device.call("shell", "wm", "user-rotation", *rotation)
    restart(device, "Draft restored")
    device.find("123")


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--adb", type=Path, required=True)
    parser.add_argument("--serial", required=True)
    parser.add_argument("--apk", type=Path, required=True)
    args = parser.parse_args()
    if not args.serial.startswith("emulator-"):
        parser.error("Use a dedicated Android emulator with no existing notes.")
    device = Device(args.adb, args.serial)
    if (
        f"package:{PACKAGE}"
        in device.call("shell", "pm", "list", "packages", PACKAGE).splitlines()
    ):
        parser.error("Use an emulator without an existing Notebook installation.")
    device.call("install", "-R", str(args.apk.resolve()))
    try:
        verify(device)
    finally:
        device.call("shell", "rm", "-f", device.dump)


if __name__ == "__main__":
    main()
