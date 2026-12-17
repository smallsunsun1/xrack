"""Join XRack frame records to actual Metal presentations on a common clock."""

from __future__ import annotations

import argparse
import csv
import json
import math
from pathlib import Path
from statistics import median

Row = dict[str, int]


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


def summarize(rows: list[Row], warmup: float, seconds: float) -> dict[str, object]:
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
    return dict(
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


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("directories", nargs="+", type=Path)
    parser.add_argument("--warmup", type=float, default=3)
    parser.add_argument("--seconds", type=float, default=9)
    args = parser.parse_args()
    if args.warmup < 0 or args.seconds <= 0:
        parser.error("choose a nonnegative warmup and a positive duration")
    print(
        json.dumps(
            {
                str(p): summarize(read(p), args.warmup, args.seconds)
                for p in args.directories
            },
            indent=2,
        )
    )


if __name__ == "__main__":
    main()
