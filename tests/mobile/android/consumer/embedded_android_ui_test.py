"""Verify input, resize, and saved state through the packaged XRack Android SDK."""

import argparse
import csv
import re
import shlex
import struct
import subprocess
import time
from functools import partial
from http.server import SimpleHTTPRequestHandler, ThreadingHTTPServer
from threading import Thread
from pathlib import Path
from tempfile import TemporaryDirectory
from urllib.parse import quote
from uuid import uuid4
from xml.etree import ElementTree
from zipfile import ZipFile

from examples.android.uiautomator import Device

PACKAGE = "dev.xrack.sdk.consumer"
ACTIVITY = f"{PACKAGE}/.EmbeddedActivity"
RESTORATION_ACTIVITY = f"{PACKAGE}/.RestorationActivity"
RESTORATION_HOME_LINK = "xrack-sdk-restore://home"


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
    def resume(*, open_home: bool = False) -> None:
        target: tuple[str, ...] = (
            (
                "-a",
                "android.intent.action.VIEW",
                "-d",
                RESTORATION_HOME_LINK,
                "-p",
                PACKAGE,
            )
            if open_home
            else ("-n", RESTORATION_ACTIVITY)
        )
        device.call(
            "shell",
            "am",
            "start",
            "-W",
            "--activity-reorder-to-front",
            *target,
        )

    def verify_cleared_draft(transient: int) -> None:
        device.find("Draft: []")
        device.find("Saved count: 18")
        device.find("Orders: 0")
        device.find("Restoration home")
        device.find(f"Transient: {transient}")

    device.call("shell", "am", "start", "-W", "-n", RESTORATION_ACTIVITY)
    device.find("Fresh Android activity")
    device.tap("Order history")
    device.find("Restoration history")
    device.tap("Jump to order 40")
    _, reading_y = device.find("Order 41")
    device.tap("Prepare draft")
    device.find("Restoration details")
    device.find("Transient: 1")
    original_pid: str = device.call("shell", "pidof", PACKAGE)
    assert original_pid, "the consumer has no process"

    device.kill_background_process(PACKAGE)
    resume()
    device.find("Android activity restored")
    new_pid: str = device.call("shell", "pidof", PACKAGE)
    assert new_pid and new_pid != original_pid, "the consumer process did not change"
    device.find("Draft: [草稿🚀]")
    device.find("Saved count: 17")
    device.find("Orders: 1")
    device.find("Transient: 0")
    device.find("Restoration details")
    device.find("Order ID: 42")
    device.call("shell", "input", "keyevent", "KEYCODE_BACK")
    device.find("Restoration history")
    _, restored_y = device.find("Order 41")
    assert abs(reading_y - restored_y) <= 2, (reading_y, restored_y)
    print(f"PASS embedded archive row restored at y={restored_y}")
    device.call("shell", "input", "keyevent", "KEYCODE_BACK")
    device.find("Restoration home")

    device.tap("Prepare draft")
    device.find("Restoration details")
    device.kill_background_process(PACKAGE)
    resume(open_home=True)
    device.find("Android activity restored")
    device.find("Link saw draft: [草稿🚀]")
    device.find("Orders: 2")
    device.find("Restoration home")
    linked_pid: str = device.call("shell", "pidof", PACKAGE)
    assert linked_pid and linked_pid not in (original_pid, new_pid)
    print("PASS Android embedded link read the restored draft and selected Home")

    device.tap("Clear draft")
    verify_cleared_draft(transient=1)
    device.call("shell", "input", "keyevent", "KEYCODE_HOME")
    resume(open_home=True)
    device.find("Link saw draft: []")
    verify_cleared_draft(transient=1)
    assert device.call("shell", "pidof", PACKAGE) == linked_pid

    device.kill_background_process(PACKAGE)
    resume()
    device.find("Android activity restored")
    cleared_pid: str = device.call("shell", "pidof", PACKAGE)
    assert cleared_pid and cleared_pid not in (original_pid, new_pid, linked_pid)
    verify_cleared_draft(transient=0)
    assert "Link saw draft:" not in device.call("exec-out", "cat", device.dump)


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


def verify_barcode_reader(
    device: Device, *, standalone: bool, camera: bool, live_fixture: str | None = None
) -> None:
    activity = (
        "dev.xrack.mobile_barcodes/dev.xrack.platform.XRackActivity"
        if standalone
        else ACTIVITY
    )
    extras = () if standalone else ("--ez", "xrack-barcode-reader", "true")
    expected = "code128: XRACK-042 | qr: https://example.org/票据"
    package = activity.split("/", maxsplit=1)[0]
    device.call("shell", "am", "force-stop", package)
    device.call("shell", "am", "start", "-W", "-n", activity, *extras)
    if live_fixture is not None:
        device.call("shell", "pm", "grant", package, "android.permission.CAMERA")
        if live_fixture == "blank":
            for _ in range(2):
                device.tap("Scan live")
                device.find("Point the camera at a barcode")
                time.sleep(1)
                device.tap("Cancel")
                device.find("Selection canceled")
            print(
                f"PASS {activity}: canceled and reopened the barcode scanner",
                flush=True,
            )
        else:
            device.tap("Scan live")
            device.find("Barcodes decoded")
            device.find("code128: XRACK-042")
            print(
                f"PASS {activity}: decoded rotated Code 128 from the live camera",
                flush=True,
            )
        return
    device.tap("Read sample")
    device.find("Barcodes decoded")
    device.find(expected)
    device.tap("Read blank image")
    device.find("No barcodes found")
    device.tap("Save sample to Photos")
    device.find("Sample saved")
    device.tap("Choose photo")
    photo = picker_nodes(device, re.compile(r"(?:photo taken|image taken)", re.I))[0]
    device.call("shell", "input", "tap", *map(str, photo))
    device.find("Barcodes decoded")
    device.find(expected)
    print(
        f"PASS {activity}: read mixed codes from a sample and a system-selected photo",
        flush=True,
    )
    if camera:
        device.call("shell", "pm", "grant", package, "android.permission.CAMERA")
        device.tap("Read blank image")
        device.find("No barcodes found")
        device.tap("Scan live")
        device.find("Barcodes decoded")
        device.find("qr: https://example.org/票据")
        print(f"PASS {activity}: decoded the QR code from the live camera", flush=True)
        device.tap("Read blank image")
        device.find("No barcodes found")
        device.tap("Take photo")
        device.tap("Shutter")
        device.tap("Done")
        device.find("Barcodes decoded")
        device.find("qr: https://example.org/票据")
        print(
            f"PASS {activity}: decoded the QR code from the completed camera capture",
            flush=True,
        )


def verify_native_schedule(device: Device, *, standalone: bool) -> None:
    activity = (
        "dev.xrack.mobile_schedule/dev.xrack.platform.XRackActivity"
        if standalone
        else ACTIVITY
    )
    extras = () if standalone else ("--ez", "xrack-native-schedule", "true")
    package = activity.split("/", maxsplit=1)[0]
    device.call("shell", "am", "force-stop", package)
    device.call("shell", "am", "start", "-W", "-n", activity, *extras)
    try:
        device.find("Date 2028-02-28")
        device.find("Time 14:37:28")
        device.tap("Choose date")
        device.find_label("26 February 2028", require_enabled=False)
        root = ElementTree.fromstring(device.call("exec-out", "cat", device.dump))
        day = next(
            node
            for node in root.iter("node")
            if node.get("content-desc") == "26 February 2028"
        )
        assert day.get("enabled") == "false", (
            "the day before the lower bound is selectable"
        )
        device.tap("29 February 2028")
        device.tap("OK")
        device.find("Date 2028-02-29")

        device.tap("Choose time")
        device.tap("37")
        device.tap("00", "0", "0 minutes")
        device.find_label("OK", require_enabled=False)
        root = ElementTree.fromstring(device.call("exec-out", "cat", device.dump))
        accept = next(
            node
            for node in root.iter("node")
            if node.get("resource-id") == "android:id/button1"
        )
        assert accept.get("enabled") == "false", "an out-of-range time is selectable"
        device.tap("35", "35 minutes")
        device.tap("OK")
        device.find("Time 14:35:28")

        device.tap("Choose time")
        device.tap("35")
        device.tap("40", "40 minutes")
        device.tap("Cancel")
        device.find("Selection canceled")
        device.find("Time 14:35:28")
        print(
            f"PASS {activity}: selected a leap day, enforced bounds, and retained seconds",
            flush=True,
        )
    finally:
        device.call("shell", "am", "force-stop", package)
        device.call("shell", "rm", "-f", device.dump)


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


def verify_native_dialogs(device: Device) -> None:
    name = f"xrack-dialog-{uuid4().hex[:8]}"
    remote = f"/sdcard/Download/{name}.txt"
    folders = f"/sdcard/Documents/{name}"

    def choose_folder(folder: str) -> None:
        device.tap("Documents", require_enabled=False)
        device.tap(name)
        device.tap(folder)
        device.tap("Use this folder")
        device.tap("Allow")

    device.call(
        "shell", "mkdir", "-p", f"{folders}/Pump/notes", f"{folders}/Valve/notes"
    )
    try:
        with TemporaryDirectory(prefix="xrack-dialogs-") as staging:
            fixture = Path(staging) / "fixture.txt"
            for destination, content in (
                (remote, "Shared field report 巡检"),
                (f"{folders}/Pump/notes/field-note.txt", "Pump report"),
                (f"{folders}/Valve/notes/field-note.txt", "Valve report"),
            ):
                fixture.write_text(content, encoding="utf-8")
                device.call("push", str(fixture), destination)
        device.call(
            "shell",
            "am",
            "start",
            "-W",
            "-n",
            ACTIVITY,
            "--ez",
            "xrack-native-dialogs",
            "true",
        )
        device.tap("Queue confirmations")
        device.find("Save these changes?")
        device.tap("No")
        device.find("Queued confirmation")
        device.tap("OK")
        device.find("Replies: No OK")

        device.tap("Choose document")
        device.find("Show roots")
        device.call("shell", "input", "keyevent", "KEYCODE_BACK")
        device.find("Document selection canceled")
        device.tap("Choose document")
        device.tap("Show roots")
        device.tap("Downloads")
        device.tap(f"{name}.txt")
        device.find("Imported documents: 1")
        device.find("Shared field report 巡检")

        device.tap("Choose directories")
        choose_folder("Pump")
        device.tap("Add another folder")
        choose_folder("Valve")
        device.tap("Import selected folders")
        device.find("Imported directories: 2")
        device.find("Pump report | Valve report")
    finally:
        device.call("shell", "rm", "-r", folders)
        device.call("shell", "rm", "-f", remote)


