"""Run the same Order Desk navigation loop on a dedicated Android or iOS simulator."""

import argparse
import csv
import math
import os
from pathlib import Path
import plistlib
import statistics
import subprocess
import tempfile
import time

from run_app import install_simulator, tool, wait_for_android
from examples.android.uiautomator import Device
from order_report import write_report

APP = "dev.xrack.extensions"
PHASES = (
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
COLUMNS = ("step", "action_ns", "submitted", "total_ns", *(p + "_ns" for p in PHASES))


def parse(text: str) -> list[dict[str, int]]:
    reader = csv.DictReader(text.strip().splitlines())
    if tuple(reader.fieldnames or []) != COLUMNS:
        raise ValueError("Unexpected mobile frame CSV schema")
    rows = [{key: int(value) for key, value in row.items()} for row in reader]
    if len(rows) != 72:
        raise ValueError(f"Expected 72 transitions, got {len(rows)}")
    for i, row in enumerate(rows):
        if row["step"] != i or row["submitted"] != 1 or min(row.values()) < 0:
            raise ValueError(f"Invalid navigation sample {i}")
        if abs(sum(row[p + "_ns"] for p in PHASES) - row["total_ns"]) > 1000:
            raise ValueError(f"Overlapping timings in sample {i}")
    return rows


def report(rows: list[dict[str, int]]) -> None:
    for step in ("total", "action", *PHASES):
        values = sorted(row[step + "_ns"] / 1_000_000 for row in rows[8:])
        print(
            f"{step:>10} p50 {statistics.median(values):8.3f} ms   p95 {values[math.ceil(0.95 * len(values)) - 1]:8.3f} ms"
        )


def android(args: argparse.Namespace) -> str:
    phone = Device(Path(tool(args.adb)), args.serial)
    wait_for_android(phone.call, args.serial)
    phone.call("install", "-r", str(args.package), timeout=120)
    phone.call("shell", "am", "force-stop", APP)
    try:
        result = phone.call(
            "shell",
            "am",
            "start",
            "-W",
            "-n",
            f"{APP}/.OrdersActivity",
            "--ez",
            "profile-orders",
            "true",
        )
        if "Status: ok" not in result:
            raise RuntimeError(result)
        pid = phone.call("shell", "pidof", APP)
        if not pid.isdecimal():
            raise RuntimeError("Order Desk did not start")
        deadline = time.monotonic() + 150
        while time.monotonic() < deadline:
            output = phone.call(
                "logcat", "-d", "--pid=" + pid, "-v", "raw", "-s", "XRackBench:I"
            )
            lines = output.splitlines()
            if "complete" in lines:
                end = len(lines) - 1 - lines[::-1].index("complete")
                return "\n".join(lines[end - 73 : end])
            time.sleep(0.5)
        raise TimeoutError("Android benchmark did not finish")
    finally:
        phone.call("shell", "am", "force-stop", APP)


def ios(args: argparse.Namespace) -> str:
    def sim(*parts: str) -> str:
        return subprocess.check_output(
            ["xcrun", "simctl", parts[0], args.udid, *parts[1:]], text=True, timeout=120
        ).strip()

    sim("bootstatus", "-b")
    with tempfile.TemporaryDirectory() as temp:
        subprocess.run(["ditto", "-x", "-k", args.package, temp], check=True)
        (app,) = (Path(temp) / "Payload").glob("*.app")
        info = plistlib.loads((app / "Info.plist").read_bytes())
        if (
            info["CFBundleIdentifier"] != APP
            or info["DTPlatformName"] != "iphonesimulator"
        ):
            raise ValueError("Expected the Order Desk simulator IPA")
        install_simulator(args.udid, app, APP, info["CFBundleExecutable"])
    target = Path(sim("get_app_container", APP, "data")) / "Library/Caches/orders.csv"
    previous = target.stat().st_mtime_ns if target.exists() else None
    subprocess.run(
        [
            "xcrun",
            "simctl",
            "launch",
            "--terminate-running-process",
            args.udid,
            APP,
            "--profile-orders",
        ],
        check=True,
        timeout=60,
    )
    try:
        deadline = time.monotonic() + 150
        while time.monotonic() < deadline:
            if target.is_file() and target.stat().st_mtime_ns != previous:
                return target.read_text()
            time.sleep(0.5)
        raise TimeoutError("iOS benchmark did not finish")
    finally:
        subprocess.run(
            ["xcrun", "simctl", "terminate", args.udid, APP], check=False, timeout=30
        )


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--adb", required=True)
    parser.add_argument("--package", type=Path)
    parser.add_argument("--rounds", default=3, type=int)
    parser.add_argument("--out", required=True, type=Path)
    device = parser.add_mutually_exclusive_group(required=True)
    device.add_argument("--serial")
    device.add_argument("--udid")
    device.add_argument(
        "--compare", type=Path, help="Read base/fast-{android,ios}-{1..rounds}.csv"
    )
    args = parser.parse_args()
    if args.serial and not args.serial.startswith("emulator-"):
        parser.error("Use a dedicated emulator")
    base = Path(os.environ.get("BUILD_WORKING_DIRECTORY", "."))
    target = base / args.out
    if args.compare:
        if args.package or target.suffix != ".html":
            parser.error("Comparison expects an HTML report path and no package")
        write_report(base / args.compare, target, parse, args.rounds)
        return
    if args.package is None:
        parser.error("A device run requires --package")
    args.package = (base / args.package).resolve(strict=True)
    if target.suffix != ".csv":
        parser.error("Expected a .csv report path")
    raw = android(args) if args.serial else ios(args)
    rows = parse(raw)
    target.parent.mkdir(parents=True, exist_ok=True)
    target.write_text(raw.strip() + "\n")
    report(rows)


if __name__ == "__main__":
    main()
