#!/usr/bin/env python3
"""Create an interactive frame report from XRack profiler CSV captures."""

from __future__ import annotations

import argparse
import csv
import json
import math
from pathlib import Path
from typing import TypedDict
from urllib.parse import quote

PHASES: tuple[str, ...] = ("prepare_us", "acquire_us", "draw_us", "gpu_wait_us")
COLUMNS: tuple[str, ...] = (
    "frame",
    "at_us",
    "work_us",
    "budget_us",
    "slow_context",
    *PHASES,
    "input_to_submit_us",
    "evaluations",
    "cache_hits",
    "layouts",
    "layout_reuses",
    "rows",
    "submissions",
)


class ActionSite(TypedDict):
    label: str
    url: str | None


class FrameAction(TypedDict):
    action: int
    phase: str
    at_us: int
    input_at_us: int | None
    callback_us: int | None
    origin: str
    generation: int
    component: str
    element: str
    kind: str
    mounted_item: str
    row_key: str
    declaration: ActionSite | None
    handler: ActionSite | None


def action_site(row: dict[str, str], prefix: str) -> ActionSite | None:
    filename = row.get(f"{prefix}_file")
    if not filename:
        return None
    line = int(row[f"{prefix}_line"])
    column = int(row[f"{prefix}_column"])
    local_path = Path(filename).resolve()
    url = None
    if local_path.is_file():
        url = f"vscode://file/{quote(local_path.as_posix().lstrip('/'), safe='/!$&()*+,-.:;=@_~')}:{line}:{column}"
    return {"label": f"{filename}:{line}:{column}", "url": url}


def read_actions(path: Path, frame_ids: set[int]) -> dict[int, list[FrameAction]]:
    actions: dict[int, list[FrameAction]] = {}
    sidecar = path.with_suffix(".actions.csv")
    if not sidecar.is_file():
        return actions
    with sidecar.open(encoding="utf-8", newline="") as handle:
        for row in csv.DictReader(handle):
            frame = int(row["frame"])
            if frame not in frame_ids:
                continue
            actions.setdefault(frame, []).append(
                {
                    "action": int(row["action"]),
                    "phase": row["phase"],
                    "at_us": int(row["at_us"]),
                    "input_at_us": int(row["input_at_us"])
                    if row.get("input_at_us")
                    else None,
                    "callback_us": int(row["callback_us"])
                    if row["callback_us"]
                    else None,
                    "origin": row["origin"],
                    "generation": int(row["generation"]),
                    "component": row["component"],
                    "element": row["element"],
                    "kind": row["kind"],
                    "mounted_item": row["mounted_item"],
                    "row_key": row["row_key"],
                    "declaration": action_site(row, "source"),
                    "handler": action_site(row, "handler"),
                }
            )
    return actions


class TimingSegment(TypedDict):
    label: str
    kind: str
    start_us: int
    end_us: int
    frame: int | None


class ActionTimeline(TypedDict):
    click: FrameAction
    start_us: int
    segments: list[TimingSegment]
    presented: list[dict[str, int]]


