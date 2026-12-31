"""Collect paired XRack scene, Bloom, linked filter and queue handoff results."""

import argparse
import json
import re
import statistics
from collections import defaultdict
from dataclasses import dataclass
from pathlib import Path

METRICS = ("submit", "completion", "gpu")


@dataclass
class Run:
    name: str
    device: str
    backend: str
    size: str
    mode: str
    decision: int | None
    pairs: list
    selected: str | None = None
    reused_bytes: int | None = None
    details: dict | None = None


def parse_filters(name: str, log: str) -> Run:
    """Check the preselected queue policy or an isolated serial fusion trial."""
    header = re.findall(
        r"^filter device=(.*?) api=(\w+) size=(\d+x\d+) load=(\d+) "
        r"reference=(rows|materialized) pipeline=(live|aot) "
        r"independent=(true|false) timed=(true|false)$",
        log,
        re.MULTILINE,
    )
    decisions = re.findall(
        r"^filter decision=(\d+) calibration=(\d+)$", log, re.MULTILINE
    )
    profiles = re.findall(
        r"^filter profile=\w+ restored=(true|false) samples=(\d+) times=",
        log,
        re.MULTILINE,
    )
    counts = re.findall(
        r"^filter complete=(\d+) rounds=(\d+) arms=(2|6)$", log, re.MULTILINE
    )
    if not (
        len(header) == len(decisions) == len(profiles) == len(counts) == 1
        and re.search(r"^test result: ok\. 1 passed; 0 failed;", log, re.MULTILINE)
    ):
        raise ValueError("expected one completed filter comparison")
    device, api, size, load, reference, pipeline, independent, timed = header[0]
    isolated = reference == "rows"
    choice, calibration = map(int, decisions[0])
    restored, samples = profiles[0]
    complete, total, arms = map(int, counts[0])
    if isolated:
        if (
            pipeline != "live"
            or (independent, timed, restored) != ("false", "false", "false")
            or (arms, choice, calibration, int(samples)) != (2, 1, 0, 0)
        ):
            raise ValueError("expected two fixed serial programs for filter fusion")
    elif (
        independent != "true"
        or timed != "true"
        or choice not in (1, 2, 3)
        or calibration < 1
        or ((restored == "true") != (int(samples) == 0))
    ):
        raise ValueError("inconsistent filter decision")
    copies = re.findall(
        r"filter plan arm=([01]) passes=(\d+) payload=\d+ private=\d+ image_copies=(\d+)",
        log,
    )
    before = ("0", "9", "2") if isolated else ("0", "13", "6")
    after = ("1", "8" if pipeline == "live" else "9", "2")
    if copies != [before, after]:
        raise ValueError("unexpected filter schedules")
    ids = tuple(range(6)) if arms == 6 else (0, choice)
    checks = re.findall(r"^filter-check,(\d+),(\d+),(\d+)$", log, re.MULTILINE)
    required = {(0, i, 0) for i in ids[1:]} | {(total - 1, i, 0) for i in ids}
    if (
        total < 2
        or len(checks) != len(required)
        or {tuple(map(int, check)) for check in checks} != required
    ):
        raise ValueError("missing or mismatched filter readbacks")
    pairs = []
    turn = {}
    rotation = None
    for line in log.splitlines():
        if not line.startswith(("filter,", "filter-missing,")):
            continue
        kind, frame_id, arm_id, *fields = line.split(",")
        frame, arm = int(frame_id), int(arm_id)
        if frame == 1 and rotation is None:
            rotation = (ids.index(arm) - 1) % arms
        expected = ids[(frame + (rotation or 0) + len(turn)) % arms]
        if frame != len(pairs) or arm != expected or arm in turn:
            raise ValueError("incorrect filter run order")
        if kind == "filter":
            gpu, compute, graphics, overlap, submit, wall = map(int, fields)
            if not (
                gpu > 0
                and 0 <= overlap <= min(compute, graphics)
                and 0 < submit <= wall
            ):
                raise ValueError("invalid filter measurement")
            turn[arm] = (submit, wall, gpu)
        elif fields:
            raise ValueError("unexpected missing-sample payload")
        else:
            turn[arm] = None
        if len(turn) == arms:
            order = list(turn)
            selected_first = int(order.index(choice) < order.index(0))
            pairs.append(
                (turn[0], turn[choice], selected_first) if all(turn.values()) else None
            )
            turn = {}
    if turn or len(pairs) != total or sum(row is not None for row in pairs) != complete:
        raise ValueError("incomplete filter measurements")
    mode = "restored" if restored == "true" else "learned"
    if isolated:
        mode = "rows-fusion"
    elif arms == 2:
        mode += "-paired"
    if pipeline == "aot":
        mode += "-aot"
    return Run(
        name,
        device,
        api,
        size,
        f"filters-{load}-{mode}",
        calibration,
        pairs,
        ("serial", "compute-first", "graphics-first")[choice - 1],
    )


