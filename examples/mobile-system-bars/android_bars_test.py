"""Verify both Android hosts drive the real system bar appearance and visibility."""

import argparse
from pathlib import Path
import re
import time
from xml.etree import ElementTree

from examples.android.uiautomator import Device


def wait_for_bars(device: Device, *, visible: bool, dark: bool) -> None:
    deadline = time.monotonic() + 10
    latest: tuple[bool | None, bool | None, bool] = (None, None, False)
    while time.monotonic() < deadline:
        display = device.call("shell", "dumpsys", "window", "displays")
        regions = re.search(
            r"mLastStatusBarAppearanceRegions=\s*\n((?:\s+AppearanceRegion\{[^\n]+\}\n)*)",
            display,
        )
        appearance = regions.group(1) if regions else ""
        flags: list[bool | None] = []
        for bar in ("statusBars", "navigationBars"):
            source = re.search(
                rf"^\s*InsetsSource id=\S+ type={bar} frame=[^\n]*? visible=(true|false)",
                display,
                re.MULTILINE,
            )
            flags.append(source.group(1) == "true" if source else None)
        # Android calls this flag LIGHT_STATUS_BARS because the foreground
        # icons are drawn dark against a light background.
        latest = (flags[0], flags[1], "LIGHT_STATUS_BARS" in appearance)
        if latest[:2] == (visible, visible) and (not visible or latest[2] == dark):
            return
        time.sleep(0.15)
    raise AssertionError(
        f"Unexpected system bars {latest}, wanted {visible=} and {dark=}"
    )


def verify(
    device: Device, package: str, activity: str, extras: tuple[str, ...]
) -> None:
    device.call("shell", "am", "force-stop", package)
    device.call("shell", "am", "start", "-W", "-n", f"{package}/{activity}", *extras)
    try:
        initial = device.find("System bars")
        wait_for_bars(device, visible=True, dark=True)
        device.tap("Use dark theme")
        device.find("Use light theme")
        wait_for_bars(device, visible=True, dark=False)

        device.tap("Enter immersive mode")
        device.find("Immersive mode is on", "Got it")
        hierarchy = ElementTree.fromstring(device.call("exec-out", "cat", device.dump))
        if any(node.get("text") == "Got it" for node in hierarchy.iter("node")):
            device.tap("Got it")
        device.find("Immersive mode is on")
        wait_for_bars(device, visible=False, dark=False)
        immersive = device.find("System bars")
        if immersive[1] > initial[1]:
            raise AssertionError(
                f"Immersive content moved down: {initial} → {immersive}"
            )

        device.tap("Show system bars")
        device.find("System bars are visible")
        wait_for_bars(device, visible=True, dark=False)
        restored = device.find("System bars")
        if abs(restored[1] - initial[1]) > 2:
            raise AssertionError(
                f"Restored content changed its vertical position: {initial} → {restored}"
            )
        device.tap("Use light theme")
        wait_for_bars(device, visible=True, dark=True)
        print(
            f"PASS {package}: dark and light system icons, immersive bars, restored layout"
        )
    finally:
        device.call("shell", "am", "force-stop", package)


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--adb", type=Path, required=True)
    parser.add_argument("--serial", required=True)
    parser.add_argument("--apk", type=Path, required=True)
    parser.add_argument("--embedded-apk", type=Path, required=True)
    args = parser.parse_args()
    device = Device(args.adb, args.serial)
    device.call("install", "-r", str(args.apk.resolve()))
    device.call("install", "-r", str(args.embedded_apk.resolve()))
    verify(
        device, "dev.xrack.mobile_system_bars", "dev.xrack.platform.XRackActivity", ()
    )
    verify(
        device,
        "dev.xrack.sdk.consumer",
        ".EmbeddedActivity",
        ("--ez", "xrack-system-bars", "true"),
    )


if __name__ == "__main__":
    main()
