"""Exercise vertical reading, a horizontal swipe, and a model move on Android."""

import argparse
from pathlib import Path
import re

from examples.android.uiautomator import Device


def verify(device: Device) -> None:
    size = re.findall(r"(\d+)x(\d+)", device.call("shell", "wm", "size"))
    width, height = map(int, size[-1])

    def swipe(x: float, y: float, end_x: float, end_y: float) -> None:
        device.call(
            "shell",
            "input",
            "swipe",
            str(round(x * width)),
            str(round(y * height)),
            str(round(end_x * width)),
            str(round(end_y * height)),
            "350",
        )

    device.find("The tide line")
    for _ in range(2):
        swipe(0.5, 0.78, 0.5, 0.27)
    _, coast_y = device.find("Sea caves")
    swipe(0.85, 0.5, 0.15, 0.5)
    _, forest_start = device.find("Under the canopy")
    swipe(0.5, 0.72, 0.5, 0.31)
    _, forest_y = device.find("A forest floor")
    original_x, _ = device.find("Forest")
    device.tap("Move first")
    moved_x, _ = device.find("Forest")
    assert moved_x < original_x, (original_x, moved_x)
    _, moved_y = device.find("A forest floor")
    assert abs(moved_y - forest_y) <= 2, (forest_y, moved_y)
    # A short, slow drag previews Coast and settles back to Forest.
    swipe(0.65, 0.5, 0.58, 0.5)
    _, settled_y = device.find("A forest floor")
    assert abs(settled_y - forest_y) <= 2, (forest_y, settled_y)
    # Forest is now first. Swipe both ways to the already scrolled pages.
    swipe(0.85, 0.5, 0.15, 0.5)
    _, returned_y = device.find("Sea caves")
    assert abs(returned_y - coast_y) <= 2, (coast_y, returned_y)
    swipe(0.15, 0.5, 0.85, 0.5)
    _, returned_y = device.find("A forest floor")
    assert abs(returned_y - forest_y) <= 2, (forest_y, returned_y)
    device.tap("Forest")
    _, reset_y = device.find("Under the canopy")
    assert abs(reset_y - forest_start) <= 2, (forest_start, reset_y)
    device.tap("Coast")
    _, returned_y = device.find("Sea caves")
    assert abs(returned_y - coast_y) <= 2, (coast_y, returned_y)
    for layout in ("Top tabs", "Stacked pages"):
        device.tap("Page layout")
        device.tap(layout)
        device.tap("Coast")
        _, start_y = device.find("The tide line")
        for _ in range(2):
            swipe(0.5, 0.78, 0.5, 0.31)
        _, reading_y = device.find("Sea caves")
        device.tap("Hills")
        device.find("Above the clouds")
        device.tap("Coast")
        _, returned_y = device.find("Sea caves")
        assert abs(returned_y - reading_y) <= 2, (layout, reading_y, returned_y)
        device.tap("Coast")
        _, reset_y = device.find("The tide line")
        assert abs(reset_y - start_y) <= 2, (layout, start_y, reset_y)


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--adb", type=Path, required=True)
    parser.add_argument("--serial", required=True)
    parser.add_argument("--apk", type=Path, required=True)
    parser.add_argument("--sdk-apk", type=Path, required=True)
    args = parser.parse_args()
    if not args.serial.startswith("emulator-"):
        parser.error("Use a dedicated test emulator.")
    device = Device(args.adb, args.serial)
    apps = (
        ("dev.xrack.field_library", "dev.xrack.platform.XRackActivity", args.apk, ()),
        (
            "dev.xrack.sdk.consumer",
            ".EmbeddedActivity",
            args.sdk_apk,
            ("--ez", "xrack-field-library", "true"),
        ),
    )
    for package, activity, apk, extra in apps:
        device.call("install", "-r", str(apk.resolve()), timeout=90)
        try:
            device.call("shell", "am", "force-stop", package)
            device.call(
                "shell", "am", "start", "-W", "-n", f"{package}/{activity}", *extra
            )
            verify(device)
            print(f"PASS {package} retained both reading positions", flush=True)
        finally:
            device.call("shell", "am", "force-stop", package)
            device.call("shell", "rm", "-f", device.dump)


if __name__ == "__main__":
    main()
