"""Drive the native video sample through each Android app path."""

import argparse
import os
from pathlib import Path
import re
import subprocess
import tempfile
import time
from collections.abc import Callable

from examples.android import simulator_ui_test as images
from examples.android.uiautomator import Device


def verify(
    device: Device,
    screen: images.Emulator,
    package: str,
    activity: str,
    extras: tuple[str, ...],
    https: bool,
    untrusted_url: str | None,
    live: bool,
    focus: bool = False,
    audio_route: bool = False,
    audio_route_fixture: bool = False,
) -> None:
    target = f"{package}/{activity}"
    device.call("shell", "am", "force-stop", package)
    device.call("shell", "am", "start", "-W", "-n", target, *extras)
    try:
        device.find("Video ready")
        center = device.find("Video preview")
        preview = screen.visible("Video ready")
        pixel = images.pixel_rgb(preview.png, *center)
        clip_colors = ((17, 36, 55), (148, 232, 161))
        if not any(
            all(abs(actual - expected) <= 6 for actual, expected in zip(pixel, color))
            for color in clip_colors
        ):
            raise AssertionError(
                f"Expected the decoded first frame at {center}, found {pixel}"
            )
        device.tap("Playback position")
        device.find("Seek complete")
        device.tap("Play video")
        # The playback slider keeps updating the accessibility tree. Use the
        # screenshot-based harness while video is playing.
        playing = screen.visible("Playing video")
        screen.tap(playing, "Pause video")
        device.find("Video ready", "Seek complete")
        device.tap("Play video")
        screen.visible("Playing video")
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
        device.find("Video ready", "Seek complete")
        device.tap("Stop video")
        device.find("Stopped video")
        print(f"PASS {package}: H.264/AAC playback, seek, pause and suspension")
        if focus:
            verify_focus(device, screen)
            print(f"PASS {package}: competing Android focus paused playback until Play")
        if audio_route:
            verify_audio_route(device, screen)
            print(f"PASS {package}: disconnecting headphones paused playback until Play")
        if audio_route_fixture:
            verify_output_disconnect(
                device, screen,
                lambda: screen.tap(screen.visible("Playing video"), "Simulate audio unplug"),
            )
            print(f"PASS {package}: the noisy-route receiver paused playback until Play")
        if untrusted_url:
            device.tap("Media URL")
            screen.type_text(untrusted_url)
            device.call("shell", "input", "keyevent", "KEYCODE_BACK")
            device.tap("Open URL")
            device.find("Open failed")
            print(f"PASS {package}: rejected the untrusted HTTPS server")
        if https:
            device.tap("HTTPS sample")
            screen.visible("Stream ready")
            device.tap("Play video")
            screen.visible("Playing video")
            print(f"PASS {package}: played the HTTPS HLS sample")
        if live:
            verify_live(device, screen)
            print(
                f"PASS {package}: live rendition changes, DVR seek and return to live"
            )
    finally:
        device.call("shell", "am", "force-stop", package)


def verify_live(device: Device, screen: images.Emulator) -> None:
    screen.tap(screen.visible("Local live"), "Local live")
    screen.tap(screen.visible("Live stream ready", "Go live"), "Go live")
    high = screen.visible(
        "Playing video", "480 kbps", "Simulate weak network", timeout=45
    )
    screen.tap(high, "Simulate weak network")
    low = screen.visible("Playing video", "120 kbps", "Restore network", timeout=45)
    screen.tap(low, "Restore network")
    restored = screen.visible("Playing video", "480 kbps", "Pause video", timeout=50)
    screen.tap(restored, "Pause video")

    x, y = device.find("Playback position")
    device.call(
        "shell",
        "input",
        "swipe",
        str(round(x * 1.5)),
        str(y),
        str(round(x * 0.5)),
        str(y),
        "400",
    )
    replay = screen.wait_for(
        "within the DVR window at least six seconds behind live",
        lambda frame: (
            any(
                (match := re.fullmatch(r"(\d+) s behind live", label.text.casefold()))
                and int(match[1]) >= 6
                for label in frame.labels
            )
            and frame.find("Live stream ready") is not None
        ),
    )
    screen.tap(replay, "Go live")
    screen.visible("Playing video", "At live edge")


