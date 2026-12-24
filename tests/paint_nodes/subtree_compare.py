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
        for engine in ("qt", "xrack") if index % 2 else ("xrack", "qt"):
            if engine == "qt":
                report = json.loads(
                    subprocess.check_output(
                        [args.qt_dir / "native_items", "subtree", root / "qt.rgba"],
                        env=qt_env(args),
                        text=True,
                        timeout=30,
                    )
                )
                run["qt"] = {
                    "total_p50": report["total"]["p50"],
                    "total_p95": report["total"]["p95"],
                }
            else:
                env = dict(
                    os.environ,
                    TEST_UNDECLARED_OUTPUTS_DIR=folder,
                    XRACK_RENDER_THREAD=str(int(args.worker)),
                    XRACK_RETAINED_FIRST=str(int(index % 2)),
                )
                text = subprocess.check_output(
                    [
                        args.xrack.resolve(),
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
                    run["retained" if enabled == "true" else "streamed"] = dict(
                        zip(FIELDS, map(float, numbers))
                    )
        if set(run) != {"qt", "streamed", "retained"}:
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
        images = [
            (root / name).read_bytes()
            for name in ("subtree-false.rgba", "subtree-true.rgba", "qt.rgba")
        ]
        if (
            len(images[0]) != 512 * 288 * 4
            or images[0] != images[1]
            or images[0] != images[2]
        ):
            raise ValueError("different subtree pixels")
    return run


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--output", type=Path, required=True)
    parser.add_argument("--qt-dir", type=Path, required=True)
    parser.add_argument("--qt-lib", type=Path)
    parser.add_argument(
        "--xrack", type=Path, default=Path("bazel-bin/tests/window_damage_test")
    )
    parser.add_argument("--rounds", type=int, default=12)
    parser.add_argument("--worker", action="store_true")
    args = parser.parse_args()
    if args.rounds < 2 or args.rounds % 2:
        parser.error("use a positive even round count")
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
