"""Exercise swipe reveal and full row actions through Android touch input."""

import argparse
from pathlib import Path
import re

from examples.android.uiautomator import Device

PACKAGE = "dev.xrack.mobile_swipe"


def exercise(device: Device) -> None:
    device.call("shell", "am", "force-stop", PACKAGE)
    device.call(
        "shell",
        "am",
        "start",
        "-W",
        "-n",
        f"{PACKAGE}/dev.xrack.platform.XRackActivity",
    )
    dimensions = re.findall(r"(\d+)x(\d+)", device.call("shell", "wm", "size"))
    width = int(dimensions[-1][0])

    def swipe(index: int, start: float, end: float) -> None:
        subject = f"Email {index:02}"
        _, y = device.find(subject, f"{subject} · 点击 0")
        device.call(
            "shell",
            "input",
            "swipe",
            str(round(width * start)),
            str(y),
            str(round(width * end)),
            str(y),
            "340",
        )

    device.find("Swipe past 75% to act")
    swipe(1, 0.77, 0.45)
    device.find("Archive")
    device.find("邮件 01 · 点击 0")

    swipe(2, 0.88, 0.09)
    device.find("邮件 02 · 已归档 · 点击 0")
    swipe(3, 0.10, 0.90)
    device.find("邮件 03 · 已置顶 · 点击 0")
    print("PASS Android partial reveal and both full-swipe actions", flush=True)


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--adb", type=Path, required=True)
    parser.add_argument("--serial", required=True)
    parser.add_argument("--apk", type=Path, required=True)
    args = parser.parse_args()
    device = Device(args.adb, args.serial)
    device.call("install", "-r", str(args.apk.resolve()))
    try:
        exercise(device)
    finally:
        device.call("shell", "am", "force-stop", PACKAGE)
        device.call("shell", "rm", "-f", device.dump)


if __name__ == "__main__":
    main()
