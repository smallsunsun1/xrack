"""Replay XRack's declared hazards and allocation intervals without a GPU."""

import argparse
import json
from bisect import bisect_left
from collections import Counter, defaultdict
from dataclasses import dataclass, field
from pathlib import Path

import rdg_trace

WRITES = {
    "StorageWrite",
    "StorageReadWrite",
    "DepthWrite",
    "DepthLoad",
    "Color",
    "ColorLoad",
    "CopyDst",
    "Write",
}
LOADS = {"StorageReadWrite", "DepthLoad", "ColorLoad"}
READS = LOADS | {
    "Uniform",
    "Vertex",
    "Index",
    "Indirect",
    "DepthRead",
    "Read",
    "Sample",
    "StorageRead",
    "CopySrc",
}


def number(value: int) -> int:
    if type(value) is not int or not 0 <= value < 1 << 64:
        raise ValueError(f"expected an unsigned count, got {value!r}")
    return value


def by_id(items: list[dict]) -> dict[int, dict]:
    result = {number(item["id"]): item for item in items}
    if len(items) != len(result):
        raise ValueError("duplicate graph ID")
    return result


@dataclass
class Cell:
    writer: int | None = None
    readers: set[int] = field(default_factory=set)
    preceding_layout: set[int] = field(default_factory=set)
    discarded: bool = False
    state: str | None = None

    def visit(
        self, task: int, deps: set[int], mode: str, imported: bool, discard: bool
    ) -> None:
        if mode not in WRITES and mode not in READS:
            raise ValueError(f"unknown access {mode}")
        if mode in READS and (self.discarded or (self.writer is None and not imported)):
            raise ValueError(f"pass {task} reads an unavailable version")
        if self.writer is not None and self.writer not in deps:
            raise ValueError(f"missing producer edge {self.writer} to {task}")
        if mode in WRITES:
            if not self.readers.issubset(deps):
                raise ValueError(f"pass {task} overwrites an active reader")
            self.readers.clear()
            self.preceding_layout.clear()
            self.writer = task
            self.discarded = discard
        else:
            if self.state != mode:
                self.preceding_layout = self.readers.copy()
            if not self.preceding_layout.issubset(deps):
                raise ValueError(f"pass {task} changes an outstanding read layout")
            self.readers.add(task)
        self.state = mode


Transition = tuple[str | None, str, int | None]


def checked_transitions(
    task: dict, cuts: dict[int, list[int]], expected: dict[tuple[int, int], Transition]
) -> None:
    """Compare canonical intervals even when one barrier spans several views."""
    index = task["id"]
    found: dict[tuple[int, int], Transition] = {}
    for change in task["transitions"]:
        r = change["resource"]
        owner = change["alias"]
        if owner is not None:
            number(owner)
        for i in range(
            bisect_left(cuts[r], change["start"]), bisect_left(cuts[r], change["end"])
        ):
            if (r, i) in found:
                raise ValueError(
                    f"overlapping transitions at pass {index}, resource {r}"
                )
            found[r, i] = change["from"], change["to"], owner
    if found != expected:
        for key in sorted(found.keys() | expected.keys()):
            if found.get(key) != expected.get(key):
                r, i = key
                raise ValueError(
                    f"wrong transition at pass {index}, resource {r} "
                    f"[{cuts[r][i]}, {cuts[r][i + 1]}), "
                    f"expected {expected.get(key)}, got {found.get(key)}"
                )


def check_frame_memory(event: dict) -> None:
    """Reconcile placed heap bytes, queue reservations and the scene target."""
    m: dict[str, int] = {k: number(v) for k, v in event["memory"].items()}
    primary: int = (
        m["image_bytes"]
        - m["native_payload"]
        + m["native_bytes"]
        + m["buffer_bytes"]
        + m["frame_input_bytes"]
    )
    total: int = primary + m["compute_bytes"]
    if (
        m["native_payload"] > m["image_bytes"]
        or m["native_bytes"] > m["native_separate"]
        or m["recycled_bytes"] > m["native_bytes"]
        or m["primary_bytes"] != primary
        or m["total_bytes"] != total
    ):
        raise ValueError("invalid physical scene memory totals")
    for name in ("compute", "transfer"):
        limit = event[name + "_limit"]
        if limit is not None and m[name + "_bytes"] > number(limit):
            raise ValueError(f"scene exceeds {name} allowance")
    over: int = max(
        [0]
        + [
            value - number(event[key])
            for key, value in (("transient_target", primary), ("total_target", total))
            if event[key] is not None
        ]
    )
    if over != m["over_target"] or (over and m["compute_bytes"]):
        raise ValueError("incorrect scene budget decision")


