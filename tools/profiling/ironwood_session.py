"""Analyze a bounded XRack stream and optional Ironwood room telemetry."""

from __future__ import annotations

import argparse
import csv
import json
import math
from pathlib import Path
from statistics import mean, median
from typing import NamedTuple


class Frame(NamedTuple):
    number: int
    at: int
    revision: int
    width: int
    height: int
    raster_width: int
    raster_height: int
    samples: int
    draws: int
    prepare: int
    acquire: int
    draw: int
    gate: int
    lights: int
    creations: int
    creation_ns: int
    record_ns: int
    thread_ns: int
    scaling: int
    switches: int


class Match(NamedTuple):
    time_ms: int
    tick: int
    mask: int
    east: int
    west_support: int
    east_support: int
    repairs: int
    west_units: int
    east_units: int
    figures: int
    projectiles: int
    damage_notes: int
    replacements: int
    west_commands: int
    east_commands: int
    west_support_commands: int
    east_support_commands: int
    digest: int


def load(path: Path) -> tuple[list[Frame], dict[int, int], int]:
    frames: list[Frame] = []
    displayed: dict[int, int] = {}
    lost = None
    with path.open(newline="") as stream:
        rows = csv.reader(stream)
        header = next(rows, [])
        if len(header) != 21 or header[:3] != ["kind", "frame", "time_us"]:
            raise ValueError("invalid stream header")
        for row in rows:
            if not row or lost is not None:
                raise ValueError("unexpected event after stream end or empty row")
            tag, *raw = row
            data = list(map(int, raw))
            if len(data) < 2 or min(data) < 0:
                raise ValueError("invalid stream event")
            if tag == "submit" and len(data) == 20:
                f = Frame(*data)
                if (
                    f.number < 1
                    or frames
                    and (f.number <= frames[-1].number or f.at < frames[-1].at)
                ):
                    raise ValueError("duplicate or out-of-order submission")
                frames.append(f)
            elif (
                tag == "present"
                and len(data) == 2
                and data[0] > 0
                and data[1] > 0
                and data[0] not in displayed
            ):
                displayed[data[0]] = data[1]
            elif tag == "lost" and len(data) == 2:
                lost = data[0]
            else:
                raise ValueError("unrecognized or duplicate event")
    if lost is None or not frames:
        raise ValueError("incomplete stream, wait for normal window shutdown")
    if not lost and (
        frames[-1].number != len(frames) or any(i > len(frames) for i in displayed)
    ):
        raise ValueError("missing producer record")
    return frames, displayed, lost


def percentile(values: list[int], p: float) -> int:
    return sorted(values)[math.ceil(len(values) * p) - 1]


def summarize(
    frames: list[Frame], present: dict[int, int], target: int
) -> dict[str, object]:
    if not frames:
        return {"submitted": 0, "presented": 0, "fps": None}
    received = [present[f.number] for f in frames if f.number in present]
    times = sorted(set(received))
    gaps = [b - a for a, b in zip(times, times[1:])]
    active = [f for f in frames if f.draws]
    result: dict[str, object] = dict(
        submitted=len(frames),
        presented=len(times),
        unmatched=len(frames) - len(received),
        duplicate_times=len(received) - len(times),
        drawn=len(active),
        intervals=len(gaps),
        fps=None,
        start_frame=frames[0].number,
        end_frame=frames[-1].number,
        surfaces=sorted({(f.width, f.height) for f in frames}),
        rasters=sorted({(f.raster_width, f.raster_height, f.samples) for f in active}),
        prepare_ms=median(f.prepare for f in frames) / 1000,
        draw_ms=median(f.draw for f in frames) / 1000,
        prepare_p99_ms=percentile([f.prepare for f in frames], 0.99) / 1000,
        draw_p99_ms=percentile([f.draw for f in frames], 0.99) / 1000,
        cpu_work_ms=median(f.prepare + f.draw for f in frames) / 1000,
        creations=sum(f.creations for f in frames),
        creation_ms=sum(f.creation_ns for f in frames) / 1e6,
        draws=median(f.draws for f in frames),
        lights=median(f.lights for f in frames),
        scale_switches=sum(f.switches for f in frames),
        scale_presentations=sum(f.scaling for f in frames),
    )
    if gaps:
        span = times[-1] - times[0]
        over = sum(g * target > 1_000_000 for g in gaps)
        result.update(
            fps=len(gaps) * 1e6 / span,
            span_s=span / 1e6,
            p50_ms=median(gaps) / 1000,
            p95_ms=percentile(gaps, 0.95) / 1000,
            p99_ms=percentile(gaps, 0.99) / 1000,
            worst_ms=max(gaps) / 1000,
            over=over,
            over_pct=100 * over / len(gaps),
        )
    return result


