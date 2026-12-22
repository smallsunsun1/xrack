"""Check an exported Studio player on an empty, dedicated Android emulator."""

from __future__ import annotations

import argparse
import json
import os
import re
import subprocess
import time
from pathlib import Path

from examples.android.uiautomator import Device


def level(device: Device, name: str) -> None:
    # Interpolated Fluent values may contain bidirectional isolation marks.
    wrapped = f"\u2068{name}\u2069"
    device.find_label(
        name,
        f"Level {name}",
        f"Level {wrapped}",
        f"关卡 {name}",
        f"关卡 {wrapped}",
        require_enabled=False,
        timeout=40,
    )


def capture(device: Device, name: str) -> None:
    root = os.environ.get("TEST_UNDECLARED_OUTPUTS_DIR")
    if root:
        png = subprocess.check_output(
            [device.adb, "-s", device.serial, "exec-out", "screencap", "-p"],
            timeout=20,
        )
        if not png.startswith(b"\x89PNG\r\n\x1a\n"):
            raise AssertionError("Invalid emulator frame")
        (Path(root) / f"{name}.png").write_bytes(png)


def exercise_stick(device: Device) -> None:
    """Test a portrait level with follow camera and top-down movement enabled."""
    density = re.findall(r"density:\s*(\d+)", device.call("shell", "wm", "density"))
    if not density:
        raise AssertionError("Missing emulator density")
    scale = int(density[-1]) / 160.0
    # Anchor both contacts to the map button, avoiding status and system bar offsets.
    _, (right, y) = device.find_label("Map", "全图")
    device.call("shell", "input", "tap", str(right), str(y))
    device.find("Follow", "跟随")
    capture(device, "overview")
    x = round(74 * scale)
    stick_y = y - round(87 * scale)
    device.call(
        "shell",
        "input",
        "swipe",
        str(x),
        str(stick_y),
        str(x + round(94 * scale)),
        str(stick_y),
        "1100",
    )
    device.find("Follow", "跟随")
    capture(device, "after-stick")
    device.call("shell", "input", "tap", str(right), str(y - round(69 * scale)))
    device.tap("Follow", "跟随")
    device.find("Map", "全图")
    capture(device, "follow")


