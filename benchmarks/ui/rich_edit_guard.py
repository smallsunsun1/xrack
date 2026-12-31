"""Check rotating XRack trials against a trusted capture from the same machine.

Use a separate baseline for --gpu-passes. CPU clocks are sampled at workload
barriers, never inferred from frame wall time. Only timestamp queries contribute
to GPU results. Exit 1 for a regression, 2 for an invalid comparison.
"""

from __future__ import annotations

import argparse
import json
import math
import statistics
from pathlib import Path
from typing import Any

OPS = ("load", "edit", "scroll", "width")
BARRIERS = ("ready", "loaded", "edit", "scroll", "complete")


def require(value: object, message: str) -> None:
    if not value:
        raise ValueError(message)


def measure(value: Any, field: str) -> float:
    require(
        type(value) in (int, float) and math.isfinite(value) and value >= 0,
        f"Invalid {field}",
    )
    return float(value)


def percentile(samples: list[float], p: int) -> float:
    return sorted(samples)[math.ceil(p * len(samples) / 100) - 1]


def frame_costs(row: dict[str, Any], plan: dict[str, Any]) -> dict[str, float]:
    """Reduce each rotation separately so one busy rotation cannot dominate."""
    timing = row["gpuTiming"]
    require(
        timing in (("requested", "unsupported") if plan["gpu_passes"] else ("off",)),
        "Unexpected GPU timing mode",
    )
    count = plan["frames"] + plan["warmup"]
    frames = row["frames"]
    require(len(frames) == 1 + 3 * count, "Missing or extra frames")
    result = {}
    serial = 0
    for op in OPS:
        costs: dict[str, list[float]] = {"frame_ms": [], "host_ms": []}
        if timing == "requested":
            costs["gpu_busy_ms"] = []
        for tick in range(1 if op == "load" else count):
            frame = frames[serial]
            serial += 1
            warm = op != "load" and tick < plan["warmup"]
            require(
                frame["op"] == op
                and frame["tick"] == tick
                and frame["serial"] == serial
                and frame["warm"] is warm,
                f"Wrong operation, tick, serial or warm-up at {serial}",
            )
            require(frame["submitted"] is True, f"Unsubmitted frame {serial}")
            total, change, prepare, submit, wait = (
                measure(frame[k], k)
                for k in ("total", "change", "prepare", "submit", "wait")
            )
            host = change + prepare + submit
            require(
                total > 0
                and math.isclose(host + wait, total, abs_tol=1e-5, rel_tol=1e-5),
                f"Inconsistent time at {serial}",
            )
            if not warm:
                costs["frame_ms"].append(total)
                costs["host_ms"].append(host)
            if timing == "requested":
                busy = measure(frame.get("gpu_busy"), "GPU time")
                span = measure(frame.get("gpu_span"), "GPU span")
                require(
                    0 < busy <= span and frame["gpu_passes"] > 0,
                    f"Incomplete GPU timestamp at {serial}",
                )
                if not warm:
                    costs["gpu_busy_ms"].append(busy)
            else:
                require("gpu_busy" not in frame, "GPU timestamps without capture")
        for metric, values in costs.items():
            result[f"{op}.{metric}.p50"] = statistics.median(values)
            if op != "load":
                result[f"{op}.{metric}.p95"] = percentile(values, 95)
                result[f"{op}.{metric}.worst"] = max(values)
    return result


def rotation(row: dict[str, Any], plan: dict[str, Any]) -> dict[str, float]:
    values = frame_costs(row, plan)
    memory = [measure(row["memory"][p], "memory") for p in BARRIERS]
    clocks = [measure(row["process_cpu_seconds"][p], "CPU clock") for p in BARRIERS]
    require(
        min(memory) > 0 and clocks == sorted(clocks) and clocks[-1] > clocks[0],
        "Invalid process counters",
    )
    values["memory_mib"] = max(memory) / (1024**2)
    values["memory_growth_mib"] = (max(memory) - memory[0]) / (1024**2)
    # These deltas include warm-up, readback and barrier work. They measure
    # process CPU consumption, not keyboard latency or thread scheduling delay.
    for i, op in enumerate(OPS):
        count = 1 if op == "load" else plan["frames"] + plan["warmup"]
        values[f"{op}.process_cpu_ms"] = 1000 * (clocks[i + 1] - clocks[i]) / count
    values["process_cpu_ms"] = 1000 * (clocks[-1] - clocks[0]) / len(row["frames"])
    return values