def network(log: Path) -> dict[str, object]:
    rows: list[Match] = []
    errors: list[str] = []
    if not log.exists():
        return {}
    for line in log.read_text().splitlines():
        if line.startswith("match_error,"):
            errors.append(line)
        if not line.startswith("match,"):
            continue
        data = list(map(int, line.split(",")[1:]))
        if len(data) != len(Match._fields):
            raise ValueError("invalid match record")
        rows.append(Match(*data))
    if not rows:
        return {"errors": errors}
    end = rows[-1]
    settled = [r for r in rows if r.time_ms >= 2000] or rows
    return dict(
        errors=errors,
        seconds=end.time_ms / 1000,
        samples=len(rows),
        tick=end.tick,
        verified_tick_rate=(end.tick - rows[0].tick)
        * 1000
        / max(1, end.time_ms - rows[0].time_ms),
        occupied=sum(r.mask == 15 for r in rows),
        repairs=end.repairs,
        orders=end[13:17],
        peer_ticks=[end.tick, end.east, end.west_support, end.east_support],
        max_tick_difference=max(max(abs(r.tick - t) for t in r[3:6]) for r in settled),
        west=mean(r.west_units for r in settled),
        east=mean(r.east_units for r in settled),
        figures=mean(r.figures for r in settled),
        projectiles=mean(r.projectiles for r in settled),
        replacements=end.replacements,
        digest=str(end.digest),
    )


def analyze(
    folder: Path, target: int = 90, warmup: float = 3, seconds: float | None = None
) -> dict[str, object]:
    if (
        target <= 0
        or not math.isfinite(warmup)
        or warmup < 0
        or seconds is not None
        and (seconds <= 0 or not math.isfinite(seconds))
    ):
        raise ValueError("invalid measurement interval or FPS")
    paths = list(folder.glob("window-*.stream.csv"))
    if len(paths) != 1:
        raise ValueError("expected a single window stream")
    frames, present, lost = load(paths[0])
    epoch = frames[0].at
    begin = epoch + round(warmup * 1e6)
    stop = frames[-1].at + 1 if seconds is None else begin + round(seconds * 1e6)
    chosen = [f for f in frames if begin <= f.at < stop]
    if not chosen:
        raise ValueError("selected interval has no frames")
    buckets: dict[int, list[Frame]] = {}
    for f in frames:
        buckets.setdefault((f.at - epoch) // 1_000_000, []).append(f)
    count = (frames[-1].at - epoch) // 1_000_000 + 1
    return dict(
        target=target,
        warmup_s=warmup,
        lost=lost,
        window_s=(frames[-1].at - epoch) / 1e6,
        full=summarize(frames, present, target),
        selected=summarize(chosen, present, target),
        network=network(folder / "play.log"),
        minutes=[
            summarize(
                [f for f in frames if k * 1e6 <= f.at - epoch < (k + 60) * 1e6],
                present,
                target,
            )
            for k in range(0, count, 60)
        ],
        seconds=[summarize(buckets.get(k, []), present, target) for k in range(count)],
    )


def main() -> None:
    cli = argparse.ArgumentParser(description=__doc__)
    cli.add_argument("folder", type=Path)
    cli.add_argument("--target-fps", type=int, default=90)
    cli.add_argument("--warmup", type=float, default=3)
    cli.add_argument("--seconds", type=float)
    args = cli.parse_args()
    try:
        result = analyze(args.folder, args.target_fps, args.warmup, args.seconds)
    except (OSError, ValueError) as e:
        cli.error(str(e))
    print(json.dumps(result, indent=2))


if __name__ == "__main__":
    main()