def replay_plan(plan: dict) -> dict:
    """Check the captured order, including disjoint ranges and both queue clocks."""
    tasks = by_id(plan["tasks"])
    resources = by_id(plan["resources"])
    if set(by_id(plan["culled"])) & tasks.keys():
        raise ValueError("culled task still executes")
    boundaries = {i: {0, number(r["units"])} for i, r in resources.items()}
    for task in tasks.values():
        for use in (*task["uses"], *task["transitions"]):
            resource = number(use["resource"])
            start, end = rdg_trace.interval(use["start"], use["end"])
            if (
                resource not in resources
                or not start < end <= resources[resource]["units"]
            ):
                raise ValueError(f"invalid view in pass {task['id']}")
            boundaries[resource].update((start, end))
    cuts = {i: sorted(values) for i, values in boundaries.items()}
    states = {i: [Cell() for _ in points[1:]] for i, points in cuts.items()}
    slots = by_id(plan["metrics"]["slots"])
    aliases = {
        new: old
        for slot in slots.values()
        for old, new in zip(slot["resources"], slot["resources"][1:])
    }
    waves: dict[int, int] = {}
    accesses: dict[int, list[int]] = defaultdict(list)
    clocks: dict[int, tuple[int, int]] = {}
    acquire: dict[int, tuple[int, int]] = {}
    retire: dict[int, tuple[int, int]] = {}
    queues = [[0, 0], [0, 0]]
    totals: Counter[str] = Counter()
    reasons: Counter[str] = Counter()
    for rank, (index, task) in enumerate(tasks.items()):
        deps = {number(v) for v in task["dependencies"]}
        waits = {number(v) for v in task["waits"]}
        if not deps.issubset(waves) or not waits.issubset(deps):
            raise ValueError(f"unresolved input or wait at pass {index}")
        if task["queue"] not in ("Primary", "Compute"):
            raise ValueError("unknown queue")
        lane = int(task["queue"] == "Compute")
        if lane and (task["pipe"] != "Compute" or task["recorded"]):
            raise ValueError(f"illegal compute placement of pass {index}")
        if any(tasks[d]["queue"] == task["queue"] for d in waits):
            raise ValueError(f"same-queue wait at pass {index}")
        before = queues[lane].copy()
        for dep in waits:
            for k in (0, 1):
                before[k] = max(before[k], clocks[dep][k])
        for dep in deps:
            if any(clocks[dep][k] > before[k] for k in (0, 1)):
                raise ValueError(f"missing queue wait from {dep} to {index}")
        after = before.copy()
        after[lane] += 1
        queues[lane] = after
        clocks[index] = (after[0], after[1])
        waves[index] = max((waves[d] + 1 for d in deps), default=0)
        if number(task["wave"]) != waves[index]:
            raise ValueError(f"invalid dependency level at pass {index}")
        if {edge["source"] for edge in task["causes"]} != deps:
            raise ValueError(f"incomplete dependency explanation at pass {index}")
        reasons.update(edge["cause"] for edge in task["causes"])
        totals["transitions"] += len(task["transitions"])
        totals["waits"] += len(waits)
        totals["recorded"] += int(task["recorded"])
        for key in ("read_bytes", "write_bytes"):
            totals[key] += number(task[key])
        expected: dict[tuple[int, int], Transition] = {}
        seen: dict[tuple[int, int], str] = {}
        for u in task["uses"]:
            r, mode = u["resource"], u["access"]
            life = resources[r]
            accesses[r].append(rank)
            first = acquire.setdefault(r, (before[0], before[1]))
            last = retire.setdefault(r, (0, 0))
            acquire[r] = (min(first[0], before[0]), min(first[1], before[1]))
            retire[r] = (max(last[0], after[0]), max(last[1], after[1]))
            for i in range(
                bisect_left(cuts[r], u["start"]), bisect_left(cuts[r], u["end"])
            ):
                if (r, i) in seen:
                    if mode != seen[r, i] or mode in WRITES:
                        raise ValueError(f"conflicting aliases at pass {index}")
                    continue
                seen[r, i] = mode
                cell = states[r][i]
                if life["kind"] != "Token" and (cell.state != mode or mode in WRITES):
                    owner = aliases.get(r) if rank == life["first"] else None
                    expected[r, i] = cell.state, mode, owner
                cell.visit(index, deps, mode, life["imported"], r in task["discard"])
        checked_transitions(task, cuts, expected)
    owners: dict[int, list[int]] = defaultdict(list)
    logical = 0
    for index, r in resources.items():
        users = accesses[index]
        if (
            not users
            or r["first"] != users[0]
            or r["last"] != (len(tasks) if r["exported"] else users[-1])
        ):
            raise ValueError(f"invalid lifetime for resource {index}")
        if r["exported"] and any(
            v.discarded or (v.writer is None and not r["imported"])
            for v in states[index]
        ):
            raise ValueError(f"resource {index} exports unavailable contents")
        slot = r["slot"]
        if slot is None:
            if not r["imported"] and r["bytes"]:
                raise ValueError(f"missing allocation for resource {index}")
            continue
        if (
            r["imported"]
            or slot not in slots
            or number(r["bytes"]) > number(slots[slot]["bytes"])
        ):
            raise ValueError(f"invalid slot for resource {index}")
        logical += r["bytes"]
        owners[slot].append(index)
    for slot, item in slots.items():
        live = sorted(owners[slot], key=lambda i: resources[i]["first"])
        if not live or live != item["resources"]:
            raise ValueError(f"inconsistent slot {slot} owners")
        for old, new in zip(live, live[1:]):
            if resources[old]["last"] >= resources[new]["first"] or any(
                retire[old][lane] > acquire[new][lane] for lane in (0, 1)
            ):
                raise ValueError(
                    f"resource {old} has not retired before {new} in slot {slot}"
                )
    if (
        logical != plan["logical_bytes"]
        or sum(s["bytes"] for s in slots.values()) != plan["allocated_bytes"]
    ):
        raise ValueError("allocation totals disagree with resource slots")
    for key in ("transitions", "waits", "recorded", "read_bytes", "write_bytes"):
        if min(totals[key], (1 << 64) - 1) != plan["metrics"][key]:
            raise ValueError(f"incorrect {key} total")
    memory = plan["metrics"].get("memory")
    if memory is not None:
        classes: Counter[str] = Counter()
        for resource in resources.values():
            owner = resource["residency"]
            if owner not in ("Transient", "FrameInput", "External", "History") or (
                (owner == "Transient") == resource["imported"]
            ):
                raise ValueError("resource ownership disagrees with import")
            classes[owner] += number(resource["bytes"])
        if (
            classes["Transient"] != logical
            or classes["History"] != memory["history_bytes"]
            or classes["External"] != memory["external_bytes"]
            or classes["FrameInput"] != memory["frame_input_bytes"]
            or memory["image_bytes"] + memory["buffer_bytes"] != plan["allocated_bytes"]
        ):
            raise ValueError("incorrect scene resource class totals")
    return {
        "passes": len(tasks),
        "culled": len(plan["culled"]),
        "allocated_bytes": plan["allocated_bytes"],
        "logical_bytes": logical,
        "levels": max(waves.values(), default=-1) + 1,
        "causes": dict(reasons),
        **totals,
    }


