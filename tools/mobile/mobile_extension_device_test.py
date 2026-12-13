"""Exercise a native button, repeated page visits and hidden anchors in both SDKs."""

import argparse
from collections.abc import Callable
import json
import os
from pathlib import Path
import subprocess
import tempfile
from uuid import uuid4

from examples.android.uiautomator import Device
from examples.ios.hardware_keyboard_test import Simulator
from run_app import Apple, tool, wait_for_android

APP = "dev.xrack.extensions"
BUTTON = "Open same order"


def exercise(
    tap: Callable[[str], object],
    label: Callable[[str], object],
    hidden: Callable[[], None],
    edit: Callable[[str], None],
    capture: Callable[[], None],
) -> None:
    label("Order 57")
    label(BUTTON)
    edit("1")
    label("Draft: 1")
    tap(BUTTON)
    label("Visit 1  /  Depth 2")
    edit("2")
    label("Draft: 2")
    tap("Open order 81")
    label("Order 81")
    tap("Previous visit")
    label("Visit 1  /  Depth 2")
    label("Draft: 2")
    tap("Toggle native button")
    hidden()
    tap("Toggle native button")
    label(BUTTON)
    tap(BUTTON)
    label("Visit 3  /  Depth 3")
    capture()
    tap("Previous visit")
    tap("Previous visit")
    label("Visit 0  /  Depth 1")
    label("Draft: 1")


def exercise_clip(
    tap: Callable[[str], object],
    label: Callable[[str], object],
    hidden: Callable[[], None],
    capture: Callable[[], None],
) -> None:
    label("Native 0 / Behind 0")
    label(BUTTON)
    capture()
    # The full native button extends across the center of Behind. This tap
    # only reaches XRack if hit testing respects the parent's clip.
    tap("Behind")
    label("Native 0 / Behind 1")
    tap(BUTTON)
    label("Native 1 / Behind 1")
    tap("Move anchor")
    tap(BUTTON)
    label("Native 2 / Behind 1")
    tap("Change enabled")
    hidden()
    tap("Change enabled")
    label(BUTTON)
    tap("Release native view")
    hidden()
    tap("Move anchor")
    hidden()
    print("PASS native clip, hit testing, disabled state and removal")


def android(args: argparse.Namespace, screenshot: Path) -> None:
    phone = Device(Path(tool(args.adb)), args.serial)
    wait_for_android(phone.call, args.serial)
    phone.call("install", "-r", str(args.package.resolve()), timeout=120)

    def launch(*extras: str) -> None:
        result = phone.call(
            "shell", "am", "start", "-W", "-n", f"{APP}/.OrdersActivity", *extras
        )
        assert "Status: ok" in result, result

    def hidden() -> None:
        try:
            phone.find_label(BUTTON, timeout=2)
        except AssertionError:
            return
        raise AssertionError("Hidden anchor still accepts input")

    def capture(file: Path = screenshot) -> None:
        file.write_bytes(
            subprocess.check_output(
                [str(phone.adb), "-s", args.serial, "exec-out", "screencap", "-p"]
            )
        )

    def edit(value: str) -> None:
        phone.tap("Private draft")
        phone.wait_keyboard_visible(True)
        phone.call("shell", "input", "text", value)
        phone.call("shell", "input", "keyevent", "KEYCODE_BACK")
        phone.wait_keyboard_visible(False)

    try:
        phone.call("shell", "am", "force-stop", APP)
        launch("--ez", "verify", "true")
        exercise(phone.tap, phone.find, hidden, edit, capture)
        event = ("--es", "xrack_id", uuid4().hex, "--es", "xrack_route", "orders/92")
        launch(*event)
        phone.find("Order 92")
        phone.call("shell", "am", "force-stop", APP)
        launch(*event)
        phone.find("Visit 0  /  Depth 1")
        phone.find("Order 57")
        print("PASS duplicate Android delivery ignored after restart")
        phone.call("shell", "am", "force-stop", APP)
        refresh = str(uuid4().int % 100000000)
        launch("--ez", "refresh", "true", "--ei", "refresh-id", refresh)
        # The system might already have run this one-off job.
        phone.call(
            "shell", "cmd", "jobscheduler", "run", "-f", APP, refresh, "||", "true"
        )
        phone.find("Order 42")
        phone.find("Visit 1  /  Depth 2")
        print("PASS job delivery without returning to the Home screen")
        phone.call("shell", "am", "force-stop", APP)
        launch("--ez", "clip-probe", "true")
        exercise_clip(
            phone.tap,
            phone.find,
            hidden,
            lambda: capture(screenshot.with_name("clipped.png")),
        )
    finally:
        phone.call("shell", "am", "force-stop", APP)
        phone.call("shell", "rm", "-f", phone.dump)


def ios(args: argparse.Namespace, screenshot: Path) -> None:
    device = Simulator(args)
    with tempfile.TemporaryDirectory() as directory:
        device.install(args.package.resolve(), Path(directory))
    assert device.bundle == APP

    def edit(value: str) -> None:
        device.tap("Private draft")
        rows = device.wait(
            "keyboard or input tutorial",
            lambda tree: (
                device.has(tree, "Continue")
                or any("KeyboardKey" in (row.get("traits") or []) for row in tree)
            ),
        )
        if device.has(rows, "Continue"):
            device.tap("Continue")
        device.keyboard(True)
        device.key(29 + int(value))

    def notify(event: str, order: str) -> None:
        payload = {
            "aps": {"alert": {"title": "Order update", "body": "Open order"}},
            "xrack_id": event,
            "xrack_route": f"orders/{order}",
        }
        subprocess.run(
            ["xcrun", "simctl", "push", device.udid, APP, "-"],
            input=json.dumps(payload),
            text=True,
            timeout=30,
            check=True,
        )

    try:
        device.launch(BUTTON, "--verify")
        exercise(
            device.tap,
            device.label,
            lambda: device.label(BUTTON, present=False),
            edit,
            lambda: Apple(device.udid, False, True).capture(screenshot),
        )
        event = uuid4().hex
        notify(event, "92")
        device.label("Order 92")
        notify(event, "92")
        notify(uuid4().hex, "29")
        device.label("Order 29")
        device.label("Visit 5  /  Depth 3")
        print("PASS simulated foreground notifications and replay suppression")
        device.launch(BUTTON, "--clip-probe")
        exercise_clip(
            device.tap,
            device.label,
            lambda: device.label(BUTTON, present=False),
            lambda: Apple(device.udid, False, True).capture(
                screenshot.with_name("clipped.png")
            ),
        )
    finally:
        device.simctl("terminate", device.udid, APP, check=False)


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--package", type=Path, required=True)
    parser.add_argument("--adb", required=True)
    platform = parser.add_mutually_exclusive_group(required=True)
    platform.add_argument("--serial")
    platform.add_argument("--udid")
    parser.add_argument("--idb-python")
    parser.add_argument("--idb-companion", type=Path)
    parser.add_argument("--idb-site-packages", type=Path)
    args = parser.parse_args()
    if args.serial and not args.serial.startswith("emulator-"):
        parser.error("Use a dedicated emulator")
    if args.udid and not (args.idb_python and args.idb_companion):
        parser.error("Provide --idb-python and --idb-companion for Simulator")
    output = Path(os.environ["TEST_UNDECLARED_OUTPUTS_DIR"])
    (android if args.serial else ios)(args, output / "orders.png")


if __name__ == "__main__":
    main()
