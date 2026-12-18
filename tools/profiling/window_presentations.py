"""Join XRack frame records to actual Metal presentations on a common clock."""

from __future__ import annotations

import argparse
import csv
import json
import math
from pathlib import Path
from statistics import median

Row = dict[str, int]

STAGES = ("other", "poll", "scene", "scene_submit", "ui", "encode", "submit")
ENCODING_FIELDS = ["frame", "ui_group_hits", "ui_group_builds"] + [
    stage + suffix for suffix in ("_ns", "_cpu_ns") for stage in STAGES
]


def encoding_details(row: Row) -> dict[str, object]:
    """Wall minus thread time can be sleep, a lock or scheduler delay."""
    wall = {s: row[s + "_ns"] for s in STAGES}
    cpu = {s: row[s + "_cpu_ns"] for s in STAGES if s + "_cpu_ns" in row}
    if cpu and len(cpu) != len(STAGES):
        raise ValueError("incomplete thread time sample")
    total = sum(wall.values())
    return dict(
        frame=row["frame"],
        wall_ns=total,
        thread_ns=sum(cpu.values()) if cpu else None,
        gap_ns=max(0, total - sum(cpu.values())) if cpu else None,
        longest=max(wall, key=wall.__getitem__),
        stages=wall,
        thread_stages=cpu or None,
        ui_group_hits=row["ui_group_hits"],
        ui_group_builds=row["ui_group_builds"],
    )


def encoding_summary(rows: list[Row]) -> dict[str, object]:
    times = [sum(r[s + "_ns"] for s in STAGES) for r in rows]
    maximum = times.index(max(times))
    stage_p99 = {}
    for stage in STAGES:
        values = sorted(r[stage + "_ns"] for r in rows)
        stage_p99[stage] = values[math.ceil(0.99 * len(values)) - 1] / 1e6
    return dict(
        samples=len(rows),
        worst=encoding_details(rows[maximum]),
        p99_ms=sorted(times)[math.ceil(0.99 * len(times)) - 1] / 1e6,
        stage_p99_ms=stage_p99,
        ui_group_hits=sum(r["ui_group_hits"] for r in rows),
        ui_group_builds=sum(r["ui_group_builds"] for r in rows),
    )


def read(directory: Path) -> list[Row]:
    (path,) = directory.glob("window-*.render.csv")
    timeline = path.with_name(path.name.replace(".render.csv", ".timeline.csv"))
    with timeline.open() as stream:
        presented = {
            int(r["frame"]): int(r["start_us"])
            for r in csv.DictReader(stream)
            if r["kind"] == "presented" and r["frame"]
        }
    with path.open() as stream:
        rows = [{k: int(v) for k, v in r.items() if v} for r in csv.DictReader(stream)]
    for row in rows:
        if row["frame"] in presented:
            row["presented_us"] = presented[row["frame"]]
    return rows


def percentile(values: list[int], q: float) -> float | None:
    if not values:
        return None
    return sorted(values)[math.ceil(len(values) * q) - 1] / 1000


