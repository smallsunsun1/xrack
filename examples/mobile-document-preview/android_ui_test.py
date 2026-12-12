"""Verify native document handoff and the missing PDF viewer result."""

import argparse
from pathlib import Path
import time

from examples.android.uiautomator import Device


def wait_for_viewer(device: Device, viewer: str) -> None:
    deadline = time.monotonic() + 15
    while time.monotonic() < deadline:
        records = device.call("shell", "dumpsys", "activity", "activities")
        if any(
            f"{viewer}/" in line
            for line in records.splitlines()
            if "topResumedActivity" in line
        ):
            return
        time.sleep(0.25)
    raise AssertionError(f"Android did not open {viewer} for the preview.")


def verify(device: Device, package: str, activity: str, pdf_viewer: str | None) -> None:
    device.call("shell", "am", "force-stop", package)
    device.call(
        "shell",
        "am",
        "start",
        "-W",
        "-f",
        "0x10008000",
        "-n",
        f"{package}/{activity}",
    )
    device.find("Ready to preview")
    device.tap("Preview sample PDF")
    if pdf_viewer is None:
        device.find("No compatible document viewer")
        print(f"PASS {package}: unavailable viewer result", flush=True)
    else:
        wait_for_viewer(device, pdf_viewer)
        device.find("xrack-preview-sample.pdf")
        device.call("shell", "input", "keyevent", "KEYCODE_BACK")
        device.find("Preview requested")
        print(f"PASS {package}: PDF opened in the registered viewer", flush=True)

    for _ in range(2):
        device.tap("Preview sample note")
        wait_for_viewer(device, "com.android.htmlviewer")
        device.find(
            "XRack document preview sample.", "XRack document preview sample.\n"
        )
        device.call("shell", "input", "keyevent", "KEYCODE_BACK")
        device.find("Preview requested")
    print(
        f"PASS {package}: note rendered in system viewer and returned to XRack twice",
        flush=True,
    )


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--adb", type=Path, required=True)
    parser.add_argument("--serial", required=True)
    parser.add_argument("--apk", type=Path, required=True)
    parser.add_argument("--sdk-apk", type=Path, required=True)
    parser.add_argument(
        "--pdf-viewer", help="Package name of a PDF viewer installed on the emulator"
    )
    args = parser.parse_args()
    device = Device(args.adb, args.serial)
    apps = (
        ("dev.xrack.document_preview", "dev.xrack.platform.XRackActivity", args.apk),
        ("dev.xrack.sdk.consumer", ".DocumentPreviewActivity", args.sdk_apk),
    )
    try:
        for package, activity, apk in apps:
            device.call("install", "-r", str(apk.resolve()), timeout=90)
            verify(device, package, activity, args.pdf_viewer)
    finally:
        for package, _, _ in apps:
            device.call("shell", "am", "force-stop", package)
        device.call("shell", "rm", "-f", device.dump)


if __name__ == "__main__":
    main()
