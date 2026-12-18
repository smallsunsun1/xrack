"""Analyze asynchronous XRack GPU pass intervals on one device clock.

Overlapping intervals describe observed timestamp coverage, not additive
execution costs. Only compare consecutive frames with matching clock periods.
"""

from __future__ import annotations

import argparse
from collections import defaultdict
import csv
from dataclasses import dataclass, field
import json
import math
from pathlib import Path
from statistics import median

from window_presentations import interval_union

Span = tuple[int, int]
SECOND = 1_000_000_000


@dataclass
class Sample:
    origin: int | None
    period: float | None
    renderer: int
    intervals: list[Span] = field(default_factory=list)
    stages: dict[str, list[Span]] = field(default_factory=dict)
    invalid: bool = False

    def delta(self, following: Sample) -> int | None:
        if (
            self.origin is None
            or following.origin is None
            or not self.period
            or self.period != following.period
            or following.origin < self.origin
        ):
            return None
        # GPU timestamps may already be beyond exact IEEE-754 integer range.
        delta = (following.origin - self.origin) * self.period
        return round(delta) if 0 < delta <= SECOND else None


def distribution(values: list[int]) -> dict[str, float | int]:
    if not values:
        return {"samples": 0}
    seq = sorted(values)
    return dict(
        samples=len(seq),
        p50_ms=median(seq) / 1e6,
        p95_ms=seq[math.ceil(0.95 * len(seq)) - 1] / 1e6,
        p99_ms=seq[math.ceil(0.99 * len(seq)) - 1] / 1e6,
    )


def host_pipeline(
    path: Path, sampled: set[int], first: int, last: int | None
) -> dict[str, object]:
    """Only correlate submissions with the same ID, never subtract GPU and host timestamps."""
    with path.open(newline="") as stream:
        rows = [
            r
            for r in csv.DictReader(stream)
            if int(r["frame"]) >= first and (last is None or int(r["frame"]) <= last)
        ]
    ids = [int(r["frame"]) for r in rows]
    if len(set(ids)) != len(ids):
        raise ValueError("duplicate render submission")
    timings: dict[str, list[int]] = defaultdict(list)
    for r in rows:
        for stage in (
            "prepare",
            "acquire",
            "draw",
            "gate",
            "drawable",
            "drawable_wait",
        ):
            if v := r.get(stage + "_us"):
                if int(v) < 0:
                    raise ValueError("negative host timing")
                timings[stage].append(int(v) * 1000)
    result: dict[str, object] = dict(
        frames=len(rows),
        matched_gpu_samples=len(sampled.intersection(ids)),
        timing={k: distribution(v) for k, v in timings.items()},
    )
    # Time parked in the event loop is separate from active acquisition.
    # A legacy file cannot distinguish asynchronous wakeups from a zero wait.
    if "drawable_wait" in timings:
        waits = [v for v in timings["drawable_wait"] if v > 0]
        result["drawable_wakeups"] = distribution(waits)
    for flag in ("prepare_ahead", "deferred", "prefetched"):
        if rows and all(r.get(flag) in ("0", "1") for r in rows):
            result[flag] = sum(int(r[flag]) for r in rows)
    return result


