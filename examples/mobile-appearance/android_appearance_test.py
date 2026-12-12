"""Exercise Android system appearance with the same .xr in two native hosts."""

import argparse
from collections.abc import Callable
from pathlib import Path
import re
import struct
import subprocess
import time
import xml.etree.ElementTree as ET

from examples.android.uiautomator import Device


Box = tuple[int, int, int, int]
STANDALONE_PACKAGE = "dev.xrack.mobile_appearance"
EMBEDDED_PACKAGE = "dev.xrack.sdk.consumer"
INHERITED = "System direction"
EXPLICIT = "Explicit left to right"
SMALL_TYPE = "Small type"
LARGE_TYPE = "Large type"


def bounds(device: Device) -> dict[str, Box]:
    device.call("shell", "uiautomator", "dump", device.dump)
    tree = ET.fromstring(device.call("exec-out", "cat", device.dump))
    frames: dict[str, Box] = {}
    for node in tree.iter("node"):
        label = node.get("text") or node.get("content-desc")
        if label and (value := node.get("bounds")):
            left, top, right, bottom = map(int, re.findall(r"-?\d+", value))
            frames[label] = (left, top, right, bottom)
    return frames


def wait_for_layout(
    device: Device, check: Callable[[dict[str, Box]], bool]
) -> dict[str, Box]:
    deadline = time.monotonic() + 15.0
    frames: dict[str, Box] = {}
    while time.monotonic() < deadline:
        frames = bounds(device)
        if check(frames):
            return frames
    raise AssertionError(f"Expected appearance layout did not arrive: {frames!r}")


def font_width(box: Box) -> int:
    return box[2] - box[0]