def parse_pyramid(name: str, log: str) -> Run:
    """Check both readbacks and the scratch allocation for the fixed raster schedule."""
    headers = re.findall(
        r"bloom device=([^\n]+?) api=(\w+) size=(\d+)x(\d+) saved=(\d+) "
        r"first=([01]) fxaa=(true|false)$",
        log,
        re.MULTILINE,
    )
    if len(headers) != 1 or not re.search(
        r"^test result: ok\. 1 passed; 0 failed;", log, re.MULTILINE
    ):
        raise ValueError("expected one successful single Bloom test")
    device, api, width, height, saved, first, fxaa = headers[0]
    w, h = int(width), int(height)
    if fxaa == "false":
        w, h = (w + 1) // 2, (h + 1) // 2
    if int(saved) != w * h * 8 or not int(saved):
        raise ValueError("unexpected display texture size")
    checks = re.findall(
        r"^bloom check=(\d+) max_delta=(\d+) bytes=(\d+)$", log, re.MULTILINE
    )
    if checks != [("0", "0", saved), ("150", "0", saved)]:
        raise ValueError("missing Bloom readback or handoff")
    pairs = []
    pending = None
    for line in log.splitlines():
        if not line.startswith("pyramid,"):
            continue
        frame, arm, submit, wall, gpu, bloom, passes = map(int, line.split(",")[1:])
        expected = (len(pairs) + int(first) + int(pending is not None)) % 2
        if frame != len(pairs) or arm != expected:
            raise ValueError("incorrect Bloom frame order")
        if not (0 < submit <= wall and 0 < bloom <= gpu and passes >= 9):
            raise ValueError("invalid Bloom timing")
        row = (submit, wall, gpu, bloom)
        if pending is None:
            pending = row, passes
        else:
            previous, count = pending
            if count != passes:
                raise ValueError("different pass counts within a Bloom pair")
            a, b = (previous, row) if arm else (row, previous)
            pairs.append((a, b, 1 - arm))
            pending = None
    if pending is not None or len(pairs) != 150:
        raise ValueError("missing Bloom frame pairs")
    return Run(
        name,
        device,
        api,
        f"{width}x{height}",
        "fxaa-handoff" if fxaa == "true" else "bloom-handoff",
        None,
        pairs,
        reused_bytes=int(saved),
    )


def parse(name: str, log: str) -> Run:
    """Accept one completed measurement, keeping the original paired order."""
    if "bloom device=" in log:
        return parse_pyramid(name, log)
    if re.search(r"^filter device=", log, re.MULTILINE):
        return parse_filters(name, log)
    headers = re.findall(
        r"device=([^\n]+?) backend=(\w+) size=(\d+x\d+)$", log, re.MULTILINE
    )
    if len(headers) != 1 or not re.search(
        r"^test result: ok\. 1 passed; 0 failed;", log, re.MULTILINE
    ):
        raise ValueError("expected one successful mixed-scene test with --nocapture")
    checks = re.findall(r"^view-check (\d+) max_delta=(\d+)$", log, re.MULTILINE)
    if checks != [(str(i), "0") for i in range(6)]:
        raise ValueError("missing or mismatched RGBA8 readbacks")
    choices = re.findall(r"^(settled|restored)=(\d+) choice=.+$", log, re.MULTILINE)
    if len(choices) != 1 or "view-coverage shadow=[true, true]" not in log:
        raise ValueError("missing controller decision or shadow coverage")
    mode, decision = choices[0]
    pairs = []
    first = None
    for line in log.splitlines():
        if not line.startswith("view,"):
            continue
        frame, arm, submit, completion, gpu, bloom, ao, passes = map(
            int, line.split(",")[1:]
        )
        if arm not in (0, 1) or frame != len(pairs):
            raise ValueError("invalid frame number or arm")
        if not (0 < submit <= completion and gpu > 0 and min(bloom, ao, passes) > 0):
            raise ValueError(f"invalid measurement at frame {frame + 1}")
        if arm == 0 and (bloom, ao) != (13, 2):
            raise ValueError("unexpected reference schedule")
        row = (submit, completion, gpu)
        if first is None:
            if pairs and arm == pairs[-1][2]:
                raise ValueError("the first arm must alternate between frames")
            first = (arm, row)
        else:
            if arm == first[0]:
                raise ValueError("duplicate arm")
            reference, automatic = (row, first[1]) if arm == 0 else (first[1], row)
            pairs.append((reference, automatic, first[0]))
            first = None
    if first is not None or int(decision) >= len(pairs):
        raise ValueError("incomplete pairs or decision outside the capture")
    return Run(name, *headers[0], mode, int(decision) + 1, pairs)


