"""Select or record video and verify MediaPlayer in a dedicated Android emulator."""

import argparse
import re
import subprocess
from pathlib import Path
from time import monotonic, sleep
from xml.etree import ElementTree

from examples.android.uiautomator import Device

APP: str = "dev.xrack.video_picker/dev.xrack.platform.XRackActivity"
SDK: str = "dev.xrack.sdk.consumer/.EmbeddedActivity"
HEVC_FIXTURE: Path = Path(__file__).parents[2] / "crates/xrack-media/tests/hevc-hlg.mov"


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
        matches: set[tuple[int, int]] = set()
        for node in tree.iter("node"):
            label = node.get("content-desc") or node.get("text") or ""
            labels.append(label)
            if "media" not in node.get("package", "") or not re.search(
                r"video (?:taken|recorded)|^video,", label, re.IGNORECASE
            ):
                continue
            left, top, right, bottom = map(
                int, re.findall(r"\d+", node.attrib["bounds"])
            )
            if right > left and bottom > top:
                matches.add(((left + right) // 2, (top + bottom) // 2))
        if matches:
            x, y = min(matches, key=lambda point: (point[1], point[0]))
            device.call("shell", "input", "tap", str(x), str(y))
            return
    raise AssertionError(f"No selectable video in the picker: {labels}")


def library_video_ids(device: Device) -> set[str]:
    result = device.call(
        "shell",
        "content",
        "query",
        "--uri",
        "content://media/external/video/media",
        "--projection",
        "_id",
    )
    return set(re.findall(r"\b_id=(\d+)\b", result))


def verify_saved_copy(device: Device) -> None:
    before = library_video_ids(device)
    device.tap("Save copy")
    device.find("Video saved to Photos")
    saved = library_video_ids(device) - before
    if len(saved) != 1:
        raise AssertionError(
            f"Saving one copy should add one video to MediaStore: {saved}"
        )
    saved_id = next(iter(saved))
    published = subprocess.check_output(
        [
            str(device.adb),
            "-s",
            device.serial,
            "exec-out",
            "content",
            "read",
            "--uri",
            f"content://media/external/video/media/{saved_id}",
        ],
        timeout=15,
    )
    if published != HEVC_FIXTURE.read_bytes():
        raise AssertionError(
            "The published copy differs from the selected HEVC fixture"
        )
    pick_video(device)
    device.find("Video selected")
    device.find("Video ready")
    device.tap("Play")
    # The short fixture can finish before UIAutomator captures the next tree.
    device.find("Playing video", "Seek complete")


def verify_playback(device: Device) -> None:
    device.find("Video selected")
    device.find("Video ready")
    device.find("Video position")
    tree: ElementTree.Element = ElementTree.fromstring(
        device.call("exec-out", "cat", device.dump)
    )
    slider: ElementTree.Element = next(
        node
        for node in tree.iter("node")
        if "Video position" in (node.get("content-desc"), node.get("text"))
    )
    left, top, right, bottom = map(int, re.findall(r"\d+", slider.attrib["bounds"]))
    y: int = (top + bottom) // 2
    device.call(
        "shell",
        "input",
        "swipe",
        str(left + 16),
        str(y),
        str(left + (right - left) * 4 // 5),
        str(y),
        "360",
    )
    device.find("Seek complete")
    device.call(
        "shell",
        "input",
        "swipe",
        str(left + (right - left) * 4 // 5),
        str(y),
        str(left + 16),
        str(y),
        "360",
    )
    device.find("Video ready")
    device.tap("Play")
    device.find("Playing video", "Seek complete")


def camera_button(device: Device, label: str) -> tuple[str, str]:
    device.find(label)
    tree: ElementTree.Element = ElementTree.fromstring(
        device.call("exec-out", "cat", device.dump)
    )
    button: ElementTree.Element = next(
        node
        for node in tree.iter("node")
        if node.get("package") == "com.android.camera2"
        and label in (node.get("content-desc"), node.get("text"))
    )
    left, top, right, bottom = map(int, re.findall(r"\d+", button.attrib["bounds"]))
    # Camera2 reports a hit area that extends below the navigation bar.
    return str((left + right) // 2), str(top + (bottom - top) * 2 // 5)


def verify_recording(device: Device) -> None:
    device.tap("Record video")
    shutter = camera_button(device, "Shutter")
    device.call("shell", "input", "tap", *shutter)
    sleep(4.0)
    device.call("shell", "input", "tap", *shutter)
    device.call("shell", "input", "tap", *camera_button(device, "Done"))
    device.find("Video recorded")
    device.find("Video ready")

    device.tap("Record video")
    camera_button(device, "Shutter")
    device.call("shell", "input", "keyevent", "KEYCODE_BACK")
    device.find("Recording canceled")
    device.tap("Play")
    device.find("Playing video", "Seek complete")
    device.tap("Save copy")
    device.find("Video saved to Photos")


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--adb", type=Path, required=True)
    parser.add_argument("--serial", required=True)
    parser.add_argument("--app-apk", type=Path, required=True)
    parser.add_argument("--sdk-apk", type=Path, required=True)
    parser.add_argument(
        "--record", action="store_true", help="test recording with the AOSP Camera2 app"
    )
    args = parser.parse_args()
    if not args.serial.startswith("emulator-"):
        parser.error("this test requires a dedicated Android emulator")

    device = Device(args.adb, args.serial)
    device.call("install", "-r", str(args.app_apk.resolve()))
    device.call("install", "-r", str(args.sdk_apk.resolve()))
    try:
        if args.record:
            for component, extras in (
                (SDK, ("--ez", "xrack-video-picker", "true")),
                (APP, ()),
            ):
                device.call(
                    "shell", "am", "start", "-S", "-W", "-n", component, *extras
                )
                verify_recording(device)
                print(
                    f"PASS Android {component} recorded, canceled and saved", flush=True
                )
            return
        device.call(
            "shell",
            "am",
            "start",
            "-S",
            "-W",
            "-n",
            SDK,
            "--ez",
            "xrack-video-picker",
            "true",
            "--ez",
            "xrack-seed-video",
            "true",
        )
        device.find("Test video ready")
        pick_video(device)
        verify_playback(device)
        verify_saved_copy(device)
        device.call("shell", "am", "force-stop", "dev.xrack.sdk.consumer")
        device.call(
            "shell",
            "am",
            "start",
            "-W",
            "-n",
            SDK,
            "--ez",
            "xrack-video-picker",
            "true",
            "--el",
            "xrack-video-byte-limit",
            "1",
        )
        pick_video(device)
        device.find("Video import failed")
        print(
            "PASS Android SDK selected, played, exported, reopened, and enforced the byte limit",
            flush=True,
        )

        device.call("shell", "am", "force-stop", SDK.split("/")[0])
        device.call("shell", "input", "keyevent", "KEYCODE_HOME")
        device.call("shell", "am", "start", "-S", "-W", "-n", APP)
        pick_video(device)
        verify_playback(device)
        verify_saved_copy(device)
        print(
            "PASS Android Rust application selected, played, sought, exported and reopened a video",
            flush=True,
        )
    finally:
        device.call("shell", "am", "force-stop", APP.split("/")[0])
        device.call("shell", "am", "force-stop", "dev.xrack.sdk.consumer")
        device.call("shell", "rm", "-f", device.dump)


if __name__ == "__main__":
    main()
