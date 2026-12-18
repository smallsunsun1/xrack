"""Check SoundEffect playback and suspension in both Android app paths."""

import argparse
from pathlib import Path
import subprocess

from examples.android.uiautomator import Device

READY = "Click or press F2"
PLAYING = "Playing sound"


def verify(
    device: Device, package: str, activity: str, extras: tuple[str, ...]
) -> None:
    target = f"{package}/{activity}"
    device.call("shell", "am", "force-stop", package)
    device.call("shell", "am", "start", "-W", "-n", target, *extras)
    try:
        device.find(READY)
        device.tap("Loop playback")
        device.tap("Play chime")
        device.find(PLAYING)
        device.tap("Stop sound (F3)")
        device.find(READY)

        device.tap("Play chime")
        device.find(PLAYING)
        device.call("shell", "input", "keyevent", "KEYCODE_HOME")
        device.call(
            "shell",
            "am",
            "start",
            "-W",
            "--activity-reorder-to-front",
            "-n",
            target,
            *extras,
        )
        device.find(READY)
        print(f"PASS {package}: preloaded, played in a loop, stopped and suspended")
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
    for apk in (args.apk, args.embedded_apk):
        subprocess.run(
            [str(device.adb), "-s", device.serial, "install", "-r", str(apk.resolve())],
            check=True,
            timeout=90,
        )
    verify(device, "dev.xrack.mobile_sound", "dev.xrack.platform.XRackActivity", ())
    verify(
        device,
        "dev.xrack.sdk.consumer",
        ".EmbeddedActivity",
        ("--ez", "xrack-sound-effect", "true"),
    )


if __name__ == "__main__":
    main()