def verify_declarative_export(device: Device, notebook_apk: Path | None) -> None:
    if notebook_apk is None:
        activity = ACTIVITY
        flags = ("--ez", "xrack-native-dialogs", "true")
        button, canceled, saved = (
            "Export report",
            "Report export canceled",
            "Report exported",
        )
        filename, content = "xrack-export-report.txt", "XRack export report 巡检"
    else:
        device.call("install", "-r", str(notebook_apk.resolve()))
        activity = "dev.xrack.mobile_notebook/dev.xrack.platform.XRackActivity"
        flags = ()
        button, canceled, saved = "Export copy", "Export canceled", "Copy exported"
        filename, content = "note.txt", "Offline export proof"
    output = f"/sdcard/Download/{filename}"
    assert device.call("shell", f"test ! -e {output} && echo available") == "available"
    try:
        device.call(
            "shell", "am", "start", "-W", "-f", "0x10008000", "-n", activity, *flags
        )
        if notebook_apk is not None:
            device.find("Draft")
            root = ElementTree.fromstring(device.call("exec-out", "cat", device.dump))
            editor = next(
                node
                for node in root.iter("node")
                if node.get("content-desc") == "Draft"
            )
            draft = editor.get("text", "")
            if draft and draft != "Write a note":
                content = draft
            else:
                device.tap("Draft")
                device.call("shell", "input", "text", content.replace(" ", "%s"))
                device.find(content)
        device.tap(button)
        device.find("Save")
        for _ in range(4):
            focus = next(
                (
                    line
                    for line in device.call("shell", "dumpsys", "window").splitlines()
                    if "mCurrentFocus=" in line
                ),
                "",
            )
            if ".picker.PickActivity" not in focus:
                break
            device.call("shell", "input", "keyevent", "KEYCODE_BACK")
            time.sleep(0.5)
        device.find(canceled)
        assert (
            device.call("shell", f"test ! -e {output} && echo available") == "available"
        )
        device.tap(button)
        device.tap("Show roots")
        device.tap("Downloads")
        device.tap("Save")
        device.find(saved)
        assert device.call("shell", "cat", output) == content
    finally:
        device.call("shell", "am", "force-stop", activity.split("/", maxsplit=1)[0])
        device.call("shell", "rm", "-f", output)


def verify_local_notifications(device: Device) -> None:
    device.call(
        "shell", "am", "start", "-W", "-n", ACTIVITY, "--ez", "xrack-reminders", "true"
    )
    device.find("Permission required")
    device.tap("Enable reminders")
    device.tap("Allow", "允许")
    device.find("Reminders enabled")

    def pending() -> int:
        source: str = device.call("shell", "dumpsys", "activity", "intents", PACKAGE)
        return source.count("act=dev.xrack.platform.LOCAL_NOTIFICATION")

    device.tap("Schedule cancelable reminder")
    device.find("Cancelable reminder scheduled")
    assert pending() == 1, "Android did not register the delayed reminder"
    device.tap("Cancel reminder")
    device.find("Reminder canceled")
    assert pending() == 0, "Android retained the canceled reminder"

    device.tap("Schedule reminder")
    device.find("Reminder scheduled")
    original_pid: str = device.call("shell", "pidof", PACKAGE)
    assert original_pid
    device.call("shell", "input", "keyevent", "KEYCODE_HOME")
    device.call("shell", "cmd", "statusbar", "expand-notifications")
    device.find("XRack field trip")
    deadline: float = time.monotonic() + 10
    while True:
        device.call("shell", "am", "kill", PACKAGE)
        if not device.call("shell", "pidof", PACKAGE, "||", "true"):
            break
        assert time.monotonic() < deadline, "the Android app is still running"
        time.sleep(0.2)
    device.tap("XRack field trip")
    device.find("Opened field-trip: itinerary/42")
    new_pid: str = device.call("shell", "pidof", PACKAGE)
    assert new_pid and new_pid != original_pid

    device.tap("Schedule reminder")
    device.find("Reminder scheduled")
    device.call("shell", "input", "keyevent", "KEYCODE_HOME")
    device.call("shell", "cmd", "statusbar", "expand-notifications")
    device.find("XRack field trip")
    device.kill_background_process(PACKAGE)
    device.call("shell", "cmd", "statusbar", "expand-notifications")
    device.tap("Open map")
    device.find("Opened field-trip: itinerary/42/map")
    action_pid: str = device.call("shell", "pidof", PACKAGE)
    assert action_pid and action_pid != new_pid
    print("PASS Android opened the selected notification action after process death")


def verify_notification_document_tasks(device: Device) -> None:
    activity: str = f"{PACKAGE}/.ReminderDocumentActivity"

    def resumed_task() -> int:
        stack: str = device.call("shell", "dumpsys", "activity", "activities")
        resumed = re.search(
            rf"(?:topResumedActivity|mResumedActivity)=.* {re.escape(activity)} t(\d+)\}}",
            stack,
        )
        assert resumed is not None, "The reminder document Activity is not resumed."
        return int(resumed.group(1))

    def open_document(name: str) -> int:
        device.call(
            "shell",
            "am",
            "start",
            "-W",
            "-a",
            "android.intent.action.VIEW",
            "-d",
            f"xrack-sdk-reminders://documents/{name}",
            "-n",
            activity,
        )
        device.find(f"Reminder document {name}")
        return resumed_task()

    if int(device.call("shell", "getprop", "ro.build.version.sdk")) >= 33:
        device.call(
            "shell", "pm", "grant", PACKAGE, "android.permission.POST_NOTIFICATIONS"
        )
    task_a: int = open_document("A")
    device.find("Reminders enabled")
    device.tap("Schedule reminder")
    device.find("Reminder scheduled")
    task_b: int = open_document("B")
    assert task_a != task_b
    device.find("No reminder opened")

    device.call("shell", "cmd", "statusbar", "expand-notifications")
    device.tap("XRack field trip")
    device.find("Reminder document A")
    device.find("Opened field-trip: itinerary/42")
    device.find("Reminder scheduled")
    assert resumed_task() == task_a, (
        "The reminder did not reopen its existing document task."
    )

    assert open_document("B") == task_b
    device.find("No reminder opened")
    print("PASS Android opened the reminder in its original document task", flush=True)

    device.tap("Schedule reminder")
    device.find("Reminder scheduled")
    original_pid: str = device.call("shell", "pidof", PACKAGE)
    assert original_pid
    device.kill_background_process(PACKAGE)
    device.call("shell", "cmd", "statusbar", "expand-notifications")
    device.tap("Review details")
    device.find("Reminder document B")
    device.find("Opened field-trip: itinerary/42/details")
    restored_pid: str = device.call("shell", "pidof", PACKAGE)
    assert restored_pid and restored_pid != original_pid
    assert resumed_task() == task_b
    print(
        "PASS Android routed the next delivery to its document after process death",
        flush=True,
    )


def verify_notification_settings(
    device: Device, standalone_apk: Path | None = None
) -> None:
    permission: str = "android.permission.POST_NOTIFICATIONS"
    package: str = PACKAGE
    activity: str = ACTIVITY
    extras: tuple[str, ...] = ("--ez", "xrack-reminders", "true")
    if standalone_apk is not None:
        package = "dev.xrack.mobile_notifications"
        activity = f"{package}/dev.xrack.platform.XRackActivity"
        extras = ()
        device.call("install", "-r", str(standalone_apk.resolve()))
    device.call("shell", "pm", "grant", package, permission)
    device.call("shell", "am", "start", "-W", "-n", activity, *extras)
    device.find(
        "Application notifications on · Reminder channel not created",
        "Application notifications on · Reminder channel enabled",
    )
    if standalone_apk is None:
        device.tap("Schedule cancelable reminder")
        device.find("Cancelable reminder scheduled")
    else:
        device.tap("Schedule reminder")
        device.find("Reminder scheduled")
    device.find("Application notifications on · Reminder channel enabled")
    device.tap("Cancel reminder")
    device.find("Reminder canceled")
    device.tap("Open reminder settings")
    device.find("Reminders")
    toggle: tuple[str, ...] = ("Allow notifications", "Show notifications")
    device.tap(*toggle)
    device.call("shell", "input", "keyevent", "KEYCODE_BACK")
    device.find("Application notifications on · Reminder channel blocked")
    device.tap("Open reminder settings")
    device.find("Reminders")
    device.tap(*toggle)
    device.call("shell", "input", "keyevent", "KEYCODE_BACK")
    device.find("Application notifications on · Reminder channel enabled")


def verify_credentials(device: Device) -> None:
    def launch() -> None:
        device.call(
            "shell",
            "am",
            "start",
            "-W",
            "-n",
            ACTIVITY,
            "--ez",
            "xrack-credentials",
            "true",
        )
        device.find("Ready to check the store")

    def expect(button: str, status: str) -> None:
        device.tap(button)
        device.find(status)

    launch()
    expect("Remove credential", "Credential removed")
    expect("Read credential", "No credential saved")
    expect("Save sample", "Sample saved")
    expect("Read credential", "Sample credential found")
    expect("Replace sample", "Replacement saved")
    original_pid: str = device.call("shell", "pidof", PACKAGE)
    assert original_pid
    device.call("shell", "am", "force-stop", PACKAGE)
    launch()
    new_pid: str = device.call("shell", "pidof", PACKAGE)
    assert new_pid and new_pid != original_pid
    expect("Read credential", "Replacement credential found")
    expect("Remove credential", "Credential removed")
    expect("Read credential", "No credential saved")
    expect("Remove credential", "Credential removed")


def verify_app_links(device: Device) -> None:
    def open_order(order: int, note: str) -> None:
        url: str = f"xrack-sdk-links://orders/{order}?note={quote(note, safe='')}"
        device.call(
            "shell",
            "am",
            "start",
            "-W",
            "-a",
            "android.intent.action.VIEW",
            "-d",
            shlex.quote(url),
        )

    def wait_for_foreground(package: str) -> None:
        deadline: float = time.monotonic() + 15
        while time.monotonic() < deadline:
            activities: str = device.call("shell", "dumpsys", "activity", "activities")
            if any(
                f" {package}/" in line
                for line in activities.splitlines()
                if "topResumedActivity" in line
            ):
                return
            time.sleep(0.2)
        raise AssertionError(f"{package} did not open in the foreground")

    open_order(42, "现场 A&复核")
    device.find("Order 42: 现场 A&复核")
    device.find("Link deliveries: 1")
    original_pid: str = device.call("shell", "pidof", PACKAGE)
    assert original_pid
    open_order(43, "next order")
    device.find("Order 43: next order")
    device.find("Link deliveries: 2")
    assert device.call("shell", "pidof", PACKAGE) == original_pid

    device.tap("Open unhandled link")
    device.find("No app could open the link")
    device.tap("Try blocked link")
    device.find("Link was rejected")

    device.tap("Open app settings")
    wait_for_foreground("com.android.settings")
    device.find("XRack SDK Consumer")
    device.call("shell", "input", "keyevent", "KEYCODE_BACK")
    device.find("System accepted the request")

    browser: str = device.call(
        "shell",
        "cmd",
        "package",
        "resolve-activity",
        "--brief",
        "-a",
        "android.intent.action.VIEW",
        "-c",
        "android.intent.category.BROWSABLE",
        "-d",
        "http://127.0.0.1:9/",
    ).splitlines()[-1]
    assert "/" in browser, f"No test browser is installed: {browser}"
    device.tap("Open browser")
    wait_for_foreground(browser.partition("/")[0])
    device.call(
        "shell",
        "am",
        "start",
        "-W",
        "--activity-reorder-to-front",
        "-n",
        f"{PACKAGE}/.AppLinksActivity",
    )
    device.find("System accepted the request")
    device.find("Link deliveries: 2")


