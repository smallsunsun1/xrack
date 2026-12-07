"""Verify input, resize, and saved state through the packaged XRack Android SDK."""

import argparse
import re
import time
from pathlib import Path
from xml.etree import ElementTree

from examples.android.uiautomator import Device

PACKAGE = "dev.xrack.sdk.consumer"
ACTIVITY = f"{PACKAGE}/.EmbeddedActivity"


def tap_surface(device: Device) -> int:
    device.call("shell", "uiautomator", "dump", device.dump)
    root = ElementTree.fromstring(device.call("exec-out", "cat", device.dump))
    surface = next(
        node
        for node in root.iter("node")
        if node.get("class") == "android.view.SurfaceView"
    )
    left, top, right, bottom = [
        int(n) for n in re.findall(r"\d+", surface.attrib["bounds"])
    ]
    density_dpi = int(re.findall(r"\d+", device.call("shell", "wm", "density"))[-1])
    x, y = (left + right) // 2, top + round(142 * density_dpi / 160)
    assert top <= y < bottom
    device.call("shell", "input", "tap", str(x), str(y))
    return bottom - top


def verify_saved_state_after_process_death(device: Device) -> None:
    device.call(
        "shell", "am", "start", "-W", "-n", ACTIVITY, "--ez", "xrack-restore", "true"
    )
    device.find("Fresh Android activity")
    device.tap("Prepare draft")
    device.find("Restoration details")
    device.find("Transient: 1")
    original_pid: str = device.call("shell", "pidof", PACKAGE)
    assert original_pid, "the consumer has no process"

    device.call("shell", "input", "keyevent", "KEYCODE_HOME")
    deadline: float = time.monotonic() + 10
    while True:
        device.call("shell", "am", "kill", PACKAGE)
        if not device.call("shell", "pidof", PACKAGE, "||", "true"):
            break
        assert time.monotonic() < deadline, (
            "Android did not reclaim the background process"
        )
        time.sleep(0.2)

    device.call(
        "shell",
        "am",
        "start",
        "-W",
        "--activity-reorder-to-front",
        "-n",
        ACTIVITY,
        "--ez",
        "xrack-restore",
        "true",
    )
    device.find("Android activity restored")
    new_pid: str = device.call("shell", "pidof", PACKAGE)
    assert new_pid and new_pid != original_pid, "the consumer process did not change"
    device.find("Draft: [草稿🚀]")
    device.find("Saved count: 17")
    device.find("Orders: 1")
    device.find("Transient: 0")
    device.find("Restoration details")
    device.call("shell", "input", "keyevent", "KEYCODE_BACK")
    device.find("Restoration home")


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--adb", type=Path, required=True)
    parser.add_argument("--apk", type=Path, required=True)
    parser.add_argument("--serial", required=True)
    parser.add_argument("--restoration", action="store_true")
    args = parser.parse_args()
    if not args.serial.startswith("emulator-"):
        parser.error("this test requires a dedicated Android emulator")
    device = Device(args.adb, args.serial)
    device.call("install", "-r", str(args.apk.resolve()))
    device.call("shell", "am", "force-stop", PACKAGE)
    if args.restoration:
        verify_saved_state_after_process_death(device)
        return
    device.call("shell", "am", "start", "-W", "-n", ACTIVITY)
    device.find("Native Android host")
    device.find("Loaded from the XRack SDK")
    device.find("Increment")
    device.tap("Set XRack count to 10")
    device.find("XRack count set to 10")
    first = tap_surface(device)
    device.tap("Read XRack count")
    device.find("XRack count: 11")
    device.tap("Resize XRack view")
    device.find("XRack resized")
    device.find("Increment")
    second = tap_surface(device)
    assert first != second, f"surface height was {first} both times"
    device.tap("Read XRack count")
    device.find("XRack count: 12")
    device.find("Increment")

    device.call("shell", "input", "keyevent", "KEYCODE_HOME")
    device.call(
        "shell",
        "am",
        "start",
        "-W",
        "--activity-reorder-to-front",
        "-n",
        "dev.xrack.sdk.consumer/.EmbeddedActivity",
    )
    device.find("XRack count: 12")
    tap_surface(device)
    device.tap("Read XRack count")
    device.find("XRack count: 13")


if __name__ == "__main__":
    main()
