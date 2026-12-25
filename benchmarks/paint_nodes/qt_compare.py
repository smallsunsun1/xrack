"""Alternate the Metal probes. Record real display receipts separately from offscreen completion."""

from __future__ import annotations

import argparse
import json
import math
import os
import re
import statistics
import subprocess
from pathlib import Path
from tempfile import TemporaryDirectory
from typing import Any

import compare
import pipeline

CASES = {"sparse": "auto", "clip": "clip-auto", "list": "list", "text": "text"}
Timings = dict[str, float]


def percentiles(values: list[float]) -> Timings:
    if not values:
        raise ValueError("No presentation feedback. Keep the probe window visible.")
    values.sort()
    return {f"p{p}": values[(p * len(values) + 99) // 100 - 1] for p in (50, 95)}


def native(
    args: argparse.Namespace,
    directory: Path,
    qt: bool,
    clicks: bool,
    window: Path | None = None,
) -> dict[str, Any]:
    flags = ["--input"] if clicks else []
    directory.mkdir(parents=True)
    samples: list[tuple[float, float, float]] = []
    if qt:
        data = json.loads(
            subprocess.check_output(
                [args.qt_dir / "qt_scroll_window", *flags], env=qt_env(args), timeout=24
            )
        )
        (directory / "qt.json").write_text(json.dumps(data, indent=2))
        if not data["threaded"] or data["swaps"] != (64 if clicks else 160):
            raise ValueError(
                f"Unexpected Qt frame count or threaded mode in {directory}"
            )
        samples = [(a * 1000, b * 1000, c * 1000) for a, b, c in data["frames"]]
        extent = [data["width"], data["height"]]
    else:
        env = dict(
            os.environ,
            XRACK_FRAME_PROFILE_DIR=str(directory.resolve()),
            XRACK_GPU_PASS_INTERVAL="1",
        )
        env.pop("XRACK_RENDER_THREAD", None)
        subprocess.run(
            [(window or args.window).resolve(), *flags], env=env, timeout=24, check=True
        )
        renders = pipeline.read(directory, "render")
        receipts = {
            r["frame"]: int(r["start_us"]) / 1000
            for r in pipeline.read(directory, "timeline")
            if r["kind"] == "presented"
        }
        if not clicks:
            pipeline.summarize(directory, True, False)
        extent = [int(renders[0][key]) for key in ("width", "height")]
        for r in renders:
            if clicks and not r["input_to_submit_us"]:
                continue
            submit = int(r["at_us"]) / 1000
            samples.append(
                (
                    submit - int(r["input_to_submit_us"] or 0) / 1000,
                    submit,
                    receipts.get(r["frame"], 0),
                )
            )
        if clicks and len(samples) < 50:
            raise ValueError(f"Insufficient click frames in {directory}")
    steady = samples[8:64] if clicks else samples[24:145]
    observed = [c - (a if clicks else b) for a, b, c in steady if c > 0]
    if len(observed) < len(steady) * 0.9 or any(t < 0 for t in observed):
        raise ValueError(
            f"Metal display receipts {len(observed)}/{len(steady)} in {directory}. Check screen lock, occlusion and clock order."
        )
    result: dict[str, Any] = dict(
        extent=extent,
        scheduled=len(samples),
        receipts=len(observed),
        missing=len(steady) - len(observed),
    )
    if clicks:
        result["input_to_display"] = percentiles(observed)
    else:
        result["swap_to_display"] = percentiles(observed)
        result["interval"] = percentiles(
            [t[2] - s[2] for s, t in zip(steady, steady[1:]) if s[2] > 0 and t[2] > 0]
        )
    return result


def qt_env(args: argparse.Namespace) -> dict[str, str]:
    env = dict(os.environ)
    if args.qt_lib:
        env["DYLD_LIBRARY_PATH"] = str(args.qt_lib)
    return env


def offscreen(args: argparse.Namespace, index: int) -> dict[str, Any]:
    bins = {"xrack": args.xrack}
    if args.baseline:
        bins["before"] = args.baseline
    modes = [*bins, "qt"]
    if len(modes) == 3:
        shift = index % 3
        modes = modes[shift:] + modes[:shift]
    if index % 2:
        modes.reverse()
    results: dict[str, Any] = {}
    with TemporaryDirectory() as folder:
        root = Path(folder)
        for mode in modes:
            if mode == "qt":
                results[mode] = {}
                for case in CASES:
                    sample = json.loads(
                        subprocess.check_output(
                            [
                                args.qt_dir / "native_items",
                                case,
                                root / (case + ".rgba"),
                            ],
                            env=qt_env(args),
                            timeout=30,
                        )
                    )
                    results[mode][case] = sample["total"]
                    results["version"] = sample["qt"]
            else:
                metrics = compare.sample(bins[mode], root / mode, args.worker)
                results[mode] = {
                    k: {p: metrics[name]["complete_" + p] for p in ("p50", "p95")}
                    for k, name in CASES.items()
                }
                results[mode + "_detail"] = metrics
        results["order"] = modes
        results["different_pixels"] = {}
        for case, name in CASES.items():
            q = (root / (case + ".rgba")).read_bytes()
            x = (root / "xrack" / (name + ".rgba")).read_bytes()
            if (
                len(q) != 512 * 288 * 4
                or len(x) != len(q)
                or (case != "text" and q != x)
            ):
                raise ValueError(f"Different Qt pixels for {case}")
            results["different_pixels"][case] = (
                0
                if q == x
                else sum(q[i : i + 4] != x[i : i + 4] for i in range(0, len(q), 4))
            )
        if args.baseline:
            for name in compare.CASES:
                if (root / "xrack" / (name + ".rgba")).read_bytes() != (
                    root / "before" / (name + ".rgba")
                ).read_bytes():
                    raise ValueError(f"XRack pixel regression for {name}")
    return results


def queue_probe(args: argparse.Namespace) -> dict[str, Timings]:
    """Measure a fully drained batch, separately from synchronized comparisons."""
    env = dict(os.environ, XRACK_RENDER_THREAD=str(int(args.worker)))
    raw = subprocess.check_output(
        [
            args.xrack.resolve(),
            "--ignored",
            "--nocapture",
            "benchmark_offscreen_scroll",
        ],
        env=env,
        text=True,
        timeout=120,
    )
    samples: dict[str, Timings] = {}
    for labels, depth, elapsed, wait, p50, p95 in re.findall(
        r"labels=(true|false) depth=([123]) elapsed_ms_per_frame=(\S+) wait_ms_per_frame=(\S+) retirement_ms=\(([^,]+), ([^)]+)\)",
        raw,
    ):
        name = "text" if labels == "true" else "list"
        samples[f"{name}-{depth}"] = {
            "elapsed_per_frame": float(elapsed),
            "wait_per_frame": float(wait),
            "retirement_p50": float(p50),
            "retirement_p95": float(p95),
        }
    if len(samples) != 6 or not all(
        math.isfinite(n) and n >= 0 for m in samples.values() for n in m.values()
    ):
        raise ValueError(f"Invalid offscreen queue benchmark {raw}")
    # Older reference binaries only report timings.
    counts = re.findall(
        r"bindings labels=(true|false) depth=([123]) reused=(\d+) built=(\d+)", raw
    )
    if counts:
        for labels, depth, hits, builds in counts:
            name = "text" if labels == "true" else "list"
            sample = samples[f"{name}-{depth}"]
            sample["binding_hits"] = int(hits)
            sample["binding_builds"] = int(builds)
        if len(counts) != len(samples) or any(
            "binding_hits" not in value for value in samples.values()
        ):
            raise ValueError("Incomplete binding counters")
    return samples


def readback_probe(args: argparse.Namespace, index: int) -> dict[str, Timings]:
    """Compare synchronous snapshots with bounded queues, including drain."""
    env = dict(os.environ, XRACK_RENDER_THREAD=str(int(args.worker)))
    env.pop("XRACK_QUEUE_REVERSE", None)
    if index % 2:
        env["XRACK_QUEUE_REVERSE"] = "1"
    output = subprocess.check_output(
        [
            args.xrack.resolve(),
            "--ignored",
            "--nocapture",
            "benchmark_queued_snapshots",
        ],
        text=True,
        env=env,
        timeout=90,
    )
    samples: dict[str, Timings] = {}
    for depth, elapsed, retire, p50, p95 in re.findall(
        r"readback depth=([0123]) elapsed_ms=(\S+) retire_ms=(\S+) latency=\(([^,]+), ([^)]+)\)",
        output,
    ):
        row = {
            "elapsed_per_frame": float(elapsed),
            "latency_p50": float(p50),
            "latency_p95": float(p95),
        }
        if depth != "0":
            row["retire_per_frame"] = float(retire)
        samples[depth] = row
    if len(samples) != 4 or any(
        not math.isfinite(n) or n < 0 for row in samples.values() for n in row.values()
    ):
        raise ValueError(f"Invalid readback benchmark {output}")
    return samples


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--qt-dir", required=True, type=Path)
    parser.add_argument("--qt-lib", type=Path)
    parser.add_argument("--output", required=True, type=Path)
    parser.add_argument(
        "--window", type=Path, default=Path("bazel-bin/benchmarks/paint_window")
    )
    parser.add_argument(
        "--xrack", type=Path, default=Path("bazel-bin/benchmarks/paint_nodes_benchmark")
    )
    parser.add_argument("--baseline", type=Path)
    parser.add_argument(
        "--baseline-window",
        type=Path,
        help="Earlier self-closing paint_window binary for native measurements",
    )
    parser.add_argument("--rounds", type=int, default=12)
    parser.add_argument("--pairs", type=int, default=4)
    parser.add_argument(
        "--worker",
        action="store_true",
        help="Force worker for synchronous XRack offscreen draws",
    )
    parser.add_argument("--queue-rounds", type=int, default=0)
    parser.add_argument("--readback-rounds", type=int, default=0)
    args = parser.parse_args()
    if (
        min(args.pairs, args.rounds, args.queue_rounds, args.readback_rounds) < 0
        or args.pairs + args.rounds + args.queue_rounds + args.readback_rounds == 0
    ):
        parser.error("choose a nonnegative number of runs and at least one measurement")
    args.output.mkdir(parents=True, exist_ok=False)
    for test, count in (
        ("animation", args.pairs),
        ("click", args.pairs),
        ("offscreen", args.rounds),
    ):
        runs: list[dict[str, Any]] = []
        for i in range(count):
            if test == "offscreen":
                runs.append(offscreen(args, i))
                sides = runs[-1]["order"]
                cases = list(CASES)
            else:
                sides = ["qt", "xrack"] if i % 2 else ["xrack", "qt"]
                if args.baseline_window:
                    sides = ["before", "xrack", "qt"]
                    start = i % 3
                    sides = sides[start:] + sides[:start]
                    if i % 2:
                        sides.reverse()
                runs.append(
                    {
                        s: native(
                            args,
                            args.output / f"{test}-{i}-{s}",
                            s == "qt",
                            test == "click",
                            args.baseline_window if s == "before" else None,
                        )
                        for s in sides
                    }
                )
                if any(
                    runs[-1][s]["extent"] != runs[-1]["qt"]["extent"] for s in sides
                ):
                    raise ValueError("Mismatched native drawable dimensions")
                cases = (
                    ["input_to_display"]
                    if test == "click"
                    else ["interval", "swap_to_display"]
                )
            medians = {
                k: {
                    s: {
                        p: statistics.median(r[s][k][p] for r in runs)
                        for p in ("p50", "p95")
                    }
                    for s in sides
                }
                for k in cases
            }
            (args.output / (test + ".json")).write_text(
                json.dumps(
                    dict(
                        units="ms",
                        worker=args.worker if test == "offscreen" else True,
                        summary=medians,
                        runs=runs,
                    ),
                    indent=2,
                )
                + "\n"
            )
            print(test, i + 1, medians, flush=True)
    for probe, count in [
        ("queue", args.queue_rounds),
        ("readback", args.readback_rounds),
    ]:
        if count == 0:
            continue
        runs_queue = [
            queue_probe(args) if probe == "queue" else readback_probe(args, i)
            for i in range(count)
        ]
        stats = {
            k: {m: statistics.median(run[k][m] for run in runs_queue) for m in values}
            for k, values in runs_queue[0].items()
        }
        (args.output / (probe + ".json")).write_text(
            json.dumps(
                dict(
                    units="ms",
                    worker=args.worker,
                    frames_per_run=121,
                    summary=stats,
                    runs=runs_queue,
                ),
                indent=2,
            )
            + "\n"
        )
        print(probe, stats)


if __name__ == "__main__":
    main()
