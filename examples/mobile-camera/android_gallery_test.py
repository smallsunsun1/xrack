"""Exercise the standalone camera and verify the published MediaStore JPEG."""

import argparse
import re
import shlex
import subprocess
from pathlib import Path

from examples.android.uiautomator import Device

PACKAGE: str = "dev.xrack.mobile_camera"
IMAGES: str = "content://media/external/images/media"


def images(device: Device) -> set[int]:
    source: str = device.call(
        "shell",
        "content",
        "query",
        "--uri",
        IMAGES,
        "--projection",
        "_id",
        "--where",
        shlex.quote(
            f"owner_package_name='{PACKAGE}' AND mime_type='image/jpeg' AND is_pending=0"
        ),
    )
    return {int(value) for value in re.findall(r"_id=(\d+)", source)}


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--adb", required=True, type=Path)
    parser.add_argument("--apk", required=True, type=Path)
    parser.add_argument("--serial", required=True)
    args = parser.parse_args()
    if not args.serial.startswith("emulator-"):
        parser.error("this test requires a dedicated Android emulator")
    device = Device(args.adb, args.serial)
    device.call("install", "-r", str(args.apk.resolve()))
    try:
        device.call("shell", "am", "force-stop", PACKAGE)
        before: set[int] = images(device)
        device.call(
            "shell",
            "am",
            "start",
            "-W",
            "-n",
            f"{PACKAGE}/dev.xrack.platform.XRackActivity",
        )
        device.tap("Take photo")
        device.tap("Shutter")
        device.tap("Done")
        device.find("Photo captured")
        device.tap("Save to Photos")
        device.find("Photo saved to Photos")
        (created,) = images(device) - before
        data: bytes = subprocess.check_output(
            [
                str(device.adb),
                "-s",
                device.serial,
                "exec-out",
                "content",
                "read",
                "--uri",
                f"{IMAGES}/{created}",
            ],
            timeout=15,
        )
        assert len(data) > 100 and data.startswith(b"\xff\xd8\xff"), (
            "the gallery entry is not a JPEG"
        )
    finally:
        device.call("shell", "am", "force-stop", PACKAGE)
        device.call("shell", "rm", "-f", device.dump)


if __name__ == "__main__":
    main()
