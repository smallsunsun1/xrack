"""Check the advertised Android IME actions and the effects of pressing them."""

import argparse
import os
from pathlib import Path
import subprocess
import tempfile

from examples.android import simulator_ui_test as images
from examples.android.uiautomator import Device


def exercise(
    device: Device, keyboard: images.Emulator, apk: Path, embedded: bool
) -> None:
    # UI Automator can only see the current app. Read the test IME's separate
    # window using the same screen reader as the Android contact regression.
    def press(label: str) -> None:
        keyboard.tap(keyboard.visible(label), label)

    package = "dev.xrack.sdk.consumer" if embedded else "dev.xrack.keyboard_actions"
    activity = ".EmbeddedActivity" if embedded else "dev.xrack.platform.XRackActivity"
    options = ["--ez", "xrack-keyboard-actions", "true"] if embedded else []
    device.call("install", "-r", str(apk), timeout=100)
    device.call(
        "shell", "am", "start", "-S", "-W", "-n", f"{package}/{activity}", *options
    )
    try:
        device.tap("Find a conversation")
        keyboard.visible("Text keyboard Search")
        press("Submit")
        device.wait_keyboard_visible(False)
        device.find("Search submitted")

        device.tap("Room number")
        keyboard.visible("Integer keyboard Previous")
        press("Commit number")
        press("Submit")
        device.find("Room confirmed")
        keyboard.visible("URL keyboard Go")
        press("Submit")
        device.wait_keyboard_visible(False)
        device.find("Link submitted")

        device.tap("Message")
        keyboard.visible("Text keyboard Send")
        press("Submit")
        device.find("Link submitted")
        for count in (1, 2):
            press("Commit number")
            press("Submit")
            device.find(f"Sent {count} / 47")
            device.wait_keyboard_visible(True)
            keyboard.visible("Text keyboard Send")
    finally:
        device.call("shell", "am", "force-stop", package)


def main() -> None:
    parser = argparse.ArgumentParser()
    parser.add_argument("--adb", type=Path, required=True)
    parser.add_argument("--serial", required=True)
    parser.add_argument("--keyboard-apk", type=Path, required=True)
    parser.add_argument("--apk", type=Path, required=True)
    parser.add_argument("--sdk-apk", type=Path, required=True)
    args = parser.parse_args()
    if not args.serial.startswith("emulator-"):
        parser.error("Use a dedicated emulator for the test keyboard")
    device = Device(args.adb, args.serial)

    artifacts = Path(os.environ.get("TEST_UNDECLARED_OUTPUTS_DIR", "."))
    with tempfile.TemporaryDirectory() as directory:
        recognize = Path(directory) / "screen_text"
        subprocess.run(
            [
                "xcrun",
                "--sdk",
                "macosx",
                "swiftc",
                Path(images.__file__).with_name("screen_text.swift"),
                "-o",
                recognize,
            ],
            check=True,
        )
        keyboard = images.Emulator(device.adb, args.serial, recognize, artifacts)
        with images.test_input_method(keyboard.call, args.keyboard_apk):
            exercise(device, keyboard, args.apk, False)
            exercise(device, keyboard, args.sdk_apk, True)


if __name__ == "__main__":
    main()
