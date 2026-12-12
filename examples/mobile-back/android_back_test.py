"""Exercise the Android system gesture in Rust AOT and the embedded SDK."""

import argparse
import os
from pathlib import Path
import re
import struct
import subprocess
import time

from examples.android.uiautomator import Device


GESTURE_OVERLAY = "com.android.internal.systemui.navbar.gestural"
STANDALONE = "dev.xrack.mobile_back"
EMBEDDED = "dev.xrack.sdk.consumer"


def display_size(device: Device) -> tuple[int, int]:
    sizes = re.findall(r"(\d+)x(\d+)", device.call("shell", "wm", "size"))
    width, height = sizes[-1]
    return int(width), int(height)


def probe(device: Device, center: tuple[int, int]) -> bytes:
    screenshot = subprocess.check_output(
        [str(device.adb), "-s", device.serial, "exec-out", "screencap"], timeout=20
    )
    width, height, channel_format = struct.unpack_from("<III", screenshot)
    offset = len(screenshot) - width * height * 4
    if channel_format != 1 or offset not in (12, 16):
        raise AssertionError("Expected an RGBA Android emulator screenshot")
    # A label can use the full width of the stack for accessibility.
    # Include both edges, where the previous page first appears.
    _, y = center
    top, bottom = max(0, y - 45), min(height, y + 45)
    stride = width * 4
    return screenshot[offset + top * stride : offset + bottom * stride]


def color_difference(a: bytes, b: bytes) -> float:
    assert len(a) == len(b) and a
    return sum(abs(p - q) > 8 for p, q in zip(a, b)) / len(a)


def home_pixels(region: bytes) -> int:
    # The inbox uses #dbecff. Allow color conversion on the emulated display.
    return sum(
        abs(r - 219) <= 5 and abs(g - 236) <= 5 and b >= 250
        for r, g, b, _ in struct.iter_unpack("BBBB", region)
    )


def swipe_back(device: Device, width: int, y: str) -> None:
    device.call("shell", "input", "swipe", "1", y, str(round(width * 0.40)), y, "320")


def verify(device: Device, package: str, activity: str, *extras: str) -> None:
    device.call("shell", "am", "force-stop", package)
    device.call("shell", "am", "start", "-W", "-n", f"{package}/{activity}", *extras)
    device.tap("Open details")
    device.find("Navigation details")
    device.find("Leave attempts: 0")
    center = device.find("Navigation details")
    toolbar = device.find("Open details")
    before = probe(device, center)
    toolbar_before = probe(device, toolbar)
    width, height = display_size(device)
    y = str(height // 2)

    def move(x: int, pressed: bool) -> None:
        expected = device.call(
            "emu", "event", "mouse", str(x), y, "0", str(int(pressed))
        )
        assert expected == "OK", f"Could not inject touch: {expected}"

    move(1, True)
    try:
        for step in range(1, 7):
            move(round(width * 0.24 * step / 6), True)
            time.sleep(0.065)
        deadline = time.monotonic() + 3
        during = probe(device, center)
        while home_pixels(during) <= 100 and time.monotonic() < deadline:
            time.sleep(0.1)
            during = probe(device, center)
        toolbar_during = probe(device, toolbar)
        if output := os.environ.get("TEST_UNDECLARED_OUTPUTS_DIR"):
            image = subprocess.check_output(
                [str(device.adb), "-s", device.serial, "exec-out", "screencap", "-p"],
                timeout=20,
            )
            (Path(output) / f"{package}-back-preview.png").write_bytes(image)
        for step in range(5, -1, -1):
            move(max(1, round(width * 0.24 * step / 6)), True)
            time.sleep(0.065)
        time.sleep(0.28)
    finally:
        move(1, False)
    device.find("Navigation details")
    device.find("Leave attempts: 0")
    after = probe(device, center)
    assert color_difference(before, during) > 0.01, (
        "An active Back gesture did not move the stack"
    )
    assert home_pixels(during) > home_pixels(before) + 100, (
        "Back did not expose the previous page",
        home_pixels(before),
        home_pixels(during),
    )
    assert color_difference(toolbar_before, toolbar_during) < 0.01, (
        "Back moved the toolbar outside the navigation stack"
    )
    assert color_difference(before, after) < 0.01, (
        "Cancelling Back did not restore the stack"
    )

    device.tap("Open notice")
    device.find("Navigation notice")
    swipe_back(device, width, y)
    device.find("Open notice")
    device.find("Leave attempts: 0")
    swipe_back(device, width, y)
    device.find("Navigation details")
    device.find("Leave attempts: 1")
    device.tap("Allow leaving")
    swipe_back(device, width, y)
    device.find("Navigation home")
    device.find("Leave attempts: 2")
    swipe_back(device, width, y)
    deadline = time.monotonic() + 8
    while True:
        activities = device.call("shell", "dumpsys", "activity", "activities")
        resumed = next(
            (line for line in activities.splitlines() if "topResumedActivity=" in line),
            "",
        )
        if resumed and package not in resumed:
            break
        if time.monotonic() >= deadline:
            raise AssertionError(
                f"Back at the root did not leave the activity: {resumed}"
            )
        time.sleep(0.2)
    print(
        f"PASS {package}: drag, cancel, modal dismissal, leave guard, stack commit, and root Back",
        flush=True,
    )


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--adb", type=Path, required=True)
    parser.add_argument("--serial", required=True)
    parser.add_argument("--apk", type=Path, required=True)
    parser.add_argument("--embedded-apk", type=Path, required=True)
    args = parser.parse_args()
    if not args.serial.startswith("emulator-"):
        parser.error("this test requires a dedicated Android emulator")
    device = Device(args.adb, args.serial)
    overlays = device.call("shell", "cmd", "overlay", "list", "--user", "0")
    previous = re.search(
        r"\[x\]\s+(com\.android\.internal\.systemui\.navbar\.\S+)", overlays
    )
    original = previous[1] if previous else None
    change = (
        "shell",
        "cmd",
        "overlay",
        "enable-exclusive",
        "--category",
        "--user",
        "0",
    )
    try:
        if original != GESTURE_OVERLAY:
            device.call(*change, GESTURE_OVERLAY)
        device.call("install", "-r", str(args.apk.resolve()))
        device.call("install", "-r", str(args.embedded_apk.resolve()))
        verify(device, STANDALONE, "dev.xrack.platform.XRackActivity")
        verify(device, EMBEDDED, ".EmbeddedActivity", "--ez", "xrack-back", "true")
    finally:
        for package in (STANDALONE, EMBEDDED):
            device.call("shell", "am", "force-stop", package)
        device.call("shell", "rm", "-f", device.dump)
        if original is None:
            device.call(
                "shell", "cmd", "overlay", "disable", "--user", "0", GESTURE_OVERLAY
            )
        elif original != GESTURE_OVERLAY:
            device.call(*change, original)


if __name__ == "__main__":
    main()
