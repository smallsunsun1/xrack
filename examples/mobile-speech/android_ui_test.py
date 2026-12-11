"""Verify speech callbacks through Android's speech services on a test emulator."""

import argparse
from pathlib import Path

from examples.android.uiautomator import Device

ENGINE: str = "dev.xrack.testing.speech"
APP: str = "dev.xrack.mobile_speech"
SETTING: str = "tts_default_synth"


def verify_sdk(device: Device) -> None:
    device.call("shell", "am", "force-stop", ENGINE)
    device.call("shell", "am", "start", "-W", "-n", f"{ENGINE}/.SpeechProbeActivity")
    device.find("Ready to read")
    device.tap("Read aloud")
    device.find("Finished reading")
    device.tap("Read long text")
    device.find("Reading")
    device.tap("Stop")
    device.find("Reading stopped")
    device.tap("Unsupported language")
    device.find("No Android speech voice is available for ja-JP.")
    device.tap("Read aloud")
    device.find("Finished reading")
    print(
        "PASS Android SDK completed, stopped, recovered from an unavailable voice, and read again"
    )


def verify_app(device: Device) -> None:
    device.call(
        "shell", "am", "start", "-W", "-n", f"{APP}/dev.xrack.platform.XRackActivity"
    )
    device.find("Ready to read")
    device.tap("Read aloud")
    device.find("Finished reading")
    device.tap("Text to read")
    text: str = (
        " The emulator can read this longer line while the stop button stays active."
    )
    device.call("shell", "input", "text", text.strip().replace(" ", "%s"))
    device.call("shell", "input", "keyevent", "KEYCODE_BACK")
    device.tap("Read aloud")
    device.find("Reading")
    device.tap("Stop")
    device.find("Reading stopped")
    print("PASS Android Rust app completed and stopped speech")


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--adb", type=Path, required=True)
    parser.add_argument("--engine-apk", type=Path, required=True)
    parser.add_argument("--app-apk", type=Path)
    parser.add_argument("--serial", required=True)
    args = parser.parse_args()
    if not args.serial.startswith("emulator-"):
        parser.error("this test requires a dedicated Android emulator")
    device = Device(args.adb, args.serial)
    previous: str = device.call("shell", "settings", "get", "secure", SETTING)
    try:
        device.call("install", "-r", str(args.engine_apk.resolve()))
        device.call("shell", "settings", "put", "secure", SETTING, ENGINE)
        assert device.call("shell", "settings", "get", "secure", SETTING) == ENGINE
        verify_sdk(device)
        if args.app_apk is not None:
            device.call("install", "-r", str(args.app_apk.resolve()))
            verify_app(device)
    finally:
        device.call("shell", "am", "force-stop", ENGINE)
        if args.app_apk is not None:
            device.call("shell", "am", "force-stop", APP)
        if previous == "null":
            device.call("shell", "settings", "delete", "secure", SETTING)
        else:
            device.call("shell", "settings", "put", "secure", SETTING, previous)
        device.call("shell", "rm", "-f", device.dump)


if __name__ == "__main__":
    main()
