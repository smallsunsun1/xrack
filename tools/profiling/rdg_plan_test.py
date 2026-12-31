"""Cross-check scheduled XRack frame reports against their declaration order."""

import json
import subprocess
import sys
from collections import Counter

import rdg_replay


def versions(plan: dict) -> dict[tuple[int, ...], tuple[int, ...]]:
    """Track the producer per byte or plane independently of graph edges."""
    owners = {r["id"]: [-1] * r["units"] for r in plan["resources"]}
    reads = {}
    for task in plan["tasks"]:
        for use in task["uses"]:
            r, start, end = use["resource"], use["start"], use["end"]
            if use["access"] in rdg_replay.READS:
                reads[task["id"], r, start, end] = tuple(owners[r][start:end])
            if use["access"] in rdg_replay.WRITES:
                owners[r][start:end] = [task["id"]] * (end - start)
    for resource in plan["resources"]:
        if resource["exported"]:
            r = resource["id"]
            reads[-1, r] = tuple(owners[r])
    return reads


def verify(before: dict, after: dict, counts: Counter[str]) -> None:
    base = rdg_replay.replay_plan(before)
    packed = rdg_replay.replay_plan(after)
    if versions(before) != versions(after):
        raise ValueError("a read or exported range changed its producer")
    original = [p["id"] for p in before["tasks"]]
    order = [p["id"] for p in after["tasks"]]
    if set(original) != set(order) or not base["culled"] == packed["culled"] > 0:
        raise ValueError("inconsistent live task set")
    counts["plans"] += 2
    counts["reordered"] += int(original != order)
    counts["reduced"] += int(base["allocated_bytes"] > packed["allocated_bytes"])
    counts["with_waits"] += int(packed["waits"] > 0)
    counts["largest_plan"] = max(counts["largest_plan"], packed["passes"])


def check(executable: str) -> None:
    counts: Counter[str] = Counter()
    with subprocess.Popen(
        [executable], stdout=subprocess.PIPE, text=True, encoding="utf-8"
    ) as producer:
        if producer.stdout is None:
            raise RuntimeError("missing plan stream")
        for i, line in enumerate(producer.stdout):
            case, parallel, before, after = json.loads(line)
            if case != i // 2 or parallel is not bool(i % 2):
                raise ValueError("missing or repeated execution plan")
            try:
                verify(before, after, counts)
            except (KeyError, TypeError, ValueError, IndexError) as error:
                raise ValueError(
                    f"frame {case}, parallel {parallel}, {error}"
                ) from error
    if producer.returncode or counts["plans"] != 2048:
        raise RuntimeError(f"incomplete plan stream, {counts}")
    if not counts["with_waits"] or counts["largest_plan"] <= 64:
        raise ValueError("missing multi-queue or large graph coverage")
    if not counts["reordered"] or not counts["reduced"]:
        raise ValueError("no scheduling or storage reduction was exercised")
    print(dict(counts))


if __name__ == "__main__":
    from python.runfiles import runfiles

    files = runfiles.Create()
    path = files.Rlocation(sys.argv[1]) if files else None
    if not path:
        raise FileNotFoundError(sys.argv[1])
    check(path)