def tap_box(device: Device, box: Box) -> None:
    left, top, right, bottom = box
    device.call(
        "shell", "input", "tap", str((left + right) // 2), str((top + bottom) // 2)
    )


def motion_width(device: Device, button: Box) -> int:
    # Use the raw RGBA screenshot to avoid PNG decoding on the test hot path.
    screenshot = subprocess.check_output(
        [str(device.adb), "-s", device.serial, "exec-out", "screencap"],
        timeout=20,
    )
    width, height, pixel_format = struct.unpack_from("<III", screenshot)
    pixel_start = len(screenshot) - width * height * 4
    if pixel_format != 1 or pixel_start not in (12, 16):
        raise AssertionError(f"Unexpected Android screenshot format {pixel_format}")
    step = width * 4
    button_top, button_height = button[1], button[3] - button[1]
    # The animation probe is the teal bar just above the button. Count only
    # fully covered pixels so antialiased edges do not affect the comparison.
    teal = b"\x36\x83\x9f\xff"
    first_row = max(0, button_top - button_height)
    bar_width = 0
    for row in range(first_row, min(button_top, height)):
        start = pixel_start + row * step
        bar_width = max(bar_width, screenshot.count(teal, start, start + step))
    return bar_width


def set_locale(device: Device, package: str, locale: str) -> None:
    args = ["shell", "cmd", "locale", "set-app-locales", package, "--user", "0"]
    if locale:
        args.extend(["--locales", locale])
    device.call(*args)


def verify(
    device: Device, package: str, activity: str, extras: tuple[str, ...]
) -> None:
    original = device.call(
        "shell", "cmd", "locale", "get-app-locales", package, "--user", "0"
    )
    match = re.search(r"\[([^\]]*)\]\s*$", original)
    if match is None:
        raise AssertionError(f"Could not read the app locale: {original}")
    try:
        device.call("shell", "settings", "put", "system", "font_scale", "1.0")
        device.call(
            "shell", "settings", "put", "global", "animator_duration_scale", "1.0"
        )
        device.call("shell", "cmd", "uimode", "night", "no")
        set_locale(device, package, "en-US")
        device.call("shell", "am", "force-stop", package)
        device.call(
            "shell", "am", "start", "-W", "-n", f"{package}/{activity}", *extras
        )
        initial = wait_for_layout(
            device,
            lambda frames: (
                {
                    "Change width",
                    "Light appearance",
                    "Standard motion",
                    INHERITED,
                    SMALL_TYPE,
                    LARGE_TYPE,
                }
                <= frames.keys()
            ),
        )
        pid = device.call("shell", "pidof", package)

        button = initial["Change width"]
        collapsed = motion_width(device, button)
        if collapsed <= 0:
            raise AssertionError("The animation bar is missing")
        tap_box(device, button)
        time.sleep(0.25)
        first = motion_width(device, button)
        wait_for_layout(device, lambda frames: "Reset width" in frames)
        expanded = motion_width(device, button)
        if not collapsed < first < expanded or expanded < collapsed * 4:
            raise AssertionError(
                f"Expected an animated expansion: {collapsed=}, {first=}, {expanded=}"
            )

        device.call("shell", "cmd", "uimode", "night", "yes")
        wait_for_layout(
            device, lambda frames: {"Dark appearance", "Reset width"} <= frames.keys()
        )
        device.call("shell", "cmd", "uimode", "night", "no")
        wait_for_layout(
            device, lambda frames: {"Light appearance", "Reset width"} <= frames.keys()
        )

        device.call("shell", "settings", "put", "system", "font_scale", "2.0")
        scaled = wait_for_layout(
            device,
            lambda frames: (
                "Reset width" in frames
                and {INHERITED, SMALL_TYPE, LARGE_TYPE} <= frames.keys()
                and font_width(frames[INHERITED])
                >= font_width(initial[INHERITED]) * 1.15
            ),
        )
        small_ratio = font_width(scaled[SMALL_TYPE]) / font_width(initial[SMALL_TYPE])
        large_ratio = font_width(scaled[LARGE_TYPE]) / font_width(initial[LARGE_TYPE])
        if small_ratio < 1.65 or large_ratio < 0.95 or small_ratio - large_ratio < 0.30:
            raise AssertionError(
                f"Expected Android nonlinear scaling: {small_ratio=:.2f}, {large_ratio=:.2f}"
            )
        set_locale(device, package, "ar")
        mirrored = wait_for_layout(
            device,
            lambda frames: (
                "Reset width" in frames
                and INHERITED in frames
                and frames[INHERITED][0] > scaled[INHERITED][0] + 30
            ),
        )
        if abs(mirrored[EXPLICIT][0] - scaled[EXPLICIT][0]) > 2:
            raise AssertionError("The explicitly left-to-right layout moved")

        device.call(
            "shell", "settings", "put", "global", "animator_duration_scale", "0.0"
        )
        wait_for_layout(device, lambda frames: "Reduced motion" in frames)
        button = mirrored["Reset width"]
        tap_box(device, button)
        switched = motion_width(device, button)
        if abs(switched - collapsed) > 2:
            raise AssertionError(
                f"Reduced motion still animated the bar: {switched=}, {collapsed=}"
            )
        wait_for_layout(device, lambda frames: "Change width" in frames)
        device.call("shell", "settings", "put", "system", "font_scale", "1.0")
        wait_for_layout(
            device,
            lambda frames: (
                {SMALL_TYPE, LARGE_TYPE} <= frames.keys()
                and abs(
                    font_width(frames[SMALL_TYPE]) - font_width(initial[SMALL_TYPE])
                )
                <= 2
                and abs(
                    font_width(frames[LARGE_TYPE]) - font_width(initial[LARGE_TYPE])
                )
                <= 2
            ),
        )
        if device.call("shell", "pidof", package) != pid:
            raise AssertionError(
                f"{package} restarted while applying system preferences"
            )
        print(
            f"PASS {package}: 12sp ×{small_ratio:.2f}, 30sp ×{large_ratio:.2f},"
            f" body width {font_width(initial[INHERITED])}"
            f" → {font_width(scaled[INHERITED])} px, start x {scaled[INHERITED][0]}"
            f" → {mirrored[INHERITED][0]} px, animated bar {collapsed} → {first}"
            f" → {expanded} px, immediate collapse to {switched} px,"
            " custom palette follows light → dark → light"
        )
    finally:
        device.call("shell", "am", "force-stop", package)
        set_locale(device, package, match.group(1))


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--adb", type=Path, required=True)
    parser.add_argument("--serial", required=True)
    parser.add_argument("--apk", type=Path, required=True)
    parser.add_argument("--embedded-apk", type=Path, required=True)
    args = parser.parse_args()
    device = Device(args.adb, args.serial)
    settings = (("system", "font_scale"), ("global", "animator_duration_scale"))
    original = {key: device.call("shell", "settings", "get", *key) for key in settings}
    night_mode = device.call("shell", "cmd", "uimode", "night").split()[-1]
    if night_mode not in ("yes", "no", "auto", "custom"):
        raise AssertionError(f"Unknown Android night mode: {night_mode}")
    try:
        device.call("install", "-r", str(args.apk.resolve()))
        device.call("install", "-r", str(args.embedded_apk.resolve()))
        verify(device, STANDALONE_PACKAGE, "dev.xrack.platform.XRackActivity", ())
        verify(
            device,
            EMBEDDED_PACKAGE,
            ".EmbeddedActivity",
            ("--ez", "xrack-appearance", "true"),
        )
    finally:
        device.call("shell", "cmd", "uimode", "night", night_mode)
        for key, value in original.items():
            if value == "null":
                device.call("shell", "settings", "delete", *key)
            else:
                device.call("shell", "settings", "put", *key, value)


if __name__ == "__main__":
    main()
