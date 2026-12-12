"""Open, replace and reopen an original document on an Android device."""

import argparse
from pathlib import Path
from tempfile import TemporaryDirectory
from uuid import uuid4
from xml.etree import ElementTree

from examples.android.uiautomator import Device

ORIGINAL = "Original text from the external file provider"
REPLACEMENT = "Saved entry"


def verify(device: Device, activity: str) -> None:
    package = activity.split("/", maxsplit=1)[0]
    filename = f"xrack-original-{uuid4().hex[:10]}.txt"
    remote = f"/sdcard/Download/{filename}"

    def launch() -> None:
        device.call("shell", "am", "start", "-W", "-n", activity)

    def reopen() -> None:
        pid = device.call("shell", "pidof", package)
        device.call("shell", "am", "force-stop", package)
        launch()
        assert device.call("shell", "pidof", package) != pid

    def select_file(action: str) -> None:
        device.tap(action)
        device.tap("Show roots")
        device.tap("Downloads")
        device.tap(filename)

    with TemporaryDirectory(prefix="xrack-original-") as directory:
        fixture = Path(directory) / filename
        fixture.write_text(ORIGINAL, encoding="utf-8")
        device.call("push", str(fixture), remote)
    try:
        device.call("shell", "am", "force-stop", package)
        launch()
        device.tap("Forget document")
        device.find("Document forgotten")
        device.tap("Open original")
        device.find("Show roots")
        device.call("shell", "input", "keyevent", "KEYCODE_BACK")
        device.find("Selection canceled")
        device.find("No document open")

        select_file("Open original")
        device.find("Opened original")
        device.find(ORIGINAL)
        device.tap("Clear draft")
        device.tap("Document text")
        device.call("shell", "input", "text", "Saved%sentry")
        device.find(REPLACEMENT)
        device.call("shell", "input", "keyevent", "KEYCODE_BACK")
        device.tap("Save original")
        device.find("Document saved")
        assert device.call("shell", "cat", remote) == REPLACEMENT

        reopen()
        device.tap("Restore document")
        device.find("Document restored")
        device.find(REPLACEMENT)
        select_file("Open read-only")
        device.find("Opened read-only")
        reopen()
        device.tap("Restore document")
        device.find("Document restored")
        device.find_label(REPLACEMENT, require_enabled=False)
        device.find_label("Save original", require_enabled=False)
        nodes = ElementTree.fromstring(device.call("exec-out", "cat", device.dump))
        save = next(
            node
            for node in nodes.iter("node")
            if "Save original" in (node.get("text"), node.get("content-desc"))
        )
        assert save.get("enabled") == "false", "the read-only handle enabled saving"
        device.tap("Forget document")
        device.find("Document forgotten")
        device.tap("Restore document")
        device.find("No saved document")
        assert device.call("shell", "cat", remote) == REPLACEMENT
        print(
            f"PASS {package}: replaced the original and restored its bookmark across process restarts",
            flush=True,
        )
    finally:
        device.call("shell", "am", "force-stop", package)
        device.call("shell", "rm", "-f", remote, device.dump)


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--adb", type=Path, required=True)
    parser.add_argument("--serial", required=True)
    parser.add_argument("--apk", type=Path, required=True)
    parser.add_argument("--embedded-apk", type=Path, required=True)
    args = parser.parse_args()
    device = Device(args.adb, args.serial)
    device.call("install", "-r", str(args.apk.resolve()))
    device.call("install", "-r", str(args.embedded_apk.resolve()))
    verify(device, "dev.xrack.mobile_document_editor/dev.xrack.platform.XRackActivity")
    verify(device, "dev.xrack.sdk.consumer/.OpenDocumentActivity")


if __name__ == "__main__":
    main()
