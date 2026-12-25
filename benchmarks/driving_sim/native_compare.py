"""Compare the cadence and update-to-present latency of the macOS Pilot replay."""

import argparse
from dataclasses import dataclass
import json
import os
import re
import signal
import statistics
import subprocess
import time
from pathlib import Path
from typing import Any

from compare import ROOT, build_qt, import_scene, run, validate_review_trace

WINDOW = ROOT / "bazel-bin/examples/driving_sim/driving_sim"
BENCHMARK = ROOT / "bazel-bin/benchmarks/driving_sim_bench"
TICKS = 179
TRIM_TICKS = 10


@dataclass(frozen=True)
class NativeReplay:
    adapter: str
    timestamps: list[int]
    timed_updates: list[tuple[int, int, int]]


def xrack_presents(
    binary: Path,
    output: Path,
    trace: dict[str, Any],
    arguments: tuple[str | Path, ...] = ("--matched-city-replay", "--profile-present"),
) -> NativeReplay:
    log = output / "native.log"
    env = dict(os.environ)
    env.pop("XRACK_GPU_TRACE_DIR", None)
    with (
        log.open("wb") as events,
        subprocess.Popen(
            (binary, *arguments),
            stdout=subprocess.DEVNULL,
            stderr=events,
            env=env,
        ) as app,
    ):
        try:
            deadline = time.monotonic() + 20
            while app.poll() is None and time.monotonic() < deadline:
                if f"pilot_tick={TICKS}\n" in log.read_text(errors="replace"):
                    time.sleep(0.75)
                    break
                time.sleep(0.05)
        finally:
            if app.poll() is None:
                app.terminate()
                try:
                    app.wait(timeout=5)
                except subprocess.TimeoutExpired:
                    app.kill()
                    app.wait()
    if app.returncode not in (0, -signal.SIGTERM, -signal.SIGKILL):
        raise ValueError(f"XRack exited with {app.returncode}; see {log}")
    raw = log.read_text(errors="replace")
    return parse_xrack_replay(raw, trace, log)


def parse_xrack_replay(raw: str, trace: dict[str, Any], log: Path) -> NativeReplay:
    ticks = [int(tick) for tick in re.findall(r"^pilot_tick=(\d+)$", raw, re.M)]
    if ticks != list(range(TICKS + 1)):
        raise ValueError(f"XRack did not play every tick in {log}: {ticks}")
    if f"pilot_step_millis={trace['step_millis']}\n" not in raw:
        raise ValueError(f"XRack replay period differs from the trace in {log}")
    delivered = [
        int(value)
        for value in re.findall(
            r'event="timer_delivered_for_presentation" sequence=(\d+)',
            raw,
        )
    ]
    if delivered != list(range(1, TICKS + 1)):
        raise ValueError(
            f"XRack timed delivery sequence differs from the replay in {log}"
        )
    frames = re.findall(
        r'event="frame_presented" host_micros=(\d+).*drawable_width=(\d+) drawable_height=(\d+)',
        raw,
    )
    if not frames:
        raise ValueError(f"No Metal presentation feedback in {log}")
    if {tuple(map(int, row[1:])) for row in frames} != {tuple(trace["size"])}:
        raise ValueError(f"XRack did not present at the matching pixel extent in {log}")
    adapters = set(
        re.findall(r'event="native_presentation_adapter" adapter="([^"]+)"', raw)
    )
    if len(adapters) != 1:
        raise ValueError(f"Expected one native Metal adapter in {log}")
    updates = [
        tuple(map(int, parts))
        for parts in re.findall(
            r'event="timer_frame_presented" sequence=(\d+) started_host_micros=(\d+) host_micros=(\d+)',
            raw,
        )
    ]
    return NativeReplay(adapters.pop(), [int(row[0]) for row in frames], updates)


def qt_presents(binary: Path, qml: Path, trace: Path, output: Path) -> NativeReplay:
    with (output / "native.log").open("wb") as log:
        subprocess.run(
            (binary, qml, trace, output, "--native", "--instance-vehicles"),
            stdout=log,
            stderr=subprocess.STDOUT,
            check=True,
            timeout=20,
        )
    report = json.loads((output / "present.json").read_bytes())
    if report["applied_ticks"] != TICKS:
        raise ValueError(f"Qt Quick did not play every tick in {output}")
    expected = json.loads(trace.read_bytes())
    if any(
        report[field] != expected[field]
        for field in ("size", "pixel_ratio", "step_millis")
    ):
        raise ValueError(
            f"Qt Quick presented with different replay settings in {output}"
        )
    updates = [
        (row["sequence"], row["started_host_micros"], row["host_micros"])
        for row in report["timed_updates"]
    ]
    return NativeReplay(report["adapter"], report["presented_host_micros"], updates)


def intervals(presented: list[int], period_ms: int) -> list[float]:
    times = sorted(set(presented))
    if not times:
        raise ValueError("No real Metal presentation feedback")
    period_us = period_ms * 1000
    # Exclude the first and last ten tick intervals on each fresh window.
    start = times[0] + TRIM_TICKS * period_us
    end = times[0] + (TICKS - TRIM_TICKS) * period_us
    if times[-1] < end:
        raise ValueError("Drawable feedback does not cover the steady replay")
    steady = [time for time in times if start <= time <= end]
    if len(steady) < 3:
        raise ValueError("Insufficient presented frames in the steady replay")
    return [(second - first) / 1000 for first, second in zip(steady, steady[1:])]


