"""Compare homogeneous Mac benchmark runs and confirm outliers before alerting."""

from __future__ import annotations

import argparse
from collections.abc import Callable
import json
import math
import platform
from pathlib import Path
import statistics
import subprocess
import tempfile
from typing import Any

import performance

Metrics = dict[str, float]
Report = dict[str, Any]
MIN_BASELINES = 3
WINDOW = 7
RETAIN = 30


def metrics(report: Report) -> Metrics:
    values: Metrics = {}
    for backend in ("aot", "interpreter"):
        for mode, timings in (
            ("headless_table", ("prepare_ms",)),
            ("known_row_table", ("immediate_ms", "batch_ms")),
        ):
            row = report["table"][f"{mode}/{backend}"]
            for timing in timings:
                for percentile in ("p50", "p95"):
                    key = f"{backend}/{row['rows']}/{timing}/{percentile}"
                    values[key] = float(row[timing][percentile])
    for name, value in report["ns_per_query"].items():
        values[f"lookup/{name}/ns"] = float(value)
    for name, sample in report["generation"].items():
        values[f"generate/{name}/ms"] = float(sample["median_ms"])
    if any(not math.isfinite(value) or value <= 0 for value in values.values()):
        raise ValueError("Expected positive finite measurements")
    return values


def compare(
    current: Metrics,
    prior: list[Metrics],
    repeat: Callable[[], Metrics],
) -> Report:
    limits: Metrics = {}
    for key in current:
        samples = [run[key] for run in prior[-WINDOW:] if key in run]
        if len(samples) >= MIN_BASELINES:
            limits[key] = statistics.median(samples)

    def outliers(sample: Metrics) -> list[str]:
        return [
            key
            for key, base in limits.items()
            if sample[key] > base * (1.30 if key.endswith("/p95") else 1.20)
        ]

    suspect = outliers(current)
    runs = [current]
    if suspect:
        runs.extend([repeat(), repeat()])
    measured = {key: statistics.median(r[key] for r in runs) for key in current}
    return {
        "baseline": limits,
        "measurements": measured,
        "attempts": runs,
        "confirmed": sorted(set(suspect).intersection(outliers(measured))),
    }


def repeat() -> Metrics:
    for name, filters in [
        (
            "ui_frame_benchmark",
            [
                "headless_table_preparation_work_stays_bounded",
                "table_batches_with_known_rows",
                "--exact",
            ],
        ),
        ("item_property_benchmark", []),
    ]:
        subprocess.run(
            [
                "bazel",
                "test",
                "--lockfile_mode=off",
                "--nocache_test_results",
                "--test_output=errors",
                *(f"--test_arg={t}" for t in filters),
                "--test_arg=--nocapture",
                f"//benchmarks:{name}",
            ],
            cwd=performance.ROOT,
            check=True,
        )
    with tempfile.TemporaryDirectory() as temp:
        result = performance.capture(
            performance.ROOT / "bazel-testlogs",
            performance.ROOT / "bazel-bin",
            Path(temp),
        )
    return metrics(result)


def record(
    history: dict[str, list[Report]],
    machine: str,
    revision: str,
    current: Metrics,
    retry: Callable[[], Metrics],
) -> Report:
    # A rerun must never serve as its own baseline. Retain one measurement
    # per commit for this machine, even if an old cache contains duplicates.
    unique: dict[str, Metrics] = {}
    for previous in history.get(machine, []):
        commit = previous["commit"]
        if commit != revision:
            unique.pop(commit, None)
            unique[commit] = previous["metrics"]
    result = compare(current, list(unique.values()), retry)
    result.update(
        machine=machine,
        commit=revision,
        reference_commits=list(unique)[-WINDOW:],
    )
    unique[revision] = result["measurements"]
    history[machine] = [
        {"commit": commit, "metrics": values}
        for commit, values in list(unique.items())[-RETAIN:]
    ]
    return result


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--report", type=Path, required=True)
    parser.add_argument("--history", type=Path, required=True)
    parser.add_argument("--output", type=Path, required=True)
    options = parser.parse_args()
    chip = subprocess.check_output(
        ["sysctl", "-n", "machdep.cpu.brand_string"], text=True
    ).strip()
    key = "/".join(
        [
            platform.system(),
            platform.mac_ver()[0].split(".")[0],
            platform.machine(),
            chip,
        ]
    )
    revision = subprocess.check_output(
        ["git", "rev-parse", "HEAD"], text=True, cwd=performance.ROOT
    ).strip()
    history = (
        json.loads(options.history.read_text()) if options.history.is_file() else {}
    )
    result = record(
        history,
        key,
        revision,
        metrics(json.loads(options.report.read_text())),
        repeat,
    )
    options.output.write_text(json.dumps(result, indent=2) + "\n")
    options.history.write_text(json.dumps(history, indent=2) + "\n")
    print(
        f"Compared {len(result['baseline'])} metrics on {key} using {len(result['attempts'])} attempt(s)"
    )
    for metric in result["confirmed"]:
        old = result["baseline"][metric]
        new = result["measurements"][metric]
        print(
            f"::warning title=Confirmed XRack performance drift::{metric} {old:.4g} to {new:.4g} ({new / old - 1:+.1%})"
        )


if __name__ == "__main__":
    main()