def summarize(
    rows: list[Row], warmup: float, seconds: float, target_fps: int | None = None
) -> dict[str, object]:
    if not rows:
        raise ValueError("empty native frame profile")
    start = rows[0]["at_us"] + round(warmup * 1e6)
    stop = start + round(seconds * 1e6)
    if rows[-1]["at_us"] < stop:
        raise ValueError("profile is shorter than the selected interval")
    submitted = [r for r in rows if start <= r["at_us"] < stop]
    frames = sorted(
        (r for r in submitted if "presented_us" in r), key=lambda r: r["presented_us"]
    )
    if len(frames) < 2:
        raise ValueError("no usable Metal presentation feedback")
    if len(frames) != len(submitted):
        raise ValueError(
            f"incomplete Metal feedback for selected interval "
            f"({len(frames)} of {len(submitted)} frames matched)"
        )
    changes = [
        r
        for i, r in enumerate(frames)
        if i == 0 or r["revision"] != frames[i - 1]["revision"]
    ]
    times = sorted({r["presented_us"] for r in frames})
    if len(times) < 2:
        raise ValueError("no distinct presentations")
    dt = [b - a for a, b in zip(times, times[1:])]
    latency = [
        r["presented_us"] - r["at_us"] + r["input_to_submit_us"]
        for r in frames
        if "input_to_submit_us" in r
    ]
    lag = [r["presented_us"] - r["at_us"] for r in frames]
    interval = (times[-1] - times[0]) / 1e6
    result: dict[str, object] = dict(
        submitted=len(submitted),
        presented=len(times),
        unmatched=len(submitted) - len(frames),
        duplicate_timestamps=len(frames) - len(times),
        surface=sorted({(r["width"], r["height"]) for r in frames}),
        raster=sorted(
            {
                (r["raster_width"], r["raster_height"], r["samples"])
                for r in frames
                if r["draws"]
            }
        ),
        rendered=sum(r["draws"] > 0 for r in frames),
        interval_s=interval,
        fps=(len(times) - 1) / interval,
        revision_hz=(len(changes) - 1) / interval,
        interval_p50_ms=median(dt) / 1000,
        interval_p95_ms=percentile(dt, 0.95),
        interval_p99_ms=percentile(dt, 0.99),
        worst_ms=max(dt) / 1000,
        over_60hz=sum(t > 16670 for t in dt),
        over_60hz_pct=100 * sum(t > 16670 for t in dt) / len(dt),
        prepare_ms=median(r["prepare_us"] for r in frames) / 1000,
        acquire_ms=median(r["acquire_us"] for r in frames) / 1000,
        draw_ms=median(r["draw_us"] for r in frames) / 1000,
        submit_to_display_ms=median(lag) / 1000,
        input_samples=len(latency),
        event_to_display_p50_ms=median(latency) / 1000 if latency else None,
        event_to_display_p95_ms=percentile(latency, 0.95),
        event_to_display_p99_ms=percentile(latency, 0.99),
    )
    if target_fps is not None:
        if target_fps <= 0:
            raise ValueError("target FPS must be positive")
        misses = sum(delta * target_fps > 1_000_000 for delta in dt)
        result.update(
            target_fps=target_fps,
            budget_ms=1000 / target_fps,
            over_budget=misses,
            over_budget_pct=100 * misses / len(dt),
        )
    return result


def gpu_passes(path: Path, selected: set[int]) -> dict[str, object]:
    """Aggregate valid passes within a frame before comparing frames."""
    spans: dict[int, int] = {}
    totals: dict[str, dict[int, int]] = {}
    dropped: set[int] = set()
    with path.open() as stream:
        for row in csv.DictReader(stream):
            frame = int(row["frame"])
            if frame not in selected:
                continue
            if int(row["truncated"]) or not row["span_ns"]:
                dropped.add(frame)
                continue
            span = int(row["span_ns"])
            if span <= 0 or spans.setdefault(frame, span) != span:
                dropped.add(frame)
                continue
            group = totals.setdefault(row["pass"], {})
            group[frame] = group.get(frame, 0) + int(row["gpu_ns"])

    def timings(values: dict[int, int]) -> dict[str, object]:
        nanos = sorted(t for f, t in values.items() if f not in dropped)
        if not nanos:
            return {"samples": 0}
        return {
            "samples": len(nanos),
            "p50_ms": median(nanos) / 1e6,
            "p95_ms": nanos[math.ceil(0.95 * len(nanos)) - 1] / 1e6,
            "max_ms": nanos[-1] / 1e6,
        }

    return {
        "viewport_span": timings(spans),
        "incomplete_frames": len(dropped),
        "passes": {name: timings(times) for name, times in sorted(totals.items())},
    }


def interval_union(intervals: list[tuple[int, int]]) -> int:
    """Measure covered ticks once even when different pipelines overlap."""
    covered = 0
    last = 0
    for begin, end in sorted(intervals):
        covered += max(0, end - max(begin, last))
        last = max(last, end)
    return covered