def action_timelines(
    path: Path,
    frames: list[dict[str, int | None]],
    actions: dict[int, list[FrameAction]],
    workers: dict[int, dict[str, int]] | None = None,
) -> list[ActionTimeline]:
    moments: dict[int, list[TimingSegment]] = {}
    presented_frames: dict[int, int] = {}
    sidecar = path.with_suffix(".timeline.csv")
    if sidecar.is_file():
        with sidecar.open(encoding="utf-8", newline="") as handle:
            for row in csv.DictReader(handle):
                start, end = int(row["start_us"]), int(row["end_us"])
                if start < 0 or end < start:
                    raise ValueError(f"{sidecar}: invalid timing range")
                if row["kind"] == "presented":
                    presented_frames[int(row["frame"])] = start
                else:
                    action = int(row["action"])
                    moments.setdefault(action, []).append(
                        {
                            "label": row["name"],
                            "kind": row["kind"],
                            "start_us": start,
                            "end_us": end,
                            "frame": None,
                        }
                    )
    submissions = {
        int(frame["frame"] or 0): int(frame["at_us"] or 0) for frame in frames
    }
    activations: dict[int, tuple[int, FrameAction]] = {}
    results: dict[int, list[tuple[int, FrameAction]]] = {}
    for frame_number, links in actions.items():
        for link in links:
            if link["phase"] == "click":
                activations[link["action"]] = (frame_number, link)
            elif link["phase"] == "result":
                results.setdefault(link["action"], []).append((frame_number, link))

    timelines: list[ActionTimeline] = []
    for action_id, (click_frame, click) in sorted(activations.items()):
        start = click["at_us"] if click["input_at_us"] is None else click["input_at_us"]
        segments: list[TimingSegment] = []
        result_presentations: list[dict[str, int]] = []

        if click["input_at_us"] is not None:
            segments.append(
                {
                    "label": "Click delivered → Callback",
                    "kind": "input",
                    "start_us": start,
                    "end_us": click["at_us"],
                    "frame": click_frame,
                }
            )
        callback_end = click["at_us"] + (click["callback_us"] or 0)
        segments.append(
            {
                "label": "Click callback",
                "kind": "ui",
                "start_us": click["at_us"],
                "end_us": callback_end,
                "frame": click_frame,
            }
        )

        for marker in moments.get(action_id, []):
            label = marker["label"]
            if marker["kind"] == "background":
                segments.append({**marker, "label": f"{label} · Background work"})
            elif marker["kind"] == "write":
                matching_waits = [
                    work
                    for work in moments[action_id]
                    if work["kind"] == "background"
                    and work["label"] == label
                    and work["end_us"] <= marker["start_us"]
                ]
                if matching_waits:
                    ready = max(work["end_us"] for work in matching_waits)
                    segments.append(
                        {
                            "label": f"{label} · Background completion → UI update",
                            "kind": "resume",
                            "start_us": ready,
                            "end_us": marker["start_us"],
                            "frame": None,
                        }
                    )
                segments.append({**marker, "label": f"{label} · Write back"})

        linked_frames = [(click_frame, click), *results.get(action_id, [])]
        for result_index, (frame, link) in enumerate(linked_frames):
            submitted = submissions[frame]
            completed = callback_end if link["phase"] == "click" else link["at_us"]
            label = "Update on click" if link["phase"] == "click" else "Results updated"
            worker = (workers or {}).get(frame)
            if worker and worker["handoff_us"] >= completed:
                handoff = worker["handoff_us"]
                begin = worker["render_start_us"]
                submitted = worker["queue_submit_us"]
                for part, phase, a, b in [
                    ("UI to handoff", "submit", completed, handoff),
                    ("Worker queue", "worker", handoff, begin),
                    ("Encode and submit", "worker", begin, submitted),
                ]:
                    segments.append(
                        {
                            "label": f"{label} · {part} · Frame {frame}",
                            "kind": phase,
                            "start_us": a,
                            "end_us": b,
                            "frame": frame,
                        }
                    )
            elif submitted >= completed:
                segments.append(
                    {
                        "label": f"{label} · Pending submit · Frame {frame}",
                        "kind": "submit",
                        "start_us": completed,
                        "end_us": submitted,
                        "frame": frame,
                    }
                )
            presented = presented_frames.get(frame)
            if presented is not None and presented >= submitted:
                segments.append(
                    {
                        "label": f"{label} · Submit to present · Frame {frame}",
                        "kind": "present",
                        "start_us": submitted,
                        "end_us": presented,
                        "frame": frame,
                    }
                )
                if link["phase"] == "result":
                    result_presentations.append(
                        {
                            "frame": frame,
                            "elapsed_us": presented - start,
                            "result_index": result_index,
                        }
                    )
        timelines.append(
            {
                "click": click,
                "start_us": start,
                "segments": sorted(segments, key=lambda segment: segment["start_us"]),
                "presented": result_presentations,
            }
        )
    return timelines


class Observations(TypedDict):
    events: list[dict[str, str]]
    counters: dict[str, int]


