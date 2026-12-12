"""Activate dynamic shortcuts through the Android launcher."""

import argparse
from pathlib import Path
import re

from examples.android.uiautomator import Device


def open_menu(device: Device, label: str) -> None:
    device.call("shell", "input", "keyevent", "KEYCODE_HOME")
    dimensions = re.findall(r"(\d+)x(\d+)", device.call("shell", "wm", "size"))
    width, height = map(int, dimensions[-1])
    for attempt in range(5):
        try:
            _, (x, y) = device.find_label(label, timeout=4)
            device.call(
                "shell", "input", "swipe", str(x), str(y), str(x), str(y), "880"
            )
            return
        except AssertionError:
            if attempt == 4:
                raise
            device.call(
                "shell",
                "input",
                "swipe",
                str(width // 2),
                str(round(height * 0.87)),
                str(width // 2),
                str(round(height * 0.24)),
                "340",
            )


def verify(device: Device, package: str, activity: str, label: str) -> None:
    device.call("shell", "am", "force-stop", package)
    device.call("shell", "am", "start", "-W", "-n", f"{package}/{activity}")
    device.tap("Publish shortcuts")
    device.find("Quick actions installed")
    first = device.call("shell", "pidof", package)
    device.kill_background_process(package)

    open_menu(device, label)
    device.tap("Review order 42")
    device.find("Order 42: quick review")
    device.find("Link deliveries: 1")
    cold = device.call("shell", "pidof", package)
    assert first != cold

    open_menu(device, label)
    device.tap("Review order 43")
    device.find("Order 43: next order")
    device.find("Link deliveries: 2")
    assert device.call("shell", "pidof", package) == cold

    device.tap("Remove shortcuts")
    device.find("Quick actions cleared")
    open_menu(device, label)
    try:
        device.find_label("Review order 42", "Review order 43", timeout=3)
    except AssertionError:
        pass
    else:
        raise AssertionError("A removed shortcut remains in the launcher menu")
    print(
        f"PASS {package}: cold and warm launcher routes and dynamic shortcut removal",
        flush=True,
    )


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--adb", type=Path, required=True)
    parser.add_argument("--serial", required=True)
    parser.add_argument("--apk", type=Path, required=True)
    parser.add_argument("--sdk-apk", type=Path, required=True)
    args = parser.parse_args()
    device = Device(args.adb, args.serial)
    for apk in (args.apk, args.sdk_apk):
        device.call("install", "-r", str(apk.resolve()), timeout=90)
    try:
        verify(
            device,
            "dev.xrack.quick_actions",
            "dev.xrack.platform.XRackActivity",
            "XRack Orders",
        )
        verify(
            device, "dev.xrack.sdk.consumer", ".AppLinksActivity", "XRack SDK Orders"
        )
    finally:
        device.call("shell", "am", "force-stop", "dev.xrack.quick_actions")
        device.call("shell", "am", "force-stop", "dev.xrack.sdk.consumer")
        device.call("shell", "rm", "-f", device.dump)


if __name__ == "__main__":
    main()