def summarize(
    plan: dict[str, Any],
    data: list[dict[str, Any]],
    *,
    require_gpu: bool = False,
    min_runs: int = 3,
    worker: str = "xrack",
) -> dict[str, Any]:
    require(worker in ("xrack", "before", "compact"), "Expected a regular XRack worker")
    runs, cases = plan["runs"], plan["cases"]
    require(
        len(runs) >= min_runs > 0
        and runs == list(range(runs[0], runs[0] + len(runs)))
        and runs[0] >= 0,
        "Incomplete rotation list",
    )
    require(
        cases
        and all(
            "xrack" in names and worker in names and len(set(names)) == len(names)
            for names in cases.values()
        ),
        f"Missing XRack or {worker} trial, or duplicate engine",
    )
    require(
        type(plan["frames"]) is int
        and type(plan["warmup"]) is int
        and plan["frames"] > 0
        and plan["warmup"] >= 0,
        "Invalid counts",
    )
    expected = []
    for case, names in cases.items():
        for run in runs:
            shift = run % len(names)
            expected.extend((case, run, name) for name in names[shift:] + names[:shift])
    require(
        expected == [(r["case"], r["run"], r["name"]) for r in data],
        "Missing, repeated or reordered trials",
    )
    output: dict[str, Any] = {"manifest": plan, "cases": {}}
    for row in data:
        if row["name"] != worker:
            continue
        require(
            row["engine"] == "XRack" and row.get("ink", {}).get("enabled") is True,
            f"{worker} must come from an instrumented XRack binary with normal drawing",
        )
        require(
            row["api"]
            and row["gpu"]
            and row["driver"]
            and row["memory_metric"] in ("private", "rss"),
            "Incomplete device metadata",
        )
        if "compact" in cases[row["case"]] and worker in ("compact", "xrack"):
            require(
                row.get("memoryHint")
                == ("compact" if worker == "compact" else "performance"),
                "Missing confirmed memory hint",
            )
        if require_gpu:
            require(row["gpuTiming"] == "requested", "GPU timestamps required")
        require(
            len(row["binary_sha256"]) == len(row["source_sha256"]) == 64,
            "Missing executable or input hash",
        )
        for key in (
            "api",
            "gpu",
            "driver",
            "memory_metric",
            "gpuTiming",
            "binary_sha256",
        ):
            require(
                output.setdefault(key, row[key]) == row[key], f"Changed {key} mid-run"
            )
        require(
            all(
                measure(row["geometry"][k], k) > 0 for k in ("utf16", "rows", "height")
            ),
            "Empty text or layout",
        )
        series = output["cases"].setdefault(
            row["case"],
            {
                "geometry": row["geometry"],
                "source_sha256": row["source_sha256"],
                "trials": [],
            },
        )
        require(
            series["geometry"] == row["geometry"]
            and series["source_sha256"] == row["source_sha256"],
            "Unstable input or geometry",
        )
        try:
            series["trials"].append(rotation(row, plan))
        except ValueError as e:
            raise ValueError(f"{row['case']} rotation {row['run']} {e}") from e
    for series in output["cases"].values():
        trials = series["trials"]
        series["median"] = {
            k: statistics.median(row[k] for row in trials) for k in trials[0]
        }
    return output


def compare(
    current: dict[str, Any],
    baseline: dict[str, Any],
    *,
    percent: float = 20.0,
    floor_ms: float = 0.15,
    floor_mib: float = 8.0,
    cpu_ms: float = 0.5,
) -> list[dict[str, Any]]:
    for value in (percent, floor_ms, floor_mib, cpu_ms):
        measure(value, "tolerance")
    for key in ("api", "gpu", "driver", "memory_metric", "gpuTiming", "manifest"):
        require(
            current[key] == baseline[key], f"Different {key}. Use matching captures"
        )
    failures = []
    for case, series in current["cases"].items():
        previous = baseline["cases"][case]
        for key in ("geometry", "source_sha256"):
            require(series[key] == previous[key], f"Different {key} for {case}")
        for name, value in series["median"].items():
            # A separate frame budget checks recurrent spikes. A cold-load
            # CPU tick has insufficient resolution for a relative comparison.
            if name.endswith(".worst") or name == "load.process_cpu_ms":
                continue
            floor = (
                floor_mib
                if name.endswith("_mib")
                else cpu_ms
                if name.endswith("process_cpu_ms")
                else floor_ms
            )
            before = previous["median"][name]
            limit = before + max(floor, before * percent / 100)
            if value > limit:
                failures.append(
                    {
                        "case": case,
                        "metric": name,
                        "baseline": before,
                        "current": value,
                        "limit": limit,
                    }
                )
    return failures


