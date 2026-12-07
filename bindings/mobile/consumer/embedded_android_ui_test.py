"""Verify input, resize, and saved state through the packaged XRack Android SDK."""

import argparse
import re
import time
from pathlib import Path
from tempfile import TemporaryDirectory
from uuid import uuid4
from xml.etree import ElementTree

from examples.android.uiautomator import Device

PACKAGE = "dev.xrack.sdk.consumer"
ACTIVITY = f"{PACKAGE}/.EmbeddedActivity"


def tap_surface(device: Device) -> int:
    device.call("shell", "uiautomator", "dump", device.dump)
    root = ElementTree.fromstring(device.call("exec-out", "cat", device.dump))
    surface = next(
        node
        for node in root.iter("node")
        if node.get("class") == "android.view.SurfaceView"
    )
    left, top, right, bottom = [
        int(n) for n in re.findall(r"\d+", surface.attrib["bounds"])
    ]
    density_dpi = int(re.findall(r"\d+", device.call("shell", "wm", "density"))[-1])
    x, y = (left + right) // 2, top + round(142 * density_dpi / 160)
    assert top <= y < bottom
    device.call("shell", "input", "tap", str(x), str(y))
    return bottom - top


def verify_saved_state_after_process_death(device: Device) -> None:
    device.call(
        "shell", "am", "start", "-W", "-n", ACTIVITY, "--ez", "xrack-restore", "true"
    )
    device.find("Fresh Android activity")
    device.tap("Prepare draft")
    device.find("Restoration details")
    device.find("Transient: 1")
    original_pid: str = device.call("shell", "pidof", PACKAGE)
    assert original_pid, "the consumer has no process"

    device.call("shell", "input", "keyevent", "KEYCODE_HOME")
    deadline: float = time.monotonic() + 10
    while True:
        device.call("shell", "am", "kill", PACKAGE)
        if not device.call("shell", "pidof", PACKAGE, "||", "true"):
            break
        assert time.monotonic() < deadline, (
            "Android did not reclaim the background process"
        )
        time.sleep(0.2)

    device.call(
        "shell",
        "am",
        "start",
        "-W",
        "--activity-reorder-to-front",
        "-n",
        ACTIVITY,
        "--ez",
        "xrack-restore",
        "true",
    )
    device.find("Android activity restored")
    new_pid: str = device.call("shell", "pidof", PACKAGE)
    assert new_pid and new_pid != original_pid, "the consumer process did not change"
    device.find("Draft: [草稿🚀]")
    device.find("Saved count: 17")
    device.find("Orders: 1")
    device.find("Transient: 0")
    device.find("Restoration details")
    device.call("shell", "input", "keyevent", "KEYCODE_BACK")
    device.find("Restoration home")


def verify_file_drop(device: Device) -> None:
    device.call(
        "shell", "am", "start", "-W", "-n", ACTIVITY, "--ez", "xrack-file-drop", "true"
    )
    device.find("Batches: 0")
    for label in ("Drag mixed batch", "Drag two documents"):
        start = device.find(label)
        end = device.find("Drop text files")
        device.call("shell", "input", "swipe", *map(str, (*start, *end, 1100)))
        if label == "Drag mixed batch":
            device.find("Batches: 0")
    device.find("Batches: 1")
    device.find("巡检.TXT: first | next.md: second")