def submission_gaps(path: Path, first: int, last: int | None) -> dict[str, object]:
    """Relate consecutive host submissions to work measured in the latter frame.

    The signed remainder can include event dispatch, async waits, frame caps
    and timing overlap. It is neither measured GPU time nor idle CPU time.
    """
    prior: tuple[int, int] | None = None
    gaps: list[dict[str, int]] = []
    missing = 0
    lost: int | None = None
    with path.open(newline="") as stream:
        for row in csv.DictReader(stream):
            if lost is not None:
                raise ValueError("unexpected event after stream footer")
            if row["kind"] == "lost":
                lost = int(row["frame"])
                continue
            if row["kind"] == "present":
                continue
            if row["kind"] != "submit":
                raise ValueError("unknown stream event")
            frame = int(row["frame"])
            if frame < first or last is not None and frame > last:
                continue
            at = int(row["time_us"])
            if prior is not None:
                number, previous = prior
                if frame <= number or at < previous:
                    raise ValueError("invalid submission order")
                if frame == number + 1:
                    costs = {
                        stage: int(row[stage])
                        for stage in ("prepare_us", "acquire_us", "draw_us", "gate_us")
                    }
                    if min(costs.values()) < 0:
                        raise ValueError("negative host timing")
                    span = at - previous
                    gaps.append(
                        dict(
                            frame=frame,
                            interval_us=span,
                            remainder_us=span - sum(costs.values()),
                            **costs,
                        )
                    )
                else:
                    missing += frame - number - 1
            prior = frame, at
    if lost is None or lost < 0:
        raise ValueError("missing or invalid stream footer")
    return dict(
        lost_events=lost,
        missing_submissions=missing,
        interval=distribution([r["interval_us"] * 1000 for r in gaps]),
        remainder=distribution([r["remainder_us"] * 1000 for r in gaps]),
        slowest=sorted(gaps, key=lambda r: -r["interval_us"])[:10],
    )


PHASES = (
    "events",
    "tick",
    "redraw",
    "gate",
    "callback",
    "refresh",
    "drawable",
    "acquire",
    "encode_setup",
    "encode",
    "present",
    "tail",
)


def phase_breakdown(
    path: Path, first: int = 1, last: int | None = None
) -> dict[str, object]:
    """Attribute exclusive host time. Rounded endpoints may differ by one microsecond."""
    prior: tuple[int, int] | None = None
    totals: dict[str, list[int]] = defaultdict(list)
    active: dict[str, list[int]] = defaultdict(list)
    longest: list[tuple[int, int, dict[str, int], dict[str, int]]] = []
    max_error = 0
    missing = 0
    with path.open(newline="") as stream:
        reader = csv.DictReader(stream)
        if reader.fieldnames != ["frame", "time_us"] + [
            k + suffix for suffix in ("_ns", "_cpu_ns") for k in PHASES
        ]:
            raise ValueError("unexpected window phases header")
        for r in reader:
            n, t = int(r["frame"]), int(r["time_us"])
            if n <= 0 or t < 0 or None in r or None in r.values():
                raise ValueError("invalid phase sample")
            if n < first or last is not None and n > last:
                continue
            prev = prior
            prior = (n, t)
            if prev is None:
                continue
            if n <= prev[0] or t < prev[1]:
                raise ValueError("window phases out of order")
            if n != prev[0] + 1:
                missing += n - prev[0] - 1
                continue
            wall = {k: int(r[k + "_ns"]) for k in PHASES}
            cpu = {k: int(r[k + "_cpu_ns"]) for k in PHASES if r[k + "_cpu_ns"]}
            if len(cpu) not in (0, len(wall)) or min(*wall.values(), *cpu.values()) < 0:
                raise ValueError("invalid phase timing")
            ns = sum(wall.values())
            error = abs(ns - (t - prev[1]) * 1000)
            if error > 1000:
                raise ValueError(f"frame {n} does not account for its full interval")
            max_error = max(max_error, error)
            for k, v in wall.items():
                totals[k].append(v)
            for k, v in cpu.items():
                active[k].append(v)
            longest.append((ns, n, wall, cpu))
            if len(longest) > 10:
                longest.remove(min(longest))
    return dict(
        intervals=len(totals.get("events", [])),
        missing_submissions=missing,
        max_rounding_ns=max_error,
        wall={k: distribution(v) for k, v in totals.items()},
        cpu={k: distribution(v) for k, v in active.items()},
        slowest=[
            dict(frame=n, interval_ns=ns, wall_ns=wall, cpu_ns=cpu)
            for ns, n, wall, cpu in sorted(longest, reverse=True)
        ],
    )


