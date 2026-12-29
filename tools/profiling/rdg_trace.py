"""Export XRack frame graph captures as local Perfetto JSON traces."""

import argparse
import json
from itertools import count
from pathlib import Path


def interval(start: int, end: int) -> tuple[int, int]:
    if type(start) is not int or type(end) is not int or not 0 <= start <= end:
        raise ValueError(f"invalid GPU interval [{start!r}, {end!r}]")
    return start, end


def timed_passes(frame: dict) -> dict[int, dict]:
    """Only attach costs to a graph that the recorder matched as a whole."""
    plans = [
        graph["plan"]
        for graph in frame["graphs"]
        if graph["scope"] == "frame attachments"
    ]
    if len(plans) != 1:
        return {}
    plan = plans[0]
    path = plan["metrics"]["path"]
    tasks = plan["tasks"]
    timeline = frame["timeline"]
    if path["work_ns"] is None or len(tasks) != len(timeline):
        return {}
    labels = {task["id"]: task["label"] for task in tasks}
    if len(labels) != len(tasks):
        raise ValueError("duplicate frame pass ID")
    resources = {item["id"]: item["label"] for item in plan["resources"]}
    chain = set(path["tasks"])
    result = {}
    for index, (task, gpu) in enumerate(zip(tasks, timeline)):
        if (
            task["label"] != gpu["name"]
            or task["gpu_ns"] != gpu["end_ns"] - gpu["start_ns"]
        ):
            return {}
        result[index] = {
            "pass_id": task["id"],
            "pipeline": task["pipe"],
            "wave": task["wave"],
            "weighted_path": task["id"] in chain,
            "predecessors": task["dependencies"],
            "dependencies": [f"{key} {labels[key]}" for key in task["dependencies"]],
            "bindings": [
                f"{item['resource']} {resources[item['resource']]} "
                f"{item['access']} [{item['start']}, {item['end']})"
                for item in task["uses"]
            ],
            "waits": task["waits"],
            "transitions": task["transitions"],
            "resolves": task["resolves"],
            "discard": task["discard"],
        }
    return result


class Trace:
    def __init__(self):
        self.events = []
        self.ids = count(1)
        self.flows = count(1)

    def process(self, name: str) -> None:
        self.pid = next(self.ids)
        self.lanes = {}
        self.events.append(
            {
                "ph": "M",
                "name": "process_name",
                "pid": self.pid,
                "tid": self.pid,
                "args": {"name": f"{name} · relative time"},
            }
        )

    def span(
        self, track: str, label: str, category: str, start: int, end: int, args: dict
    ) -> dict:
        # Crossing slices on one thread are ambiguous in the Chrome JSON format.
        lanes = self.lanes.setdefault(track, {})
        tid = next((tid for tid, last in lanes.items() if last <= start), None)
        if tid is None:
            tid = next(self.ids)
            name = f"{track} ({len(lanes) + 1})" if lanes else track
            self.events.append(
                {
                    "ph": "M",
                    "name": "thread_name",
                    "pid": self.pid,
                    "tid": tid,
                    "args": {"name": name},
                }
            )
        lanes[tid] = end
        event = {
            "pid": self.pid,
            "tid": tid,
            "name": label,
            "cat": category,
            "ts": start / 1000,
            "args": args,
        }
        if end > start:
            event.update(ph="X", dur=(end - start) / 1000)
        else:
            event.update(ph="i", s="t")
        self.events.append(event)
        return event

    def frame(self, frame: dict, number: int) -> None:
        self.process(f"Frame {number}")
        timeline = frame["timeline"]
        ranges = [interval(g["start_ns"], g["end_ns"]) for g in timeline]
        passes = timed_passes(frame)
        summary = {
            key: frame[key]
            for key in (
                "gpu",
                "issues",
                "feedback",
                "screen_pso",
                "joint_trial",
                "joint_replay",
            )
            if frame.get(key)
        }
        summary["events"] = [
            event for event in frame["events"] if event["type"] != "queues"
        ]
        summary["timed_graph"] = bool(passes)
        self.span("Capture", "Frame metadata", "xrack.report", 0, 0, summary)
        recorded = {}
        for i in sorted(range(len(timeline)), key=ranges.__getitem__):
            gpu = timeline[i]
            args = passes.get(i, {})
            item = self.span(gpu["domain"], gpu["name"], "xrack.gpu", *ranges[i], args)
            if args:
                recorded[args["pass_id"]] = item
        for target in recorded.values():
            for predecessor in target["args"]["predecessors"]:
                self.dependency(recorded[predecessor], target)
        submissions = [event for event in frame["events"] if event["type"] == "queues"]
        for index, sample in enumerate(submissions, 1):
            self.process(f"Frame {number} · queue sample {index} · {sample['policy']}")
            for name, key in (
                ("Compute", "compute_range"),
                ("Graphics", "graphics_range"),
                ("Join window", "join_range"),
            ):
                start, end = interval(*sample[key])
                if end > sample["gpu_ns"]:
                    raise ValueError("queue range exceeds submission")
                if end == start:
                    continue
                track = (
                    "Compute"
                    if name == "Compute" and sample["independent"]
                    else "Graphics"
                )
                self.span(track, name, "xrack.queue", start, end, sample)

    def dependency(self, source: dict, target: dict) -> None:
        if source["ts"] >= target["ts"] or "dur" not in source or "dur" not in target:
            return
        link = {
            "name": "Dependency",
            "cat": "xrack.edge",
            "id": next(self.flows),
            "pid": self.pid,
        }
        self.events.append(dict(**link, ph="s", tid=source["tid"], ts=source["ts"]))
        self.events.append(
            dict(**link, ph="f", bp="e", tid=target["tid"], ts=target["ts"])
        )


def export(capture: dict, selected: int | None = None) -> dict:
    if capture["format"] == "xrack.rdg.v2":
        frames = [capture]
    elif capture["format"] == "xrack.history.v2":
        frames = capture["frames"]
    else:
        raise ValueError("expected xrack.rdg.v2 or xrack.history.v2")
    trace = Trace()
    seen = set()
    for frame in frames:
        if frame["format"] != "xrack.rdg.v2":
            raise ValueError("expected xrack.rdg.v2 frame")
        number = frame.get("id", 1) if frame is capture else frame["id"]
        if type(number) is not int or number < 0 or number in seen:
            raise ValueError("invalid or duplicate frame ID")
        seen.add(number)
        if selected is None or selected == number:
            trace.frame(frame, number)
    if not trace.events:
        raise ValueError("capture has no matching frames")
    return {"traceEvents": trace.events}


def main(argv=None) -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("capture", type=Path, help="Insights or FrameHistory JSON")
    parser.add_argument("--frame", type=int, help="only export this recorded frame ID")
    parser.add_argument("-o", "--output", type=Path, required=True)
    args = parser.parse_args(argv)
    try:
        if args.output.exists() and args.capture.samefile(args.output):
            raise ValueError("output would overwrite the input capture")
        capture = json.loads(args.capture.read_text(encoding="utf-8-sig"))
        data = json.dumps(
            export(capture, args.frame),
            allow_nan=False,
            ensure_ascii=False,
            separators=(",", ":"),
        )
        args.output.write_text(data, encoding="utf-8")
    except (OSError, ValueError, TypeError, KeyError, AttributeError) as error:
        parser.error(f"cannot export capture ({error})")


if __name__ == "__main__":
    main()