def gpu_timeline(path: Path, selected: set[int]) -> dict[int, Row]:
    """Group recorded intervals by host frame, ignoring invalid captures."""
    good: dict[int, dict[str, list[tuple[int, int]]]] = {}
    bad: set[int] = set()
    with path.open() as stream:
        for row in csv.DictReader(stream):
            frame = int(row["frame"])
            if frame not in selected:
                continue
            begin, end = int(row["start_ns"]), int(row["end_ns"])
            domain = row["domain"]
            if (
                int(row["truncated"])
                or begin < 0
                or end < begin
                or domain not in {"scene", "ui"}
            ):
                bad.add(frame)
                continue
            good.setdefault(frame, {}).setdefault(domain, []).append((begin, end))
    result: dict[int, Row] = {}
    for frame, stages in good.items():
        if frame in bad:
            continue
        scene = stages.get("scene", [])
        ui = stages.get("ui", [])
        intervals = scene + ui
        covered = interval_union(intervals)
        span = max(end for _, end in intervals) - min(begin for begin, _ in intervals)
        if not 0 < span <= 1_000_000_000:
            continue
        values: Row = {"span_ns": span, "covered_ns": covered}
        if ui:
            values["ui_ns"] = interval_union(ui)
        if scene:
            values["scene_ns"] = interval_union(scene)
        if ui and scene:
            values["overlap_ns"] = values["ui_ns"] + values["scene_ns"] - covered
        result[frame] = values
    return result


def report(
    directory: Path, warmup: float, seconds: float, target_fps: int | None
) -> dict[str, object]:
    rows = read(directory)
    result = summarize(rows, warmup, seconds, target_fps)
    start = rows[0]["at_us"] + round(warmup * 1e6)
    stop = start + round(seconds * 1e6)
    frames = [r for r in rows if start <= r["at_us"] < stop]
    if any("redraw_at_us" in r for r in frames):
        previous = {b["frame"]: a["at_us"] for a, b in zip(rows, rows[1:])}
        before_redraw = [
            r["redraw_at_us"] - previous[r["frame"]]
            for r in frames
            if r["frame"] in previous and "redraw_at_us" in r
        ]
        result.update(
            prefetched=sum(r.get("prefetched", 0) for r in frames),
            gate_stalls=sum(r.get("gate_us", 0) > 0 for r in frames),
            gate_p95_ms=percentile([r.get("gate_us", 0) for r in frames], 0.95),
            submit_to_redraw_p95_ms=percentile(before_redraw, 0.95),
            drawable_p95_ms=percentile(
                [r["drawable_us"] for r in frames if "drawable_us" in r], 0.95
            ),
            acquire_p95_ms=percentile([r["acquire_us"] for r in frames], 0.95),
        )
    measured = [r for r in frames if "scene_submit_ns" in r]
    if measured:
        result["encoding"] = encoding_summary(measured)
    if any("creation_ns" in r for r in frames):
        result["pipelines"] = {
            "device_requests": sum(r.get("pipeline_requests", 0) for r in frames),
            "driver_creations": sum(r.get("pipeline_creations", 0) for r in frames),
            "creation_ms": sum(r.get("creation_ns", 0) for r in frames) / 1e6,
            "frames_with_creation": [
                r["frame"] for r in frames if r.get("pipeline_creations", 0)
            ],
        }
    (render,) = directory.glob("window-*.render.csv")
    passes = render.with_name(render.name.removesuffix(".render.csv") + ".passes.csv")
    if passes.exists():
        result["gpu"] = gpu_passes(passes, {r["frame"] for r in frames})
    gpu = render.with_name(render.name.removesuffix(".render.csv") + ".gpu.csv")
    if gpu.exists():
        intervals = gpu_timeline(gpu, {r["frame"] for r in frames})
        stats: dict[str, object] = {}
        for key in ("span_ns", "covered_ns", "scene_ns", "ui_ns", "overlap_ns"):
            samples = sorted(row[key] for row in intervals.values() if key in row)
            if samples:
                stats[key.removesuffix("_ns")] = {
                    "samples": len(samples),
                    "p50_ms": median(samples) / 1e6,
                    "p95_ms": samples[math.ceil(0.95 * len(samples)) - 1] / 1e6,
                }
        result["timed_passes"] = stats
    return result


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("directories", nargs="+", type=Path)
    parser.add_argument("--warmup", type=float, default=3)
    parser.add_argument("--seconds", type=float, default=9)
    parser.add_argument(
        "--target-fps",
        type=int,
        help="count actual display intervals above this frame budget",
    )
    args = parser.parse_args()
    if args.target_fps is not None and args.target_fps <= 0:
        parser.error("target FPS must be positive")
    if args.warmup < 0 or args.seconds <= 0:
        parser.error("choose a nonnegative warmup and a positive duration")
    print(
        json.dumps(
            {
                str(p): report(p, args.warmup, args.seconds, args.target_fps)
                for p in args.directories
            },
            indent=2,
        )
    )


if __name__ == "__main__":
    main()
