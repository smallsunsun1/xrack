"""Exercise list-detail reflow and system Back on Android."""

import argparse
from pathlib import Path

from examples.android.uiautomator import Device


def verify(device: Device, activity: str, *, embedded: bool = False) -> None:
    package = activity.split("/", maxsplit=1)[0]

    def rotate(rotation: int) -> None:
        device.call("shell", "wm", "user-rotation", "lock", str(rotation))

    try:
        rotate(0)
        device.call("shell", "am", "force-stop", package)
        device.call("shell", "am", "start", "-W", "-n", activity)
        device.find("One pane")
        device.tap("Pump station")
        device.tap("Show site information")
        device.find("North intake site")
        device.tap("Report draft")
        device.wait_keyboard_visible(True)
        device.call("shell", "input", "keyevent", "KEYCODE_MOVE_END")
        device.call("shell", "input", "keyevent", "KEYCODE_PERIOD")
        edited_draft = "Check the intake valve."
        device.find(edited_draft)
        device.call("shell", "input", "keyevent", "KEYCODE_BACK")
        device.wait_keyboard_visible(False)
        device.find("Back to list")
        pid = device.call("shell", "pidof", package)

        rotate(1)
        device.find("Two panes")
        device.find("Reports")
        device.find("North intake site")
        device.find(edited_draft)
        device.wait_keyboard_visible(False)
        if embedded:
            device.tap("Report draft")
            device.wait_keyboard_visible(True)
            device.call("shell", "input", "keyevent", "KEYCODE_BACK")
            device.wait_keyboard_visible(False)
        assert device.call("shell", "pidof", package) == pid
        device.tap("Valve inspection")
        device.find("South circuit site")
        device.find("Replace the seal")

        rotate(0)
        device.find("One pane")
        device.find("Back to list")
        device.find("South circuit site")
        device.call("shell", "input", "keyevent", "KEYCODE_BACK")
        device.find("Reports")
        device.tap("Pump station")
        device.find(edited_draft)
        assert device.call("shell", "pidof", package) == pid
        print(
            f"PASS {package}: retained the editor through rotation and handled system Back",
            flush=True,
        )
    finally:
        device.call("shell", "am", "force-stop", package)
        device.call("shell", "rm", "-f", device.dump)


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--adb", type=Path, required=True)
    parser.add_argument("--serial", required=True)
    parser.add_argument("--apk", type=Path, required=True)
    parser.add_argument("--embedded-apk", type=Path, required=True)
    args = parser.parse_args()
    device = Device(args.adb, args.serial)
    previous_rotation = device.call("shell", "wm", "user-rotation").split()
    try:
        device.call("install", "-r", str(args.apk.resolve()))
        device.call("install", "-r", str(args.embedded_apk.resolve()))
        verify(device, "dev.xrack.mobile_adaptive/dev.xrack.platform.XRackActivity")
        verify(device, "dev.xrack.sdk.consumer/.AdaptiveReportsActivity", embedded=True)
    finally:
        device.call("shell", "wm", "user-rotation", *previous_rotation)


if __name__ == "__main__":
    main()