def observations(path: Path, selected: set[int]) -> dict[int, Observations]:
    """Join by submitted frame ID, never by the position of a sampled row."""
    output: dict[int, Observations] = {}
    for suffix in ("pipeline", "causes"):
        companion = path.with_suffix(f".{suffix}.csv")
        if not companion.is_file():
            continue
        with companion.open(encoding="utf-8", newline="") as stream:
            for row in csv.DictReader(stream):
                frame = int(row["frame"])
                if frame not in selected:
                    continue
                item = output.setdefault(frame, {"events": [], "counters": {}})
                if suffix == "pipeline":
                    times = {
                        k: int(row[k])
                        for k in (
                            "handoff_us",
                            "render_start_us",
                            "queue_submit_us",
                            "present_submit_us",
                            "overlap_us",
                            "deferred_redraws",
                            "pressure_us",
                        )
                        if row.get(k)
                    }
                    if not (
                        times["handoff_us"]
                        <= times["render_start_us"]
                        <= times["queue_submit_us"]
                        <= times["present_submit_us"]
                    ):
                        raise ValueError(
                            f"{companion}: out-of-order handoff at frame {frame}"
                        )
                    if "handoff_us" in item["counters"]:
                        raise ValueError(
                            f"{companion}: duplicate handoff at frame {frame}"
                        )
                    if (
                        any(v < 0 for v in times.values())
                        or times.get("pressure_us", 0)
                        > times["present_submit_us"] - times["handoff_us"] + 1
                    ):
                        raise ValueError(
                            f"{companion}: invalid worker interval at frame {frame}"
                        )
                    item["counters"].update(times)
                elif row["kind"] == "summary":
                    item["counters"].update(
                        {
                            k: int(row[k])
                            for k in ("compared", "reused", "reconciled", "truncated")
                        }
                    )
                else:
                    item["events"].append(
                        {
                            k: row[k]
                            for k in (
                                "phase",
                                "kind",
                                "target",
                                "source",
                                "before",
                                "after",
                                "nanos",
                                "bytes",
                            )
                        }
                    )
    return output


class CaptureData(TypedDict):
    observations: dict[int, Observations]
    name: str
    frames: list[dict[str, int | None]]
    actions: dict[int, list[FrameAction]]
    timelines: list[ActionTimeline]
    p95: int
    peak: int
    overBudget: int
    gpuWait: bool


def load_capture(path: Path) -> CaptureData:
    frames: list[dict[str, int | None]] = []
    scores: list[int] = []
    budgets: list[int] = []
    with path.open(encoding="utf-8", newline="") as handle:
        reader = csv.DictReader(handle)
        if not set(COLUMNS).issubset(reader.fieldnames or ()):
            raise ValueError(f"{path}: invalid XRack frame profile header")
        for row in reader:
            frame = {key: int(row[key]) if row.get(key) else None for key in COLUMNS}
            optional = {"gpu_wait_us", "input_to_submit_us"}
            for key, value in frame.items():
                if (value is None and key not in optional) or (
                    value is not None and value < 0
                ):
                    raise ValueError(f"{path}:{reader.line_num}: invalid {key}")
            if frame["work_us"] != sum(frame[phase] or 0 for phase in PHASES):
                raise ValueError(f"{path}:{reader.line_num}: invalid stage sum")
            frames.append(frame)
            scores.append(int(row["work_us"]))
            budgets.append(int(row["budget_us"]))
    if not frames:
        raise ValueError(f"{path}: capture has no submitted frames")
    identifiers = [int(frame["frame"] or 0) for frame in frames]
    if any(left >= right for left, right in zip(identifiers, identifiers[1:])):
        raise ValueError(f"{path}: frame IDs must increase")
    p95 = sorted(scores)[math.ceil(len(scores) * 0.95) - 1]
    actions = read_actions(path, set(identifiers))
    details = observations(path, set(identifiers))
    workers = {
        k: v["counters"] for k, v in details.items() if "handoff_us" in v["counters"]
    }
    for frame in frames:
        timing = workers.get(int(frame["frame"] or 0))
        if timing and frame["at_us"] is not None:
            # The UI CSV timestamps the end of GUI recording. A worker can
            # submit before or after that timestamp. Use its observed fence.
            if frame["input_to_submit_us"] is not None:
                origin = frame["at_us"] - frame["input_to_submit_us"]
                frame["input_to_submit_us"] = max(0, timing["queue_submit_us"] - origin)
            frame["at_us"] = timing["queue_submit_us"]
    return {
        "name": path.stem,
        "frames": frames,
        "actions": actions,
        "observations": details,
        "timelines": action_timelines(path, frames, actions, workers),
        "p95": p95,
        "peak": max(range(len(frames)), key=scores.__getitem__),
        "overBudget": sum(score > budget for score, budget in zip(scores, budgets)),
        "gpuWait": any(frame["gpu_wait_us"] is not None for frame in frames),
    }


