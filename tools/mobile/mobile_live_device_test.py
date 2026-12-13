"""Exercise a generated live profile on one dedicated emulator or Simulator."""

import argparse
import os
from pathlib import Path
import shutil
import tempfile

from build_loop import RunError
from live_bundle import bundle
from run_app import Android, Apple, tool
from examples.android.uiautomator import Device
from examples.ios.hardware_keyboard_test import Simulator


def exercise(args: argparse.Namespace, package: Path, entry: Path) -> None:
    original = args.source.read_text()
    artifacts = Path(os.environ["TEST_UNDECLARED_OUTPUTS_DIR"])

    def compile_ui(text: str) -> Path:
        entry.write_text(text)
        archive = package.with_suffix(".tar")
        bundle(args.compiler, entry, [], [], archive)
        return archive

    compile_ui(original)
    android = args.serial is not None
    runner: Android | Apple
    if android:
        runner = Android(tool(args.adb), tool(args.aapt2), args.serial)
    else:
        runner = Apple(args.udid, False, True)
    runner.install(package, None, live=True)
    live = runner.live
    assert live is not None
    if android:
        phone = Device(Path(tool(args.adb)), args.serial)
        phone.tap("Edit profile")
        phone.wait_keyboard_visible(True)
        phone.call("shell", "input", "keycombination", "KEYCODE_CTRL_LEFT", "KEYCODE_A")
        phone.call("shell", "input", "text", "123")
        phone.find("123")
    else:
        ios = Simulator(args)
        ios.bundle = live.app_id
        ios.idb("connect", ios.udid)
        ios.tap("Edit profile")
        ios.wait(
            "keyboard or input tutorial",
            lambda rows: (
                ios.has(rows, "Continue")
                or any("KeyboardKey" in row.get("traits", []) for row in rows)
            ),
        )
        if ios.has(ios.tree(), "Continue"):
            ios.tap("Continue")
        ios.keyboard(True)
        ios.key(4, command=True)  # Select any value saved by an earlier run.
        for key in (30, 31, 32):
            ios.key(key)
        ios.value("Display name", "123")

    def pid() -> str:
        if android:
            return phone.call("shell", "pidof", live.app_id)
        processes = ios.simctl("spawn", ios.udid, "launchctl", "list")
        return next(
            line.split()[0]
            for line in processes.splitlines()
            if live.app_id + "[" in line
        )

    def verify_editor(action: str) -> None:
        if android:
            phone.find(action)
            phone.find("123")
            phone.wait_keyboard_visible(True)
        else:
            ios.label(action)
            ios.value("Display name", "123")
            ios.keyboard(True)

    process = pid()
    assert process.isdecimal()
    runner.capture(artifacts / "before.png")
    try:
        live.reload(
            compile_ui(
                original.replace(
                    "callback persist(", "callback new-api(); callback persist("
                )
            )
        )
    except RunError as error:
        assert "public interface" in str(error), str(error)
    else:
        raise AssertionError("Accepted incompatible host callbacks")
    verify_editor("Save")
    assert pid() == process
    for caption in ("Apply", "Store"):
        live.reload(compile_ui(original.replace('"Save"', f'"{caption}"')))
        verify_editor(caption)
        assert pid() == process
    runner.capture(artifacts / "updated.png")
    # Continue typing without refocusing and run the original Rust persistence callback.
    if android:
        phone.call("shell", "input", "text", "4")
        phone.find("1234")
        phone.tap("Store")
        phone.find("Profile saved")
        phone.find("1234")
    else:
        ios.key(33)
        ios.value("Display name", "1234")
        ios.tap("Store")
        ios.label("Profile saved")
        ios.label("1234")
    assert pid() == process
    runner.capture(artifacts / "saved.png")
    print(
        f"PASS {live.app_id} stayed in PID {process} through rejection, two reloads and Save"
    )


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--compiler", type=Path, required=True)
    parser.add_argument("--source", type=Path, required=True)
    parser.add_argument("--adb", required=True)
    parser.add_argument("--aapt2", required=True)
    parser.add_argument("--package", type=Path, required=True)
    device = parser.add_mutually_exclusive_group(required=True)
    device.add_argument("--serial")
    device.add_argument("--udid")
    parser.add_argument("--idb-python")
    parser.add_argument("--idb-companion", type=Path)
    parser.add_argument("--idb-site-packages", type=Path)
    args = parser.parse_args()
    if args.serial and not args.serial.startswith("emulator-"):
        parser.error("Use a dedicated emulator for the live app test")
    if args.udid and not (args.idb_python and args.idb_companion):
        parser.error("iOS requires --idb-python and --idb-companion")
    with tempfile.TemporaryDirectory() as tmp:
        package = Path(tmp) / args.package.name
        shutil.copyfile(args.package, package)
        exercise(args, package, Path(tmp) / "main.xr")


if __name__ == "__main__":
    main()
