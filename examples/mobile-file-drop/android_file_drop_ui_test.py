"""Drag private documents between two Android packages using the system split screen."""

import argparse
from pathlib import Path
import re
import subprocess
import time

from examples.android.uiautomator import Device

SOURCE: str = "dev.xrack.sdk.consumer"
STANDALONE_SOURCE: str = "dev.xrack.file_drag"
TARGET: str = "dev.xrack.file_drop"


def task_id(
    device: Device, package: str, *, split: bool = False, visible: bool = False
) -> str | None:
    state = device.call("shell", "dumpsys", "activity", "activities")
    for line in state.splitlines():
        match = re.search(r"^\s*\* Task\{\w+ #(\d+)\b.*\bA=\d+:([\w.]+)\b", line)
        if (
            match is not None
            and match[2] == package
            and (not split or "mode=multi-window" in line)
            and (not (visible or split) or "visible=true" in line)
        ):
            return match[1]
    return None


def verify(device: Device, source: str, source_mode: str) -> None:
    activity = f"{TARGET}/dev.xrack.platform.XRackActivity"
    device.call("shell", "am", "start", "-W", "-n", activity)
    device.find("Batches: 0")
    source_activity = (
        f"{source}/dev.xrack.platform.XRackActivity"
        if source_mode == "standalone"
        else f"{source}/.EmbeddedActivity"
    )
    extras = {
        "fixture": ("--ez", "xrack-file-drop", "true"),
        "sdk": ("--ez", "xrack-file-drag", "true"),
        "standalone": (),
    }[source_mode]
    device.call("shell", "am", "start", "-W", "-n", source_activity, *extras)
    device.find("Drag two documents")
    source_task = task_id(device, source)
    assert source_task is not None, "No source task"
    device.call(
        "shell", "wm", "shell", "splitscreen", "moveToSideStage", source_task, "1"
    )

    deadline = time.monotonic() + 15
    while (
        task_id(device, TARGET, split=True) is None
        or task_id(device, source, split=True) is None
    ):
        assert time.monotonic() < deadline, (
            "Android did not show both apps in split screen"
        )
        time.sleep(0.25)

    result = subprocess.check_output(
        [
            str(device.adb),
            "-s",
            device.serial,
            "shell",
            "am",
            "instrument",
            "-w",
            "-r",
            "-e",
            "scenario",
            "native-file-drop" if source_mode == "fixture" else "anchored-file-drag",
            "-e",
            "source",
            source,
            "dev.xrack.accessibility_test/.ControlsProbe",
        ],
        text=True,
        timeout=105,
    )
    print(result, flush=True)
    operation = "drop" if source_mode == "fixture" else "drag"
    assert (
        f"PASS accessibility Android cross-app file {operation}" in result
        and "INSTRUMENTATION_CODE: -1" in result
    ), result

    target_task = task_id(device, TARGET, split=True)
    assert target_task is not None, "Drag unexpectedly closed the split-screen target"
    device.call("shell", "wm", "shell", "splitscreen", "exitSplitScreen", target_task)
    device.find("Batches: 1")
    device.call("shell", "input", "keyevent", "KEYCODE_HOME")
    deadline = time.monotonic() + 10
    while task_id(device, TARGET, visible=True) is not None:
        assert time.monotonic() < deadline, "The receiver did not leave the foreground"
        time.sleep(0.25)
    device.call("shell", "am", "start", "-W", "--activity-single-top", "-n", activity)
    device.find("Batches: 1")
    device.find("巡检.TXT: first | next.md: second")


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--adb", required=True, type=Path)
    parser.add_argument("--serial", required=True)
    parser.add_argument("--target-apk", required=True, type=Path)
    parser.add_argument("--source-apk", required=True, type=Path)
    parser.add_argument(
        "--source-mode", choices=("fixture", "sdk", "standalone"), default="fixture"
    )
    parser.add_argument("--probe-apk", required=True, type=Path)
    args = parser.parse_args()
    device = Device(args.adb, args.serial)
    if (
        not args.serial.startswith("emulator-")
        or device.call("shell", "getprop", "ro.kernel.qemu") != "1"
    ):
        parser.error("this test requires a dedicated Android emulator")

    source = STANDALONE_SOURCE if args.source_mode == "standalone" else SOURCE
    for package, apk in ((TARGET, args.target_apk), (source, args.source_apk)):
        device.call("install", "-r", str(apk.resolve()))
        device.call("shell", "am", "force-stop", package)
    device.call("install", "-r", "-t", str(args.probe_apk.resolve()))
    try:
        verify(device, source, args.source_mode)
    finally:
        target_task = task_id(device, TARGET, split=True)
        if target_task is not None:
            device.call(
                "shell", "wm", "shell", "splitscreen", "exitSplitScreen", target_task
            )
        for package in (TARGET, source):
            device.call("shell", "am", "force-stop", package)
        device.call("shell", "rm", "-f", device.dump)


if __name__ == "__main__":
    main()
