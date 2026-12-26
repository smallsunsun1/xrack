"""Exercise real desktop drawables and check cross-frame ordering."""

from __future__ import annotations

import argparse
import csv
import json
import math
import os
from pathlib import Path
import statistics
import subprocess
from typing import Optional

Row = dict[str, str]
Metrics = dict[str, Optional[float]]


def read(directory: Path, suffix: str) -> list[Row]:
    (path,) = directory.glob(f"window-*.{suffix}.csv")
    with path.open(encoding="utf-8") as stream:
        return list(csv.DictReader(stream))


def summarize(directory: Path, threaded: bool, resize: bool) -> Metrics:
    rows = read(directory, "render")
    ids = [int(r["frame"]) for r in rows]
    if ids != list(range(1, 161)):
        raise ValueError(f"Expected 160 ordered frames in {directory}, got {ids}")
    widths = [int(r["width"]) for r in rows]
    if resize and (max(widths) <= widths[0] or widths[-1] != widths[0]):
        raise ValueError(f"Missing round-trip surface resize in {directory}")
    sample = rows[24:145]
    selected = {r["frame"] for r in sample}
    presented = {
        r["frame"]: int(r["start_us"])
        for r in read(directory, "timeline")
        if r["kind"] == "presented" and r["frame"] in selected
    }
    gpu = [
        int(r["ui_busy_ns"]) / 1e6
        for r in read(directory, "ui-gpu")
        if r["frame"] in selected
    ]
    metrics: Metrics = {
        "scheduled": len(ids),
        "first_submit_ms": int(rows[0]["at_us"]) / 1e3,
        "first_gui_draw_ms": int(rows[0]["draw_us"]) / 1e3,
        "gpu_samples": len(gpu),
        "presentations": len(presented),
        "min_width": min(widths),
        "max_width": max(widths),
    }
    values: dict[str, list[float]] = {
        "gui_draw": [int(r["draw_us"]) / 1e3 for r in sample],
        "gpu_ui": gpu,
        "present_lag": [
            (presented[r["frame"]] - int(r["at_us"])) / 1e3
            for r in sample
            if r["frame"] in presented
        ],
        "display_interval": [
            (presented[b["frame"]] - presented[a["frame"]]) / 1e3
            for a, b in zip(sample, sample[1:])
            if a["frame"] in presented and b["frame"] in presented
        ],
    }
    if threaded:
        pipeline = read(directory, "pipeline")
        if [int(r["frame"]) for r in pipeline] != ids:
            raise ValueError("Missing or reordered window handoff")
        prior = 0
        for r in pipeline:
            handoff, start, submit, end = (
                int(r[k])
                for k in (
                    "handoff_us",
                    "render_start_us",
                    "queue_submit_us",
                    "present_submit_us",
                )
            )
            if not prior <= handoff <= start <= submit <= end:
                raise ValueError(f"Overlapping ownership of a drawable at {r}")
            prior = end
            if r["next_prepare_start_us"]:
                a, b = int(r["next_prepare_start_us"]), int(r["next_prepare_end_us"])
                overlap = max(0, min(submit, b) - max(start, a))
                if b < a or a < handoff or abs(overlap - int(r["overlap_us"])) > 1:
                    raise ValueError(f"Inconsistent overlap at {r}")
        for name in (
            "worker_canvases",
            "worker_passes",
            "worker_quads",
            "worker_uploads",
        ):
            if name in pipeline[0]:
                metrics[name] = sum(
                    int(row[name]) for row in pipeline if row["frame"] in selected
                )
        if metrics.get("worker_passes") == 0 or metrics.get("worker_quads") == 0:
            raise ValueError(
                "Scroll probe did not encode painter passes and atlas quads on the worker"
            )
        if "deferred_redraws" in pipeline[0]:
            active = [r for r in pipeline if r["frame"] in selected]
            counts = [int(r["deferred_redraws"]) for r in active]
            metrics["deferred_redraws"] = sum(counts)
            metrics["pressured_frames"] = sum(n > 0 for n in counts)
            values["pressure"] = []
            for row, count in zip(active, counts, strict=True):
                delay = int(row["pressure_us"])
                elapsed = int(row["present_submit_us"]) - int(row["handoff_us"])
                if not 0 <= delay <= elapsed + 1 or (not count and delay):
                    raise ValueError(f"Invalid backpressure interval at {row}")
                values["pressure"].append(delay / 1e3)
        values["worker_queue"] = [
            (int(r["render_start_us"]) - int(r["handoff_us"])) / 1e3
            for r in pipeline
            if r["frame"] in selected
        ]
        values["worker"] = [
            (int(r["queue_submit_us"]) - int(r["render_start_us"])) / 1e3
            for r in pipeline
            if r["frame"] in selected
        ]
        values["overlap"] = [
            int(r["overlap_us"]) / 1e3 for r in pipeline if r["frame"] in selected
        ]
        metrics["overlapped_frames"] = sum(t > 0 for t in values["overlap"])
        if not metrics["overlapped_frames"]:
            raise ValueError("The worker did not overlap preparation in this run")
    for key, samples in values.items():
        samples.sort()
        for pct in (50, 95):
            metrics[f"{key}_p{pct}_ms"] = (
                samples[math.ceil(len(samples) * pct / 100) - 1] if samples else None
            )
    return metrics


