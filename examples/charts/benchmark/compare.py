"""Alternate Qt and XRack on one GPU for the same Canvas workload."""

from __future__ import annotations

import argparse
import hashlib
import json
import os
import statistics
import subprocess
from pathlib import Path


def run(args: argparse.Namespace) -> dict[str, object]:
    output = args.output.resolve()
    output.mkdir(parents=True, exist_ok=True)
    script = Path(__file__).resolve().with_name("workload.qml")
    runs: list[dict[str, object]] = []
    backends = [
        name
        for name, path in (
            ("qt-canvas", args.qt),
            ("baseline-aot", args.baseline),
            ("aot", args.xrack),
            ("baseline-interpreter", args.baseline),
            ("interpreter", args.xrack),
        )
        if path is not None
    ]
    if args.baseline and args.baseline_workload is None:
        raise ValueError("--baseline requires --baseline-workload")
    if not backends or args.rounds <= 0 or args.frames <= 0:
        raise ValueError("select at least one backend and positive rounds and frames")
    hashes: dict[tuple[str, str, str], str] = {}
    for shape in ("rectangle", "path"):
        for scenario in ("static", "sparse", "rebuild"):
            for repetition in range(args.rounds):
                order = (
                    backends[repetition % len(backends) :]
                    + backends[: repetition % len(backends)]
                )
                for backend in order:
                    pixels = output / f"{backend}-{shape}-{scenario}.rgba"
                    env = os.environ.copy()
                    if backend == "qt-canvas":
                        command: list[str | Path] = [
                            args.qt.resolve(),
                            script,
                            scenario,
                            shape,
                            str(args.frames),
                        ]
                        if repetition == 0:
                            command.append(pixels)
                    else:
                        baseline = backend.startswith("baseline-")
                        program = args.baseline if baseline else args.xrack
                        workload = args.baseline_workload if baseline else args.workload
                        env.update(
                            {
                                "XRACK_CANVAS_BACKEND": backend.removeprefix(
                                    "baseline-"
                                ),
                                "XRACK_CANVAS_WORKLOAD": str(workload.resolve()),
                                "XRACK_CANVAS_SCENARIO": scenario,
                                "XRACK_CANVAS_SHAPE": shape,
                                "XRACK_CANVAS_FRAMES": str(args.frames),
                                "XRACK_CANVAS_RENDER": args.render,
                            }
                        )
                        if repetition == 0:
                            env["XRACK_CANVAS_SNAPSHOT"] = str(pixels)
                        command = [program.resolve(), "--nocapture", "canvas_offscreen"]
                    reply = subprocess.check_output(command, env=env, text=True)
                    report = next(
                        json.loads(line)
                        for line in reply.splitlines()
                        if line.startswith("{")
                    )
                    report["backend"] = backend
                    report["round"] = repetition
                    if repetition == 0:
                        if pixels.stat().st_size != 512 * 288 * 4:
                            raise ValueError(
                                f"invalid snapshot dimensions from {backend}"
                            )
                        digest = hashlib.sha256(pixels.read_bytes()).hexdigest()
                        report["rgba_sha256"] = digest
                        hashes[backend, shape, scenario] = digest
                    runs.append(report)
                    print(
                        f"{shape:9} {scenario:7} {backend:11} #{repetition + 1} "
                        f"p95={report['stats']['total_ms']['p95']:.3f} ms",
                        flush=True,
                    )
    summary = {}
    for backend in backends:
        for shape in ("rectangle", "path"):
            for scenario in ("static", "sparse", "rebuild"):
                key = f"{backend}/{shape}/{scenario}"
                subset = [
                    r["stats"]
                    for r in runs
                    if (r["backend"], r["shape"], r["scenario"])
                    == (backend, shape, scenario)
                ]
                summary[key] = {
                    metric: {
                        percentile: statistics.median(
                            row[metric][percentile] for row in subset
                        )
                        for percentile in ("p50", "p95")
                    }
                    for metric in subset[0]
                    if metric.endswith("_ms")
                }
    pixel_errors = []
    for scenario in ("static", "sparse", "rebuild"):
        for backend in backends:
            if backend != "qt-canvas" and "qt-canvas" in backends:
                if (
                    hashes[backend, "rectangle", scenario]
                    != hashes["qt-canvas", "rectangle", scenario]
                ):
                    pixel_errors.append(
                        f"rectangle pixels differ from Qt for {backend}/{scenario}"
                    )
            baseline = "baseline-" + backend
            if baseline not in backends:
                continue
            for shape in ("rectangle", "path"):
                if (
                    hashes[backend, shape, scenario]
                    != hashes[baseline, shape, scenario]
                ):
                    pixel_errors.append(
                        f"pixels differ from the XRack baseline for {backend}/{shape}/{scenario}"
                    )
    return {
        "rounds": args.rounds,
        "frames": args.frames,
        "runs": runs,
        "summary": summary,
        "pixel_errors": pixel_errors,
    }


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--qt", type=Path)
    parser.add_argument("--xrack", type=Path)
    parser.add_argument("--baseline", type=Path)
    parser.add_argument("--baseline-workload", type=Path)
    parser.add_argument(
        "--workload", type=Path, default=Path(__file__).with_name("workload.xr")
    )
    parser.add_argument("--rounds", type=int, default=5)
    parser.add_argument("--frames", type=int, default=120)
    parser.add_argument("--render", choices=("window", "full"), default="window")
    parser.add_argument("--output", type=Path, required=True)
    args = parser.parse_args()
    report = run(args)
    (args.output / "report.json").write_text(json.dumps(report, indent=2) + "\n")
    if report["pixel_errors"]:
        raise ValueError(report["pixel_errors"])


if __name__ == "__main__":
    main()
