"""Check Android permission prompts and grants using the sample APK on an emulator."""

from __future__ import annotations

import argparse
from pathlib import Path
from examples.android.uiautomator import Device
from run_app import wait_for_android

CAMERA: str = "android.permission.CAMERA"
MICROPHONE: str = "android.permission.RECORD_AUDIO"


def launch(device: Device, package: str) -> None:
    activity = f"{package}/dev.xrack.platform.XRackActivity"
    device.call("shell", "am", "start", "-W", "-f", "0x10008000", "-n", activity)
    device.find("Request microphone")


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--adb", required=True, type=Path)
    parser.add_argument("--apk", required=True, type=Path)
    parser.add_argument("--serial", required=True)
    parser.add_argument("--app-id", default="dev.xrack.mobile_permissions")
    parser.add_argument("--app-name", default="XRack Permissions")
    args = parser.parse_args()
    package: str = args.app_id
    device = Device(args.adb, args.serial)
    wait_for_android(device.call, args.serial)
    device.call("install", "-r", str(args.apk.resolve()))
    try:
        device.call("shell", "am", "force-stop", package)
        for permission in (CAMERA, MICROPHONE):
            device.call("shell", "pm", "revoke", package, permission)
            device.call(
                "shell",
                "pm",
                "clear-permission-flags",
                package,
                permission,
                "user-set",
                "user-fixed",
            )
        launch(device, package)
        device.find("Camera: Denied")
        device.find("Microphone: Denied")

        device.tap("Request camera")
        device.tap("Don’t allow", "Don't allow")
        device.find("Camera: Denied")
        process: str = device.call("shell", "pidof", package)
        device.tap("Open app settings")
        device.find("App info")
        device.find(args.app_name)
        device.call("shell", "pm", "grant", package, CAMERA)
        device.call("shell", "input", "keyevent", "KEYCODE_BACK")
        device.find("Camera: Granted")
        assert device.call("shell", "pidof", package) == process
        device.tap("Request microphone")
        device.tap("While using the app")
        device.find("Microphone: Granted")
        device.tap("Request microphone")
        device.find("Microphone: Granted")
        device.tap("Check access")
        device.find("Microphone: Granted")

        device.call("shell", "pm", "revoke", package, MICROPHONE)
        device.call("shell", "am", "force-stop", package)
        launch(device, package)
        device.find("Microphone: Denied")
    finally:
        device.call("shell", "rm", "-f", device.dump)
        device.call("shell", "am", "force-stop", package)


if __name__ == "__main__":
    main()