def verify_camera(device: Device) -> None:
    microphone: str = "android.permission.RECORD_AUDIO"
    device.call("shell", "pm", "grant", PACKAGE, "android.permission.CAMERA")
    device.call("shell", "pm", "revoke", PACKAGE, microphone)
    device.call(
        "shell",
        "pm",
        "clear-permission-flags",
        PACKAGE,
        microphone,
        "user-set",
        "user-fixed",
    )
    device.call("shell", "am", "start", "-W", "-n", f"{PACKAGE}/.CameraActivity")
    device.find("Ready to use the camera")
    device.tap("Request microphone")
    device.tap("Don’t allow", "Don't allow", "不允许")
    device.find("Microphone access denied")
    device.tap("Request microphone")
    device.tap("While using the app", "仅在使用该应用时允许")
    device.find("Microphone access granted")

    device.tap("Take photo")
    device.find("Shutter")
    device.call("shell", "input", "keyevent", "KEYCODE_BACK")
    device.find("Capture canceled")

    def capture(action: str) -> None:
        device.tap(action)
        device.tap("Shutter")
        device.tap("Done")

    capture("Capture with 1 byte limit")
    device.find("The captured photo exceeds the requested byte limit.")
    capture("Take photo")
    device.find("Photo captured")
    device.tap("Release photo")
    device.find("Photo released")


def verify_photo_library(device: Device) -> None:
    device.call("shell", "am", "start", "-W", "-n", f"{PACKAGE}/.PhotoLibraryActivity")
    device.find("Ready to save an image")
    device.tap("Save image to Photos")
    device.find("Image saved to Photos")
    device.tap("Check gallery copy")
    device.find("Gallery copy verified")


def verify_gradle_consumer(device: Device, apk: Path, *, voice_pcm: bool) -> None:
    package: str = "dev.xrack.consumer"
    with ZipFile(apk) as archive:
        for member in (
            "assets/xrack/ui.mlir",
            "assets/xrack/ui.json",
            "assets/xrack/XRackResources.bundle/assets/images/badge.svg",
            "lib/arm64-v8a/libxrack_mobile_runtime.so",
            "lib/x86_64/libxrack_mobile_runtime.so",
        ):
            assert archive.getinfo(member).file_size > 0, f"Empty APK member {member}"
    device.call("install", "-r", str(apk))
    try:
        device.call("shell", "am", "force-stop", package)
        device.call(
            "shell",
            "am",
            "start",
            "-W",
            "-n",
            f"{package}/.MainActivity",
            "--ez",
            "xrack-test-writer",
            "true",
            "--ez",
            "xrack-test-output",
            "true" if voice_pcm else "false",
        )
        device.find("Native Kotlin host")
        device.find("XRack SDK Canvas")
        device.find("Count: 10")
        device.tap("Increment")
        device.find("Count: 11")
        device.find("Kotlin received 11")
        device.tap("Read XRack count")
        device.find("XRack count: 11")
        if voice_pcm:
            device.tap("Check voice output")
            device.find("Voice samples played")
            device.tap("Read XRack count")
            device.find("XRack count: 11")
    finally:
        device.call("shell", "am", "force-stop", package)
        device.call("shell", "rm", "-f", device.dump)


def verify_screen_awake(device: Device) -> None:
    activity: str = f"{PACKAGE}/.ScreenAwakeActivity"

    def expect_awake(awake: bool) -> None:
        deadline: float = time.monotonic() + 10
        hold: list[str] = []
        while time.monotonic() < deadline:
            windows: str = device.call("shell", "dumpsys", "window")
            hold = [
                line for line in windows.splitlines() if "mHoldScreenWindow=" in line
            ]
            if hold and any(PACKAGE in line for line in hold) == awake:
                print(f"PASS WindowManager awake = {awake}", flush=True)
                return
            time.sleep(0.2)
        raise AssertionError(f"WindowManager awake = {awake} was expected; got {hold}")

    device.call("shell", "am", "start", "-W", "-n", activity)
    device.find("Screen awake fixture")
    expect_awake(False)
    device.tap("Hold primary")
    device.tap("Hold extra")
    device.tap("Release primary")
    expect_awake(True)
    device.tap("Hold secondary")
    device.tap("Toggle primary attachment")
    expect_awake(True)
    device.tap("Release secondary")
    expect_awake(False)
    device.tap("Toggle primary attachment")
    expect_awake(True)
    device.call("shell", "input", "keyevent", "KEYCODE_HOME")
    expect_awake(False)
    device.call(
        "shell", "am", "start", "-W", "--activity-reorder-to-front", "-n", activity
    )
    expect_awake(True)
    device.tap("Release extra")
    expect_awake(False)
    device.tap("Toggle host awake flag")
    device.tap("Hold primary")
    device.tap("Release primary")
    expect_awake(True)
    device.tap("Toggle host awake flag")
    expect_awake(False)
    device.tap("Hold primary")
    expect_awake(True)
    device.tap("Close primary component")
    expect_awake(False)


def verify_directory_access(device: Device, standalone: bool = False) -> None:
    package: str = "dev.xrack.mobile_directory" if standalone else PACKAGE
    activity: str = (
        f"{package}/dev.xrack.platform.XRackActivity"
        if standalone
        else f"{package}/.DirectoryActivity"
    )
    folder_name: str = f"XRackFolderFixture-{uuid4().hex[:8]}"
    folder: str = f"/sdcard/Documents/{folder_name}"
    source: str = f"{folder}/notes"
    device.call("shell", "mkdir", "-p", source)
    device.call(
        "shell",
        "sh",
        "-c",
        shlex.quote(
            f"printf '%s' 'Field report from authorized directory' > {source}/field-note.txt"
        ),
    )

    def remember(button: str = "Remember folder") -> None:
        device.tap(button)
        if standalone:
            opened = f"Files in {folder_name}"
            label, point = device.find_label(
                opened, folder_name, "Documents", "Show roots"
            )
            if label == "Show roots":
                device.call("shell", "input", "tap", str(point[0]), str(point[1]))
                model = device.call("shell", "getprop", "ro.product.model")
                device.tap(model, "Internal storage", "Internal shared storage")
                label, point = device.find_label("Documents")
            if label == "Documents":
                device.call("shell", "input", "tap", str(point[0]), str(point[1]))
                device.tap(folder_name)
            elif label == folder_name:
                device.call("shell", "input", "tap", str(point[0]), str(point[1]))
        else:
            device.tap(folder_name)
        device.tap("Use this folder")
        device.tap("Allow", "允许")
        device.find("Folder remembered")

    def restart() -> None:
        original_pid: str = device.call("shell", "pidof", package)
        assert original_pid
        device.call("shell", "am", "force-stop", package)
        device.call("shell", "am", "start", "-W", "-n", activity)
        new_pid: str = device.call("shell", "pidof", package)
        assert new_pid and new_pid != original_pid

    moved: str = f"{folder}-moved"
    try:
        launch = ("-f", "0x10008000") if standalone else ()
        device.call("shell", "am", "start", "-W", *launch, "-n", activity)
        remember()
        restart()
        device.tap("Restore folder")
        device.find("Folder restored")
        device.tap("Read with 1 byte limit")
        device.find("The file exceeds the requested byte limit.")
        device.tap("Read nested note")
        device.find("Field report from authorized directory")
        device.tap("Save report")
        device.find("The folder has no write grant.")
        device.tap("Forget folder")
        device.find("Folder access released")

        remember("Remember writable folder")
        restart()
        device.tap("Restore folder")
        device.find("Folder restored")
        device.tap("Save report")
        device.find("Report saved")
        device.tap("Save report")
        device.find("An item with that name already exists.")
        device.tap("Read saved report")
        device.find("Saved report in authorized directory")
        assert (
            device.call("shell", "cat", f"{folder}/exports/report.txt")
            == "Saved report in authorized directory"
        )
        device.call("shell", "mv", folder, moved)
        restart()
        device.tap("Restore folder")
        device.find(
            "The selected folder is no longer available.",
            "Android no longer grants read access to this folder.",
        )
        device.tap("Forget folder")
        device.find("Folder access released")
    finally:
        device.call("shell", "rm", "-rf", folder, moved)


def verify_image_clipboard(device: Device, receiver_apk: Path) -> None:
    target = f"{PACKAGE}/.ImageClipboardActivity"
    device.call("install", "-r", str(receiver_apk.resolve()))
    device.call("shell", "am", "force-stop", PACKAGE)
    device.call("shell", "am", "start", "-W", "-n", target)
    device.tap("Copy image")
    device.find("Image copied")
    device.call(
        "shell",
        "am",
        "start",
        "-W",
        "-n",
        "dev.xrack.share_test/.ShareReceiverActivity",
        "--ez",
        "xrack-test-image-clipboard",
        "true",
    )
    device.tap("Read clipboard image")
    device.find("Clipboard image received: 37 x 23")
    device.call("shell", "am", "start", "-W", "-n", target)
    device.tap("Paste with 1 byte limit")
    device.find("The received documents exceed the requested byte limit.")
    device.tap("Paste image")
    device.find("Image pasted")
    device.find("Clipboard image rendered")


def verify_application_lifecycle(device: Device) -> None:
    target = f"{PACKAGE}/.ApplicationLifecycleActivity"
    device.call("shell", "am", "force-stop", PACKAGE)
    device.call("shell", "am", "start", "-W", "-n", target)
    device.find("Lifecycle: Active")
    device.find("Scene: Active")
    device.find("Page refreshes: 0")
    device.find("Activations: 1")
    device.find("Waiting for background")
    device.find("Power watch: 1 started, 0 stopped")
    device.find("Power policy: Normal", "Power policy: Saving")
    device.tap("Check current state")
    device.find("Initial state: Active")

    device.tap("Open native dialog")
    device.find("Native dialog")
    device.tap("Close dialog")
    device.find("Observed inactive")
    device.find("Scene observed inactive")
    device.find("Page refreshes: 0")
    device.find("Activations: 2")
    device.find("Power watch: 2 started, 1 stopped")
    device.find("Waiting for background")

    device.call("shell", "input", "keyevent", "KEYCODE_HOME")
    device.wait_activity_stopped(target)

    device.call(
        "shell", "am", "start", "-W", "--activity-reorder-to-front", "-n", target
    )
    device.find("Lifecycle: Active")
    device.find("Activations: 3")
    device.find("Observed background")
    device.find("Scene: Active")
    device.find("Page refreshes: 1")
    device.find("Power watch: 3 started, 2 stopped")
    device.tap("Stop power watch")
    device.find("Power watch: 3 started, 3 stopped")
    device.tap("Open native dialog")
    device.tap("Close dialog")
    device.find("Activations: 4")
    device.find("Power watch off")
    device.find("Power watch: 3 started, 3 stopped")


