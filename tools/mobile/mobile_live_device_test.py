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
        ios.initial_keyboard()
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
    for before, after, expected in (
        (
            "callback persist(",
            "callback new-api(); callback persist(",
            "callback new-api",
        ),
        (
            "in property <ColorScheme> scheme:",
            "out property <ColorScheme> scheme:",
            "property scheme",
        ),
    ):
        assert before in original
        try:
            live.reload(compile_ui(original.replace(before, after)))
        except RunError as error:
            assert expected in str(error), str(error)
        else:
            raise AssertionError(f"Accepted an incompatible change to {expected}")
        verify_editor("Save")
        assert pid() == process
    for caption in ("Apply", "Store"):
        # The two new properties and second window were absent from the
        # installed Rust facade. Exercise a global binding with the IME open.
        extended = (
            original.replace(
                "export global ProfileTheme {",
                f'export global ProfileTheme {{ in property <string> action: "{caption}";',
            )
            .replace(
                "callback persist(",
                "out property <string> save-title <- ProfileTheme.action; callback persist(",
            )
            .replace('text: "Save";', "text <- root.save-title;")
            + f"\nexport component Other inherits Window {{ callback on-{caption.lower()}(); }}\n"
        )
        live.reload(compile_ui(extended))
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

    # Simulate an independent editor in this disposable Live app's sandbox.
    # Publish between UI actions so no test depends on scheduling a race.
    filename = "profile/name".encode().hex() + ".state"

    def replace_from_other_editor(value: str | None) -> None:
        if android:
            path = f"files/xrack-state/{filename}"
            if value is None:
                live.android(f"rm {path}")
            else:
                assert value.isdecimal()
                live.android(
                    f"printf %s {value} > {path}.next && mv {path}.next {path}"
                )
        else:
            assert live.cache is not None
            file = (
                live.cache.parent.parent
                / "Application Support"
                / "xrack-state"
                / filename
            )
            if value is None:
                file.unlink()
            else:
                temporary = file.with_suffix(".next")
                temporary.write_text(value, encoding="utf-8")
                temporary.replace(file)

    def stored_name() -> str:
        if android:
            return live.android(f"cat files/xrack-state/{filename}")
        assert live.cache is not None
        return (
            live.cache.parent.parent / "Application Support" / "xrack-state" / filename
        ).read_text(encoding="utf-8")

    def tap(text: str) -> None:
        if android:
            phone.tap(text)
        else:
            ios.tap(text)

    def label(text: str) -> None:
        if android:
            phone.find(text)
        else:
            ios.label(text)

    def edit_name(value: str) -> None:
        tap("Edit profile")
        if android:
            phone.wait_keyboard_visible(True)
            phone.call(
                "shell", "input", "keycombination", "KEYCODE_CTRL_LEFT", "KEYCODE_A"
            )
            phone.call("shell", "input", "text", value)
            phone.find(value)
        else:
            ios.keyboard(True)
            ios.key(4, command=True)
            for digit in value:
                ios.key(39 if digit == "0" else 29 + int(digit))
            ios.value("Display name", value)

    assert stored_name() == "1234"
    edit_name("2222")
    replace_from_other_editor("3333")
    tap("Store")
    label("Profile changed elsewhere")
    label("Your draft: 2222")
    label("On device: 3333")
    assert stored_name() == "3333"
    runner.capture(artifacts / "conflict.png")
    replace_from_other_editor("4444")
    tap("Keep mine")
    label("On device: 4444")
    label("Your draft: 2222")
    assert stored_name() == "4444"
    tap("Use device")
    label("4444")
    assert stored_name() == "4444"
    edit_name("5555")
    replace_from_other_editor(None)
    tap("Store")
    label("Profile deleted on device")
    label("Your draft: 5555")
    runner.capture(artifacts / "deleted.png")
    tap("Keep mine")
    label("Profile saved")
    label("5555")
    assert stored_name() == "5555"
    assert pid() == process
    print(
        f"PASS {live.app_id} preserved the draft through two conflicts and a deletion"
    )

    # Restart with the accepted on-device bundle, without staging another
    # initial generation. A rejected change must not replace that bundle.
    try:
        live.reload(
            compile_ui(
                original.replace(
                    "in property <bool> busy:", "out property <bool> busy:"
                )
            )
        )
    except RunError as error:
        assert "property busy" in str(error), str(error)
    else:
        raise AssertionError("Accepted a read-only property in place of a Rust setter")
    if android:
        phone.call("shell", "am", "force-stop", live.app_id)
        phone.call(
            "shell",
            "am",
            "start",
            "-W",
            "-n",
            f"{live.app_id}/dev.xrack.platform.XRackActivity",
        )
    else:
        ios.simctl("terminate", ios.udid, live.app_id)
        ios.simctl("launch", ios.udid, live.app_id)
    label("5555")
    restarted = pid()
    assert restarted.isdecimal() and restarted != process, (process, restarted)
    tap("Edit profile")
    label("Store")
    runner.capture(artifacts / "after-restart.png")
    live.reload(compile_ui(original))
    label("Save")
    if android:
        phone.find("5555")
    else:
        ios.value("Display name", "5555")
    assert pid() == restarted
    print(
        f"PASS accepted generation survived restart {process} -> {restarted} and removal of the extra properties"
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