def analyze(
    path: Path,
    first: int = 1,
    last: int | None = None,
    render: Path | None = None,
    stream_file: Path | None = None,
    phases: Path | None = None,
) -> dict[str, object]:
    if first < 1 or last is not None and last < first:
        raise ValueError("invalid frame interval")
    samples: dict[int, Sample] = {}
    with path.open(newline="") as stream:
        for row in csv.DictReader(stream):
            frame = int(row["frame"])
            if frame < first or last is not None and frame > last:
                continue
            a, b = int(row["start_ns"]), int(row["end_ns"])
            origin = int(row["origin_ticks"]) if row.get("origin_ticks") else None
            period = float(row["tick_ns"]) if row.get("tick_ns") else None
            renderer = int(row["renderer_frame"])
            if frame not in samples:
                samples[frame] = Sample(origin, period, renderer)
            s = samples[frame]
            if (
                int(row["truncated"])
                or not 0 <= a <= b <= SECOND
                or row["domain"] not in ("scene", "ui")
                or (origin, period, renderer) != (s.origin, s.period, s.renderer)
                or (origin is None) != (period is None)
                or origin is not None
                and origin <= 0
                or period is not None
                and not 0 < period <= SECOND
            ):
                s.invalid = True
                continue
            s.intervals.append((a, b))
            s.stages.setdefault(row["domain"] + "/" + row["pass"], []).append((a, b))
    valid = {
        f: s
        for f, s in samples.items()
        if not s.invalid and interval_union(s.intervals) > 0
    }
    stages: dict[str, list[int]] = defaultdict(list)
    spans: dict[int, int] = {}
    covered: dict[int, int] = {}
    for f, s in valid.items():
        spans[f] = max(b for _, b in s.intervals) - min(a for a, _ in s.intervals)
        covered[f] = interval_union(s.intervals)
        for key, intervals in s.stages.items():
            stages[key].append(interval_union(intervals))
    overlaps: list[int] = []
    gaps: list[int] = []
    starts: list[int] = []
    for f, s in valid.items():
        nxt = valid.get(f + 1)
        if nxt is None or (delta := s.delta(nxt)) is None:
            continue
        shifted = [(a + delta, b + delta) for a, b in nxt.intervals]
        starts.append(delta)
        overlaps.append(
            covered[f] + covered[f + 1] - interval_union(s.intervals + shifted)
        )
        gaps.append(max(0, min(a for a, _ in shifted) - max(b for _, b in s.intervals)))
    worst = max(spans, key=lambda f: spans[f], default=None)
    result: dict[str, object] = dict(
        frames=len(valid),
        discarded=len(samples) - len(valid),
        longest_frame=worst,
        span=distribution(list(spans.values())),
        covered=distribution(list(covered.values())),
        start_interval=distribution(starts),
        adjacent_overlap=distribution(overlaps),
        overlapping_pairs=sum(x > 0 for x in overlaps),
        uncovered_gap=distribution(gaps),
        passes={key: distribution(values) for key, values in sorted(stages.items())},
    )
    if render is not None:
        result["host"] = host_pipeline(render, set(valid), first, last)
    if stream_file is not None:
        result["submissions"] = submission_gaps(stream_file, first, last)
    if phases is not None:
        result["phases"] = phase_breakdown(phases, first, last)
    return result


def main() -> None:
    cli = argparse.ArgumentParser(description=__doc__)
    cli.add_argument("timeline", type=Path)
    cli.add_argument(
        "--render", type=Path, help="matching window .render.csv from this capture"
    )
    cli.add_argument(
        "--stream",
        type=Path,
        help="matching window .stream.csv with consecutive submissions",
    )
    cli.add_argument(
        "--phases", type=Path, help="matching exclusive .phases.csv between submissions"
    )
    cli.add_argument("--first", type=int, default=1)
    cli.add_argument("--last", type=int)
    args = cli.parse_args()
    try:
        info = analyze(
            args.timeline, args.first, args.last, args.render, args.stream, args.phases
        )
    except (ValueError, KeyError, OSError, csv.Error, TypeError) as e:
        cli.error(str(e))
    print(json.dumps(info, indent=2, ensure_ascii=False))


if __name__ == "__main__":
    main()