def verify_voice_capture(device: Device) -> None:
    target = f"{PACKAGE}/.VoiceCaptureActivity"
    device.call("shell", "pm", "grant", PACKAGE, "android.permission.RECORD_AUDIO")
    device.call("shell", "am", "force-stop", PACKAGE)
    device.call(
        "shell",
        "am",
        "start",
        "-W",
        "-n",
        target,
        "--ez",
        "xrack-virtual-audio",
        "true",
        "--ez",
        "xrack-test-output",
        "true",
    )
    device.tap("Start microphone")
    device.find("Receiving PCM")
    device.tap("Start local loopback")
    device.find("Playing PCM")
    device.tap("Stop local loopback")
    device.find("Playback stopped")
    device.find("Receiving PCM")
    device.tap("Start local loopback")
    device.find("Playing PCM")
    for interruption in ("Simulate audio unplug", "Take audio focus"):
        device.tap(interruption)
        device.find("Playback interrupted")
        device.find("Receiving PCM")
        device.tap("Start local loopback", require_enabled=True)
        device.find("Playing PCM")
    device.tap("Stop microphone")
    device.find("Stopped")
    device.find("Playback stopped")

    device.tap("Start microphone")
    device.find("Receiving PCM")
    device.tap("Start local loopback")
    device.find("Playing PCM")
    device.call("shell", "input", "keyevent", "KEYCODE_HOME")
    device.wait_activity_stopped(target)
    device.call(
        "shell", "am", "start", "-W", "--activity-reorder-to-front", "-n", target
    )
    device.find_label("Start microphone", require_enabled=True)
    device.find("Playback stopped")


