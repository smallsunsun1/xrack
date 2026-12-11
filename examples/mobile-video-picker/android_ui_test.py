"""Select a local video and verify MediaPlayer in a dedicated Android emulator."""

import argparse
from pathlib import Path
import re
from time import monotonic, sleep
from xml.etree import ElementTree

from examples.android.uiautomator import Device

APP: str = "dev.xrack.video_picker/dev.xrack.platform.XRackActivity"
SDK: str = "dev.xrack.sdk.consumer/.EmbeddedActivity"


def pick_video(device: Device) -> None:
    device.tap("Choose video")
    deadline: float = monotonic() + 22
    labels: list[str] = []
    while monotonic() < deadline:
        if "dumped to" not in device.call("shell", "uiautomator", "dump", device.dump):
            sleep(0.2)
            continue
        tree: ElementTree.Element = ElementTree.fromstring(
            device.call("exec-out", "cat", device.dump)
        )
        labels = []
        for node in tree.iter("node"):
            label = node.get("content-desc") or node.get("text") or ""
            labels.append(label)
            if "media" not in node.get("package", "") or not re.search(
                r"video (?:taken|recorded)|^video,", label, re.IGNORECASE
            ):
                continue
            left, top, right, bottom = map(int, re.findall(r"\d+", node.attrib["bounds"]))
            device.call("shell", "input", "tap", str((left + right) // 2), str((top + bottom) // 2))
            return
    raise AssertionError(f"Video picker did not show a video: {labels}")


def verify_playback(device: Device) -> None:
    device.find("Video selected")
    device.find("Video ready")
    device.find("Video position")
    tree: ElementTree.Element = ElementTree.fromstring(
        device.call("exec-out", "cat", device.dump)
    )
    slider: ElementTree.Element = next(
        node for node in tree.iter("node")
        if "Video position" in (node.get("content-desc"), node.get("text"))
    )
    left, top, right, bottom = map(int, re.findall(r"\d+", slider.attrib["bounds"]))
    y: int = (top + bottom) // 2
    device.call(
        "shell", "input", "swipe", str(left + 16), str(y),
        str(left + (right - left) * 4 // 5), str(y), "360",
    )
    device.find("Seek complete")
    device.call(
        "shell", "input", "swipe", str(left + (right - left) * 4 // 5), str(y),
        str(left + 16), str(y), "360",
    )
    device.find("Video ready")
    device.tap("Play")
    device.find("Playing video", "Seek complete")


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--adb", type=Path, required=True)
    parser.add_argument("--serial", required=True)
    parser.add_argument("--app-apk", type=Path, required=True)
    parser.add_argument("--sdk-apk", type=Path, required=True)
    args = parser.parse_args()
    if not args.serial.startswith("emulator-"):
        parser.error("this test requires a dedicated Android emulator")

    device = Device(args.adb, args.serial)
    device.call("install", "-r", str(args.app_apk.resolve()))
    device.call("install", "-r", str(args.sdk_apk.resolve()))
    try:
        device.call(
            "shell", "am", "start", "-W", "-n", SDK, "--ez", "xrack-video-picker", "true",
            "--ez", "xrack-seed-video", "true",
        )
        device.find("Test video ready")
        pick_video(device)
        verify_playback(device)
        device.call("shell", "am", "force-stop", "dev.xrack.sdk.consumer")
        device.call(
            "shell", "am", "start", "-W", "-n", SDK, "--ez", "xrack-video-picker", "true",
            "--el", "xrack-video-byte-limit", "1",
        )
        pick_video(device)
        device.find("Video import failed")
        print("PASS Android SDK played an imported video and enforced its byte limit", flush=True)

        device.call("shell", "am", "start", "-W", "-n", APP)
        pick_video(device)
        verify_playback(device)
        print("PASS Android Rust application selected, played, and sought in a video", flush=True)
    finally:
        device.call("shell", "am", "force-stop", APP.split("/")[0])
        device.call("shell", "am", "force-stop", "dev.xrack.sdk.consumer")
        device.call("shell", "rm", "-f", device.dump)


if __name__ == "__main__":
    main()
