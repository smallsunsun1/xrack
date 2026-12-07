"""Exercise Android's native session snapshots in the standalone sample."""

import argparse
from pathlib import Path
import time

from examples.android.uiautomator import Device

PACKAGE = "dev.xrack.mobile_session"
ACTIVITY = f"{PACKAGE}/dev.xrack.platform.XRackActivity"


def resume(device: Device) -> None:
    device.call(
        "shell", "am", "start", "-W", "--activity-reorder-to-front", "-n", ACTIVITY
    )


def background(device: Device) -> None:
    device.call("shell", "input", "keyevent", "KEYCODE_HOME")


def verify(device: Device) -> None:
    device.call("shell", "am", "force-stop", PACKAGE)
    resume(device)
    device.find("Restoration home")
    device.find("Transient: 0")
    original_pid = device.call("shell", "pidof", PACKAGE)
    device.tap("Prepare draft")
    device.find("Restoration details")
    device.find("Transient: 1")

    background(device)
    resume(device)
    device.find("Transient: 1")
    device.find("Restoration details")
    if device.call("shell", "pidof", PACKAGE) != original_pid:
        raise AssertionError("The live-resume check created another process")

    background(device)
    deadline = time.monotonic() + 15
    while True:
        device.call("shell", "am", "kill", PACKAGE)
        if not device.call("shell", "pidof", PACKAGE, "||", "true"):
            break
        if time.monotonic() >= deadline:
            raise AssertionError("Android kept the background process alive")
        time.sleep(0.2)

    resume(device)
    device.find("Draft: [草稿🚀]")
    device.find("Saved count: 17")
    device.find("Orders: 1")
    device.find("Restoration details")
    device.find("Transient: 0")
    restored_pid = device.call("shell", "pidof", PACKAGE)
    if not restored_pid or restored_pid == original_pid:
        raise AssertionError("The restored activity must run in a new process")
    print(
        f"PASS native Android live resume and process restoration ({original_pid} → {restored_pid})"
    )


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--adb", type=Path, required=True)
    parser.add_argument("--serial", required=True)
    parser.add_argument("--apk", type=Path, required=True)
    args = parser.parse_args()
    if not args.serial.startswith("emulator-"):
        parser.error("Use a dedicated Android emulator for the process-death scenario.")
    device = Device(args.adb, args.serial)
    device.call("install", "-r", str(args.apk.resolve()))
    verify(device)


if __name__ == "__main__":
    main()
