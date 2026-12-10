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


def verify_gradle_consumer(device: Device, apk: Path) -> None:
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
        device.call("shell", "am", "start", "-W", "-n", f"{package}/.MainActivity")
        device.find("Native Kotlin host")
        device.find("XRack SDK Canvas")
        device.find("Count: 10")
        device.tap("Increment")
        device.find("Count: 11")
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


def wait_for_stopped_activity(device: Device, target: str) -> None:
    deadline = time.monotonic() + 15
    while time.monotonic() < deadline:
        activities = device.call("shell", "dumpsys", "activity", "activities")
        if any(
            target in record and re.search(r"\bstate=STOPPED\b", record)
            for record in re.split(r"\* Hist +#", activities)[1:]
        ):
            return
        time.sleep(0.2)
    raise AssertionError(f"{target} did not reach Android's stopped state.")


def verify_application_lifecycle(device: Device) -> None:
    target = f"{PACKAGE}/.ApplicationLifecycleActivity"
    device.call("shell", "am", "force-stop", PACKAGE)
    device.call("shell", "am", "start", "-W", "-n", target)
    device.find("Lifecycle: Active")
    device.find("Activations: 1")
    device.find("Waiting for background")
    device.tap("Check current state")
    device.find("Initial state: Active")

    device.tap("Open native dialog")
    device.find("Native dialog")
    device.tap("Close dialog")
    device.find("Observed inactive")
    device.find("Activations: 2")
    device.find("Waiting for background")

    device.call("shell", "input", "keyevent", "KEYCODE_HOME")
    wait_for_stopped_activity(device, target)

    device.call(
        "shell", "am", "start", "-W", "--activity-reorder-to-front", "-n", target
    )
    device.find("Lifecycle: Active")
    device.find("Activations: 3")
    device.find("Observed background")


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
    )
    device.tap("Start microphone")
    device.find("Receiving PCM")
    device.tap("Start local loopback")
    device.find("Playing PCM")
    device.tap("Stop microphone")
    device.find("Stopped")
    device.find("Playback stopped")

    device.tap("Start microphone")
    device.find("Receiving PCM")
    device.tap("Start local loopback")
    device.find("Playing PCM")
    device.call("shell", "input", "keyevent", "KEYCODE_HOME")
    wait_for_stopped_activity(device, target)
    device.call(
        "shell", "am", "start", "-W", "--activity-reorder-to-front", "-n", target
    )
    device.find("Start microphone")
    device.find("Playback stopped")


def verify_web_view(device: Device) -> None:
    pages = Path(__file__).parent.parent / "verification/web_view"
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
    device.tap("Second: 0")
    device.find("Second: 1")
    device.tap("Apply typed edits")
    device.find("Typed edits applied")
    device.find("Second updated: 1")
    device.find("Third: 0")
    device.tap("Replace entire model")
    device.find("Old row key rejected")
    device.find("Fresh row: 0")


def verify_accessibility(device: Device, probe: Path, *, ime: bool) -> None:
    if ime:
        launch = (ACTIVITY, "--ez", "xrack-accessibility-ime", "true")
        scenario = "embedded-accessibility-ime"
        expected = "PASS accessibility embedded SDK commits marked text before accessibility click"
    else:
        launch = (f"{PACKAGE}/.LiveStatusActivity",)
        scenario = "embedded-live-status"
        expected = "PASS accessibility embedded SDK live region"
    device.call("install", "-r", "-t", str(probe.resolve()))
    try:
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
        assert expected in result, result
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
    for run in range(1, 4):
        if run == 3:
            device.call("shell", "input", "keyevent", "KEYCODE_HOME")
            activate()
        previous_sample = read_frame_pacing_sample(device, run, previous_sample)
        frame_count = int(previous_sample.removeprefix(f"Frame sample {run}: "))
        assert 20 <= frame_count <= 240, previous_sample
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
    assert len(starts) == 3, starts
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
        start: int = header + (y * width + x) * 4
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
    parser.add_argument("--share-sheet", action="store_true")
    parser.add_argument("--document-picker", action="store_true")
    parser.add_argument("--native-dialogs", action="store_true")
    parser.add_argument("--native-export", action="store_true")
    parser.add_argument("--notebook-export-apk", type=Path)
    parser.add_argument("--local-notifications", action="store_true")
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
        verify_gradle_consumer(device, args.apk.resolve())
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
    if args.keyboard_form:
        try:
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
    if args.voice_capture:
        try:
            verify_voice_capture(device)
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
    if args.local_notifications:
        device.call("shell", "pm", "clear", PACKAGE)
        try:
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
