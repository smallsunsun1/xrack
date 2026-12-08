"""Check Android permission prompts and grants using the sample APK on an emulator."""

from __future__ import annotations

import argparse
from pathlib import Path
from examples.android.uiautomator import Device

PACKAGE: str = "dev.xrack.mobile_permissions"
ACTIVITY: str = f"{PACKAGE}/dev.xrack.platform.XRackActivity"
CAMERA: str = "android.permission.CAMERA"
MICROPHONE: str = "android.permission.RECORD_AUDIO"


def launch(device: Device) -> None:
    device.call("shell", "am", "start", "-W", "-f", "0x10008000", "-n", ACTIVITY)
    device.find("Request microphone")


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--adb", required=True, type=Path)
    parser.add_argument("--apk", required=True, type=Path)
    parser.add_argument("--serial", required=True)
    args = parser.parse_args()
    device = Device(args.adb, args.serial)
    device.call("install", "-r", str(args.apk.resolve()))
    try:
        device.call("shell", "am", "force-stop", PACKAGE)
        for permission in (CAMERA, MICROPHONE):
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
        launch(device)
        device.find("Camera: Denied")
        device.find("Microphone: Denied")

        device.tap("Request camera")
        device.tap("Don’t allow", "Don't allow")
        device.find("Camera: Denied")
        process: str = device.call("shell", "pidof", PACKAGE)
        device.tap("Open app settings")
        device.find("App info")
        device.find("XRack Permissions")
        device.call("shell", "pm", "grant", PACKAGE, CAMERA)
        device.call("shell", "input", "keyevent", "KEYCODE_BACK")
        device.find("Camera: Granted")
        assert device.call("shell", "pidof", PACKAGE) == process
        device.tap("Request microphone")
        device.tap("While using the app")
        device.find("Microphone: Granted")
        device.tap("Request microphone")
        device.find("Microphone: Granted")
        device.tap("Check access")
        device.find("Microphone: Granted")

        device.call("shell", "pm", "revoke", PACKAGE, MICROPHONE)
        device.call("shell", "am", "force-stop", PACKAGE)
        launch(device)
        device.find("Microphone: Denied")
    finally:
        device.call("shell", "rm", "-f", device.dump)
        device.call("shell", "am", "force-stop", PACKAGE)


if __name__ == "__main__":
    main()
