"""Check native PDF preview, page selection, cancellation and Save as PDF."""

import argparse
import os
from pathlib import Path
import re
import subprocess
import xml.etree.ElementTree as ET

from examples.android.uiautomator import Device


def replace_text(device: Device, value: str) -> None:
    device.call("shell", "input", "keycombination", "113", "29")
    device.call("shell", "input", "text", value)


def tap_range_editor(device: Device) -> None:
    for _ in range(6):
        device.call("shell", "uiautomator", "dump", device.dump)
        root = ET.fromstring(device.call("exec-out", "cat", device.dump))
        for field in root.iter("node"):
            if (
                field.get("resource-id")
                != "com.android.printspooler:id/page_range_edittext"
            ):
                continue
            left, top, right, bottom = map(
                int, re.findall(r"\d+", field.attrib["bounds"])
            )
            device.call(
                "shell",
                "input",
                "tap",
                str((left + right) // 2),
                str((top + bottom) // 2),
            )
            return
    raise AssertionError("The system print panel did not expose a page range editor.")


def open_print_panel(device: Device) -> None:
    device.tap("Print sample PDF")
    label, (x, y) = device.find_label("Save to PDF", "Select a printer")
    if label.casefold() == "select a printer":
        device.call("shell", "input", "tap", str(x), str(y))
        device.tap("Save as PDF")
        device.find("Save to PDF")


def verify(device: Device, package: str, activity: str, suffix: str) -> None:
    device.call("shell", "am", "force-stop", package)
    device.call("shell", "am", "start", "-W", "-n", f"{package}/{activity}")
    device.find("Ready to print")
    open_print_panel(device)
    device.call("shell", "input", "keyevent", "KEYCODE_BACK")
    device.find("Print canceled")

    open_print_panel(device)
    device.tap("Expand handle")
    device.tap("All 2")
    device.tap("Range of 2")
    tap_range_editor(device)
    replace_text(device, "2")
    device.tap("Save to PDF")
    device.tap("XRack Print Sample", "XRack Print Sample.pdf")
    name = f"xrack-print-{suffix}-{os.getpid()}"
    replace_text(device, name)
    device.tap("Save")
    device.find("Print accepted")

    path = f"/sdcard/Download/{name}.pdf"
    try:
        pdf = subprocess.check_output(
            [str(device.adb), "-s", device.serial, "exec-out", "cat", path], timeout=15
        )
        assert pdf.startswith(b"%PDF-")
        assert len(re.findall(rb"/Type\s*/Page\b", pdf)) == 1, (
            "The output must contain only the selected page"
        )
    finally:
        device.call("shell", "rm", "-f", path)
    print(
        f"PASS {package}: native print preview, cancellation and one-page PDF export",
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
    apps = (
        ("dev.xrack.print_pdf", "dev.xrack.platform.XRackActivity", args.apk, "aot"),
        ("dev.xrack.sdk.consumer", ".PdfPrintingActivity", args.sdk_apk, "sdk"),
    )
    try:
        for package, activity, apk, suffix in apps:
            device.call("install", "-r", str(apk.resolve()), timeout=90)
            verify(device, package, activity, suffix)
    finally:
        for package, _, _, _ in apps:
            device.call("shell", "am", "force-stop", package)
        device.call("shell", "rm", "-f", device.dump)


if __name__ == "__main__":
    main()