def run(
    binary: Path, directory: Path, threaded: bool, *flags: str, default: bool = False
) -> Metrics:
    directory.mkdir(parents=True)
    env = dict(
        os.environ,
        XRACK_RENDER_THREAD=str(int(threaded)),
        XRACK_GPU_PASS_INTERVAL="1",
        XRACK_FRAME_PROFILE_DIR=str(directory.resolve()),
    )
    if default:
        env.pop("XRACK_RENDER_THREAD", None)
    subprocess.run([binary.resolve(), *flags], check=True, env=env, timeout=30)
    return summarize(directory, threaded, "--resize" in flags)


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument(
        "--window", type=Path, default=Path("bazel-bin/benchmarks/paint_window")
    )
    parser.add_argument("--output", type=Path, required=True)
    parser.add_argument("--pairs", type=int, default=4)
    parser.add_argument(
        "--baseline",
        type=Path,
        help="Previous paint_window binary with the inline default",
    )
    parser.add_argument(
        "--check-default",
        action="store_true",
        help="Test automatic selection with no thread variable",
    )
    args = parser.parse_args()
    if args.pairs <= 0:
        parser.error("pairs must be positive")
    modes: dict[str, list[Metrics]] = {"inline": [], "threaded": []}
    if args.baseline:
        modes.update({"baseline": [], "baseline_threaded": []})
    summary: dict[str, Metrics] = {}
    for pair in range(args.pairs):
        for mode in list(modes) if pair % 2 == 0 else list(reversed(modes)):
            previous = mode.startswith("baseline")
            modes[mode].append(
                run(
                    args.baseline if previous else args.window,
                    args.output / f"{pair}-{mode}",
                    mode.endswith("threaded"),
                    default=args.check_default and mode in ("threaded", "baseline"),
                )
            )
    for mode, runs in modes.items():
        summary[mode] = {}
        for key in runs[0]:
            samples = [r[key] for r in runs if r[key] is not None]
            summary[mode][key] = statistics.median(samples) if samples else None
    out = {
        "summary": summary,
        "runs": modes,
        "resize": run(
            args.window,
            args.output / "resize",
            True,
            "--resize",
            default=args.check_default,
        ),
        "surface": run(
            args.window,
            args.output / "surface",
            True,
            "--surface",
            default=args.check_default,
        ),
    }
    (args.output / "pipeline.json").write_text(
        json.dumps(out, indent=2) + "\n", encoding="utf-8"
    )
    print(json.dumps(summary, indent=2))


if __name__ == "__main__":
    main()
