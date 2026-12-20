"""Collect the same application submission clock on iOS devices and simulators."""

from __future__ import annotations

import argparse
import csv
import json
import math
import os
from pathlib import Path
import plistlib
import shutil
import subprocess
import tempfile
import time
import uuid


def command(*args: str, env: dict[str, str] | None = None) -> str:
    result = subprocess.run(args, capture_output=True, text=True, timeout=180, env=env)
    if result.returncode:
        raise RuntimeError(f"{args[0]} failed: {result.stderr or result.stdout}")
    return result.stdout.strip()


def report(path: Path, seconds: int, warmup: int) -> dict[str, object]:
    with path.open(encoding="utf-8") as source:
        rows = [
            r
            for r in csv.DictReader(source)
            if r["kind"] == "submit" and r.get("scale_switches")
        ]
    if len(rows) < 2:
        raise ValueError("No complete frame samples")
    first = int(rows[0]["time_us"])
    start = first + warmup * 1_000_000
    end = start + seconds * 1_000_000
    if int(rows[-1]["time_us"]) < end:
        raise ValueError("Capture is shorter than the requested measurement interval")
    frames = [r for r in rows if start <= int(r["time_us"]) < end]
    if len(frames) < 2:
        raise ValueError("Too few foreground submissions")
    gaps = [int(b["time_us"]) - int(a["time_us"]) for a, b in zip(frames, frames[1:])]
    if min(gaps) <= 0 or any(
        int(b["frame"]) != int(a["frame"]) + 1 for a, b in zip(frames, frames[1:])
    ):
        raise ValueError("Non-monotonic or missing submissions")
    dimensions = {
        tuple(
            int(r[k])
            for k in ("width", "height", "raster_width", "raster_height", "samples")
        )
        for r in frames
    }
    if len(dimensions) != 1 or any(int(r["scale_switches"]) != 0 for r in frames):
        raise ValueError(
            "Output, render scale or sample count changed within the measurement"
        )
    gaps.sort()

    def quantile(p: float) -> float:
        return gaps[math.ceil(p * len(gaps)) - 1] / 1000

    return {
        "clock": "application submissions",
        "seconds": seconds,
        "warmup_seconds": warmup,
        "first_submission_ms": first / 1000,
        "startup_pipeline_ms": int(rows[0]["creation_ns"]) / 1_000_000,
        "surface_raster_samples": list(next(iter(dimensions))),
        "frames": len(frames),
        "submissions_per_second": round(len(frames) / seconds, 3),
        "p50_ms": quantile(0.5),
        "p95_ms": quantile(0.95),
        "p99_ms": quantile(0.99),
        "max_ms": quantile(1),
        "over_60hz_budget": sum(gap > 16_667 for gap in gaps),
        "over_25ms": sum(gap > 25_000 for gap in gaps),
        "passes_60hz_p95": len(frames) >= seconds * 59.5 and quantile(0.95) <= 16.667,
    }


def capture(
    ipa: Path,
    device: str,
    simulated: bool,
    destination: Path,
    seconds: int,
    warmup: int,
) -> None:
    key = uuid.uuid4().hex
    folder = f"xrack-profile-{key}"
    variables = {
        "XRACK_IOS_CAPTURE": key,
        "XRACK_FRAME_STREAM": "1",
        "XRACK_PLAYER_PACING": "1",
        "XRACK_GPU_CAPABILITIES": "1",
    }
    with tempfile.TemporaryDirectory() as tmp:
        command("ditto", "-xk", str(ipa), tmp)
        (app,) = (Path(tmp) / "Payload").glob("*.app")
        info = plistlib.loads((app / "Info.plist").read_bytes())
        platform = "iPhoneSimulator" if simulated else "iPhoneOS"
        if platform not in info["CFBundleSupportedPlatforms"]:
            raise ValueError(f"Expected a signed {platform} package")
        bundle = info["CFBundleIdentifier"]
        destination.mkdir(parents=True, exist_ok=False)
        if simulated:
            command("xcrun", "simctl", "install", device, str(app))
            root = Path(
                command("xcrun", "simctl", "get_app_container", device, bundle, "data")
            )
            variables["XRACK_FRAME_PROFILE_DIR"] = str(root / "tmp" / folder)
            command(
                "xcrun",
                "simctl",
                "launch",
                "--terminate-running-process",
                device,
                bundle,
                env={
                    **os.environ,
                    **{"SIMCTL_CHILD_" + k: v for k, v in variables.items()},
                },
            )
        else:
            command(
                "xcrun",
                "devicectl",
                "device",
                "install",
                "app",
                "--device",
                device,
                str(app),
            )
            command(
                "xcrun",
                "devicectl",
                "device",
                "process",
                "launch",
                "--device",
                device,
                "--terminate-existing",
                "--environment-variables",
                json.dumps(variables),
                bundle,
            )
        # The bounded profiler flushes every 120 frames. Leave room for cold
        # initialization and a full flush after the measurement window.
        time.sleep(seconds + warmup + 15)
        output = destination / "raw"
        if simulated:
            shutil.copytree(root / "tmp" / folder, output)
        else:
            command(
                "xcrun",
                "devicectl",
                "device",
                "copy",
                "from",
                "--device",
                device,
                "--domain-type",
                "appDataContainer",
                "--domain-identifier",
                bundle,
                "--source",
                "tmp/" + folder,
                "--destination",
                str(output),
            )
        (path,) = output.rglob("*.stream.csv")
        result = report(path, seconds, warmup)
        result.update({"platform": platform, "bundle": bundle, "capture": key})
        text = json.dumps(result, indent=2)
        (destination / "report.json").write_text(text + "\n")
        print(text)


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("ipa", type=Path)
    parser.add_argument("--output", type=Path, required=True)
    target = parser.add_mutually_exclusive_group(required=True)
    target.add_argument("--device")
    target.add_argument("--simulator")
    parser.add_argument("--seconds", type=int, default=120)
    parser.add_argument("--warmup", type=int, default=3)
    args = parser.parse_args()
    if not 5 <= args.seconds <= 3600 or not 0 <= args.warmup <= 120:
        parser.error("Choose 5 to 3600 seconds and 0 to 120 warm-up seconds")
    root = Path(os.environ.get("BUILD_WORKING_DIRECTORY", "."))
    capture(
        (root / args.ipa).resolve(strict=True),
        args.simulator or args.device,
        bool(args.simulator),
        (root / args.output).absolute(),
        args.seconds,
        args.warmup,
    )


if __name__ == "__main__":
    main()