def parse_sampled(name: str, log: str) -> list[Run]:
    """Validate all four arms before splitting the two queue orders."""
    headers = re.findall(
        r"sampled_device,(\w+),(.+?),(\d+)x(\d+),private=(\d+),transfers=\((\d+), (\d+)\)$",
        log,
        re.MULTILINE,
    )
    if len(headers) != 1 or not re.search(
        r"^test result: ok\. 1 passed; 0 failed;", log, re.MULTILINE
    ):
        raise ValueError("expected one successful sampled-output test")
    backend, device, width, height, private, upload, returned = headers[0]
    payload = 4 * int(width) * int(height)
    if not payload or (int(private), int(upload), int(returned)) != (
        2 * payload,
        payload,
        0,
    ):
        raise ValueError("unexpected input snapshot or publication size")

    # Keep incomplete rounds at their original positions in the frame window.
    pairs = [[None] * 120 for _ in range(2)]
    values = [[] for _ in range(4)]
    last = 7
    summary = []
    for line in log.splitlines():
        if line.startswith("sampled_pair,"):
            n, *row = map(int, line.split(",")[1:])
            if (
                summary
                or len(row) != 4
                or not last < n < 128
                or not all(0 < t <= 1_000_000_000 for t in row)
            ):
                raise ValueError("inconsistent sampled-output round")
            last = n
            # Compute first and graphics first have opposite copied/direct
            # orders. These follow measurements.rs after eight warm-up rounds.
            for mode in (0, 1):
                first = int((n % 4 in (1, 2)) != bool(mode))
                a, b = row[2 * mode : 2 * mode + 2]
                pairs[mode][n - 8] = ((a,), (b,), first)
            for column, t in zip(values, row, strict=True):
                column.append(t)
        elif line.startswith("sampled_ab,"):
            match = re.fullmatch(
                r"sampled_ab,arm=(\d),samples=(\d+),gpu_p50_ns=(\d+),gpu_p95_ns=(\d+)",
                line,
            )
            if not match:
                raise ValueError("invalid sampled-output quantiles")
            summary.append(tuple(map(int, match.groups())))
    count = len(values[0])
    if count < 24 or len(summary) != 4:
        raise ValueError("incomplete sampled-output measurements")
    for i, column in enumerate(values):
        column.sort()
        if summary[i] != (i, count, nearest(column, 50), nearest(column, 95)):
            raise ValueError("sampled-output quantiles differ from the paired data")
    return [
        Run(
            name,
            device,
            backend,
            f"{width}x{height}",
            f"sampled-{mode}",
            None,
            pairs[i],
            reused_bytes=payload,
        )
        for i, mode in enumerate(("compute-first", "graphics-first"))
    ]


