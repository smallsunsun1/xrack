"""Drive the Order Desk motion scenes using simulator touches and validate submitted frames."""

import argparse
import csv
import math
import os
from pathlib import Path
import statistics
import subprocess
import tempfile
import time
from collections.abc import Callable

from examples.android.uiautomator import Device
from examples.ios.hardware_keyboard_test import Simulator
from run_app import tool, wait_for_android

APP = "dev.xrack.extensions"
SCENES = ("MotionList", "MotionCards", "MotionDrag")
STAGES = (
    "scene",
    "layout",
    "acquire",
    "paint",
    "encode",
    "submit",
    "present",
    "bridge",
    "host",
)
FIELDS = ("submitted", "total_ns", *(f"{k}_ns" for k in STAGES))


def validate(scene: str, report: str) -> tuple[int, list[dict[str, int]]]:
    *lines, end = report.strip().splitlines()
    status, changes, count = end.split()
    if status != "done" or int(changes) < (1 if scene == "MotionCards" else 8):
        raise ValueError(f"{scene} did not respond to input: {end}")
    reader = csv.DictReader(lines)
    if tuple(reader.fieldnames or ()) != FIELDS:
        raise ValueError("Unexpected profiler columns")
    rows = [{k: int(v) for k, v in row.items()} for row in reader]
    if len(rows) != int(count) or len(rows) >= 600:
        raise ValueError("Incomplete motion capture or profiler buffer full")
    for row in rows:
        if min(row.values()) < 0 or row["submitted"] not in (0, 1):
            raise ValueError("Invalid frame")
        if abs(sum(row[f"{k}_ns"] for k in STAGES) - row["total_ns"]) > 1000:
            raise ValueError("Inconsistent frame timing")
    if sum(r["submitted"] for r in rows) < 16:
        raise ValueError(f"{scene} produced too few submitted frames")
    return int(changes), rows


def wait_for(read: Callable[[], str], prefix: str) -> str:
    deadline = time.monotonic() + 45
    while time.monotonic() < deadline:
        text = read()
        if any(line.startswith(prefix) for line in text.splitlines()):
            return text
        time.sleep(0.12)
    raise TimeoutError(f"No motion benchmark signal for {prefix}")


def touch(scene: str, width: int, height: int, swipe: Callable[..., object]) -> None:
    if scene == "MotionCards":
        return
    if scene == "MotionList":
        # Two long, deliberate forward strokes also exercise row recycling.
        for _ in range(2):
            swipe(
                str(width // 2), str(3 * height // 4), str(width // 2), str(height // 4)
            )
    else:
        y = str(height // 2)
        a, b = str(width // 6), str(width * 5 // 6)
        swipe(a, y, b, y)
        swipe(b, y, a, y)


def android(phone: Device, scene: str) -> str:
    phone.call("shell", "am", "force-stop", APP)
    width, height = map(int, phone.call("shell", "wm", "size").split()[-1].split("x"))
    try:
        result = phone.call(
            "shell",
            "am",
            "start",
            "-W",
            "-n",
            APP + "/.OrdersActivity",
            "--es",
            "motion",
            scene,
        )
        if "Status: ok" not in result:
            raise RuntimeError(result)
        pid = phone.call("shell", "pidof", APP)
        if not pid.isdecimal():
            raise RuntimeError("Motion application exited")

        def read() -> str:
            return phone.call(
                "logcat", "-d", "--pid=" + pid, "-v", "raw", "-s", "XRackMotion:I"
            )

        marker = "ready " + scene
        wait_for(read, marker)
        touch(
            scene,
            width,
            height,
            lambda *args: phone.call("shell", "input", "swipe", *args, "1100"),
        )
        output = wait_for(read, "done ")
        return output.rsplit(marker, 1)[-1].strip()
    finally:
        phone.call("shell", "am", "force-stop", APP)


def ios(device: Simulator, scene: str) -> str:
    directory = (
        Path(device.simctl("get_app_container", device.udid, APP, "data"))
        / "Library/Caches"
    )
    ready, report = directory / "motion.ready", directory / "motion.csv"

    def reader(path: Path) -> Callable[[], str]:
        stamp = path.stat().st_mtime_ns if path.is_file() else None
        return lambda: (
            path.read_text()
            if path.is_file() and path.stat().st_mtime_ns != stamp
            else ""
        )

    start, finish = reader(ready), reader(report)
    device.simctl("launch", "--terminate-running-process", device.udid, APP, scene)
    try:
        wait_for(start, scene)
        if scene != "MotionCards":
            frame = next(
                row["frame"]
                for row in device.tree()
                if row.get("type") == "Application"
            )
            touch(
                scene,
                round(frame["width"]),
                round(frame["height"]),
                lambda *args: device.ui(
                    "swipe", *args, "--duration", "1.1", "--delta", "4"
                ),
            )
        return wait_for(finish, "done ")
    finally:
        device.simctl("terminate", device.udid, APP, check=False)


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--adb", required=True)
    parser.add_argument("--package", required=True, type=Path)
    parser.add_argument("--out", required=True, type=Path)
    parser.add_argument("--scene", choices=SCENES)
    platform = parser.add_mutually_exclusive_group(required=True)
    platform.add_argument("--serial")
    platform.add_argument("--udid")
    parser.add_argument("--idb-python")
    parser.add_argument("--idb-companion", type=Path)
    parser.add_argument("--idb-site-packages", type=Path)
    args = parser.parse_args()
    base = Path(os.environ.get("BUILD_WORKING_DIRECTORY", "."))
    package = (base / args.package).resolve(strict=True)
    out = base / args.out
    if args.serial:
        if not args.serial.startswith("emulator-") or package.suffix != ".apk":
            parser.error("Use an Android emulator and the Order Desk APK")
        phone = Device(Path(tool(args.adb)), args.serial)
        wait_for_android(phone.call, args.serial)
        phone.call("install", "-r", str(package), timeout=120)
    else:
        if not args.idb_python or not args.idb_companion or package.suffix != ".ipa":
            parser.error(
                "Use the iOS simulator IPA with --idb-python and --idb-companion"
            )
        device = Simulator(args)
        with tempfile.TemporaryDirectory() as tmp:
            device.install(package, Path(tmp))
        if device.bundle != APP:
            raise ValueError("Expected the Order Desk simulator app")
    out.mkdir(exist_ok=True, parents=True)
    for name in [args.scene] if args.scene else SCENES:
        report = android(phone, name) if args.serial else ios(device, name)
        changes, rows = validate(name, report)
        (out / f"{name}.csv").write_text(report.rsplit("done ", 1)[0])
        (out / f"{name}.count").write_text(str(changes))
        submitted = [row["total_ns"] / 1e6 for row in rows if row["submitted"]]
        steady = sorted(submitted[8:])
        print(
            f"{name} changes={changes} submitted={len(submitted)} p50={statistics.median(steady):.3f} ms p95={steady[math.ceil(len(steady) * 0.95) - 1]:.3f} ms",
            flush=True,
        )


if __name__ == "__main__":
    main()