def verify_voice_note(
    device: Device, package: str, component: str, virtual: bool
) -> None:
    target = f"{package}/{component}"
    device.call("shell", "pm", "grant", package, "android.permission.RECORD_AUDIO")
    extras = ("--ez", "xrack-virtual-audio", "true") if virtual else ()
    device.call("shell", "am", "start", "-S", "-W", "-n", target, *extras)
    device.find("Start microphone")
    width, height = re.findall(r"(\d+)x(\d+)", device.call("shell", "wm", "size"))[-1]
    x, length = int(width) // 2, int(height)

    def scroll_to_note() -> None:
        device.call(
            "shell",
            "input",
            "swipe",
            str(x),
            str(length * 4 // 5),
            str(x),
            str(length // 4),
            "350",
        )

    scroll_to_note()
    device.tap("Record note")
    device.find("Recording voice note")
    time.sleep(11)
    if virtual:
        device.call("shell", "input", "keyevent", "KEYCODE_HOME")
        device.wait_activity_stopped(target)
        device.call(
            "shell", "am", "start", "-W", "--activity-reorder-to-front", "-n", target
        )
    else:
        device.tap("Stop recording")
    device.find("Recording ready")
    device.tap("Play note")
    device.find_label("Playback finished", timeout=35)
    before = set(device.call("shell", "ls", "-1", "/sdcard/Download").splitlines())
    scroll_to_note()
    device.tap("Export WAV")
    device.tap("Show roots")
    device.tap("Downloads")
    device.tap("Save")
    device.find("Recording exported")
    after = set(device.call("shell", "ls", "-1", "/sdcard/Download").splitlines())
    exported = sorted(
        name for name in after - before if re.fullmatch(r"voice-note-[\w-]+\.wav", name)
    )
    assert len(exported) == 1, exported
    path = f"/sdcard/Download/{exported[0]}"
    try:
        wav = subprocess.check_output(
            [str(device.adb), "-s", device.serial, "exec-out", "cat", path], timeout=15
        )
        assert wav[:4] == b"RIFF" and wav[8:12] == b"WAVE"
        assert struct.unpack_from("<HHIIHH", wav, 20) == (1, 1, 48000, 96000, 2, 16)
        data_bytes = struct.unpack_from("<I", wav, 40)[0]
        assert 960000 < data_bytes == len(wav) - 44, data_bytes
        print(
            f"PASS {package}: exported WAV with {data_bytes // 2} samples", flush=True
        )
    finally:
        device.call("shell", "rm", "-f", path)


def verify_web_view(device: Device) -> None:
    pages = Path(__file__).parents[2] / "fixtures/web_view"
    target = f"{PACKAGE}/.WebViewActivity"
    handler = partial(SimpleHTTPRequestHandler, directory=pages)
    with ThreadingHTTPServer(("127.0.0.1", 0), handler) as server:
        port = server.server_port
        reverse = f"tcp:{port}"
        device.call("reverse", reverse, reverse)
        seed = Thread(target=server.serve_forever, daemon=True)
        seed.start()
        try:
            device.call("shell", "am", "force-stop", PACKAGE)
            device.call(
                "shell",
                "am",
                "start",
                "-W",
                "-n",
                target,
                "--es",
                "xrack-web-url",
                f"http://127.0.0.1:{port}/index.html",
            )
            device.find("Webpage ready")
            device.find("Web view visible")
            device.tap("Send to webpage")
            device.find("Web reply: 你好 🌐")
            device.tap("Open XRack popup")
            device.find("Popup hides web")
            device.tap("Dismiss popup")
            device.find("Web view visible")
            device.tap("Close webpage")
            device.find("Webpage closed")
            device.find("Web view hidden")
        finally:
            server.shutdown()
            seed.join()
            device.call("reverse", "--remove", reverse)


def verify_visual_values(device: Device) -> None:
    device.call("shell", "am", "force-stop", PACKAGE)
    device.call("shell", "am", "start", "-W", "-n", f"{PACKAGE}/.VisualValuesActivity")
    device.find("Visual values ready")
    device.tap("Apply host style")
    device.find("Host values applied")
    device.tap("Restore host style")
    device.find("Host values restored")
    device.tap("Report host style")
    device.find("Host callback received style")


def verify_record_models(device: Device) -> None:
    device.call("shell", "am", "force-stop", PACKAGE)
    device.call("shell", "am", "start", "-W", "-n", f"{PACKAGE}/.RecordModelsActivity")
    device.find("Typed model ready")
    device.find("Update 1 · First")
    device.find("No new pins")
    device.find("Stream · First · 1 saved")
    device.tap("Pin order (1)")
    device.find("Pinned First (2)")
    device.find("Saved First")
    device.find("Stream · First · 2 saved")
    device.find("Typed model ready")
    device.tap("Second: 0")
    device.find("Second: 1")
    device.tap("Apply typed edits")
    device.find("Typed edits applied")
    device.find("Update 2 · Second updated")
    device.find("Stream · Second updated · 2 saved")
    device.find("Second updated: 1")
    device.find("Third: 0")
    device.tap("Replace entire model")
    device.find("Old row key rejected")
    device.find("Update 3 · Fresh row")
    device.find("Stream · Fresh row · 2 saved")
    device.find("Fresh row: 0")
    device.find("Pinned First (2)")


def verify_accessibility(device: Device, probe: Path, *, ime: bool) -> None:
    if ime:
        launch = (ACTIVITY, "--ez", "xrack-accessibility-ime", "true")
        scenarios = (
            (
                "embedded-accessibility-ime",
                "embedded SDK commits marked text before accessibility click",
            ),
            (
                "embedded-hardware-composition",
                "embedded SDK commits marked text and delivers hardware keys",
            ),
        )
    else:
        launch = (f"{PACKAGE}/.LiveStatusActivity",)
        scenarios = (("embedded-live-status", "embedded SDK live region"),)
    device.call("install", "-r", "-t", str(probe.resolve()))
    try:
        for scenario, coverage in scenarios:
            device.call("shell", "am", "force-stop", PACKAGE)
            device.call("shell", "am", "start", "-W", "-n", *launch)
            if ime:
                # Activity launch can finish before the embedded view publishes its first tree.
                device.find("Embedded input")
            result = device.call(
                "shell",
                "am",
                "instrument",
                "-w",
                "-r",
                "-e",
                "scenario",
                scenario,
                "dev.xrack.accessibility_test/.ControlsProbe",
                timeout=120.0,
            )
            print(result, flush=True)
            assert f"PASS accessibility {coverage}" in result, result
            assert "INSTRUMENTATION_CODE: -1" in result.splitlines(), result
    finally:
        device.call("uninstall", "dev.xrack.accessibility_test")


def verify_screen_orientation(
    device: Device, standalone_apk: Path | None, memory_pressure: bool
) -> None:
    package = "dev.xrack.mobile_orientation" if standalone_apk else PACKAGE
    activity = (
        f"{package}/dev.xrack.platform.XRackActivity"
        if standalone_apk
        else f"{PACKAGE}/.OrientationActivity"
    )
    if standalone_apk is not None:
        device.call("install", "-r", str(standalone_apk.resolve()))
    original = {
        setting: device.call("shell", "settings", "get", "system", setting)
        for setting in ("accelerometer_rotation", "user_rotation")
    }
    try:
        device.call("shell", "wm", "user-rotation", "lock", "0")
        device.call("shell", "am", "start", "-W", "-n", activity)
        device.tap("Portrait")
        portrait_position = device.find("Presses: 0")
        device.tap("Presses: 0")
        device.find("Presses: 1")
        if memory_pressure:
            result = device.call(
                "shell", "am", "send-trim-memory", package, "RUNNING_LOW"
            )
            assert not result, result
            device.call("shell", "input", "keyevent", "KEYCODE_HOME")
            device.call(
                "shell",
                "am",
                "start",
                "-W",
                "--activity-reorder-to-front",
                "-n",
                activity,
            )
            device.find("Presses: 1")
        device.tap("Landscape")
        wait_for_counter_rotation(device, "Presses: 1", portrait_position, True)
        device.tap("Presses: 1")
        device.tap("Portrait")
        wait_for_counter_rotation(device, "Presses: 2", portrait_position, False)
        device.tap("System rotation")
        device.call("shell", "wm", "user-rotation", "lock", "1")
        wait_for_counter_rotation(device, "Presses: 2", portrait_position, True)
        device.tap("Presses: 2")
        device.find("Presses: 3")
    finally:
        device.call("shell", "am", "force-stop", package)
        for name, value in original.items():
            if value == "null":
                device.call("shell", "settings", "delete", "system", name)
            else:
                device.call("shell", "settings", "put", "system", name, value)
        device.call("shell", "rm", "-f", device.dump)


def wait_for_counter_rotation(
    device: Device, label: str, portrait: tuple[int, int], landscape: bool
) -> None:
    deadline = time.monotonic() + 20
    while time.monotonic() < deadline:
        x, y = device.find(label)
        if landscape:
            if x > portrait[0] + 80 and y < portrait[1] - 80:
                return
        elif abs(x - portrait[0]) < 10 and abs(y - portrait[1]) < 10:
            return
    raise AssertionError(f"Expected landscape={landscape} after viewport at {portrait}")


def verify_frame_pacing(
    device: Device, standalone: bool, *, scroll_motion: bool
) -> None:
    activity = (
        "dev.xrack.mobile_frame_pacing/dev.xrack.platform.XRackActivity"
        if standalone
        else ACTIVITY
    )
    extras: tuple[str, ...] = (
        () if standalone else ("--ez", "xrack-frame-pacing", "true")
    )
    launch = (
        "shell",
        "am",
        "start",
        "-W",
        "--activity-reorder-to-front",
        "-n",
        activity,
        *extras,
    )
    package = activity.split("/", 1)[0]

    def activate() -> None:
        device.call(*launch)
        deadline = time.monotonic() + 12
        while time.monotonic() < deadline:
            windows = device.call("shell", "dumpsys", "window")
            if any(
                "mCurrentFocus=" in line and f" {package}/" in line
                for line in windows.splitlines()
            ):
                return
            time.sleep(0.1)
        raise AssertionError(f"Frame sample window did not gain focus: {package}")

    device.call("shell", "am", "force-stop", package)
    activate()
    if scroll_motion:
        verify_scroll_settles_after_a_flick(device)
        return
    previous_sample = "Ready to sample"
    for run in range(1, 5):
        if run == 3:
            device.call("shell", "input", "keyevent", "KEYCODE_HOME")
            activate()
        elif run == 2:
            device.tap("Cap at 15 FPS")
            device.find("Use display rate")
        elif run == 4:
            device.tap("Use display rate")
            device.find("Cap at 15 FPS")
        previous_sample = read_frame_pacing_sample(device, run, previous_sample)
        frame_count = int(previous_sample.removeprefix(f"Frame sample {run}: "))
        expected = range(8, 19) if run in (2, 3) else range(20, 241)
        assert frame_count in expected, previous_sample
        print(
            f"XRack Android {'standalone' if standalone else 'SDK'} frame sample {run}: {frame_count} callbacks in one second",
            flush=True,
        )
        if not standalone:
            submitted, _ = device.find_label(
                *(f"Submissions before result: {count}" for count in range(1, 5))
            )
            print(f"PASS Android SDK {submitted}", flush=True)


def read_frame_pacing_sample(device: Device, run: int, previous_sample: str) -> str:
    prefix = f"Frame sample {run}: "
    labels: list[str] = []
    for _ in range(2):
        device.tap("Start frame sample")
        deadline = time.monotonic() + 7
        while time.monotonic() < deadline:
            dump = device.call("shell", "uiautomator", "dump", device.dump)
            if "dumped to" not in dump:
                continue
            tree = ElementTree.fromstring(device.call("exec-out", "cat", device.dump))
            labels = [
                node.get("text") or node.get("content-desc") or ""
                for node in tree.iter("node")
            ]
            for label in labels:
                if label.startswith(prefix):
                    return label
        # Only retry a tap that left the previous status on screen.
        if previous_sample not in labels:
            break
    raise AssertionError(f"Frame animation {run} did not finish: {labels!r}")


def verify_standalone_frame_submissions(device: Device) -> None:
    package = "dev.xrack.mobile_frame_pacing"
    pid = int(device.call("shell", "pidof", package))
    profile = f"/sdcard/Android/data/{package}/files/xrack-frame-profile/window-{pid}-1"
    device.tap("Finish capture")
    deadline = time.monotonic() + 8
    while time.monotonic() < deadline:
        # The timeline is written after flushing both the frame and action reports.
        if device.call(
            "shell", f"if test -f {profile}.timeline.csv; then printf ready; fi"
        ):
            break
        time.sleep(0.1)
    else:
        raise AssertionError("Closing the frame sample did not save its capture")
    frames = list(
        csv.DictReader(device.call("shell", "cat", f"{profile}.csv").splitlines())
    )
    actions = csv.DictReader(
        device.call("shell", "cat", f"{profile}.actions.csv").splitlines()
    )
    starts = [
        row for row in actions if row["element"] == "start" and row["phase"] == "click"
    ]
    assert len(starts) == 4, starts
    for action in starts:
        start = int(action["at_us"])
        first_frame = int(action["frame"])
        frames_in_sample = [
            row
            for row in frames
            if int(row["frame"]) >= first_frame
            and int(row["at_us"]) <= start + 1_100_000
        ]
        submitted = sum(int(row["submissions"]) for row in frames_in_sample)
        assert 2 <= submitted <= 6, (
            f"A visually unchanged sample submitted {submitted} frames"
        )
        print(
            f"PASS Android unchanged frame sample submitted {submitted} frames",
            flush=True,
        )


def verify_scroll_settles_after_a_flick(device: Device) -> None:
    device.find("Kinetic frames: 0")
    x, y = device.find("Flick sample")
    device.call(
        "shell", "input", "swipe", str(x), str(y + 115), str(x), str(y - 115), "95"
    )
    deadline = time.monotonic() + 10
    labels: list[str] = []
    while time.monotonic() < deadline:
        dump = device.call("shell", "uiautomator", "dump", device.dump)
        if "dumped to" not in dump:
            continue
        tree = ElementTree.fromstring(device.call("exec-out", "cat", device.dump))
        labels = [
            node.get("text") or node.get("content-desc") or ""
            for node in tree.iter("node")
        ]
        samples = next(
            (
                int(label.removeprefix("Kinetic frames: "))
                for label in labels
                if label.startswith("Kinetic frames: ")
            ),
            0,
        )
        for label in labels:
            offset = re.match(r"^Scroll settled ([+-]?\d+(?:\.\d+)?)", label)
            if samples >= 2 and offset is not None:
                assert float(offset[1]) > 0.0, label
                print(
                    f"PASS Android {label} after {samples} kinetic frames", flush=True
                )
                return
    raise AssertionError(f"The flick did not settle after kinetic frames: {labels!r}")


def read_screen_pixels(device: Device) -> tuple[int, int, memoryview]:
    data: bytes = subprocess.check_output(
        [str(device.adb), "-s", device.serial, "exec-out", "screencap"], timeout=20
    )
    width, height, format_code = struct.unpack_from("<III", data)
    header: int = len(data) - width * height * 4
    assert format_code in (1, 2) and header in (12, 16), (
        width,
        height,
        format_code,
        header,
    )
    return width, height, memoryview(data)[header:]


def editor_bounds(
    device: Device, name: str, expected: str | None = None
) -> tuple[int, int, int, int]:
    deadline: float = time.monotonic() + 15
    while time.monotonic() < deadline:
        if "dumped to" in device.call("shell", "uiautomator", "dump", device.dump):
            root = ElementTree.fromstring(device.call("exec-out", "cat", device.dump))
            for node in root.iter("node"):
                if node.get("package") != PACKAGE or name not in (
                    node.get("content-desc"),
                    node.get("text"),
                ):
                    continue
                if expected is not None and node.get("text") != expected:
                    continue
                left, top, right, bottom = map(
                    int, re.findall(r"-?\d+", node.attrib["bounds"])
                )
                if left < right and top < bottom:
                    return left, top, right, bottom
        time.sleep(0.1)
    raise AssertionError(f"Missing {name} with the expected editor value")


def trailing_knob(
    bounds: tuple[int, int, int, int], width: int, height: int, pixels: memoryview
) -> tuple[int, int]:
    # The trailing knob is below the first line. Find its widest solid row
    # so font fallback, padding and screen density are free to change.
    left, top, right, bottom = bounds
    assert 0 <= left < right <= width and 0 <= top < bottom <= height, bounds
    longest: int = 0
    center: tuple[int, int] = (0, 0)
    for y in range((top + bottom) // 2, bottom):
        length: int = 0
        for x in range(left, right):
            i: int = (y * width + x) * 4
            if (
                abs(pixels[i] - 0x12) <= 5
                and abs(pixels[i + 1] - 0x6D) <= 5
                and abs(pixels[i + 2] - 0x98) <= 5
            ):
                length += 1
                if length > longest:
                    longest = length
                    center = x - length // 2, y
            else:
                length = 0
    assert longest >= max(3, (bottom - top) // 8), (
        "trailing selection handle is missing"
    )
    return center


def verify_edit_menu(device: Device) -> None:
    device.call(
        "shell",
        "am",
        "start",
        "-W",
        "-S",
        "-n",
        ACTIVITY,
        "--ez",
        "xrack-edit-menu",
        "true",
    )

    def hold(name: str) -> tuple[int, int, int, int]:
        device.tap(name)
        device.wait_keyboard_visible(True)
        bounds = editor_bounds(device, name)
        left, top, right, bottom = bounds
        x: int = min((left + right) // 2, left + (bottom - top) // 2)
        y: int = (top + bottom) // 2
        device.call("shell", "input", "swipe", *map(str, (x, y, x, y, 900)))
        return bounds

    source = hold("Menu source")
    device.find("Cut")
    start_x, y = trailing_knob(source, *read_screen_pixels(device))
    end_x: int = (source[0] + source[2]) // 2
    assert start_x < end_x, "the first word should leave space to expand the selection"
    device.call("shell", "input", "swipe", *map(str, (start_x, y, end_x, y, 450)))
    device.tap("Cut")
    device.find("Source: []")

    hold("Paste destination")
    device.tap("Paste")
    device.find("Pasted: [alpha beta]")
    hold("Rich paste destination")
    device.tap("Paste")
    editor_bounds(device, "Rich paste destination", "alpha beta")
    print("PASS Android selection handle, reopened toolbar, cut and both paste targets")


def verify_keyboard_form(device: Device) -> None:
    device.call(
        "shell",
        "am",
        "start",
        "-W",
        "-n",
        ACTIVITY,
        "--ez",
        "xrack-keyboard-form",
        "true",
    )
    device.tap("Contact name")
    device.tap("Probe form actions")
    device.find("XRack form actions passed")


def verify_keyboard_geometry(device: Device, standalone: bool = False) -> None:
    package = "dev.xrack.mobile_window_geometry" if standalone else PACKAGE
    activity = f"{package}/dev.xrack.platform.XRackActivity" if standalone else ACTIVITY
    positions: list[tuple[int, int]] = []
    try:
        for host_pads_keyboard in (False,) if standalone else (False, True):
            device.call("shell", "am", "force-stop", package)
            extras = (
                ()
                if standalone
                else (
                    "--ez",
                    "xrack-geometry",
                    "true",
                    "--ez",
                    "xrack-geometry-padded",
                    str(host_pads_keyboard).lower(),
                    "--ez",
                    "xrack-geometry-keyboard-host",
                    str(host_pads_keyboard).lower(),
                )
            )
            device.call("shell", "am", "start", "-W", "-n", activity, *extras)
            device.find("Keyboard clear of view")
            _, bottom_before = device.find("Safe bottom")
            device.tap("Geometry input")
            device.wait_keyboard_visible(True)
            device.find(
                "Keyboard clear of view"
                if host_pads_keyboard
                else "Keyboard overlaps view"
            )
            _, bottom_open = device.find("Safe bottom")
            assert bottom_open < bottom_before - 80, (bottom_before, bottom_open)
            device.call("shell", "input", "keyevent", "KEYCODE_BACK")
            device.wait_keyboard_visible(False)
            device.find("Keyboard clear of view")
            _, bottom_closed = device.find("Safe bottom")
            assert abs(bottom_closed - bottom_before) <= 4, (
                bottom_before,
                bottom_closed,
            )
            positions.append((bottom_before, bottom_open))
        if not standalone:
            edge_to_edge, padded = positions
            assert all(abs(a - b) <= 4 for a, b in zip(edge_to_edge, padded)), positions
        print(
            f"PASS {package}: keyboard occlusion and bottom anchor {positions}",
            flush=True,
        )
    finally:
        device.call("shell", "am", "force-stop", package)
        device.call("shell", "rm", "-f", device.dump)


def verify_motion_sensors(device: Device, standalone: bool = False) -> None:
    package = "dev.xrack.mobile_motion" if standalone else PACKAGE
    activity = f"{package}/dev.xrack.platform.XRackActivity" if standalone else ACTIVITY
    extras = () if standalone else ("--ez", "xrack-motion", "true")

    def sensor(name: str, vector: str) -> None:
        result = device.call("emu", "sensor", "set", name, vector)
        assert "OK" in result and "KO" not in result, result

    def wait_for_registration(expected: bool) -> None:
        deadline = time.monotonic() + 8
        count = 2 if expected else 0
        while time.monotonic() < deadline:
            dump = device.call("shell", "dumpsys", "sensorservice")
            marker = re.search(
                r"(?m)^\s*\d+ (?:open event|active) connections\s*$", dump
            )
            assert marker, "SensorService did not report its active connections"
            active = dump[marker.end() :].split("Previous Registrations:", 1)[0]
            registrations = sum(
                package in line or "dev.xrack.platform.XRackMotionSensors$" in line
                for line in active.splitlines()
            )
            if registrations == count:
                return
            time.sleep(0.2)
        raise AssertionError(
            f"Expected {count} XRack sensor registrations, found {registrations}"
        )

    try:
        device.call("shell", "am", "force-stop", package)
        device.call("shell", "am", "start", "-W", "-n", activity, *extras)
        device.find("Motion idle")
        device.tap("Start motion")
        sensor("acceleration", "1.2:2.3:9.4")
        sensor("gyroscope", "0.4:-0.7:1.2")
        device.find("Acceleration: 1.2, 2.3, 9.4")
        device.find("Rotation: 0.4, -0.7, 1.2")
        wait_for_registration(True)

        device.call("shell", "input", "keyevent", "KEYCODE_HOME")
        wait_for_registration(False)
        sensor("acceleration", "2.1:1.6:8.3")
        sensor("gyroscope", "0.5:-0.8:1.4")
        device.call(
            "shell",
            "am",
            "start",
            "-W",
            "--activity-reorder-to-front",
            "-n",
            activity,
            *extras,
        )
        device.find("Acceleration: 2.1, 1.6, 8.3")
        device.find("Rotation: 0.5, -0.8, 1.4")
        wait_for_registration(True)

        device.tap("Stop motion")
        device.find("Motion stopped")
        wait_for_registration(False)
        sensor("acceleration", "3.0:1.1:7.9")
        sensor("gyroscope", "0.6:-0.9:1.5")
        device.find("Acceleration: 2.1, 1.6, 8.3")
        device.find("Rotation: 0.5, -0.8, 1.4")
        device.tap("Start motion")
        device.find("Acceleration: 3.0, 1.1, 7.9")
        device.find("Rotation: 0.6, -0.9, 1.5")
        print(
            f"PASS {package}: motion readings, foreground resume and cancellation",
            flush=True,
        )
    finally:
        device.call("shell", "am", "force-stop", package)
        device.call("shell", "rm", "-f", device.dump)


def verify_state_store(device: Device) -> None:
    def launch(reset: bool = False, peer: bool = False, hold: bool = False) -> None:
        device.call("shell", "am", "force-stop", PACKAGE)
        device.call(
            "shell",
            "am",
            "start",
            "-W",
            "-n",
            ACTIVITY,
            "--ez",
            "xrack-state-store",
            "true",
            "--ez",
            "xrack-state-store-reset",
            str(reset).lower(),
            "--ez",
            "xrack-state-store-peer",
            str(peer).lower(),
            "--ez",
            "xrack-state-store-hold",
            str(hold).lower(),
        )

    try:
        launch(reset=True)
        device.find("Preferences count: 7")
        device.find("Preferences theme: system")
        for count in (11, 15):
            device.tap("Edit preferences")
            device.find(f"Preferences count: {count}")
            device.find("Temporary: edited")
            device.tap("Save preferences")
            device.find("Preferences saved")
            launch()
            device.find("Preferences restored")
            device.find(f"Preferences count: {count}")
            device.find("Preferences theme: dark")
            device.find("Temporary: session default")

        for base, decision in [(15, "Use device"), (16, "Keep mine")]:
            launch(peer=True, hold=decision == "Use device")
            device.find(f"Preferences count: {base}")
            device.tap("Auto-save")
            device.tap("Edit preferences")
            if decision == "Use device":
                device.find("Updating preferences")
                pid = device.call("shell", "pidof", PACKAGE)
                started = time.monotonic()
                device.call("shell", "input", "keyevent", "KEYCODE_HOME")
                device.wait_activity_stopped(PACKAGE)
                device.call(
                    "shell",
                    "am",
                    "start",
                    "-W",
                    "--activity-reorder-to-front",
                    "-n",
                    ACTIVITY,
                )
                assert device.call("shell", "pidof", PACKAGE) == pid
                device.find("Preferences changed elsewhere")
                elapsed = time.monotonic() - started
                assert elapsed < 30, "The background flush did not bypass the 60s timer"
                print(f"PASS background flush observed in {elapsed:.2f}s", flush=True)
            else:
                device.find("Preferences changed elsewhere")
            device.find(f"On device: {base + 1} / light")
            device.find(f"Preferences count: {base + 4}")
            device.tap(decision)
            device.find(
                "Preferences restored"
                if decision == "Use device"
                else "Preferences saved"
            )
            device.find(f"Preferences count: {16 if decision == 'Use device' else 20}")
        launch()
        device.find("Preferences count: 20")
        device.find("Preferences theme: dark")
        print(
            "PASS guarded auto-save, background flush, Use device and Keep mine",
            flush=True,
        )
        device.tap("Save then forget")
        device.find("Preferences cleared")
        launch()
        device.find("Preferences ready")
        device.find("Preferences count: 7")
        device.find("Preferences theme: system")
        device.tap("Forget preferences")
        device.find("Preferences cleared")
        print(
            "PASS durable XRack settings survive cold starts and reset independently",
            flush=True,
        )
    finally:
        device.call("shell", "am", "force-stop", PACKAGE)
        device.call("shell", "rm", "-f", device.dump)


def verify_compose_bindings(device: Device) -> None:
    package = "dev.xrack.compose.consumer"

    def verify(count: int, favorite: str) -> None:
        device.find(f"Native {count} · {favorite}")
        device.find(f"Derived {count * 2}")
        device.find(f"XRack {count} · {favorite}")

    try:
        device.call("shell", "am", "force-stop", package)
        device.call(
            "shell",
            "am",
            "start",
            "-W",
            "-n",
            f"{package}/.MainActivity",
            "--ez",
            "bindings",
            "true",
        )
        verify(0, "Regular")
        device.tap("Native increment")
        verify(1, "Regular")
        device.tap("XRack increment")
        verify(2, "Regular")
        device.tap("Native favorite")
        verify(2, "Starred")
        device.tap("XRack favorite")
        verify(2, "Regular")
        device.tap("Revert write")
        verify(2, "Regular")
        device.tap("Replace component")
        verify(0, "Regular")
        device.tap("XRack favorite")
        verify(0, "Starred")
    finally:
        device.call("shell", "am", "force-stop", package)
        device.call("shell", "rm", "-f", device.dump)


def verify_compose_list(device: Device) -> None:
    package = "dev.xrack.compose.consumer"
    activity = f"{package}/.MainActivity"
    density = int(re.findall(r"\d+", device.call("shell", "wm", "density"))[-1])
    scale = density / 160

    def launch() -> None:
        device.call("shell", "am", "force-stop", package)
        device.call("shell", "am", "start", "-W", "-n", activity)
        device.find("Compose parent at top")

    def drag(label: str, distance: int, duration: int) -> None:
        x, y = device.find(label)
        device.call(
            "shell",
            "input",
            "swipe",
            *map(str, (x, y, x, y - round(distance * scale), duration)),
        )

    try:
        launch()
        x, _ = device.find("Expand Compose card")
        assert x < 160 * scale, "The XRack card filled the Compose list width"
        _, collapsed = device.find("Compose sizing footer")
        device.tap("Expand Compose card")
        device.find("Collapse Compose card")
        _, expanded = device.find("Compose sizing footer")
        assert expanded > collapsed + 28 * scale, (collapsed, expanded)
        device.tap("Collapse Compose card")
        device.find("Expand Compose card")
        _, collapsed_again = device.find("Compose sizing footer")
        assert abs(collapsed - collapsed_again) <= 4, (collapsed, collapsed_again)

        drag("XRack drag row", 50, 750)
        device.find("XRack viewport moved")
        device.find("Compose parent at top")
        drag("XRack drag row", 205, 1500)
        device.find("Compose parent moved")

        launch()
        drag("XRack drag row", 108, 1550)
        device.find("XRack viewport moved")
        device.find("Compose parent at top")
        launch()
        drag("XRack drag row", 108, 180)
        device.find("Compose parent moved")

        launch()
        drag("Expand Compose card", 32, 650)
        device.find("Compose parent moved")
        device.find("Expand Compose card")
        print(
            "PASS packaged XRack Compose sizing, nested drag, fling and passive drag",
            flush=True,
        )
    finally:
        device.call("shell", "am", "force-stop", package)
        device.call("shell", "rm", "-f", device.dump)


def verify_content_size(device: Device) -> None:
    density = int(re.findall(r"\d+", device.call("shell", "wm", "density"))[-1])
    scale = density / 160
    try:
        device.call(
            "shell",
            "am",
            "start",
            "-W",
            "-n",
            ACTIVITY,
            "--ez",
            "xrack-content-size",
            "true",
        )
        x, _ = device.find("Expand XRack content")
        assert x < 160 * scale, "The wrap_content view filled the native parent"
        _, collapsed = device.find("Native sizing footer")
        device.tap("Expand XRack content")
        device.find(
            "Wrapped XRack note",
            "A longer note that needs several lines in the available width. "
            "The host footer follows the measured height.",
        )
        _, expanded = device.find("Native sizing footer")
        assert expanded - collapsed > 28 * scale, (collapsed, expanded)
        device.tap("Collapse XRack content")
        device.find("Expand XRack content")
        _, collapsed_again = device.find("Native sizing footer")
        assert abs(collapsed - collapsed_again) <= 4, (collapsed, collapsed_again)
        print(
            "PASS wrap_content follows XRack preferred width and wrapped height",
            flush=True,
        )
    finally:
        device.call("shell", "am", "force-stop", PACKAGE)
        device.call("shell", "rm", "-f", device.dump)


def verify_parent_scroll(device: Device) -> None:
    def drag(label: str, dp: int, duration_ms: int) -> None:
        x, y = device.find(label)
        distance = round(dp * density / 160)
        device.call(
            "shell", "input", "swipe", *map(str, (x, y, x, y - distance, duration_ms))
        )

    def start(allow_parent: bool) -> None:
        device.call("shell", "am", "force-stop", PACKAGE)
        device.call(
            "shell",
            "am",
            "start",
            "-W",
            "-n",
            ACTIVITY,
            "--ez",
            "xrack-keyboard-scroll",
            "true",
            "--ez",
            "xrack-parent-scroll",
            str(allow_parent).lower(),
        )
        device.find("Native parent at start")

    density = int(re.findall(r"\d+", device.call("shell", "wm", "density"))[-1])
    try:
        start(True)
        device.find("Reading at start")
        # Begin on a visible XRack row. A single drag reaches the last row and
        # then moves the native ScrollView without releasing the finger.
        drag("Second note", 320, 1050)
        device.find("Native parent moved")
        device.find("End of reading")
        print(
            "PASS XRack viewport passes residual drag to a native ScrollView",
            flush=True,
        )

        start(True)
        drag("Second note", 220, 2400)
        device.find("Reading moved")
        device.find("Native parent at start")
        start(True)
        drag("Second note", 220, 260)
        device.find("Native parent moved")
        device.find("End of reading")
        print(
            "PASS a released XRack fling reaches the edge and continues in Android",
            flush=True,
        )

        for allow_parent in (False, True):
            start(allow_parent)
            device.tap("Append to draft")
            device.find("Draft: [draft!]")
            drag("Reading scroll area", 60, 420)
            device.find("Reading moved")
            device.find("Native parent at start")
            # End the drag with the draft and editor still in the visible part.
            drag("Append to draft", 32, 650)
            device.find(
                "Native parent moved" if allow_parent else "Native parent at start"
            )
            device.find("Draft: [draft!]")
            device.tap("Reading note")
            device.wait_keyboard_visible(True)
        print(
            "PASS native ScrollView intercepts passive XRack drags when enabled, "
            "leaves the XRack viewport and taps intact",
            flush=True,
        )
    finally:
        device.call("shell", "am", "force-stop", PACKAGE)
        device.call("shell", "rm", "-f", device.dump)


def verify_keyboard_scroll(device: Device, standalone_apk: Path | None) -> None:
    package: str = PACKAGE if standalone_apk is None else "dev.xrack.keyboard_scroll"
    activity: str = (
        ACTIVITY
        if standalone_apk is None
        else f"{package}/dev.xrack.platform.XRackActivity"
    )
    extras: tuple[str, ...] = (
        ("--ez", "xrack-keyboard-scroll", "true") if standalone_apk is None else ()
    )
    if standalone_apk is not None:
        device.call("install", "-r", str(standalone_apk.resolve()))

    try:
        device.call("shell", "am", "start", "-W", "-n", activity, *extras)
        device.tap("Reading note")
        device.wait_keyboard_visible(True)
        device.find("Draft: [draft]")
        x, y = device.find("Reading scroll area")
        density = int(re.findall(r"\d+", device.call("shell", "wm", "density"))[-1])
        distance = round(70 * density / 160)
        device.call("shell", "input", "swipe", *map(str, (x, y, x, y - distance, 420)))
        device.find("Reading moved")
        device.wait_keyboard_visible(False)
        device.find("Draft: [draft]")
        device.find("Editor focused")
        device.tap("Append to draft")
        device.find("Draft: [draft!]")
        device.wait_keyboard_visible(False)
        device.tap("Reading note")
        device.wait_keyboard_visible(True)
        device.find("Draft: [draft!]")
    finally:
        device.call("shell", "am", "force-stop", package)
        device.call("shell", "rm", "-f", device.dump)


def verify_autofill_form(
    device: Device, standalone_apk: Path | None, *, contact: bool = False
) -> None:
    activity: str = ACTIVITY
    flag = "xrack-contact-autofill" if contact else "xrack-autofill-form"
    extras: tuple[str, ...] = ("--ez", flag, "true")
    package = (
        "dev.xrack.mobile_contact_autofill" if contact else "dev.xrack.mobile_autofill"
    )
    first_field = "Recipient name" if contact else "Autofill account"
    dataset = "Fill XRack shipping details" if contact else "Fill XRack test form"
    completed = "Shipping details filled" if contact else "Autofill complete"
    if standalone_apk is not None:
        device.call("install", "-r", str(standalone_apk.resolve()))
        activity = f"{package}/dev.xrack.platform.XRackActivity"
        extras = ()
    previous: str = device.call(
        "shell", "settings", "get", "secure", "autofill_service"
    )
    try:
        device.call(
            "shell",
            "settings",
            "put",
            "secure",
            "autofill_service",
            f"{PACKAGE}/.FixtureAutofillService",
        )
        device.call("shell", "am", "start", "-W", "-n", activity, *extras)
        device.tap(first_field)
        if standalone_apk is not None:
            try:
                device.find_label(dataset, timeout=5)
            except AssertionError:
                # Native accessibility can publish the initial tree before the
                # standalone window receives its first presented GPU frame.
                device.tap(first_field)
        device.tap(dataset)
        device.find(completed)
    finally:
        if standalone_apk is not None:
            device.call("shell", "am", "force-stop", package)
        if previous in ("", "null"):
            device.call("shell", "settings", "delete", "secure", "autofill_service")
        else:
            device.call(
                "shell", "settings", "put", "secure", "autofill_service", previous
            )


def verify_screen_privacy(device: Device, standalone_apk: Path | None) -> None:
    activity: str = ACTIVITY
    extras: tuple[str, ...] = ("--ez", "xrack-screen-privacy", "true")
    if standalone_apk is not None:
        device.call("install", "-r", str(standalone_apk.resolve()))
        activity = "dev.xrack.mobile_screen_privacy/dev.xrack.platform.XRackActivity"
        extras = ()

    def visible_at(x: int, y: int) -> bool:
        width, _, data = read_screen_pixels(device)
        start: int = (y * width + x) * 4
        red, green, blue = data[start : start + 3]
        return red > 160 and green < 100 and blue > 150

    try:
        device.call("shell", "am", "start", "-W", "-n", activity, *extras)
        x, y = device.find("Private screen sample")

        def wait_for_pixels(expected: bool) -> None:
            deadline: float = time.monotonic() + 15
            while visible_at(x, y) != expected:
                assert time.monotonic() < deadline, (
                    f"expected private sample visibility {expected}"
                )
                time.sleep(0.25)

        wait_for_pixels(True)
        device.tap("Enable screen privacy")
        device.find("Disable screen privacy")
        wait_for_pixels(False)
        if standalone_apk is None:
            device.tap("Add privacy request")
        device.tap("Disable screen privacy")
        device.find("Enable screen privacy")
        if standalone_apk is None:
            wait_for_pixels(False)
            device.tap("Remove privacy request")
        wait_for_pixels(True)
        if standalone_apk is None:
            device.tap("Secure host window")
            wait_for_pixels(False)
            device.tap("Enable screen privacy")
            device.tap("Disable screen privacy")
            wait_for_pixels(False)
            device.tap("Clear host window security")
            wait_for_pixels(True)
        print("PASS Android screen privacy capture and restoration", flush=True)
    finally:
        if standalone_apk is not None:
            device.call("shell", "am", "force-stop", "dev.xrack.mobile_screen_privacy")


def verify_permission_observation(device: Device) -> None:
    microphone: str = "android.permission.RECORD_AUDIO"
    device.call("shell", "pm", "revoke", PACKAGE, microphone)
    device.call(
        "shell",
        "am",
        "start",
        "-W",
        "-n",
        ACTIVITY,
        "--ez",
        "xrack-permission-observation",
        "true",
    )
    device.find("Observed microphone: Denied")
    process: str = device.call("shell", "pidof", PACKAGE)
    device.tap("Open permission settings")
    device.find("App info")
    device.call("shell", "pm", "grant", PACKAGE, microphone)
    device.call("shell", "input", "keyevent", "KEYCODE_BACK")
    device.find("Observed microphone: Granted")
    assert device.call("shell", "pidof", PACKAGE) == process


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--adb", type=Path, required=True)
    parser.add_argument("--apk", type=Path, required=True)
    parser.add_argument("--serial", required=True)
    parser.add_argument("--restoration", action="store_true")
    parser.add_argument("--file-drop", action="store_true")
    parser.add_argument("--photo-picker", action="store_true")
    parser.add_argument("--barcode-reader", action="store_true")
    parser.add_argument("--barcode-standalone-apk", type=Path)
    parser.add_argument("--barcode-camera", action="store_true")
    parser.add_argument("--barcode-live-fixture", choices=("blank", "code128"))
    parser.add_argument("--native-schedule", action="store_true")
    parser.add_argument("--schedule-standalone-apk", type=Path)
    parser.add_argument("--share-sheet", action="store_true")
    parser.add_argument("--document-picker", action="store_true")
    parser.add_argument("--native-dialogs", action="store_true")
    parser.add_argument("--native-export", action="store_true")
    parser.add_argument("--notebook-export-apk", type=Path)
    parser.add_argument("--local-notifications", action="store_true")
    parser.add_argument("--local-notification-documents", action="store_true")
    parser.add_argument("--notification-settings", action="store_true")
    parser.add_argument("--notification-settings-standalone-apk", type=Path)
    parser.add_argument("--credentials", action="store_true")
    parser.add_argument("--app-links", action="store_true")
    parser.add_argument("--camera", action="store_true")
    parser.add_argument("--photo-library", action="store_true")
    parser.add_argument("--gradle-consumer", action="store_true")
    parser.add_argument("--screen-awake", action="store_true")
    parser.add_argument("--directory-access", action="store_true")
    parser.add_argument("--image-clipboard", action="store_true")
    parser.add_argument("--application-lifecycle", action="store_true")
    parser.add_argument("--voice-capture", action="store_true")
    parser.add_argument(
        "--voice-pcm",
        action="store_true",
        help="Exercise PCM without the FFmpeg voice-note player",
    )
    parser.add_argument("--voice-note-standalone-apk", type=Path)
    parser.add_argument("--web-view", action="store_true")
    parser.add_argument("--visual-values", action="store_true")
    parser.add_argument("--record-models", action="store_true")
    accessibility = parser.add_mutually_exclusive_group()
    accessibility.add_argument("--live-status", action="store_true")
    accessibility.add_argument("--accessibility-ime", action="store_true")
    parser.add_argument("--screen-orientation", action="store_true")
    parser.add_argument("--frame-pacing", action="store_true")
    parser.add_argument("--frame-pacing-standalone-apk", type=Path)
    parser.add_argument("--scroll-motion", action="store_true")
    parser.add_argument("--orientation-standalone-apk", type=Path)
    parser.add_argument("--render-memory-pressure", action="store_true")
    parser.add_argument("--keyboard-form", action="store_true")
    parser.add_argument("--edit-menu", action="store_true")
    parser.add_argument("--keyboard-geometry", action="store_true")
    parser.add_argument("--standalone-keyboard-geometry", action="store_true")
    parser.add_argument("--keyboard-scroll", action="store_true")
    parser.add_argument("--parent-scroll", action="store_true")
    parser.add_argument("--content-size", action="store_true")
    parser.add_argument("--compose-list", action="store_true")
    parser.add_argument("--compose-bindings", action="store_true")
    parser.add_argument("--state-store", action="store_true")
    parser.add_argument("--motion", action="store_true")
    parser.add_argument("--motion-standalone", action="store_true")
    parser.add_argument("--keyboard-scroll-standalone-apk", type=Path)
    parser.add_argument("--autofill-form", action="store_true")
    parser.add_argument("--autofill-standalone-apk", type=Path)
    parser.add_argument("--contact-autofill", action="store_true")
    parser.add_argument("--contact-autofill-standalone-apk", type=Path)
    parser.add_argument("--screen-privacy", action="store_true")
    parser.add_argument("--permission-observation", action="store_true")
    parser.add_argument("--screen-privacy-standalone-apk", type=Path)
    parser.add_argument("--probe-apk", type=Path)
    parser.add_argument("--standalone-directory", action="store_true")
    parser.add_argument("--share-receiver-apk", type=Path)
    args = parser.parse_args()
    if args.share_sheet and args.share_receiver_apk is None:
        parser.error("--share-sheet requires --share-receiver-apk")
    if args.image_clipboard and args.share_receiver_apk is None:
        parser.error("--image-clipboard requires --share-receiver-apk")
    if args.render_memory_pressure and not (
        args.screen_orientation or args.orientation_standalone_apk is not None
    ):
        parser.error("--render-memory-pressure requires an orientation fixture")
    if not args.serial.startswith("emulator-"):
        parser.error("this test requires a dedicated Android emulator")
    device = Device(args.adb, args.serial)
    if args.gradle_consumer:
        verify_gradle_consumer(device, args.apk.resolve(), voice_pcm=args.voice_pcm)
        return
    if args.voice_note_standalone_apk is not None:
        package = "dev.xrack.mobile_voice"
        try:
            device.call("install", "-r", str(args.voice_note_standalone_apk.resolve()))
            verify_voice_note(
                device, package, "dev.xrack.platform.XRackActivity", virtual=False
            )
        finally:
            device.call("shell", "am", "force-stop", package)
            device.call("shell", "rm", "-f", device.dump)
        if not (args.voice_capture or args.voice_pcm):
            return
    if args.compose_bindings:
        device.call("install", "-r", str(args.apk.resolve()))
        verify_compose_bindings(device)
        return
    if args.compose_list:
        device.call("install", "-r", str(args.apk.resolve()))
        verify_compose_list(device)
        return
    if args.state_store:
        device.call("install", "-r", str(args.apk.resolve()))
        verify_state_store(device)
        return
    if args.motion or args.motion_standalone:
        device.call("install", "-r", str(args.apk.resolve()))
        verify_motion_sensors(device, standalone=args.motion_standalone)
        return
    if args.frame_pacing or args.frame_pacing_standalone_apk is not None:
        standalone = args.frame_pacing_standalone_apk
        device.call("install", "-r", str((standalone or args.apk).resolve()))
        try:
            verify_frame_pacing(
                device, standalone is not None, scroll_motion=args.scroll_motion
            )
            if standalone is not None and not args.scroll_motion:
                verify_standalone_frame_submissions(device)
        finally:
            device.call(
                "shell",
                "am",
                "force-stop",
                "dev.xrack.mobile_frame_pacing" if standalone is not None else PACKAGE,
            )
            device.call("shell", "rm", "-f", device.dump)
        return
    if args.screen_orientation or args.orientation_standalone_apk is not None:
        if args.screen_orientation:
            device.call("install", "-r", str(args.apk.resolve()))
            verify_screen_orientation(device, None, args.render_memory_pressure)
        if args.orientation_standalone_apk is not None:
            verify_screen_orientation(
                device, args.orientation_standalone_apk, args.render_memory_pressure
            )
        return
    device.call("install", "-r", str(args.apk.resolve()))
    if (
        args.notification_settings
        or args.notification_settings_standalone_apk is not None
    ):
        try:
            verify_notification_settings(
                device, args.notification_settings_standalone_apk
            )
        finally:
            device.call("shell", "am", "force-stop", PACKAGE)
            if args.notification_settings_standalone_apk is not None:
                device.call(
                    "shell", "am", "force-stop", "dev.xrack.mobile_notifications"
                )
            device.call("shell", "rm", "-f", device.dump)
        return
    if args.native_schedule or args.schedule_standalone_apk is not None:
        if args.native_schedule:
            verify_native_schedule(device, standalone=False)
        if args.schedule_standalone_apk is not None:
            device.call("install", "-r", str(args.schedule_standalone_apk.resolve()))
            verify_native_schedule(device, standalone=True)
        return
    if args.barcode_reader or args.barcode_standalone_apk is not None:
        apk = args.barcode_standalone_apk
        if args.barcode_reader:
            verify_barcode_reader(
                device,
                standalone=False,
                camera=args.barcode_camera,
                live_fixture=args.barcode_live_fixture,
            )
        if apk is not None:
            device.call("install", "-r", str(apk.resolve()))
            verify_barcode_reader(
                device,
                standalone=True,
                camera=args.barcode_camera,
                live_fixture=args.barcode_live_fixture,
            )
        return
    if args.permission_observation:
        try:
            verify_permission_observation(device)
        finally:
            device.call("shell", "am", "force-stop", PACKAGE)
            device.call("shell", "rm", "-f", device.dump)
        return
    if args.screen_privacy or args.screen_privacy_standalone_apk is not None:
        try:
            verify_screen_privacy(device, args.screen_privacy_standalone_apk)
        finally:
            device.call("shell", "am", "force-stop", PACKAGE)
            device.call("shell", "rm", "-f", device.dump)
        return
    if args.autofill_form or args.autofill_standalone_apk is not None:
        try:
            verify_autofill_form(device, args.autofill_standalone_apk)
        finally:
            device.call("shell", "am", "force-stop", PACKAGE)
            device.call("shell", "rm", "-f", device.dump)
        return
    if args.contact_autofill or args.contact_autofill_standalone_apk is not None:
        try:
            if args.contact_autofill:
                verify_autofill_form(device, None, contact=True)
                device.call("shell", "am", "force-stop", PACKAGE)
            if args.contact_autofill_standalone_apk is not None:
                verify_autofill_form(
                    device, args.contact_autofill_standalone_apk, contact=True
                )
        finally:
            device.call("shell", "am", "force-stop", PACKAGE)
            device.call("shell", "rm", "-f", device.dump)
        return
    if args.keyboard_geometry or args.standalone_keyboard_geometry:
        verify_keyboard_geometry(device, standalone=args.standalone_keyboard_geometry)
        return
    if args.parent_scroll:
        verify_parent_scroll(device)
        return
    if args.content_size:
        verify_content_size(device)
        return
    if args.keyboard_scroll or args.keyboard_scroll_standalone_apk is not None:
        verify_keyboard_scroll(device, args.keyboard_scroll_standalone_apk)
        return
    if args.keyboard_form or args.edit_menu:
        try:
            if args.edit_menu:
                verify_edit_menu(device)
            else:
                verify_keyboard_form(device)
        finally:
            device.call("shell", "am", "force-stop", PACKAGE)
            device.call("shell", "rm", "-f", device.dump)
        return
    if args.live_status or args.accessibility_ime:
        if args.probe_apk is None:
            mode = "--accessibility-ime" if args.accessibility_ime else "--live-status"
            parser.error(f"{mode} requires --probe-apk")
        try:
            verify_accessibility(device, args.probe_apk, ime=args.accessibility_ime)
        finally:
            device.call("shell", "am", "force-stop", PACKAGE)
        return
    if args.record_models:
        try:
            verify_record_models(device)
        finally:
            device.call("shell", "am", "force-stop", PACKAGE)
            device.call("shell", "rm", "-f", device.dump)
        return
    if args.visual_values:
        try:
            verify_visual_values(device)
        finally:
            device.call("shell", "am", "force-stop", PACKAGE)
            device.call("shell", "rm", "-f", device.dump)
        return
    if args.web_view:
        try:
            verify_web_view(device)
        finally:
            device.call("shell", "am", "force-stop", PACKAGE)
            device.call("shell", "rm", "-f", device.dump)
        return
    if args.voice_capture or args.voice_pcm:
        try:
            verify_voice_capture(device)
            if args.voice_capture:
                verify_voice_note(
                    device, PACKAGE, ".VoiceCaptureActivity", virtual=True
                )
        finally:
            device.call("shell", "am", "force-stop", PACKAGE)
            device.call("shell", "rm", "-f", device.dump)
        return
    if args.application_lifecycle:
        try:
            verify_application_lifecycle(device)
        finally:
            device.call("shell", "am", "force-stop", PACKAGE)
            device.call("shell", "rm", "-f", device.dump)
        return
    if args.image_clipboard:
        try:
            verify_image_clipboard(device, args.share_receiver_apk)
        finally:
            device.call("shell", "am", "force-stop", PACKAGE)
            device.call("shell", "am", "force-stop", "dev.xrack.share_test")
            device.call("shell", "rm", "-f", device.dump)
        return
    if args.standalone_directory:
        try:
            verify_directory_access(device, standalone=True)
        finally:
            device.call("shell", "am", "force-stop", "dev.xrack.mobile_directory")
            device.call("shell", "rm", "-f", device.dump)
        return
    device.call("shell", "am", "force-stop", PACKAGE)
    if args.native_export or args.notebook_export_apk is not None:
        if args.native_export:
            verify_declarative_export(device, None)
        if args.notebook_export_apk is not None:
            verify_declarative_export(device, args.notebook_export_apk)
        return
    if args.restoration:
        verify_saved_state_after_process_death(device)
        return
    if args.local_notifications or args.local_notification_documents:
        device.call("shell", "pm", "clear", PACKAGE)
        try:
            if args.local_notification_documents:
                verify_notification_document_tasks(device)
            else:
                verify_local_notifications(device)
        finally:
            device.call("shell", "cmd", "statusbar", "collapse")
            device.call("shell", "am", "force-stop", PACKAGE)
            device.call("shell", "rm", "-f", device.dump)
        return
    if (
        args.app_links
        or args.camera
        or args.photo_library
        or args.screen_awake
        or args.directory_access
        or args.credentials
        or args.file_drop
        or args.photo_picker
        or args.share_sheet
        or args.document_picker
        or args.native_dialogs
    ):
        try:
            if args.directory_access:
                verify_directory_access(device)
            elif args.screen_awake:
                verify_screen_awake(device)
            elif args.photo_library:
                verify_photo_library(device)
            elif args.camera:
                verify_camera(device)
            elif args.app_links:
                verify_app_links(device)
            elif args.credentials:
                verify_credentials(device)
            elif args.document_picker:
                verify_document_picker(device)
            elif args.native_dialogs:
                verify_native_dialogs(device)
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
