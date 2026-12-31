"""Export XRack frame graph captures as local Perfetto JSON traces."""

import argparse
import json
from itertools import count, pairwise
from pathlib import Path


def interval(start: int, end: int) -> tuple[int, int]:
    if type(start) is not int or type(end) is not int or not 0 <= start <= end:
        raise ValueError(f"invalid trace interval [{start!r}, {end!r}]")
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
            "read_bytes": task["read_bytes"],
            "write_bytes": task["write_bytes"],
            "recorded": task["recorded"],
            "causes": task["causes"],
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
                "pending_workers",
                "pending_timings",
            )
            if frame.get(key)
        }
        summary["events"] = [
            event
            for event in frame["events"]
            if event["type"] not in ("queues", "recording", "preparation")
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
        plans = {}
        for event in frame["events"]:
            ticket = event.get("timing_id")
            if event["type"] != "queue_plan" or ticket is None:
                continue
            if type(ticket) is not int or ticket < 1 or ticket in plans:
                raise ValueError("invalid or repeated queue timing ID")
            plans[ticket] = event
        submitted = {}
        for graph in frame["graphs"]:
            ticket = graph["plan"].get("timing_id")
            if ticket is None:
                continue
            if (
                type(ticket) is not int
                or ticket not in plans
                or ticket in submitted
                or graph["scope"] not in ("queue submission", "worker/queue submission")
            ):
                raise ValueError("invalid graph for queue timing")
            submitted[ticket] = graph["plan"]
        for sample in frame["events"]:
            if sample["type"] not in ("queues", "rejected_clock"):
                continue
            ticket = sample.get("timing_id")
            if type(ticket) is not int or ticket not in plans:
                raise ValueError("queue timing does not belong to this frame")
            plan = plans.pop(ticket)
            if sample["type"] == "rejected_clock":
                reason = sample.get("reason")
                if not isinstance(reason, str) or not reason.strip():
                    raise ValueError("missing queue timestamp rejection reason")
                continue
            if (
                sample["policy"] != plan["policy"]
                or type(sample["independent"]) is not bool
                or sample["independent"] != plan["independent"]
            ):
                raise ValueError("wrong policy for queue timing")
            self.process(f"Frame {number} · submission {ticket} · {sample['policy']}")
            self.queues(sample, plan)
            if sample["commands"]:
                if sample["command_error"] or ticket not in submitted:
                    raise ValueError("unmatched command timing")
                self.commands(sample, submitted[ticket])
            elif sample["command_error"]:
                self.span(
                    "Diagnostics",
                    "Rejected command timestamps",
                    "xrack.report",
                    0,
                    0,
                    {"timing_id": ticket, "reason": sample["command_error"]},
                )
        pending = frame.get("pending_timings", 0)
        if type(pending) is not int or pending != len(plans):
            raise ValueError(
                "pending timestamp count differs from unmeasured submissions"
            )

        groups = [
            event
            for event in frame["events"]
            if event["type"] in ("recording", "preparation")
        ]
        # Worker handoffs share a frame clock. Identical plan keys may
        # occur in both the planned and submitted copies of one graph.
        task_maps = {
            plan["plan_key"]: {t["id"]: t["label"] for t in plan["tasks"]}
            for graph in frame["graphs"]
            if (plan := graph["plan"]).get("plan_key")
        }
        common = []
        for index, group in enumerate(groups, 1):
            if group.get("offset_ns") is not None:
                interval(0, group["offset_ns"])
                common.append(group)
            else:
                self.process(f"Frame {number} · CPU {index} · {group['mode']}")
                self.recording(group)
        if common:
            self.process(f"Frame {number} · CPU")
            for group in sorted(common, key=lambda g: g["offset_ns"]):
                key = group.get("plan_key")
                if key is not None and not isinstance(key, str):
                    raise ValueError("invalid recording plan key")
                self.recording(group, task_maps.get(key))

    def recording(self, group: dict, tasks: dict | None = None) -> None:
        """Project one clock only when the capture supplies its offset."""
        offset = group.get("offset_ns") or 0
        _, limit = interval(0, group["elapsed_ns"])
        spans = group["spans"]
        threads = group["threads"]
        if (
            type(threads) is not int
            or not 0 <= threads <= len(spans)
            or len(spans) != len(group["ranges"])
        ):
            raise ValueError("inconsistent recording dimensions")
        ordered = []
        for index, (job, span) in enumerate(zip(group["ranges"], spans, strict=True)):
            lo, hi = interval(*job)
            start, end = interval(span["start_ns"], span["end_ns"])
            worker = span["worker"]
            if (
                type(worker) is not int
                or not 0 <= worker < threads
                or lo == hi
                or end > limit
            ):
                raise ValueError("invalid recording span")
            ordered.append((start, end, index, worker, lo, hi))
        previous = {}
        for start, end, index, worker, lo, hi in sorted(ordered):
            if start < previous.get(worker, 0):
                raise ValueError("overlapping work on one CPU thread")
            previous[worker] = end
            values = spans[index]
            linked = values.get("tasks", [])
            if (
                not isinstance(linked, list)
                or any(type(task) is not int or task < 0 for task in linked)
                or len(set(linked)) != len(linked)
                or tasks is not None
                and any(task not in tasks for task in linked)
            ):
                raise ValueError("invalid CPU pass link")
            thread = values.get("thread_id", f"Thread {worker + 1}")
            if not isinstance(thread, str) or not thread:
                raise ValueError("invalid CPU thread identity")
            self.span(
                thread,
                values.get("name") or f"Chunk {index + 1}",
                "xrack.cpu",
                offset + start,
                offset + end,
                {
                    "start": lo,
                    "end_exclusive": hi,
                    "group_ns": limit,
                    "offset_ns": group.get("offset_ns"),
                    "plan_key": group.get("plan_key"),
                    "pass_ids": linked,
                    "labels": [tasks[task] for task in linked]
                    if tasks is not None
                    else [],
                    "mode": group["mode"],
                    "origin": group.get("thread", "caller"),
                },
            )
        if len(previous) != threads:
            raise ValueError("unobserved recording thread")

    def queues(self, sample: dict, plan: dict) -> None:
        """Preserve individual fork/join windows in the submission clock."""
        windows = sample["intervals"]
        if not isinstance(windows, list) or not windows:
            raise ValueError("expected at least one queue interval")
        if len(windows) != len(plan["segments"]):
            raise ValueError("timing does not cover all queue intervals")
        _, limit = interval(0, sample["gpu_ns"])
        boundary = 0
        total = {"compute_ns": 0, "graphics_ns": 0, "overlap_ns": 0}
        for i, window in enumerate(windows, 1):
            compute = interval(*window["compute"])
            draw = interval(*window["graphics"])
            join = interval(*window["join"])
            if (
                min(compute[0], draw[0]) < boundary
                or draw[1] != join[0]
                or compute[1] > join[1]
                or join[1] > limit
                or (not sample["independent"] and compute[1] > draw[0])
            ):
                raise ValueError("inconsistent GPU fork/join intervals")
            boundary = join[1]
            overlap = max(0, min(compute[1], draw[1]) - max(compute[0], draw[0]))
            total["overlap_ns"] += overlap
            total["compute_ns"] += compute[1] - compute[0]
            total["graphics_ns"] += draw[1] - draw[0]
            args = {
                "timing_id": sample["timing_id"],
                "passes": plan["segments"][i - 1],
                "interval": i,
                "interval_count": len(windows),
                "overlap_ns": overlap,
                "submission_ns": limit,
                "policy": sample["policy"],
                "independent": sample["independent"],
            }
            for name, (start, end) in (
                ("Compute", compute),
                ("Graphics", draw),
                ("Join window", join),
            ):
                if start == end:
                    continue
                track = (
                    "Compute"
                    if name == "Compute" and sample["independent"]
                    else "Graphics"
                )
                self.span(track, name, "xrack.queue", start, end, args)
        if any(sample[key] != value for key, value in total.items()):
            raise ValueError("queue duration disagrees with recorded intervals")

    def commands(self, sample: dict, graph: dict) -> None:
        """Show measured physical groups and their observed resource uses."""
        ticket = sample["timing_id"]
        tasks = {task["id"]: task for task in graph["tasks"]}
        resources = {r["id"]: r for r in graph["resources"]}
        if len(tasks) != len(graph["tasks"]) or len(resources) != len(
            graph["resources"]
        ):
            raise ValueError("duplicate declaration in timed submission")
        path = graph["metrics"]["path"]
        order = path["groups"]
        hot = set(order)
        groups = sample["commands"]
        if len(hot) != len(order) or any(
            type(i) is not int or not 1 <= i <= len(groups) for i in order
        ):
            raise ValueError("invalid weighted command path")
        recorded = {}
        dependencies = []
        uses = {}
        positions = {key: i for i, key in enumerate(tasks)}
        for i, group in enumerate(groups, 1):
            start, end = interval(group["start_ns"], group["end_ns"])
            ids = group["passes"]
            labels = group["labels"]
            lane = group["queue"]
            if (
                end > sample["gpu_ns"]
                or not isinstance(ids, list)
                or not ids
                or not isinstance(labels, list)
                or len(ids) != len(labels)
                or lane not in ("Primary", "Compute")
                or (lane == "Compute" and not sample["independent"])
            ):
                raise ValueError("invalid physical command group")
            predecessors = set()
            bindings = []
            for key, name in zip(ids, labels):
                if type(key) is not int or key not in tasks or key in recorded:
                    raise ValueError("unmatched or repeated timed pass")
                task = tasks[key]
                if (
                    task["label"] != name
                    or task["pipe"] != group["pipe"]
                    or task["queue"] != lane
                ):
                    raise ValueError("command does not match the submitted graph")
                recorded[key] = None
                predecessors.update(task["dependencies"])
                for u in task["uses"]:
                    rid = u["resource"]
                    if rid not in resources:
                        raise ValueError("unknown timed resource")
                    interval(u["start"], u["end"])
                    bindings.append(dict(u, task=key, label=resources[rid]["label"]))
                    uses.setdefault(rid, []).append((start, end, key))
            if any(positions[b] != positions[a] + 1 for a, b in pairwise(ids)):
                raise ValueError("a merged command crosses a pass boundary")
            if not predecessors.issubset(tasks):
                raise ValueError("unknown timed dependency")
            predecessors.difference_update(ids)
            item = self.span(
                f"{lane} commands",
                " + ".join(labels),
                "xrack.command",
                start,
                end,
                {
                    "timing_id": ticket,
                    "group": i,
                    "weighted_path": i in hot,
                    "passes": ids,
                    "pipeline": group["pipe"],
                    "predecessors": sorted(predecessors),
                    "read_bytes": sum(tasks[k]["read_bytes"] for k in ids),
                    "write_bytes": sum(tasks[k]["write_bytes"] for k in ids),
                    "causes": [e for k in ids for e in tasks[k]["causes"]],
                    "bindings": bindings,
                },
            )
            for key in ids:
                recorded[key] = item
            dependencies.append((predecessors, item))
        if order:
            chain = [groups[i - 1] for i in order]
            if (
                len(recorded) != len(tasks)
                or [key for g in chain for key in g["passes"]] != path["tasks"]
                or any(g["end_ns"] <= g["start_ns"] for g in groups)
                or sum(g["end_ns"] - g["start_ns"] for g in chain) != path["work_ns"]
            ):
                raise ValueError(
                    "weighted path does not match measured physical groups"
                )
        # A merged command can have several edges from one predecessor group.
        for ids, target in dependencies:
            sources = {
                recorded[k]["args"]["group"]: recorded[k]
                for k in sorted(ids)
                if k in recorded
            }
            for source in sources.values():
                self.dependency(source, target)
        for rid, accesses in uses.items():
            resource = resources[rid]
            if not resource["bytes"]:
                continue
            slot = resource["slot"]
            track = f"Slot {slot}" if slot is not None else f"Resource {rid}"
            self.span(
                f"{track} · observed uses",
                resource["label"],
                "xrack.resource",
                min(a for a, _, _ in accesses),
                max(b for _, b, _ in accesses),
                {
                    "timing_id": ticket,
                    "resource": resource,
                    "observed_passes": sorted({key for _, _, key in accesses}),
                },
            )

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


def frames_for(capture: dict, selected: int | None = None) -> list[tuple[int, dict]]:
    if capture["format"] == "xrack.rdg.v4":
        frames = [capture]
    elif capture["format"] == "xrack.history.v4":
        frames = capture["frames"]
    else:
        raise ValueError("expected xrack.rdg.v4 or xrack.history.v4")
    result: list[tuple[int, dict]] = []
    seen: set[int] = set()
    for frame in frames:
        if frame["format"] != "xrack.rdg.v4":
            raise ValueError("expected xrack.rdg.v4 frame")
        number = frame.get("id", 1) if frame is capture else frame["id"]
        if type(number) is not int or number < 0 or number in seen:
            raise ValueError("invalid or duplicate frame ID")
        seen.add(number)
        if selected is None or selected == number:
            result.append((number, frame))
    if not result:
        raise ValueError("capture has no matching frames")
    return result


def export(capture: dict, selected: int | None = None) -> dict:
    trace = Trace()
    for number, frame in frames_for(capture, selected):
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
