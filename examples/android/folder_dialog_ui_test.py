"""Exercise the declarative folder picker through Android's document UI."""

from __future__ import annotations

import argparse
import tempfile
from pathlib import Path

from examples.android.uiautomator import Device


PACKAGE = "dev.xrack.folder_dialog"
PICKER = "dev.xrack.platform.XRackActivity"


def tap_then_wait(device: Device, button: str, result: str) -> None:
    device.tap(button)
    try:
        device.find_label(result, timeout=5, require_enabled=False)
    except AssertionError:
        # The window can still be animating when the control enters the accessibility tree.
        label, (x, y) = device.find_label(button, result, require_enabled=False)
        if label.casefold() == button.casefold():
            device.call("shell", "input", "tap", str(x), str(y))
            device.find_label(result, require_enabled=False)


def open_picker(device: Device, button: str) -> None:
    model = device.call("shell", "getprop", "ro.product.model")
    tap_then_wait(device, button, model)


def choose_folder(device: Device, source: str, name: str) -> None:
    # The breadcrumb text can be disabled while its parent still handles taps.
    device.tap("Documents", require_enabled=False)
    device.tap(source)
    device.tap(name)
    device.tap("Use this folder")
    device.tap("Allow")


def imported_contents(device: Device) -> list[str]:
    files = device.call(
        "shell", "run-as", PACKAGE, "find", "cache", "-name", "summary.txt"
    )
    return sorted(
        device.call("shell", "run-as", PACKAGE, "cat", path)
        for path in files.splitlines()
    )


def exercise(device: Device, apk: Path, staging: Path) -> None:
    remote = f"/sdcard/Documents/{staging.name}"
    names = {"Pump": "Pump reading – 巡检通过", "Valve": "Valve reading – 检查通过"}
    device.call("install", "-r", str(apk))
    device.call("shell", "am", "force-stop", PACKAGE)
    device.call("shell", "mkdir", "-p", remote)
    try:
        for name, content in names.items():
            directory = f"{remote}/{name}"
            device.call(
                "shell", "mkdir", "-p", f"{directory}/reports", f"{directory}/empty"
            )
            file = staging / f"{name}.txt"
            file.write_text(content, encoding="utf-8")
            device.call("push", str(file), f"{directory}/reports/summary.txt")
        device.call(
            "shell",
            "am",
            "start",
            "-W",
            "-f",
            "0x10008000",
            "-n",
            f"{PACKAGE}/{PICKER}",
        )
        open_picker(device, "Import one folder")
        device.call("shell", "input", "keyevent", "KEYCODE_BACK")
        device.find("Folder selection canceled")

        open_picker(device, "Import one folder")
        choose_folder(device, staging.name, "Pump")
        device.find("Imported 1")
        before = imported_contents(device)
        assert names["Pump"] in before, before
        empty = device.call(
            "shell", "run-as", PACKAGE, "find", "cache", "-type", "d", "-name", "empty"
        )
        assert any(path.endswith("/Pump/empty") for path in empty.splitlines()), empty

        open_picker(device, "Import folders")
        choose_folder(device, staging.name, "Valve")
        device.tap("Cancel")
        device.find("Folder selection canceled")
        assert imported_contents(device) == before

        open_picker(device, "Import folders")
        choose_folder(device, staging.name, "Valve")
        open_picker(device, "Add another folder")
        choose_folder(device, staging.name, "Pump")
        tap_then_wait(device, "Import selected folders", "Imported 2")
        assert imported_contents(device) == sorted([*before, *names.values()])
    finally:
        device.call("shell", "rm", "-r", remote)


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--adb", type=Path, required=True)
    parser.add_argument("--serial", required=True)
    parser.add_argument("--apk", type=Path, required=True)
    args = parser.parse_args()
    with tempfile.TemporaryDirectory(prefix="xrack-folders-") as temporary:
        exercise(Device(args.adb, args.serial), args.apk, Path(temporary))


if __name__ == "__main__":
    main()
