"""Relate timed Ironwood retire intervals to producer work and GPU pass spans."""

from __future__ import annotations

import argparse
import csv
import json
import math
from pathlib import Path
from typing import NamedTuple

from window_presentations import (
    ENCODING_FIELDS,
    Row,
    encoding_details,
    encoding_summary,
    gpu_timeline,
)


class Work(NamedTuple):
    step: int
    subframe: int
    update_ns: int
    wait_ns: int
    record_ns: int
    requests: int
    creations: int
    pipeline_ns: int
    creation_ns: int


def analyze(
    log: Path, depth: int, target_fps: int, timeline: Path | None = None
) -> dict[str, object]:
    """All associations describe temporal overlap, not proven causation."""
    if not 1 <= depth <= 3 or target_fps <= 0:
        raise ValueError("expected queue depth 1–3 and a positive target FPS")
    work: dict[int, Work] = {}
    retire: dict[int, tuple[int, int, int]] = {}
    encoding: dict[int, Row] = {}
    header = False
    with log.open() as stream:
        for line in stream:
            if line.startswith("encoding_fields,"):
                if header or next(csv.reader([line]))[1:] != ENCODING_FIELDS:
                    raise ValueError("invalid encoding header")
                header = True
                continue
            if line.startswith("encoding,"):
                values = next(csv.reader([line]))[1:]
                if not header or len(values) != len(ENCODING_FIELDS):
                    raise ValueError("invalid encoding row")
                sample = {k: int(v) for k, v in zip(ENCODING_FIELDS, values) if v}
                if any(
                    k not in sample
                    for k in ENCODING_FIELDS
                    if not k.endswith("_cpu_ns")
                ) or any(v < 0 for v in sample.values()):
                    raise ValueError("invalid encoding value")
                if sample["frame"] in encoding:
                    raise ValueError("duplicate encoding row")
                encoding_details(sample)
                encoding[sample["frame"]] = sample
                continue
            if not line.startswith(("producer,", "retire,")):
                continue
            kind, *args = next(csv.reader([line]))
            frame, *values = map(int, args)
            if frame < 1 or min(values, default=-1) < 0:
                raise ValueError("invalid timing value")
            if kind == "producer":
                if frame in work or len(values) != len(Work._fields):
                    raise ValueError("duplicate or malformed producer")
                work[frame] = Work(*values)
            else:
                if frame in retire or len(values) != 3:
                    raise ValueError("duplicate or malformed retirement")
                retire[frame] = (values[0], values[1], values[2])
    if (
        len(work) < 2
        or sorted(work) != list(range(1, len(work) + 1))
        or sorted(retire) != list(range(2, len(work) + 1))
    ):
        raise ValueError(
            "need one complete --retire-trace replay with producer markers"
        )
    if header and encoding.keys() != work.keys():
        raise ValueError("encoding frames do not match producer frames")
    gpu = gpu_timeline(timeline, set(work)) if timeline is not None else {}
    budget = 1e9 / target_fps
    events: list[dict[str, object]] = []
    for frame, (step, subframe, delta) in sorted(retire.items()):
        if work[frame][:2] != (step, subframe):
            raise ValueError("simulation indices do not match")
        if delta <= budget:
            continue
        # The loop advances FIRST, retires the oldest frame and only
        # then encodes the latest image. The final drain has no producer.
        record = work.get(frame + depth - 1)
        update = work.get(frame + depth)
        span = gpu.get(frame, {})
        observations: list[str] = []
        if record and record.creations:
            observations.append("pipeline_creation")
        if record and record.pipeline_ns > budget / 10:
            observations.append("pipeline_wait_or_creation")
        if record and record.record_ns > budget / 2:
            observations.append("recording")
        if update and update.update_ns > budget / 3:
            observations.append("update")
        if update and update.wait_ns > budget / 2:
            observations.append("fence_wait")
        if span.get("span_ns", 0) > budget:
            observations.append("gpu_span")
        events.append(
            dict(
                frame=frame,
                step=step,
                subframe=subframe,
                interval_ns=delta,
                record_frame=frame + depth - 1 if record else None,
                update_frame=frame + depth if update else None,
                producer=record._asdict() if record else None,
                encoding=encoding_details(encoding[frame + depth - 1])
                if encoding and record
                else None,
                update_ns=update.update_ns if update else None,
                wait_ns=update.wait_ns if update else None,
                gpu=span or None,
                observations=observations or ["unresolved"],
            )
        )
    times = sorted(x[2] for x in retire.values())
    return dict(
        frames=len(work),
        encoding=encoding_summary(list(encoding.values())) if encoding else None,
        intervals=len(times),
        target_fps=target_fps,
        queue_depth=depth,
        p99_ms=times[math.ceil(0.99 * len(times)) - 1] / 1e6,
        missed=len(events),
        requests=sum(w.requests for w in work.values()),
        creations=sum(w.creations for w in work.values()),
        creation_ms=sum(w.creation_ns for w in work.values()) / 1e6,
        events=events,
    )


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("log", type=Path)
    parser.add_argument("--depth", type=int, required=True)
    parser.add_argument("--target-fps", type=int, default=90)
    parser.add_argument("--timeline", type=Path)
    args = parser.parse_args()
    try:
        result = analyze(args.log, args.depth, args.target_fps, args.timeline)
    except (OSError, ValueError) as exc:
        parser.error(str(exc))
    print(json.dumps(result, indent=2))


if __name__ == "__main__":
    main()