def verify(
    device: Device,
    package: str,
    entry: str,
    following: str,
    stick: bool,
    kit: dict[str, list[str]] | None = None,
) -> None:
    activity = f"{package}/dev.xrack.platform.XRackActivity"

    def launch() -> str:
        device.call("shell", "am", "start", "-W", "-n", activity, timeout=60)
        if kit:
            device.find_label(*kit["begin"], *kit["pause"], timeout=45)
        else:
            device.find_label("Pause", "暂停", timeout=45)
        pid = device.call("shell", "pidof", "-s", package)
        if not pid.isdigit():
            raise AssertionError(f"Expected a running process for {package}")
        return pid

    def rotate(orientation: str) -> None:
        device.call("shell", "wm", "user-rotation", "lock", orientation)
        deadline = time.monotonic() + 8
        while time.monotonic() < deadline:
            report = device.call("shell", "dumpsys", "window", "displays")
            if re.search(
                rf"\bmRotation=(?:{orientation}|ROTATION_{int(orientation) * 90})\b",
                report,
            ):
                return
            time.sleep(0.2)
        raise AssertionError(f"Rotation {orientation} did not take effect")

    rotation = device.call("shell", "wm", "user-rotation").split()
    try:
        rotate("0")
        first = launch()
        if kit:
            device.tap(*kit["begin"])
            device.tap(*kit["gear"])
            device.tap(*kit["buy"])
            device.tap(*kit["equip"])
            device.find(*kit["unequip"])
            capture(device, "equipment")
            device.tap(*kit["save"])
            device.tap(*kit["close"])
        else:
            level(device, entry)
        capture(device, "portrait")
        if stick:
            exercise_stick(device)
        # Use a real touch in the gameplay area without assuming a fixed density.
        dims = re.findall(r"(\d+)x(\d+)", device.call("shell", "wm", "size"))
        w, h = map(int, dims[-1])
        device.call("shell", "input", "tap", str(w * 54 // 100), str(h * 48 // 100))
        device.tap("Pause", "暂停")
        device.find("Resume", "继续")
        rotate("1")
        device.find("Resume", "继续")
        capture(device, "landscape-paused")
        device.tap("Resume", "继续")
        device.find("Pause", "暂停")
        for cycle in range(3):
            device.call("shell", "input", "keyevent", "KEYCODE_HOME")
            device.wait_activity_stopped(activity)
            if launch() != first:
                raise AssertionError("The game process changed on foregrounding")
            if kit:
                device.find(*kit["gear"])
            else:
                level(device, entry)
            print(
                f"PASS Android foreground cycle {cycle + 1} · pid {first}", flush=True
            )
        if kit:
            device.tap(*kit["gear"])
            device.find(*kit["unequip"])
            device.tap(*kit["save"])
            device.tap(*kit["close"])
        elif following != entry:
            device.tap("Next", "下一关")
            level(device, following)
        if not kit:
            device.tap("Save", "保存")
            device.find_label("Saved", "已保存", require_enabled=False)
        device.call("shell", "am", "force-stop", package)
        rotate("0")
        fresh = launch()
        if fresh == first:
            raise AssertionError("The player process did not restart")
        if kit:
            device.tap(*kit["gear"])
            device.find(*kit["unequip"])
        else:
            level(device, following)
        capture(device, "restored")
        restored = "equipped blade" if kit else following
        print(f"PASS Android restart {first} → {fresh} · {restored}", flush=True)
    finally:
        device.call("shell", "am", "force-stop", package)
        device.call("shell", "wm", "user-rotation", *rotation)
        device.call("shell", "rm", "-f", device.dump)


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--adb", type=Path, required=True)
    parser.add_argument("--apk", type=Path, required=True)
    parser.add_argument("--app-id", required=True)
    parser.add_argument("--project", type=Path, required=True)
    parser.add_argument("--serial", required=True)
    parser.add_argument("--check-stick", action="store_true")
    parser.add_argument("--check-field-kit", action="store_true")
    args = parser.parse_args()
    if not re.fullmatch(r"emulator-\d+", args.serial):
        parser.error("Provide a dedicated Android emulator serial")
    if not re.fullmatch(r"[A-Za-z]\w*(?:\.[A-Za-z]\w*)+", args.app_id, flags=re.ASCII):
        parser.error("Invalid Android app ID")
    catalog = json.loads((args.project / "scenes.json").read_bytes())
    kit: dict[str, list[str]] | None = None
    if args.check_field_kit:
        if args.check_stick:
            parser.error("Choose a single player control fixture")
        kit = {}
        for source in (args.project / "ui" / "i18n").glob("*.ftl"):
            for line in source.read_text(encoding="utf-8").splitlines():
                key, separator, label = line.partition(" = ")
                if separator:
                    kit.setdefault(key, []).append(label)
        if not all(
            kit.get(key)
            for key in (
                "begin",
                "gear",
                "buy",
                "equip",
                "unequip",
                "save",
                "close",
                "pause",
            )
        ):
            parser.error("Expected the Field kit UI catalogs")
    names: list[str] = catalog["names"]
    index = int(catalog["entry"])
    if not 0 <= index < len(names):
        parser.error("Invalid entry level")
    device = Device(args.adb, args.serial)
    if device.call("shell", "getprop", "sys.boot_completed") != "1":
        parser.error("Wait for the emulator to boot")
    if (
        f"package:{args.app_id}"
        in device.call("shell", "pm", "list", "packages", args.app_id).splitlines()
    ):
        parser.error("The player is already installed. Use a clean emulator.")
    device.call("install", str(args.apk), timeout=120)
    try:
        verify(
            device,
            args.app_id,
            names[index],
            names[(index + 1) % len(names)],
            args.check_stick,
            kit,
        )
    finally:
        device.call("uninstall", args.app_id)


if __name__ == "__main__":
    main()