def summarize(presented: NativeReplay, period_ms: int) -> dict[str, Any]:
    timestamps = set(presented.timestamps)
    samples = intervals(presented.timestamps, period_ms)
    first: dict[int, tuple[int, int]] = {}
    for sequence, started, displayed in presented.timed_updates:
        if (
            not 1 <= sequence <= TICKS
            or not 0 < started <= displayed
            or displayed not in timestamps
        ):
            raise ValueError(
                f"Invalid timer presentation sample {sequence, started, displayed}"
            )
        if sequence in first:
            previous_started, previous_displayed = first[sequence]
            if started != previous_started:
                raise ValueError(f"Different start timestamps for update {sequence}")
            displayed = min(displayed, previous_displayed)
        first[sequence] = (started, displayed)
    steady = set(range(TRIM_TICKS + 1, TICKS - TRIM_TICKS + 1))
    latencies = [
        (displayed - started) / 1000
        for seq, (started, displayed) in first.items()
        if seq in steady
    ]
    return {
        "adapter": presented.adapter,
        "presented_frames": len(timestamps),
        "steady_intervals": len(samples),
        "interval_p50_ms": statistics.median(samples),
        "interval_p95_ms": statistics.quantiles(samples, n=100)[94],
        "interval_max_ms": max(samples),
        "intervals_over_1_5_steps": sum(value > 1.5 * period_ms for value in samples),
        "presented_updates": len(first),
        "steady_updates": len(latencies),
        "missing_steady_updates": sorted(steady - first.keys()),
        "update_to_present_p50_ms": statistics.median(latencies) if latencies else None,
        "update_to_present_p95_ms": statistics.quantiles(latencies, n=100)[94]
        if len(latencies) > 1
        else None,
    }


def require_aot_ahead(results: dict[str, list[dict[str, Any]]]) -> None:
    compared = [*results["xrack"], *results["qt"]]
    if len({row["adapter"] for row in compared}) != 1:
        raise SystemExit("AOT and Qt used different native Metal adapters")
    if any(row["missing_steady_updates"] for row in compared):
        raise SystemExit(
            "AOT and Qt must present every steady update to compare latency"
        )
    misses = []
    for name in ("update_to_present_p50_ms", "update_to_present_p95_ms"):
        aot = statistics.median(row[name] for row in results["xrack"])
        qt = statistics.median(row[name] for row in results["qt"])
        if aot >= qt:
            misses.append(f"{name}: AOT {aot:.3f} >= Qt {qt:.3f}")
    if misses:
        raise SystemExit("\n".join(misses))


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--qt", type=Path, required=True, help="Qt macOS SDK prefix")
    parser.add_argument("--output", type=Path, required=True)
    parser.add_argument("--xrack-window", type=Path, default=WINDOW)
    parser.add_argument("--xrack-benchmark", type=Path, default=BENCHMARK)
    parser.add_argument("--pixel-ratio", type=int, default=2)
    parser.add_argument(
        "--compare-interpreter",
        action="store_true",
        help="Also present the .xr interpreter replay",
    )
    parser.add_argument("--repeats", type=int, default=3)
    parser.add_argument(
        "--require-aot-ahead",
        action="store_true",
        help="require full steady update coverage and lower AOT presentation latency",
    )
    args = parser.parse_args()
    if args.repeats < 1 or args.pixel_ratio < 1:
        parser.error("Use a positive repeat count and pixel ratio")
    output = args.output.resolve()
    output.mkdir(parents=True, exist_ok=True)
    qt = build_qt(args.qt.resolve(), output)
    qml = import_scene(args.qt.resolve(), output).with_name("Scenario.qml")
    run(
        args.xrack_benchmark,
        "--workload",
        "city-review",
        "--profile",
        "cockpit",
        "--frames",
        str(TICKS),
        "--pixel-ratio",
        str(args.pixel_ratio),
        "--sequential-city",
        "--output",
        output / "trace",
    )
    trace_path = output / "trace/trace.json"
    validate_review_trace(trace_path)
    trace = json.loads(trace_path.read_bytes())
    period_ms = trace["step_millis"]
    engines = (
        ("xrack", "interpreter", "qt") if args.compare_interpreter else ("xrack", "qt")
    )
    results: dict[str, list[dict[str, Any]]] = {engine: [] for engine in engines}
    for index in range(args.repeats):
        offset = index % len(engines)
        order = engines[offset:] + engines[:offset]
        for engine in order:
            folder = output / f"round-{index + 1}" / engine
            folder.mkdir(parents=True, exist_ok=True)
            print(f"Presenting {engine} {index + 1}/{args.repeats}", flush=True)
            if engine == "xrack":
                presented = xrack_presents(args.xrack_window, folder, trace)
            elif engine == "interpreter":
                presented = xrack_presents(
                    args.xrack_benchmark,
                    folder,
                    trace,
                    (
                        "--present",
                        "--backend",
                        "interpreter",
                        "--workload",
                        "city-review",
                        "--profile",
                        "cockpit",
                        "--output",
                        folder,
                    ),
                )
            else:
                presented = qt_presents(qt, qml, trace_path, folder)
            results[engine].append(summarize(presented, period_ms))
    (output / "native-summary.json").write_text(
        json.dumps(
            {
                "size": trace["size"],
                "pixel_ratio": args.pixel_ratio,
                "step_millis": period_ms,
                "frames": TICKS,
                "repeats": args.repeats,
                "results": results,
            },
            indent=2,
        )
        + "\n"
    )
    if args.require_aot_ahead:
        require_aot_ahead(results)


if __name__ == "__main__":
    main()
