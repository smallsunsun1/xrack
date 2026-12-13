"""Check native URL resolution with both versions of the Orders app installed."""

import argparse
from concurrent.futures import ThreadPoolExecutor
import os
from pathlib import Path
import shlex
import shutil
import struct
import subprocess
import tempfile
import time

from examples.android.uiautomator import Device
from examples.ios.hardware_keyboard_test import Simulator
from run_app import Android, Apple, tool, wait_for_android


def verify(args: argparse.Namespace, root: Path) -> None:
    android = bool(args.serial)
    output = Path(os.environ["TEST_UNDECLARED_OUTPUTS_DIR"])
    runner: Android | Apple
    if android:
        phone = Device(Path(tool(args.adb)), args.serial)
        wait_for_android(phone.call, args.serial)
        runner = Android(tool(args.adb), tool(args.aapt2), args.serial)
        package = "dev.xrack.quick_actions"
    else:
        simulator = Simulator(args)
        simulator.simctl("bootstatus", simulator.udid, "-b")
        simulator.idb("connect", simulator.udid)
        runner = Apple(args.udid, False, True)
        package = "dev.xrack.quick-actions"

    def stop(identifier: str) -> None:
        if android:
            phone.call("shell", "am", "force-stop", identifier)
        else:
            simulator.simctl("terminate", simulator.udid, identifier, check=False)

    def process(identifier: str) -> str:
        if android:
            return phone.call("shell", "pidof", identifier)
        listing = simulator.simctl("spawn", simulator.udid, "launchctl", "list")
        return next(
            line.split()[0] for line in listing.splitlines() if identifier + "[" in line
        )

    def label(value: str) -> None:
        if android:
            phone.find(value)
        else:
            simulator.label(value)

    def tap(value: str) -> None:
        if android:
            phone.tap(value)
        else:
            simulator.tap(value)

    def system_back(*, from_related: bool = False) -> None:
        if (
            android
            and from_related
            and int(phone.call("shell", "getprop", "ro.build.version.sdk")) >= 33
            and "--duration" in phone.call("shell", "input", "help")
        ):
            # NativeActivity also receives a raw key-down before the system
            # dispatcher commits Back on release. It must not pop early.
            with ThreadPoolExecutor(max_workers=1) as worker:
                press = worker.submit(
                    phone.call,
                    "shell",
                    "input",
                    "keyevent",
                    "--duration",
                    "6000",
                    "KEYCODE_BACK",
                )
                time.sleep(0.5)
                current, _ = phone.find_label(
                    "Return to order 81",
                    "Open related order",
                    "Find an order",
                    timeout=5,
                )
                assert not press.done(), "Back was released before the check"
                assert current == "Return to order 81", (
                    f"Back popped on key-down: {current}"
                )
                press.result()
        elif android:
            phone.call("shell", "input", "keyevent", "KEYCODE_BACK")
        else:
            simulator.ui(
                "swipe", "3", "424", "230", "424", "--duration", "0.5", "--delta", "5"
            )

    def expect_note(digits: str) -> None:
        if android:
            phone.find(digits)
        else:
            simulator.value("Order note", digits)

    def resume_in_new_process(identifier: str) -> str:
        previous = process(identifier)
        if android:
            phone.kill_background_process(identifier)
            phone.call(
                "shell",
                "am",
                "start",
                "-W",
                "--activity-reorder-to-front",
                "-n",
                f"{identifier}/dev.xrack.platform.XRackActivity",
            )
        else:
            simulator.ui("button", "HOME")
            simulator.label("Link deliveries: 2", present=False)
            simulator.simctl("terminate", simulator.udid, identifier)
            simulator.simctl("launch", simulator.udid, identifier)
        label("Order #57")
        label("Link deliveries: 2")
        expect_note("573")
        restored = process(identifier)
        assert restored.isdecimal() and restored != previous, (previous, restored)
        print(
            f"PASS {identifier} restored a covered editor in a new process ({previous} -> {restored})"
        )
        return restored

    def wait_for_order_ui() -> None:
        if android:
            label("No link opened")
            return
        # A freshly booted simulator can return a transient accessibility
        # transport error after the process has submitted its first frame.
        deadline = time.monotonic() + 30
        while True:
            try:
                simulator.wait(
                    "initial order page",
                    lambda rows: simulator.has(rows, "No link opened"),
                    timeout=max(1.0, deadline - time.monotonic()),
                )
                return
            except subprocess.CalledProcessError:
                if time.monotonic() >= deadline:
                    raise
                time.sleep(0.3)

    def write_note(digits: str, landscape: Path | None = None) -> None:
        tap("Order note")
        if not android:
            simulator.initial_keyboard()
        else:
            phone.wait_keyboard_visible(True)

        def type_digits(value: str) -> None:
            if android:
                phone.call("shell", "input", "text", value)
            else:
                for digit in value:
                    simulator.key(39 if digit == "0" else 29 + int(digit))

        rotation: list[str] = []
        try:
            type_digits(digits[:1])
            expect_note(digits[:1])
            if landscape is not None:
                if android:
                    rotation = phone.call("shell", "wm", "user-rotation").split()
                    phone.call("shell", "wm", "user-rotation", "lock", "1")
                    expect_note(digits[:1])
                    phone.wait_keyboard_visible(True)
                else:
                    simulator.ui("rotate", "LANDSCAPE_LEFT")
                    simulator.wait(
                        "landscape order page",
                        lambda rows: any(
                            row.get("type") == "Application"
                            and row["frame"]["width"] > row["frame"]["height"]
                            for row in rows
                        ),
                    )
                    simulator.keyboard(True)
            type_digits(digits[1:])
            expect_note(digits)
            if landscape is not None:
                runner.capture(landscape)
                width, height = struct.unpack(">II", landscape.read_bytes()[16:24])
                assert width > height, "The device did not rotate"
                if not android:
                    field = simulator.frame("Order note")
                    # idb reports keyboard keys in device coordinates. Their x
                    # coordinate is the vertical axis in Landscape Left.
                    keys = [
                        row["frame"]["x"]
                        for row in simulator.tree()
                        if "KeyboardKey" in (row.get("traits") or [])
                    ]
                    assert field["height"] >= 44 and field["y"] + field[
                        "height"
                    ] <= min(keys)
            if android:
                phone.call("shell", "input", "keyevent", "KEYCODE_ENTER")
                phone.wait_keyboard_visible(False)
            else:
                simulator.key(40)
                simulator.keyboard(False)
        finally:
            if rotation:
                phone.call("shell", "wm", "user-rotation", *rotation)
            elif landscape is not None and not android:
                simulator.ui("rotate", "PORTRAIT")
        expect_note(digits)

    def open_link(url: str, expected: str) -> None:
        if android:
            # An explicit component would hide missing manifest registrations.
            result = phone.call(
                "shell",
                "am",
                "start",
                "-W",
                "-a",
                "android.intent.action.VIEW",
                "-c",
                "android.intent.category.BROWSABLE",
                "-d",
                shlex.quote(url),
            )
            assert "Status: ok" in result, result
        else:
            simulator.simctl("openurl", simulator.udid, url)
            # SpringBoard may ask for consent before handing a private URL to
            # the app. Confirm only a prompt naming the expected test build.
            name = (
                "XRack Orders Live"
                if url.startswith("dev.xrack.orders.live:")
                else "XRack Orders"
            )
            rows = simulator.wait(
                "order link or system confirmation",
                lambda tree: (
                    simulator.has(tree, expected)
                    or (
                        any(name in (row.get("AXLabel") or "") for row in tree)
                        and any(
                            simulator.has(tree, choice) for choice in ("Open", "打开")
                        )
                    )
                ),
                timeout=25,
            )
            if not simulator.has(rows, expected):
                simulator.tap("Open" if simulator.has(rows, "Open") else "打开")
        label(expected)

    for live, source in [(False, args.package), (True, args.live_package)]:
        directory = root / ("live" if live else "aot")
        directory.mkdir()
        target = directory / ("app.apk" if android else "app.ipa")
        shutil.copyfile(source, target)
        if live:
            shutil.copyfile(args.bundle, target.with_suffix(".tar"))
        runner.install(target, None, live=live)
        wait_for_order_ui()
        stop(package + (".live" if live else ""))

    try:
        for suffix in ["", ".live"]:
            identifier = package + suffix
            prefix = "dev.xrack.orders" + suffix + "://"
            open_link(prefix + "orders/57?note=cold%20launch", "Order 57: cold launch")
            label("Order #57")
            label("Link deliveries: 1")
            first = process(identifier)
            assert first.isdecimal()
            open_link(prefix + "orders/invalid", "Order 57: cold launch")
            label("Link deliveries: 1")
            tap("Lock order")
            label("Unlock order")
            open_link(prefix + "orders/81", "Unlock to leave this order")
            label("Order #57")
            label("Link deliveries: 1")
            tap("Unlock order")
            open_link(prefix + "orders/81?note=a%2Bb%20%26%20c", "Order 81: a+b & c")
            label("Order #81")
            label("Link deliveries: 2")
            write_note("812", output / (identifier + "-landscape.png"))
            tap("Open related order")
            label("Order #57")
            write_note("573")
            runner.capture(output / (identifier + "-related.png"))
            if suffix:
                assert runner.live is not None
                runner.live.reload(args.bundle)
                assert process(identifier) == first
                label("Order #57")
                expect_note("573")
                label("Link deliveries: 2")
            restored = resume_in_new_process(identifier)
            runner.capture(output / (identifier + "-restored.png"))
            system_back(from_related=True)
            label("Order #81")
            expect_note("812")
            label("Link deliveries: 2")
            runner.capture(output / (identifier + ".png"))
            tap("View shipment")
            label("Shipment S-81")
            label("For order #81")
            runner.capture(output / (identifier + "-shipment.png"))
            system_back()
            label("Order #81")
            expect_note("812")
            label("Link deliveries: 2")
            if android:
                phone.call("shell", "input", "keyevent", "KEYCODE_HOME")
                phone.wait_activity_stopped(package + suffix)
            else:
                simulator.ui("button", "HOME")
                simulator.label("Link deliveries: 2", present=False)
            open_link(prefix + "inbox", "All orders")
            label("Link deliveries: 3")
            assert process(identifier) == restored, "Warm open created a second process"
            print(
                f"PASS {identifier} guarded replacement, independent drafts, two Back actions and resumed links, PID {restored}"
            )
    finally:
        if android:
            phone.call("shell", "rm", "-f", phone.dump)
        for identifier in (package, package + ".live"):
            stop(identifier)


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--adb", required=True)
    parser.add_argument("--aapt2", required=True)
    parser.add_argument("--package", type=Path, required=True)
    parser.add_argument("--live-package", type=Path, required=True)
    parser.add_argument("--bundle", type=Path, required=True)
    device = parser.add_mutually_exclusive_group(required=True)
    device.add_argument("--serial")
    device.add_argument("--udid")
    parser.add_argument("--idb-python")
    parser.add_argument("--idb-companion", type=Path)
    parser.add_argument("--idb-site-packages", type=Path)
    args = parser.parse_args()
    if args.serial and not args.serial.startswith("emulator-"):
        parser.error("Select a dedicated Android emulator.")
    if args.udid and not (args.idb_python and args.idb_companion):
        parser.error("Provide --idb-python and --idb-companion for iOS Simulator.")
    with tempfile.TemporaryDirectory() as directory:
        verify(args, Path(directory))


if __name__ == "__main__":
    main()
