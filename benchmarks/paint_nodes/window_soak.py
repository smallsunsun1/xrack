"""Run the native scroll and resize probe. Keep submission and display clocks separate."""

from __future__ import annotations

import argparse
import csv
import json
import math
import os
from pathlib import Path
import statistics
import subprocess
import time
from typing import Any


def percentiles(values: list[int]) -> dict[str, int]:
    ordered = sorted(values)
    if not ordered:
        return {}
    return {
        f"p{p}": ordered[math.ceil(len(ordered) * p / 100) - 1] for p in (50, 95, 99)
    } | {"max": ordered[-1]}


def samples(folder: Path, suffix: str) -> list[dict[str, str]]:
    files = list(folder.glob(f"window-*.{suffix}.csv"))
    if len(files) != 1:
        raise ValueError(f"Expected a single {suffix} file in {folder}")
    with files[0].open() as stream:
        return list(csv.DictReader(stream))


def stretch(frames: list[dict[str, str]]) -> dict[str, Any]:
    if len(frames) < 2:
        return {}
    elapsed = int(frames[-1]["time_us"]) - int(frames[0]["time_us"])
    return {
        "submissions": len(frames),
        "rate": (len(frames) - 1) * 1_000_000 / elapsed if elapsed else None,
        "prepare_us": percentiles([int(r["prepare_us"]) for r in frames]),
        "acquire_us": percentiles([int(r["acquire_us"]) for r in frames]),
    }