def picker_nodes(device: Device, label: re.Pattern[str]) -> list[tuple[int, int]]:
    deadline = time.monotonic() + 18
    labels: list[str] = []
    while time.monotonic() < deadline:
        dump = device.call("shell", "uiautomator", "dump", device.dump)
        if "dumped to" not in dump:
            time.sleep(0.2)
            continue
        root = ElementTree.fromstring(device.call("exec-out", "cat", device.dump))
        labels = []
        points: list[tuple[int, int]] = []
        for node in root.iter("node"):
            if not any(
                name in node.get("package", "") for name in ("media", "photopicker")
            ):
                continue
            value = node.get("text") or node.get("content-desc") or ""
            labels.append(value)
            if label.search(value) and node.get("enabled") == "true":
                left, top, right, bottom = map(
                    int, re.findall(r"\d+", node.attrib["bounds"])
                )
                if right > left and bottom > top:
                    points.append(((left + right) // 2, (top + bottom) // 2))
        if points:
            return sorted(set(points), key=lambda point: (point[1], point[0]))
    raise AssertionError(f"Photo Picker has no match for {label.pattern!r}: {labels!r}")


def verify_photo_picker(device: Device) -> None:
    device.call(
        "shell",
        "am",
        "start",
        "-W",
        "-n",
        ACTIVITY,
        "--ez",
        "xrack-photo-picker",
        "true",
        "--ez",
        "xrack-seed-photos",
        "true",
    )
    device.find("Test photos ready")
    images = re.compile(
        r"(?:photo taken|image taken|Dec(?:ember)? (?:16|17).*2031)", re.I
    )
    add = re.compile(r"^Add(?:\b.*)?$", re.I)

    def tap(point: tuple[int, int]) -> None:
        device.call("shell", "input", "tap", *map(str, point))

    device.tap("Pick photos")
    picker_nodes(device, images)
    device.call("shell", "input", "keyevent", "KEYCODE_BACK")
    device.find("Photo selection canceled")

    device.tap("Pick photos")
    cells = picker_nodes(device, images)
    assert len(cells) >= 2, f"Expected two seeded photos: {cells!r}"
    tap(cells[1])
    tap(cells[0])
    tap(picker_nodes(device, add)[0])
    device.find("Imported 2 photos")
    orders = ("48x48 | 64x48", "64x48 | 48x48")
    device.find(*orders)
    # The gallery may sort images added in the same second either way.
    # Picking the same two cells in reverse must reverse the delivered batch.
    status = ElementTree.fromstring(device.call("exec-out", "cat", device.dump))
    first_order = next(
        label
        for node in status.iter("node")
        if (label := node.get("text") or node.get("content-desc")) in orders
    )
    device.tap("Pick photos")
    cells = picker_nodes(device, images)
    assert len(cells) >= 2, f"Expected two seeded photos: {cells!r}"
    tap(cells[0])
    tap(cells[1])
    tap(picker_nodes(device, add)[0])
    device.find("Imported 2 photos")
    last_order = " | ".join(reversed(first_order.split(" | ")))
    device.find(last_order)

    device.tap("Pick with small budget")
    tap(picker_nodes(device, images)[0])
    tap(picker_nodes(device, add)[0])
    device.find("Photo import failed")
    device.find(last_order)


def verify_share_sheet(device: Device, receiver: Path) -> None:
    device.call("install", "-r", str(receiver.resolve()))
    device.call(
        "shell",
        "am",
        "start",
        "-W",
        "-n",
        ACTIVITY,
        "--ez",
        "xrack-share-sheet",
        "true",
    )
    device.tap("Share text")
    device.find("XRack Test Receiver")
    device.call("shell", "input", "keyevent", "KEYCODE_BACK")
    device.find("Share canceled")

    if int(device.call("shell", "getprop", "ro.build.version.sdk")) >= 35:
        device.tap("Share text")
        device.tap("Copy text")
        device.find("Share confirmed")

    device.tap("Share text")
    device.tap("XRack Test Receiver")
    device.find("Received note")
    device.find("XRack share note")
    device.tap("Return to Pocket Tasks")
    device.find("Share confirmed")

    device.tap("Share documents")
    device.tap("XRack Test Receiver")
    device.find("Received files")
    device.tap("Read shared files")
    device.find("report.txt")
    device.find("Inspection passed")
    device.find("audit.txt")
    device.find("Checklist saved")
    device.find("Two read-only files verified")
    device.tap("Return to Pocket Tasks")
    device.find("Share confirmed")

    device.tap("Share with small budget")
    device.find("Share failed")


def verify_document_picker(device: Device) -> None:
    name = f"xrack-sdk-input-{uuid4().hex[:10]}.txt"
    remote = f"/sdcard/Download/{name}"
    export = f"/sdcard/Download/copy-{name}"
    text = "Imported field report"

    def downloads() -> None:
        device.tap("Show roots")
        device.tap("Downloads")

    try:
        with TemporaryDirectory(prefix="xrack-documents-") as staging:
            fixture = Path(staging) / name
            fixture.write_text(text, encoding="utf-8")
            device.call("push", str(fixture), remote)
        device.call(
            "shell",
            "am",
            "start",
            "-W",
            "-n",
            ACTIVITY,
            "--ez",
            "xrack-document-picker",
            "true",
        )

        device.tap("Open document")
        device.find("Show roots")
        device.call("shell", "input", "keyevent", "KEYCODE_BACK")
        device.find("Open canceled")

        device.tap("Open document")
        downloads()
        device.tap(name)
        device.find("Document imported")
        device.find(text)

        device.tap("Save a copy")
        device.find("Save")
        device.call("shell", "input", "keyevent", "KEYCODE_BACK")
        device.find("Save canceled")
        device.find(text)

        device.tap("Save a copy")
        downloads()
        device.tap("Save")
        device.find("Document exported")
        assert device.call("shell", "cat", export) == text

        device.tap("Open document")
        downloads()
        device.tap(Path(export).name)
        device.find("Document imported")
        device.find(text)
    finally:
        device.call("shell", "rm", "-f", remote, export)


def verify_local_notifications(device: Device) -> None:
    device.call(
        "shell", "am", "start", "-W", "-n", ACTIVITY, "--ez", "xrack-reminders", "true"
    )
    device.find("Permission required")
    device.tap("Enable reminders")
    device.tap("Allow")
    device.find("Reminders enabled")

    def pending() -> set[str]:
        source: str = device.call(
            "shell", "run-as", PACKAGE, "cat", "shared_prefs/xrack-reminders.xml"
        )
        return {entry.attrib["name"] for entry in ElementTree.fromstring(source)}

    device.tap("Schedule cancelable reminder")
    device.find("Cancelable reminder scheduled")
    assert "discard" in pending()
    device.tap("Cancel reminder")
    device.find("Reminder canceled")
    assert "discard" not in pending()

    device.tap("Schedule reminder")
    device.find("Reminder scheduled")
    original_pid: str = device.call("shell", "pidof", PACKAGE)
    assert original_pid
    device.call("shell", "input", "keyevent", "KEYCODE_HOME")
    device.call("shell", "cmd", "statusbar", "expand-notifications")
    device.find("XRack field trip")
    device.call("shell", "am", "kill", PACKAGE)
    deadline: float = time.monotonic() + 10
    while device.call("shell", "pidof", PACKAGE, "||", "true"):
        assert time.monotonic() < deadline, "the Android app is still running"
        time.sleep(0.2)
    device.tap("XRack field trip")
    device.find("Opened field-trip: itinerary/42")
    new_pid: str = device.call("shell", "pidof", PACKAGE)
    assert new_pid and new_pid != original_pid


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--adb", type=Path, required=True)
    parser.add_argument("--apk", type=Path, required=True)
    parser.add_argument("--serial", required=True)
    parser.add_argument("--restoration", action="store_true")
    parser.add_argument("--file-drop", action="store_true")
    parser.add_argument("--photo-picker", action="store_true")
    parser.add_argument("--share-sheet", action="store_true")
    parser.add_argument("--document-picker", action="store_true")
    parser.add_argument("--local-notifications", action="store_true")
    parser.add_argument("--share-receiver-apk", type=Path)
    args = parser.parse_args()
    if args.share_sheet and args.share_receiver_apk is None:
        parser.error("--share-sheet requires --share-receiver-apk")
    if not args.serial.startswith("emulator-"):
        parser.error("this test requires a dedicated Android emulator")
    device = Device(args.adb, args.serial)
    device.call("install", "-r", str(args.apk.resolve()))
    device.call("shell", "am", "force-stop", PACKAGE)
    if args.restoration:
        verify_saved_state_after_process_death(device)
        return
    if args.local_notifications:
        device.call("shell", "pm", "clear", PACKAGE)
        try:
            verify_local_notifications(device)
        finally:
            device.call("shell", "cmd", "statusbar", "collapse")
            device.call("shell", "am", "force-stop", PACKAGE)
            device.call("shell", "rm", "-f", device.dump)
        return
    if args.file_drop or args.photo_picker or args.share_sheet or args.document_picker:
        try:
            if args.document_picker:
                verify_document_picker(device)
            elif args.share_sheet:
                verify_share_sheet(device, args.share_receiver_apk)
            elif args.photo_picker:
                verify_photo_picker(device)
            else:
                verify_file_drop(device)
        finally:
            device.call("shell", "am", "force-stop", PACKAGE)
            device.call("shell", "rm", "-f", device.dump)
        return
    device.call("shell", "am", "start", "-W", "-n", ACTIVITY)
    device.find("Native Android host")
    device.find("Loaded from the XRack SDK")
    device.find("Increment")
    device.tap("Set XRack count to 10")
    device.find("XRack count set to 10")
    first = tap_surface(device)
    device.tap("Read XRack count")
    device.find("XRack count: 11")
    device.tap("Resize XRack view")
    device.find("XRack resized")
    device.find("Increment")
    second = tap_surface(device)
    assert first != second, f"surface height was {first} both times"
    device.tap("Read XRack count")
    device.find("XRack count: 12")
    device.find("Increment")

    device.call("shell", "input", "keyevent", "KEYCODE_HOME")
    device.call(
        "shell",
        "am",
        "start",
        "-W",
        "--activity-reorder-to-front",
        "-n",
        "dev.xrack.sdk.consumer/.EmbeddedActivity",
    )
    device.find("XRack count: 12")
    tap_surface(device)
    device.tap("Read XRack count")
    device.find("XRack count: 13")


if __name__ == "__main__":
    main()