def nearest(ordered: list[int], pct: int) -> int:
    return ordered[(pct * len(ordered) - 1) // 100]


def parse_graph(name: str, log: str) -> Run:
    """Verify the per-arm nearest ranks and actual choices in a managed RDG run."""
    records = [json.loads(line) for line in log.splitlines() if line.startswith("{")]
    if not records or not all(isinstance(v, dict) for v in records):
        raise ValueError("missing benchmark result")
    data = records[-1]
    mode = data["scenario"]
    queued = mode == "Queues"
    if (
        mode not in ("Fusion", "Heap", "Queues", "QueueImages")
        or len(records) != 1 + int(queued)
        or data["output_equal"] is not True
        or data["quantiles"] != [50, 95]
        or type(data["reverse"]) is not bool
        or not data["device"]
        or not data["backend"]
    ):
        raise ValueError("invalid graph benchmark metadata")
    width, height = data["size"]
    raw = data["raw_ns"]
    if (
        not raw
        or data["pairs"] != len(raw)
        or any(type(x) is not int or x < 0 for x in (data["discarded"], data["warmup"]))
        or any(type(x) is not int or x <= 0 for x in (width, height))
        or any(
            len(row) != 4 or any(type(v) is not int or v <= 0 for v in row)
            for row in raw
        )
    ):
        raise ValueError("invalid graph benchmark intervals")
    a, b = data["arms"]
    for i, arm in enumerate((a, b)):
        for metric, offset in (("cpu_ns", 0), ("gpu_ns", 2)):
            values = sorted(row[offset + i] for row in raw)
            if arm[metric] != [nearest(values, rank) for rank in (50, 95)]:
                raise ValueError(f"incorrect {metric} ranks in arm {i}")
    if mode == "Fusion" and (len(a["primary"]), len(b["primary"])) != (4, 2):
        raise ValueError("filter fusion did not execute both programs")
    if mode == "QueueImages" and (
        any(
            arm["independent"] is not True
            or arm["compute_set"] != [0, 1, 2]
            or arm["primary"]
            for arm in (a, b)
        )
        or a["private_bytes"] != width * height * 4 * 3
        or b["private_bytes"] != width * height * 4 * 2
    ):
        raise ValueError("private image benchmark changed placement")
    if mode == "Heap" and (
        a["recycled"]
        or not a["heap"]
        or a["heap"] != b["heap"]
        or b["heap"] != b["recycled"]
    ):
        raise ValueError("inconsistent heap reuse")
    details = {key: data[key] for key in ("arms", "warmup", "reverse", "discarded")}
    if queued:
        trial = records[0]
        policy = trial["policy"]
        choices = trial["candidates"]
        selected = trial["selected"]
        active = trial["active"]
        if (
            policy not in ("Serial", "Overlap", "GraphicsFirst")
            or len(choices) not in (2, 3)
            or type(selected) is not int
            or not 0 <= selected < len(choices)
            or active != (0 if policy == "Serial" else selected)
            or a["compute_set"] != choices[0]
            or b["compute_set"] != choices[active]
            or any(arm["independent"] != (policy != "Serial") for arm in (a, b))
        ):
            raise ValueError("inconsistent queue choice")
        details["trial"] = trial
    pairs = [
        ((cpu_a, gpu_a), (cpu_b, gpu_b), bool(i % 2) ^ data["reverse"])
        for i, (cpu_a, cpu_b, gpu_a, gpu_b) in enumerate(raw)
    ]
    return Run(
        name,
        data["device"],
        data["backend"],
        f"{width}x{height}",
        f"rdg-{mode.lower()}",
        None,
        pairs,
        details=details,
    )


SCENE_FIELDS = ("ui", "worker", "submit", "retire", "gpu")


def scene_details(data: dict) -> tuple[str, dict]:
    """Keep each queue trial separate from the command recording comparison."""
    details: dict = {k: data[k] for k in ("warmup", "verified", "timed", "arms")}
    arms = data["arms"]
    if arms == ["inline", "scene"]:
        return "rdg-scene", details
    if (
        not isinstance(arms, list)
        or len(arms) != 2
        or arms[0] != "primary"
        or arms[1] not in ("compute", "graphics", "auto", "control")
    ):
        raise ValueError("unknown scene benchmark arms")
    rows = data.get("queue")
    warmup: int = data["warmup"]
    if not isinstance(rows, list) or len(rows) != data["pairs"] + warmup:
        raise ValueError("incomplete scene queue trace")
    fields = ("candidates", "primary", "independent", "bytes", "retired", "rejected")
    prior: dict[str, int] = dict.fromkeys(fields, 0)
    for row in rows:
        if (
            any(type(row[k]) is not int or row[k] < prior[k] for k in fields)
            or row["independent"] + row["primary"] != row["candidates"]
            or row["rejected"] > row["primary"]
            or row["winner"] not in ("Serial", "GraphicsFirst", "Overlap", "Auto")
        ):
            raise ValueError("inconsistent scene queue counters")
        prior = row
    # These counters include earlier frames on the same renderer. Use the
    # final warmup snapshot as the baseline for the exact reporting window.
    details["queue"] = rows[warmup - 1 :]
    return "rdg-scene-" + arms[1], details


def parse_scene_recording(name: str, log: str) -> list[Run]:
    """Separate timestamp instrumentation from the ordinary UI/worker path."""
    records = [
        json.loads(line.split("SCENE_BENCH ", 1)[1])
        for line in log.splitlines()
        if "SCENE_BENCH " in line
    ]
    result = []
    for data in records:
        timed = data["timed"]
        width, height = data["size"]
        raw = data["raw_ns"]
        if (
            type(timed) is not bool
            or data["fields"] != list(SCENE_FIELDS)
            or data["quantiles"] != [50, 95]
            or data["verified"] < 3
            or not raw
            or len(raw) != data["pairs"]
            or data["missing"] != 0
            or not data["backend"]
            or any(type(n) is not int or n < 1 for n in [width, height, data["warmup"]])
        ):
            raise ValueError("invalid or incomplete scene benchmark")
        mode, details = scene_details(data)
        for pair in raw:
            if len(pair) != 2:
                raise ValueError("missing scene arm")
            for a in pair:
                if (
                    len(a) != len(SCENE_FIELDS)
                    or any(type(x) is not int or x <= 0 for x in a[:4])
                    or type(a[4]) is not int
                    or (a[4] <= 0 if timed else a[4] != 0)
                    or a[2] < max(a[0], a[1])
                    or a[3] < a[2]
                ):
                    raise ValueError("invalid scene interval")
        for arm in range(2):
            for i in range(len(SCENE_FIELDS)):
                values = sorted(row[arm][i] for row in raw)
                if data["ns"][arm][i] != [
                    nearest(values, p) for p in data["quantiles"]
                ]:
                    raise ValueError("incorrect scene ranks")
        pairs = [(a, b, bool((i + data["warmup"]) % 2)) for i, (a, b) in enumerate(raw)]
        result.append(
            Run(
                name,
                data.get("device", "unreported"),
                data["backend"],
                f"{width}x{height}",
                mode + ("-timed" if timed else ""),
                None,
                pairs,
                details=details,
            )
        )
    if (
        len(result) != 2
        or len({r.mode for r in result}) != 2
        or len({r.mode.removesuffix("-timed") for r in result}) != 1
        or len({(r.device, r.backend, r.size, len(r.pairs)) for r in result}) != 1
    ):
        raise ValueError("expected matching timed and ordinary scene runs")
    return result


def graph_quantiles(processes: list[dict]) -> dict:
    result: dict[str, dict] = {}
    for kind in processes[0]["metrics"]:
        times = [p["metrics"][kind] for p in processes]
        stats = {
            arm: {
                q: statistics.median(t[arm][q] for t in times) for q in ("p50", "p95")
            }
            for arm in ("reference_us", "automatic_us")
        }
        stats["median_reduction_pct"] = 100 * (
            1 - stats["automatic_us"]["p50"] / stats["reference_us"]["p50"]
        )
        stats["faster_processes"] = sum(
            t["automatic_us"]["p50"] < t["reference_us"]["p50"] for t in times
        )
        result[kind] = stats
    return result


def statistics_for(
    pairs: list, column: int, *, handoff: bool = False, graph: bool = False
) -> dict:
    a = [before[column] for before, _, _ in pairs]
    b = [after[column] for _, after, _ in pairs]

    def quantiles(values: list[int]) -> dict:
        ordered = sorted(values)
        tail = {f"p{p}": nearest(ordered, p) / 1000 for p in (90, 95, 99)}
        p50 = nearest(ordered, 50) if handoff or graph else statistics.median(ordered)
        return {"p50": p50 / 1000, **tail}

    before, after = quantiles(a), quantiles(b)
    return {
        ("copy_us" if handoff else "reference_us"): before,
        ("direct_us" if handoff else "automatic_us"): after,
        "faster_pairs": sum(y < x for x, y in zip(a, b, strict=True)),
        "median_reduction_pct": 100 * (1 - after["p50"] / before["p50"]),
        "paired_median_reduction_pct": statistics.median(
            100 * (x - y) / x for x, y in zip(a, b, strict=True)
        ),
    }


def process_quantiles(processes: list[dict]) -> dict:
    """Weight each process equally, including runs with missing query rounds."""
    result = {
        mode: {
            p: statistics.median(run["metrics"]["gpu"][mode][p] for run in processes)
            for p in ("p50", "p95")
        }
        for mode in ("copy_us", "direct_us")
    }
    result["median_reduction_pct"] = 100 * (
        1 - result["direct_us"]["p50"] / result["copy_us"]["p50"]
    )
    return result


def summarize(runs: list[Run], start: int = 1, count: int | None = None) -> dict:
    if not runs or start < 1 or (count is not None and count < 1):
        raise ValueError("specify a positive frame window and at least one capture")
    groups = defaultdict(list)
    for run in runs:
        groups[(run.device, run.backend, run.size, run.mode, len(run.pairs))].append(
            run
        )
    results = []
    for (device, backend, size, mode, total), batch in sorted(groups.items()):
        end = total if count is None else start + count - 1
        if start > total or end > total:
            raise ValueError(
                f"window exceeds the {total} captured frame pairs in {batch[0].name}"
            )
        handoff = mode.startswith("sampled-")
        graph = mode.startswith("rdg-")
        metrics = ("submit", "gpu") if graph else ("gpu",) if handoff else METRICS
        if mode.startswith("rdg-scene"):
            metrics = SCENE_FIELDS if mode.endswith("-timed") else SCENE_FIELDS[:-1]
        if mode.endswith("-handoff"):
            metrics += ("bloom",)
        pooled = []
        processes = []
        for run in batch:
            window = run.pairs[start - 1 : end]
            sample = [pair for pair in window if pair is not None]
            if not sample:
                raise ValueError(f"no complete pairs in {run.name}")
            pooled.extend(sample)
            if graph:
                metadata = dict(run.details or {})
                if "queue" in metadata:
                    samples = metadata.pop("queue")
                    a, b = samples[start - 1], samples[end]
                    metadata["queue"] = {
                        k: b[k] - a[k]
                        for k in (
                            "candidates",
                            "independent",
                            "primary",
                            "rejected",
                            "bytes",
                            "retired",
                        )
                    }
                    metadata["queue"]["winner"] = b["winner"]
                    metadata["queue"]["medians_ns"] = b["medians_ns"]
            elif handoff:
                metadata = {
                    "output_copy_bytes_avoided": run.reused_bytes,
                    "missing_groups": len(window) - len(sample),
                }
            elif run.selected:
                metadata = {
                    "selected": run.selected,
                    "calibration_frames": run.decision,
                    "missing_groups": len(window) - len(sample),
                }
            elif run.reused_bytes is not None:
                metadata = {"reused_bytes": run.reused_bytes}
            else:
                metadata = {"decision_frame": run.decision}
            processes.append(
                {
                    "source": run.name,
                    **metadata,
                    ("direct_first" if handoff else "automatic_first"): sum(
                        pair[2] for pair in sample
                    ),
                    "metrics": {
                        m: statistics_for(sample, i, handoff=handoff, graph=graph)
                        for i, m in enumerate(metrics)
                    },
                }
            )
        results.append(
            {
                "device": device,
                "backend": backend,
                "size": size,
                "mode": mode,
                "captured_pairs_per_process": total,
                "first_frame": start,
                "last_frame": end,
                "pairs": len(pooled),
                "processes": processes,
                **(
                    {"median_of_process_quantiles": graph_quantiles(processes)}
                    if graph
                    else {"median_of_process_quantiles": process_quantiles(processes)}
                    if handoff
                    else {}
                ),
                "metrics": {
                    m: statistics_for(pooled, i, handoff=handoff, graph=graph)
                    for i, m in enumerate(metrics)
                },
            }
        )
    return {"format": "xrack.rdg.pairs.v1", "groups": results}


def main(argv=None) -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("logs", nargs="+", type=Path)
    parser.add_argument(
        "--start", type=int, default=1, help="first included frame, starting at 1"
    )
    parser.add_argument(
        "--count", type=int, help="pairs per process, defaults to all remaining"
    )
    parser.add_argument("-o", "--output", type=Path, required=True)
    args = parser.parse_args(argv)
    try:
        runs = []
        seen = set()
        for path in args.logs:
            if args.output.exists() and path.samefile(args.output):
                raise ValueError("output would overwrite an input log")
            info = path.stat()
            key = info.st_dev, info.st_ino
            if key in seen:
                raise ValueError(f"duplicate log {path}")
            seen.add(key)
            try:
                text = path.read_text(encoding="utf-8-sig")
                if "SCENE_BENCH " in text:
                    runs.extend(parse_scene_recording(path.name, text))
                elif '"raw_ns"' in text:
                    runs.append(parse_graph(path.name, text))
                elif "sampled_device," in text:
                    runs.extend(parse_sampled(path.name, text))
                else:
                    runs.append(parse(path.name, text))
            except (
                ValueError,
                KeyError,
                TypeError,
                IndexError,
                AttributeError,
            ) as error:
                raise ValueError(f"{path} ({error})") from error
        report = summarize(runs, args.start, args.count)
        args.output.write_text(
            json.dumps(report, indent=2, ensure_ascii=False, allow_nan=False) + "\n",
            encoding="utf-8",
        )
    except (OSError, ValueError) as error:
        parser.error(f"cannot summarize logs ({error})")


if __name__ == "__main__":
    main()
