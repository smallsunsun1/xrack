"""Verify draft recovery across process termination on a fresh iOS simulator."""

import argparse
import tempfile
from pathlib import Path

from examples.ios.hardware_keyboard_test import Simulator


def verify(ui: Simulator) -> None:
    ui.launch("New draft")
    ui.tap("Draft")
    for key in (30, 31, 32):
        ui.key(key)
    ui.value("Draft", "123")
    ui.label("Recovery copy saved")
    ui.label("Unsaved changes")
    ui.launch("Unsaved edits recovered")
    ui.value("Draft", "123")
    ui.tap("Save draft")
    ui.label("Draft saved")
    ui.launch("Draft restored")
    ui.value("Draft", "123")
    print("PASS recovery and explicit save", flush=True)

    ui.tap("Draft")
    ui.key(33)
    ui.value("Draft", "1234")
    ui.label("Recovery copy saved")
    ui.launch("Unsaved edits recovered")
    ui.value("Draft", "1234")
    try:
        ui.ui("rotate", "LANDSCAPE_LEFT")
        ui.wait(
            "landscape notebook",
            lambda rows: any(
                row.get("type") == "Application"
                and row["frame"]["width"] > row["frame"]["height"]
                for row in rows
            ),
        )
        ui.tap("Draft")
        ui.keyboard(True)
        ui.label("Unsaved edits recovered")
        if abs(ui.frame("Save draft")["y"] - ui.frame("Discard edits")["y"]) > 1:
            raise AssertionError("The landscape toolbar did not fit on one line")
        ui.tap("Discard edits")
        ui.label("Edits discarded")
    finally:
        ui.ui("rotate", "PORTRAIT")
    ui.launch("Draft restored")
    ui.value("Draft", "123")
    print("PASS discard restored the last explicit save across relaunch", flush=True)

    data = Path(ui.simctl("get_app_container", ui.udid, ui.bundle, "data"))
    draft = data / "Library/Application Support/notebook/draft.txt"
    if draft.read_bytes() != b"123":
        raise AssertionError("The saved file does not match the editor")
    ui.simctl("terminate", ui.udid, ui.bundle)
    # Make the test's own document unreadable, then repair it while the app is open.
    try:
        draft.write_bytes(bytes([255]))
        ui.launch("Retry loading")
        ui.tap("Draft")
        ui.key(30)
        ui.label("Unsaved changes", present=False)
        if draft.read_bytes() != bytes([255]):
            raise AssertionError("The app replaced an unreadable document")
    finally:
        draft.write_bytes(b"123")
    ui.tap("Retry loading")
    ui.label("Draft restored")
    ui.value("Draft", "123")
    print("PASS retry after restoring access to the saved file", flush=True)


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--ipa", type=Path, required=True)
    parser.add_argument("--udid", required=True)
    parser.add_argument("--idb-python", required=True)
    parser.add_argument("--idb-companion", type=Path, required=True)
    parser.add_argument("--idb-site-packages", type=Path)
    args = parser.parse_args()
    ui = Simulator(args)
    if ui.simctl(
        "get_app_container", ui.udid, "dev.xrack.mobile-notebook", "data", check=False
    ):
        parser.error(
            "Use a dedicated simulator without an existing Notebook installation."
        )
    with tempfile.TemporaryDirectory() as tmp:
        ui.install(args.ipa.resolve(), Path(tmp))
        try:
            verify(ui)
        except Exception:
            ui.evidence()
            raise


if __name__ == "__main__":
    main()
