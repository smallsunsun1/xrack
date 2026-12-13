"""Drive the profile starter's simulator IPA on a clean iPhone."""

import argparse
import plistlib
import tempfile
from pathlib import Path
from zipfile import ZipFile

from examples.ios.hardware_keyboard_test import Simulator


def verify(ui: Simulator) -> None:
    ui.launch("On this device")
    ui.label("Your profile")
    ui.tap("Edit profile")
    ui.initial_keyboard()
    for key in (30, 31, 32):
        ui.key(key)
    ui.value("Display name", "123")
    try:
        ui.ui("rotate", "LANDSCAPE_LEFT")
        ui.wait(
            "landscape profile",
            lambda rows: any(
                row.get("type") == "Application"
                and row["frame"]["width"] > row["frame"]["height"]
                for row in rows
            ),
        )
        ui.keyboard(True)
        ui.value("Display name", "123")
        ui.tap("Save")
        ui.label("Profile saved")
    finally:
        ui.ui("rotate", "PORTRAIT")
    ui.launch("On this device")
    ui.label("123")
    ui.tap("Edit profile")
    ui.keyboard(True)
    ui.key(33)
    ui.value("Display name", "1234")
    ui.tap("Back")
    ui.tap("Keep editing")
    ui.value("Display name", "1234")
    ui.tap("Back")
    ui.tap("Discard")
    ui.label("Edit profile")
    ui.label("123")


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--ipa", type=Path, required=True)
    parser.add_argument("--udid", required=True)
    parser.add_argument("--idb-python", required=True)
    parser.add_argument("--idb-companion", type=Path, required=True)
    parser.add_argument("--idb-site-packages", type=Path)
    args = parser.parse_args()
    ui = Simulator(args)
    with ZipFile(args.ipa) as archive:
        (manifest,) = [
            name
            for name in archive.namelist()
            if name.startswith("Payload/")
            and name.count("/") == 2
            and name.endswith(".app/Info.plist")
        ]
        app_id: str = plistlib.loads(archive.read(manifest))["CFBundleIdentifier"]
    if ui.simctl("get_app_container", ui.udid, app_id, "data", check=False):
        parser.error("Use a dedicated simulator without an existing installation.")
    with tempfile.TemporaryDirectory() as folder:
        ui.install(args.ipa.resolve(), Path(folder))
        try:
            verify(ui)
            print(
                "PASS landscape keyboard, save, cold launch, keep editing and discard"
            )
        except Exception:
            ui.evidence()
            raise


if __name__ == "__main__":
    main()