def analyze(folder: Path, seconds: int, rss: list[int]) -> dict[str, Any]:
    rows = samples(folder, "stream")
    if not rows or rows[-1]["kind"] != "lost" or int(rows[-1]["frame"]):
        raise ValueError("Incomplete or lossy native frame log")
    frames = [row for row in rows if row["kind"] == "submit"]
    ids = [int(row["frame"]) for row in frames]
    if len(ids) < 2 or ids != list(range(ids[0], ids[0] + len(ids))):
        raise ValueError("Missing or repeated frame IDs")
    times = [int(row["time_us"]) for row in frames]
    elapsed = times[-1] - times[0]
    gaps = [b - a for a, b in zip(times, times[1:])]
    if min(gaps) < 0 or elapsed < (seconds - 1) * 1_000_000:
        raise ValueError("Non-monotonic timestamps or premature close")
    sizes = [(int(r["width"]), int(r["height"])) for r in frames]
    steady = frames[min(120, len(frames) // 4) :]
    receipts = {
        row["frame"]: int(row["time_us"])
        for row in rows
        if row["kind"] == "present" and int(row["time_us"]) > 0
    }
    displayed = [
        receipts[r["frame"]] - int(r["time_us"])
        for r in steady
        if r["frame"] in receipts
    ]
    if any(t < 0 for t in displayed):
        raise ValueError("Presentation preceded submission")
    gpu = samples(folder, "ui-gpu")
    phases = samples(folder, "phases")
    if [int(r["frame"]) for r in phases] != ids:
        raise ValueError("Phase records do not match the submission sequence")
    active = phases[len(frames) - len(steady) :]
    window = samples(folder, "render")
    longest = gaps.index(max(gaps)) + 1
    result: dict[str, Any] = {
        "submitted": len(frames),
        "elapsed_s": elapsed / 1e6,
        "submission_rate": (len(frames) - 1) * 1e6 / elapsed,
        "sizes": sorted(set(sizes)),
        "resizes": sum(a != b for a, b in zip(sizes, sizes[1:])),
        "submit_interval_us": percentiles(gaps),
        "over_16_67_ms": sum(t > 16667 for t in gaps),
        "over_33_33_ms": sum(t > 33333 for t in gaps),
        "stages_us": {
            k: percentiles([int(r[k]) for r in steady])
            for k in ("prepare_us", "acquire_us", "draw_us", "gate_us")
        },
        "steady_frames": len(steady),
        "presented": len(displayed),
        "missing_receipts": len(steady) - len(displayed),
        "submit_to_display_us": percentiles(displayed)
        if len(displayed) >= len(steady) * 0.9
        else None,
        "gpu_samples": len(gpu),
        "ui_gpu_busy_ns": percentiles([int(r["ui_busy_ns"]) for r in gpu]),
        "longest_interval": frames[longest - 1 : longest + 1],
        "phase_records": len(phases),
        "rss_samples": len(rss),
        # Time outside the redraw callback is distinct from the synchronous
        # acquisition stage and can include event scheduling delays.
        "drawable_deferred_us": percentiles(
            [int(r["drawable_ns"]) // 1000 for r in active]
        ),
        "acquire_thread_us": percentiles(
            [int(r["acquire_cpu_ns"]) // 1000 for r in active if r["acquire_cpu_ns"]]
        ),
        "tail_render_frames": len(window),
        "tail_prefetched": sum(int(r["prefetched"]) for r in window),
        "first_30s": stretch(
            [r for r in frames if int(r["time_us"]) - times[0] < 30_000_000]
        ),
        "after_30s": stretch(
            [r for r in frames if int(r["time_us"]) - times[0] >= 30_000_000]
        ),
        "longest_interval_phases": phases[longest - 1 : longest + 1],
    }
    if rss:
        result["rss_mib"] = {
            "early": statistics.median(rss[:10]) / 1024,
            "late": statistics.median(rss[-10:]) / 1024,
            "peak": max(rss) / 1024,
        }
    return result


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--seconds", type=int, default=600)
    parser.add_argument(
        "--window", type=Path, default=Path("bazel-bin/benchmarks/paint_window")
    )
    parser.add_argument("--output", type=Path, required=True)
    parser.add_argument(
        "--surface", action="store_true", help="Use the default wgpu surface path"
    )
    parser.add_argument("--require-presentation", action="store_true")
    args = parser.parse_args()
    if not 5 <= args.seconds <= 86400:
        parser.error("Use a duration from 5 to 86400 seconds")
    if args.surface and args.require_presentation:
        parser.error("The default wgpu surface does not report presentation timestamps")
    folder = args.output.resolve()
    folder.mkdir(parents=True, exist_ok=False)
    env = dict(
        os.environ,
        XRACK_FRAME_STREAM="1",
        XRACK_FRAME_PROFILE_DIR=str(folder),
        XRACK_GPU_PASS_INTERVAL="1",
        XRACK_RENDER_THREAD="1",
    )
    start = time.monotonic()
    rss: list[int] = []
    command = [args.window.resolve(), "--resize", "--soak-seconds", str(args.seconds)]
    if args.surface:
        command.append("--surface")
    with (
        subprocess.Popen(command, env=env) as child,
        (folder / "memory.csv").open("w") as log,
    ):
        print("elapsed_s,rss_kib", file=log)
        try:
            while child.poll() is None:
                if time.monotonic() - start > args.seconds + 120:
                    raise TimeoutError("Native window did not close")
                try:
                    child.wait(timeout=3)
                except subprocess.TimeoutExpired:
                    stat = subprocess.run(
                        ["ps", "-o", "rss=", "-p", str(child.pid)],
                        text=True,
                        capture_output=True,
                    )
                    if stat.stdout.strip().isdigit():
                        rss.append(int(stat.stdout.strip()))
                        print(
                            f"{time.monotonic() - start:.3f},{rss[-1]}",
                            file=log,
                            flush=True,
                        )
        finally:
            if child.poll() is None:
                child.terminate()
                try:
                    child.wait(timeout=5)
                except subprocess.TimeoutExpired:
                    child.kill()
        if child.returncode:
            raise RuntimeError(f"Native probe exited with {child.returncode}")
    result = analyze(folder, args.seconds, rss)
    (folder / "summary.json").write_text(json.dumps(result, indent=2) + "\n")
    print(
        json.dumps(
            {k: v for k, v in result.items() if not k.startswith("longest_interval")}
        )
    )
    if not result["resizes"] and result["submitted"] > 320:
        raise RuntimeError("Expected a resize during the soak")
    if args.require_presentation and result["submit_to_display_us"] is None:
        raise RuntimeError(
            "Insufficient display feedback. Check screen lock and occlusion."
        )


if __name__ == "__main__":
    main()
