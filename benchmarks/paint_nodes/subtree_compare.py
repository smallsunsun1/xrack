"""Compare retained and streamed geometry with the Qt Quick Metal probe."""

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

from qt_compare import qt_env

RESULT = re.compile(
    r"subtree=(true|false) submit=\(([^,]+), ([^)]+)\) total=\(([^,]+), ([^)]+)\) "
    r"stream=(\d+) mesh=(\d+) matrices=(\d+) reused=(\d+) streamed=(\d+) replayed=(\d+)"
)
STAGES = re.compile(
    r"stages=(true|false) prepare=\(([^,]+), ([^)]+)\) "
    r"record_submit=\(([^,]+), ([^)]+)\) wait=\(([^,]+), ([^)]+)\)"
)
STAGE_FIELDS = (
    "prepare_p50",
    "prepare_p95",
    "record_submit_p50",
    "record_submit_p95",
    "wait_p50",
    "wait_p95",
)
FIELDS = (
    "submit_p50",
    "submit_p95",
    "total_p50",
    "total_p95",
    "stream_bytes",
    "mesh_bytes",
    "matrix_bytes",
    "reused_draws",
    "streamed_draws",
    "replayed_roots",
)
Run = dict[str, dict[str, float]]


def measure(args: argparse.Namespace, index: int) -> Run:
    run: Run = {}
    with TemporaryDirectory() as folder:
        root = Path(folder)
        engines = ["xrack", "qt"]
        if args.baseline:
            engines.append("baseline")
        rotation = index % len(engines)
        engines = engines[rotation:] + engines[:rotation]
        if args.baseline and index % 2:
            engines.reverse()
        images: list[bytes] = []
        for engine in engines:
            if engine == "qt":
                report = json.loads(
                    subprocess.check_output(
                        [args.qt_dir / "native_items", "subtree", root / "qt.rgba"],
                        env=qt_env(args),
                        text=True,
                        timeout=30,
                    )
                )
                images.append((root / "qt.rgba").read_bytes())
                run["qt"] = {
                    "record_p50": report["record"]["p50"],
                    "record_p95": report["record"]["p95"],
                    "total_p50": report["total"]["p50"],
                    "total_p95": report["total"]["p95"],
                }
            else:
                dest = root / engine
                dest.mkdir()
                binary = args.xrack if engine == "xrack" else args.baseline
                prefix = "" if engine == "xrack" else "baseline_"
                env = dict(
                    os.environ,
                    TEST_UNDECLARED_OUTPUTS_DIR=str(dest),
                    XRACK_RENDER_THREAD=str(int(args.worker)),
                    XRACK_RETAINED_FIRST=str(int(index % 2)),
                )
                text = subprocess.check_output(
                    [
                        binary.resolve(),
                        "--ignored",
                        "--nocapture",
                        "benchmark_subtree",
                    ],
                    env=env,
                    text=True,
                    timeout=60,
                )
                for result in RESULT.finditer(text):
                    enabled, *numbers = result.groups()
                    run[prefix + ("retained" if enabled == "true" else "streamed")] = (
                        dict(zip(FIELDS, map(float, numbers)))
                    )
                for stages in STAGES.finditer(text):
                    enabled, *numbers = stages.groups()
                    mode = prefix + ("retained" if enabled == "true" else "streamed")
                    run[mode].update(zip(STAGE_FIELDS, map(float, numbers)))
                images.extend(
                    (dest / f"subtree-{flag}.rgba").read_bytes()
                    for flag in ("true", "false")
                )
        required = {"qt", "streamed", "retained"}
        if args.baseline:
            required.update({"baseline_retained", "baseline_streamed"})
        if set(run) != required:
            raise ValueError("incomplete subtree probe")
        if not all(
            math.isfinite(t) and t > 0
            for m in run.values()
            for k, t in m.items()
            if k.startswith("total_")
        ):
            raise ValueError("invalid completion time")
        if run["retained"]["matrix_bytes"] <= 0 or run["retained"]["reused_draws"] <= 0:
            raise ValueError("no geometry reuse recorded")
        if (
            run["retained"]["replayed_roots"] != 121
            or run["retained"]["mesh_bytes"] != 0
        ):
            raise ValueError("warm subtree missed replay or allocated another mesh")
        if len(images[0]) != 512 * 288 * 4 or any(
            img != images[0] for img in images[1:]
        ):
            raise ValueError("different subtree pixels")
    return run


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--output", type=Path, required=True)
    parser.add_argument("--qt-dir", type=Path, required=True)
    parser.add_argument("--qt-lib", type=Path)
    parser.add_argument(
        "--xrack", type=Path, default=Path("bazel-bin/benchmarks/paint_nodes_benchmark")
    )
    parser.add_argument(
        "--baseline", type=Path, help="Earlier paint_nodes_benchmark binary"
    )
    parser.add_argument("--rounds", type=int, default=12)
    parser.add_argument("--worker", action="store_true")
    args = parser.parse_args()
    period = 6 if args.baseline else 2
    if args.rounds < period or args.rounds % period:
        parser.error(f"use a positive multiple of {period} rounds")
    runs = [measure(args, i) for i in range(args.rounds)]
    summary = {
        mode: {key: statistics.median(r[mode][key] for r in runs) for key in sample}
        for mode, sample in runs[0].items()
    }
    args.output.parent.mkdir(parents=True, exist_ok=True)
    args.output.write_text(
        json.dumps(
            dict(
                worker=args.worker,
                baseline_verified=bool(args.baseline),
                frames=121,
                rounds=len(runs),
                pixels_equal=True,
                units="ms",
                runs=runs,
                summary=summary,
            ),
            indent=2,
        )
        + "\n"
    )
    print(summary)


if __name__ == "__main__":
    main()