def verify_focus(device: Device, screen: images.Emulator) -> None:
    device.tap("Play video")
    screen.visible("Playing video")
    receiver = "dev.xrack.audio_focus_probe/.FocusReceiver"
    result = device.call(
        "shell",
        "am",
        "broadcast",
        "-n",
        receiver,
        "-a",
        "dev.xrack.audio_focus_probe.TAKE",
    )
    assert "focus granted" in result, result
    try:
        device.find("Video ready", "Seek complete")
    finally:
        device.call(
            "shell",
            "am",
            "broadcast",
            "-n",
            receiver,
            "-a",
            "dev.xrack.audio_focus_probe.RELEASE",
        )
    device.find("Video ready", "Seek complete")
    device.tap("Play video")
    screen.visible("Playing video")
    screen.tap(screen.visible("Stop video"), "Stop video")
    device.find("Stopped video")


def verify_audio_route(device: Device, screen: images.Emulator) -> None:
    def headset(connected: bool) -> None:
        result: str = device.call(
            "emu", "event", "send",
            f"EV_SW:SW_HEADPHONE_INSERT:{int(connected)}", "EV_SYN:0:0",
        )
        assert result == "OK", result

    headset(True)
    try:
        for _ in range(10):
            audio: str = device.call("shell", "dumpsys", "audio")
            connected: str = audio.partition("Connected devices:")[2].partition("\n\n")[0]
            if re.search(r"(?i)wired_(?:headphone|headset)|0x(?:4|8)\b", connected):
                break
            time.sleep(0.2)
        else:
            raise AssertionError("The emulator image did not publish a wired output to Android AudioService.")
        verify_output_disconnect(device, screen, lambda: headset(False))
    finally:
        headset(False)


def verify_output_disconnect(
    device: Device, screen: images.Emulator, disconnect: Callable[[], None]
) -> None:
    device.tap("Play video")
    screen.visible("Playing video")
    disconnect()
    device.find("Video ready", "Seek complete")
    device.tap("Play video")
    screen.visible("Playing video")
    screen.tap(screen.visible("Stop video"), "Stop video")
    device.find("Stopped video")


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--adb", type=Path, required=True)
    parser.add_argument("--serial", required=True)
    parser.add_argument("--apk", type=Path, required=True)
    parser.add_argument("--embedded-apk", type=Path, required=True)
    parser.add_argument("--https", action="store_true")
    parser.add_argument("--untrusted-url")
    parser.add_argument("--live", action="store_true")
    parser.add_argument("--focus-apk", type=Path)
    parser.add_argument("--audio-route", action="store_true")
    parser.add_argument("--audio-route-fixture", action="store_true")
    args = parser.parse_args()
    if args.audio_route and not args.serial.startswith("emulator-"):
        parser.error("--audio-route requires a dedicated Android emulator")
    device = Device(args.adb, args.serial)
    for apk in (args.apk, args.embedded_apk, args.focus_apk):
        if apk is None:
            continue
        device.call("install", "-r", str(apk.resolve()))
    with tempfile.TemporaryDirectory() as directory:
        recognize = Path(directory) / "screen_text"
        subprocess.run(
            [
                "xcrun",
                "--sdk",
                "macosx",
                "swiftc",
                Path(images.__file__).with_name("screen_text.swift"),
                "-o",
                recognize,
            ],
            check=True,
            timeout=90,
        )
        artifacts = Path(os.environ.get("TEST_UNDECLARED_OUTPUTS_DIR", directory))
        screen = images.Emulator(device.adb, device.serial, recognize, artifacts)
        verify(
            device,
            screen,
            "dev.xrack.mobile_video",
            "dev.xrack.platform.XRackActivity",
            (),
            args.https,
            args.untrusted_url,
            args.live,
            args.focus_apk is not None,
            args.audio_route,
        )
        embedded_extras: tuple[str, ...] = ("--ez", "xrack-media-player", "true")
        if args.audio_route_fixture:
            embedded_extras += ("--ez", "xrack-audio-route-fixture", "true")
        verify(
            device,
            screen,
            "dev.xrack.sdk.consumer",
            ".EmbeddedActivity",
            embedded_extras,
            args.https,
            args.untrusted_url,
            args.live,
            args.focus_apk is not None,
            args.audio_route,
            args.audio_route_fixture,
        )


if __name__ == "__main__":
    main()
