"""Exercise calendar handoff from the Rust app and the Kotlin SDK consumer."""

import argparse
from datetime import datetime, timezone
from pathlib import Path
import time
import xml.etree.ElementTree as ET
from zoneinfo import ZoneInfo

from examples.android.uiautomator import Device


CALENDAR_PACKAGE = "org.fossify.calendar"


def wait_for_calendar(device: Device) -> None:
    deadline: float = time.monotonic() + 15
    while time.monotonic() < deadline:
        activities: str = device.call("shell", "dumpsys", "activity", "activities")
        if any(
            f"{CALENDAR_PACKAGE}/" in line
            for line in activities.splitlines()
            if "topResumedActivity" in line
        ):
            return
        time.sleep(0.25)
    raise AssertionError("Android did not open Fossify Calendar.")


def verify_draft(device: Device, title: str, *, all_day: bool) -> None:
    wait_for_calendar(device)
    device.find(title)
    root: ET.Element = ET.fromstring(device.call("exec-out", "cat", device.dump))
    fields: dict[str, ET.Element] = {
        node.attrib["resource-id"].split("/")[-1]: node
        for node in root.iter("node")
        if node.get("package") == CALENDAR_PACKAGE and node.get("resource-id")
    }
    assert fields["event_location"].get("text") == "Studio 2"
    assert fields["event_description"].get("text") == "Bring project notes."
    assert fields["event_all_day"].get("checked") == str(all_day).lower()
    if all_day:
        assert fields["event_start_date"].get("text") == "June 15 2030 (Sat)"
        assert fields["event_end_date"].get("text") == "June 16 2030 (Sun)"
    else:
        zone = ZoneInfo(
            device.call("shell", "getprop", "persist.sys.timezone") or "UTC"
        )
        start = datetime(2030, 6, 15, 12, tzinfo=timezone.utc).astimezone(zone)
        end = datetime(2030, 6, 15, 13, 15, tzinfo=timezone.utc).astimezone(zone)
        for field, expected in (
            ("event_start_time", start),
            ("event_end_time", end),
        ):
            label: str = fields[field].attrib["text"].strip()
            assert label in {
                expected.strftime("%I:%M %p"),
                expected.strftime("%I:%M %p").lstrip("0"),
                expected.strftime("%H:%M"),
            }, f"Incorrect prefilled time {label!r} for {field}"

    device.tap("Back")
    label, (x, y) = device.find_label("Discard", "Calendar editor opened")
    if label == "Discard":
        device.call("shell", "input", "tap", str(x), str(y))
        device.find("Calendar editor opened")
    print(f"PASS Android received and dismissed draft {title!r}", flush=True)


def verify(device: Device, package: str, activity: str, *, unavailable: bool) -> None:
    device.call("shell", "am", "force-stop", package)
    device.call(
        "shell", "am", "start", "-W", "-f", "0x10008000", "-n", f"{package}/{activity}"
    )
    manifest: str = device.call("shell", "dumpsys", "package", package)
    assert "android.permission.READ_CALENDAR" not in manifest
    assert "android.permission.WRITE_CALENDAR" not in manifest
    device.find("Ready to add an event")
    device.tap("Add appointment")
    if unavailable:
        device.find("No compatible calendar app")
        return
    verify_draft(device, "XRack workshop", all_day=False)
    device.tap("Add all-day event")
    verify_draft(device, "XRack field day", all_day=True)


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--adb", type=Path, required=True)
    parser.add_argument("--serial", required=True)
    parser.add_argument("--apk", type=Path, required=True)
    parser.add_argument("--sdk-apk", type=Path, required=True)
    parser.add_argument("--expect-no-handler", action="store_true")
    args = parser.parse_args()
    device = Device(args.adb, args.serial)
    if not args.expect_no_handler:
        device.call("shell", "am", "force-stop", CALENDAR_PACKAGE)
    apps = (
        ("dev.xrack.calendar_editor", "dev.xrack.platform.XRackActivity", args.apk),
        ("dev.xrack.sdk.consumer", ".CalendarEditorActivity", args.sdk_apk),
    )
    try:
        for package, activity, apk in apps:
            device.call("install", "-r", str(apk.resolve()), timeout=90)
            verify(device, package, activity, unavailable=args.expect_no_handler)
    finally:
        for package, _, _ in apps:
            device.call("shell", "am", "force-stop", package)
        device.call("shell", "rm", "-f", device.dump)


if __name__ == "__main__":
    main()
