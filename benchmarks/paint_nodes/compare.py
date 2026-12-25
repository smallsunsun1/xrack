"""Compare two paint_nodes_benchmark binaries on the same adapter."""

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

CASES = (
    "auto",
    "clip-auto",
    "list",
    "text",
    "sparse",
    "clip",
    "full",
    "clip-full",
    "unbatched",
)
GRAPH_CASES = ("aot-move", "aot-edit", "interpreter-move", "interpreter-edit")
GRAPH_LINE = re.compile(
    r"^graph ([a-z-]+) submit=\((.*?), (.*?)\) total=\((.*?), (.*?)\) stream=(\d+) mesh=(\d+)",
    re.MULTILINE,
)
METRICS = ("submit_p50", "submit_p95", "complete_p50", "complete_p95")
LINE = re.compile(
    r"^([a-z-]+) submit=\((.*?), (.*?)\) total=\((.*?), (.*?)\) partial=(\d+) ",
    re.MULTILINE,
)
Run = dict[str, dict[str, float]]


def sample(binary: Path, folder: Path, threaded: bool, graph: bool = False) -> Run:
    folder.mkdir()
    env = dict(
        os.environ,
        TEST_UNDECLARED_OUTPUTS_DIR=str(folder),
        XRACK_RENDER_THREAD=str(int(threaded)),
    )
    benchmark = "benchmark_incremental_graph" if graph else "benchmark_nodes"
    raw = subprocess.check_output(
        [binary.resolve(), "--ignored", "--nocapture", benchmark],
        env=env,
        text=True,
        timeout=120,
    )
    values: Run = {}
    for match in (GRAPH_LINE if graph else LINE).finditer(raw):
        case, *timings = match.groups()
        metrics = {key: float(timings[i]) for i, key in enumerate(METRICS)}
        if any(not math.isfinite(v) or v <= 0 for v in metrics.values()):
            raise ValueError(f"Invalid timing for {case}")
        values[case] = metrics
        if graph:
            metrics["stream_bytes"] = int(timings[4])
            metrics["mesh_bytes"] = int(timings[5])
        else:
            metrics["partial_frames"] = int(timings[4])
    # Extra fields are optional for historical binaries. Keep actual paired
    # waits rather than subtracting percentiles from unrelated frames.
    for line in raw.splitlines():
        if not line.startswith("scroll="):
            continue
        case = line.split()[0].split("=")[1]
        for key, value in re.findall(r"(\w+)=([\d.eE+-]+)", line):
            if key != "scroll":
                values[case][key] = float(value)
    if set(values) != set(GRAPH_CASES if graph else CASES):
        raise ValueError(f"Unexpected benchmark output {raw}")
    if threaded and not graph and not re.search(r"thread_passes=[1-9]", raw):
        raise ValueError("No worker pass was recorded")
    return values


def verify(root: Path, cases: tuple[str, ...] = CASES) -> None:
    for case in cases:
        name = case + ".rgba"
        first = (root / "baseline" / name).read_bytes()
        second = (root / "candidate" / name).read_bytes()
        if len(first) != 512 * 288 * 4 or first != second:
            raise ValueError(f"{case} did not produce identical 512x288 RGBA frames")


def compare(args: argparse.Namespace) -> list[str]:
    cases = GRAPH_CASES if args.graph else CASES
    binaries = {"baseline": args.baseline, "candidate": args.candidate}
    runs: list[dict[str, Run]] = []
    for i in range(args.rounds):
        with TemporaryDirectory() as temp:
            order = list(binaries)
            if i % 2:
                order.reverse()
            runs.append(
                {
                    k: sample(
                        binaries[k],
                        Path(temp) / k,
                        args.threaded if k == "candidate" else args.baseline_threaded,
                        args.graph,
                    )
                    for k in order
                }
            )
            verify(Path(temp), cases)
    summary = {
        case: {
            k: {m: statistics.median(run[k][case][m] for run in runs) for m in METRICS}
            for k in binaries
        }
        for case in cases
    }
    failures: list[str] = []
    for case, results in summary.items():
        for metric, old in results["baseline"].items():
            new = results["candidate"][metric]
            if new > old * (1 + args.tolerance):
                failures.append(f"{case} {metric} {old:.4f} -> {new:.4f} ms")
    args.output.parent.mkdir(parents=True, exist_ok=True)
    args.output.write_text(
        json.dumps(
            {
                "units": "ms",
                "rounds": args.rounds,
                "samples_per_round": 121,
                "warmup": 24,
                "pixels_equal": True,
                "threaded_candidate": args.threaded,
                "threaded_baseline": args.baseline_threaded,
                "tolerance": args.tolerance,
                "regressions": failures,
                "summary": summary,
                "runs": runs,
            },
            indent=2,
        )
        + "\n",
        encoding="utf-8",
    )
    return failures


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--baseline", required=True, type=Path)
    parser.add_argument("--candidate", required=True, type=Path)
    parser.add_argument("--output", required=True, type=Path)
    parser.add_argument("--rounds", type=int, default=12)
    parser.add_argument("--tolerance", type=float, default=0.05)
    parser.add_argument(
        "--graph",
        action="store_true",
        help="Compare compiled AOT and interpreted control panels",
    )
    parser.add_argument("--threaded", action="store_true")
    parser.add_argument("--baseline-threaded", action="store_true")
    args = parser.parse_args()
    if (
        args.rounds < 2
        or args.rounds % 2
        or not math.isfinite(args.tolerance)
        or args.tolerance < 0
    ):
        parser.error("Use positive even rounds and a finite nonnegative tolerance")
    if args.graph and (args.threaded or args.baseline_threaded):
        parser.error("Graph benchmark measures inline submissions only")
    failures = compare(args)
    for entry in failures:
        print(entry)
    print(
        f"Compared {len(GRAPH_CASES if args.graph else CASES)} workloads over {args.rounds} rounds. Report saved to {args.output}"
    )
    return int(bool(failures))


if __name__ == "__main__":
    raise SystemExit(main())