def reports(capture: dict, frame: int | None, scope: str | None) -> dict:
    result: dict[tuple[int, str, int], dict] = {}
    for number_id, data in rdg_trace.frames_for(capture, frame):
        if data["issues"] or data["pending_workers"]:
            raise ValueError(f"incomplete recording for frame {number_id}")
        for event in data.get("events", []):
            if event["type"] == "scene_memory":
                check_frame_memory(event)
        indices: Counter[str] = Counter()
        for graph in data["graphs"]:
            name = graph["scope"]
            if scope is not None and scope != name:
                continue
            key = (number_id, name, indices[name])
            indices[name] += 1
            try:
                result[key] = replay_plan(graph["plan"])
            except (KeyError, TypeError, ValueError, IndexError) as error:
                raise ValueError(
                    f"frame {number_id} graph {name!r} failed ({error})"
                ) from error
    if not result:
        raise ValueError("no matching graphs")
    return result


def compare(current: dict, baseline: dict | None, limits: dict[str, int]) -> list[dict]:
    if baseline is not None and current.keys() != baseline.keys():
        raise ValueError("frame IDs or graph instances do not match the baseline")
    rows: list[dict] = []
    for key, values in current.items():
        frame, scope, instance = key
        row = dict(values, frame=frame, scope=scope, instance=instance)
        for field_name, limit in limits.items():
            if values[field_name] > number(limit):
                raise ValueError(
                    f"frame {frame} graph {scope!r} exceeds {field_name} limit {limit}"
                )
        if baseline is not None:
            row["delta"] = {
                name: amount - baseline[key][name]
                for name, amount in values.items()
                if type(amount) is int
            }
        rows.append(row)
    return rows


def main(argv: list[str] | None = None) -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("capture", type=Path)
    parser.add_argument("--baseline", type=Path)
    parser.add_argument("--frame", type=int)
    parser.add_argument("--scope", help="exact graph name")
    metrics = (
        "allocated_bytes",
        "read_bytes",
        "write_bytes",
        "transitions",
        "waits",
        "passes",
    )
    for metric in metrics:
        parser.add_argument("--max-" + metric.replace("_", "-"), type=int, dest=metric)
    args = parser.parse_args(argv)

    def load(path: Path) -> dict:
        return reports(
            json.loads(path.read_text(encoding="utf-8-sig")), args.frame, args.scope
        )

    try:
        current = load(args.capture)
        baseline = None if args.baseline is None else load(args.baseline)
        limits = {
            name: getattr(args, name)
            for name in metrics
            if getattr(args, name) is not None
        }
        print(
            json.dumps(compare(current, baseline, limits), ensure_ascii=False, indent=2)
        )
    except (
        OSError,
        KeyError,
        ValueError,
        TypeError,
        AttributeError,
        IndexError,
    ) as error:
        parser.error(f"cannot replay capture ({error})")


if __name__ == "__main__":
    main()