def frame_budget(report: dict[str, Any], limit: float) -> list[dict[str, Any]]:
    """Catch recurring one-frame stalls that can disappear below P95."""
    require(measure(limit, "frame budget") > 0, "Require a positive frame budget")
    over = []
    for case, series in report["cases"].items():
        for op in OPS[1:]:
            metric = f"{op}.frame_ms.worst"
            current = series["median"][metric]
            if current > limit:
                over.append(
                    {
                        "case": case,
                        "metric": metric,
                        "current": current,
                        "limit": limit,
                        "runs": [
                            run
                            for run, row in zip(
                                report["manifest"]["runs"],
                                series["trials"],
                                strict=True,
                            )
                            if row[metric] > limit
                        ],
                    }
                )
    return over


def read(path: Path) -> tuple[dict[str, Any], list[dict[str, Any]]]:
    data = json.loads(path.read_text(encoding="utf8"))
    plan = json.loads(path.with_name("manifest.json").read_text(encoding="utf8"))
    return plan, data


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("samples", type=Path)
    source = parser.add_mutually_exclusive_group()
    source.add_argument(
        "--compact",
        action="store_true",
        help="Compare the compact worker with the default worker of the same binary in a --compare-memory capture.",
    )
    source.add_argument(
        "--paired",
        action="store_true",
        help="Compare with the --before worker in the same rotations. Both builds must record the same counters.",
    )
    source.add_argument(
        "--baseline",
        type=Path,
        help="Baseline samples.json with its adjacent manifest.json",
    )
    parser.add_argument(
        "--report",
        type=Path,
        help="Create a new JSON report with per-rotation and median metrics",
    )
    parser.add_argument("--min-runs", type=int, default=3)
    parser.add_argument("--require-gpu", action="store_true")
    parser.add_argument("--percent", type=float, default=20.0)
    parser.add_argument("--floor-ms", type=float, default=0.15)
    parser.add_argument("--cpu-ms", type=float, default=0.5)
    parser.add_argument("--floor-mib", type=float, default=8.0)
    parser.add_argument(
        "--frame-budget-ms",
        type=float,
        help="Limit the median of the slowest edit, scroll or resize frame in each rotation. Excludes loading and warm-up.",
    )
    args = parser.parse_args()
    try:
        capture = read(args.samples)
        report = summarize(
            *capture,
            require_gpu=args.require_gpu,
            min_runs=args.min_runs,
            worker="compact" if args.compact else "xrack",
        )
        over = []
        if args.frame_budget_ms is not None:
            over = frame_budget(report, args.frame_budget_ms)
            report.update(frame_budget_ms=args.frame_budget_ms, over_budget=over)
        failures = []
        if args.baseline or args.paired or args.compact:
            previous = summarize(
                *(read(args.baseline) if args.baseline else capture),
                require_gpu=args.require_gpu,
                min_runs=args.min_runs,
                worker="before" if args.paired else "xrack",
            )
            if args.paired:
                require(
                    report["binary_sha256"] != previous["binary_sha256"],
                    "Paired binaries must differ",
                )
            if args.compact:
                require(
                    report["binary_sha256"] == previous["binary_sha256"],
                    "Memory comparison requires the same binary",
                )
            report["comparison"] = (
                "compact" if args.compact else ("paired" if args.paired else "separate")
            )
            report["thresholds"] = {
                "percent": args.percent,
                "floor_ms": args.floor_ms,
                "cpu_ms": args.cpu_ms,
                "floor_mib": args.floor_mib,
            }
            failures = compare(
                report,
                previous,
                percent=args.percent,
                floor_ms=args.floor_ms,
                floor_mib=args.floor_mib,
                cpu_ms=args.cpu_ms,
            )
            report.update(
                baseline_binary_sha256=previous["binary_sha256"], regressions=failures
            )
        if args.report:
            with args.report.open("x", encoding="utf8") as stream:
                json.dump(report, stream, indent=2, allow_nan=False)
    except (
        OSError,
        ValueError,
        TypeError,
        KeyError,
        IndexError,
        OverflowError,
    ) as error:
        parser.error(str(error))
    print(
        "Validated",
        len(report["cases"]),
        "workloads on",
        report["gpu"],
        "GPU timestamps",
        report["gpuTiming"],
        "memory",
        report["memory_metric"],
    )
    if args.baseline or args.paired or args.compact:
        print(len(failures), "regressions")
        for item in failures:
            print(
                "{case} {metric} {baseline:.3f} -> {current:.3f} (limit {limit:.3f})".format(
                    **item
                )
            )
    if args.frame_budget_ms is not None:
        print(len(over), "repeated frame budget violations")
        for item in over:
            print(
                "{case} {metric} {current:.3f} ms (budget {limit:.3f} ms, runs {runs})".format(
                    **item
                )
            )
    return int(bool(failures or over))


if __name__ == "__main__":
    raise SystemExit(main())