def write_perfetto(path: Path, captures: list[CaptureData]) -> None:
    events: list[dict[str, object]] = []
    click_anchor = max(
        (
            capture["timelines"][0]["start_us"]
            for capture in captures
            if capture["timelines"]
        ),
        default=0,
    )
    for index, capture in enumerate(captures, start=1):
        track = index * 100
        first_click = (
            capture["timelines"][0]["start_us"] if capture["timelines"] else None
        )
        offset = 0 if first_click is None else click_anchor - first_click
        events.append(
            {
                "name": "process_name",
                "ph": "M",
                "pid": track,
                "tid": 0,
                "args": {"name": capture["name"]},
            }
        )
        for tid, label in (
            (1, "UI thread"),
            (2, "Tokio background"),
            (3, "Window presentation"),
            (4, "Click to result presented"),
            (5, "Window render worker"),
            (6, "Deferred redraws"),
        ):
            events.append(
                {
                    "name": "thread_name",
                    "ph": "M",
                    "pid": track,
                    "tid": track + tid - 1,
                    "args": {"name": label},
                }
            )
        for frame in capture["frames"]:
            number = frame["frame"]
            observed = (
                capture["observations"].get(number) if number is not None else None
            )
            if observed is not None:
                stats = observed["counters"]
                if "handoff_us" in stats:
                    start, submit, end = (
                        stats[k]
                        for k in (
                            "render_start_us",
                            "queue_submit_us",
                            "present_submit_us",
                        )
                    )
                    for lane, label, begin, finish in [
                        (4, "Worker queue", stats["handoff_us"], start),
                        (4, "Encode and submit", start, submit),
                        (4, "Present call", submit, end),
                        (5, "Deferred redraw", end - stats.get("pressure_us", 0), end),
                    ]:
                        if finish > begin:
                            events.append(
                                {
                                    "name": label,
                                    "ph": "X",
                                    "cat": "xrack.worker",
                                    "pid": track,
                                    "tid": track + lane,
                                    "ts": begin + offset,
                                    "dur": finish - begin,
                                    "args": {
                                        "frame": number,
                                        "deferred_redraws": stats.get(
                                            "deferred_redraws"
                                        ),
                                    },
                                }
                            )
                if frame["at_us"] is not None and observed["events"]:
                    # Bindings have duration but no independent timestamp. Keep
                    # them on a frame marker rather than inventing start times.
                    events.append(
                        {
                            "name": "Observed frame work",
                            "cat": "xrack.scene",
                            "ph": "i",
                            "s": "t",
                            "pid": track,
                            "tid": track,
                            "ts": frame["at_us"] + offset,
                            "args": {
                                "frame": number,
                                "work": observed["events"],
                                **stats,
                            },
                        }
                    )
            for metric in (*PHASES, "work_us", "input_to_submit_us"):
                at = frame["at_us"]
                if at is not None and frame[metric] is not None:
                    events.append(
                        {
                            "name": metric,
                            "ph": "C",
                            "pid": track,
                            "tid": 0,
                            "ts": at + offset,
                            "args": {"us": frame[metric]},
                        }
                    )
        for timeline in capture["timelines"]:
            click = timeline["click"]
            target = ".".join(
                filter(None, (click["component"], click["element"] or click["kind"]))
            )
            action = click["action"]
            args: dict[str, object] = {
                "action_id": action,
                "target": target,
                "origin": click["origin"],
                "source": click["declaration"],
                "handler": click["handler"],
                "row_key": click["row_key"],
                "source_generation": click["generation"],
            }
            first_result = next(
                (
                    result
                    for result in timeline["presented"]
                    if result["result_index"] == 1
                ),
                None,
            )
            if first_result:
                events.append(
                    {
                        "name": f"{target} #{action} · first result on screen",
                        "cat": "xrack.action",
                        "ph": "X",
                        "pid": track,
                        "tid": track + 3,
                        "ts": timeline["start_us"] + offset,
                        "dur": first_result["elapsed_us"],
                        "args": {**args, "frame": first_result["frame"]},
                    }
                )
            for segment in timeline["segments"]:
                kind = segment["kind"]
                if kind == "worker":  # already present on the worker track
                    continue
                tid = {"background": 2, "present": 3, "submit": 3}.get(kind, 1)
                events.append(
                    {
                        "name": segment["label"],
                        "cat": f"xrack.{kind}",
                        "ph": "X",
                        "pid": track,
                        "tid": track + tid - 1,
                        "ts": segment["start_us"] + offset,
                        "dur": segment["end_us"] - segment["start_us"],
                        "args": {**args, "frame": segment["frame"]},
                    }
                )
                if kind == "present":
                    events.append(
                        {
                            "name": f"Presented frame {segment['frame']} · #{action}",
                            "cat": "xrack.presentation",
                            "ph": "I",
                            "pid": track,
                            "tid": track + tid - 1,
                            "s": "t",
                            "ts": segment["end_us"] + offset,
                            "args": {**args, "frame": segment["frame"]},
                        }
                    )
    path.write_text(
        json.dumps({"traceEvents": events}, separators=(",", ":"), ensure_ascii=False),
        encoding="utf-8",
    )


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("captures", nargs="+", type=Path)
    parser.add_argument("-o", "--output", type=Path, required=True)
    parser.add_argument(
        "--perfetto",
        type=Path,
        help="also export action timing and frame counters for Perfetto",
    )
    parser.add_argument(
        "--fragment",
        action="store_true",
        help="emit a fragment for the inline visualizer",
    )
    args = parser.parse_args()
    try:
        captures = [
            load_capture(path)
            for path in args.captures
            if not path.name.endswith(
                (
                    ".actions.csv",
                    ".timeline.csv",
                    ".render.csv",
                    ".passes.csv",
                    ".gpu.csv",
                    ".ui-gpu.csv",
                    ".pipeline.csv",
                    ".causes.csv",
                )
            )
        ]
        if not captures:
            raise ValueError(
                "provide a frame CSV with its optional .actions.csv alongside it"
            )
    except (OSError, ValueError, KeyError) as error:
        parser.error(str(error))
    template = (
        Path(__file__).with_name("ui_frame_report.html").read_text(encoding="utf-8")
    )
    payload = json.dumps(captures, separators=(",", ":"), ensure_ascii=False).replace(
        "<", "\\u003c"
    )
    fragment = template.replace("__XRACK_CAPTURES__", payload)
    if args.fragment:
        document = fragment
    else:
        document = (
            '<!doctype html><html lang="en"><meta charset="utf-8">'
            '<meta name="viewport" content="width=device-width, initial-scale=1">'
            "<title>XRack Frame analysis</title>"
            "<style>html{color-scheme:light dark}body{max-width:1040px;margin:32px auto;"
            "padding:0 18px;font:15px system-ui;--font-size-base:15px;--foreground:CanvasText;"
            "--muted-foreground:GrayText;--border:GrayText;--viz-series-1:#3478d2;"
            "--viz-series-2:#d48429;--viz-series-3:#197f71;--viz-series-4:#9971ce;"
            "--destructive:#d85055}input[type=range]{width:100%}</style>"
            + fragment
            + "</html>"
        )
    args.output.write_text(document, encoding="utf-8")
    if args.perfetto:
        write_perfetto(args.perfetto, captures)


if __name__ == "__main__":
    main()
