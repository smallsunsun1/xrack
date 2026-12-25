"""Matched Metal panel movement and per-frame label changes."""

from __future__ import annotations

import argparse
import csv
import json
import math
import os
import re
import statistics
import subprocess
from pathlib import Path
from tempfile import TemporaryDirectory

from qt_compare import qt_env

CASES = ("mixed", "mixed-edit", "mixed-glyph", "mixed-many", "mixed-ltr", "mixed-bidi")
RESULT = re.compile(
    r"^(mixed(?:-edit|-glyph|-many|-ltr|-bidi)?) submit=\(([^,]+), ([^)]+)\) total=\(([^,]+), ([^)]+)\) bytes=(\d+)(.*)$",
    re.MULTILINE,
)
Metrics = dict[str, float]
Run = dict[str, dict[str, Metrics]]


def verify_pixels(xrack: bytes, qt: bytes, translated: bool = False) -> int:
    if len(xrack) != 512 * 288 * 4 or len(qt) != len(xrack):
        raise ValueError("incorrect frame dimensions")
    a, b = bytearray(xrack), bytearray(qt)
    # The last frame has offset 145 % 24. The font rasterizers differ.
    # Require visible text in every slot and exact RGBA everywhere else.
    # Qt can rasterize the left or right overhang one pixel outside
    # a translated label. Keep the icon and the remaining gap exact.
    overhang = int(translated)
    for n in range(24):
        x = 13 + 8 + 24 + (n % 3) * 152
        y = 16 + 6 + (n // 3) * 31
        for frame in (a, b):
            ink = 0
            for row in range(y, y + 24):
                left = (512 * row + x) * 4
                right = left + 4 * 118
                ink += sum(red > 96 for red in frame[left:right:4])
                frame[left - 4 * overhang : right + 4 * overhang] = bytes(
                    4 * (118 + 2 * overhang)
                )
            if ink < 50:
                raise ValueError(f"missing label {n}")
    if a != b:
        raise ValueError("background or image mismatch")
    return sum(xrack[i : i + 4] != qt[i : i + 4] for i in range(0, len(qt), 4))


def phase_summary(frames: list[dict[str, str]]) -> Metrics:
    # Keep the endpoints paired inside each frame. Percentiles of their
    # differences cannot be reconstructed from the summary percentiles.
    stages: dict[str, list[float]] = {
        k: [] for k in ("update", "layout", "encode", "wait")
    }
    for frame in frames:
        update = float(frame["update_ms"])
        layout = float(frame["layout_ms"])
        submit = float(frame["submit_ms"])
        stages["update"].append(update)
        stages["layout"].append(layout)
        stages["encode"].append(submit - update - layout)
        stages["wait"].append(float(frame["total_ms"]) - submit)
    result: Metrics = {}
    for name, values in stages.items():
        if any(x < -1e-9 or not math.isfinite(x) for x in values):
            raise ValueError("invalid per-frame timing")
        result[name + "_ms_p50"] = statistics.median(values)
        result[name + "_ms_p95"] = sorted(values)[math.ceil(0.95 * len(values)) - 1]
    return result


def sample(args: argparse.Namespace, index: int) -> Run:
    runs: Run = {case: {} for case in CASES}
    modes = ["xrack", "qt"]
    if args.baseline:
        modes.append("before")
    shift = index % len(modes)
    modes = modes[shift:] + modes[:shift]
    if index % 2 and len(modes) == 3:
        modes.reverse()
    with TemporaryDirectory() as directory:
        root = Path(directory)
        for mode in modes:
            out = root / mode
            out.mkdir()
            if mode == "qt":
                for case in CASES:
                    data = json.loads(
                        subprocess.check_output(
                            [args.qt_dir / "native_items", case, out / f"{case}.rgba"],
                            env=qt_env(args),
                            text=True,
                            timeout=60,
                        )
                    )
                    runs[case][mode] = {
                        "total_p50": data["total"]["p50"],
                        "total_p95": data["total"]["p95"],
                    }
                continue
            binary = args.xrack if mode == "xrack" else args.baseline
            raw = subprocess.check_output(
                [binary.resolve(), "--ignored", "--nocapture", "benchmark_mixed_tree"],
                text=True,
                timeout=90,
                env=dict(
                    os.environ,
                    TEST_UNDECLARED_OUTPUTS_DIR=str(out),
                    XRACK_RENDER_THREAD=str(int(args.worker)),
                ),
            )
            for match in RESULT.finditer(raw):
                case, *values, details = match.groups()
                metrics = dict(
                    zip(
                        (
                            "submit_p50",
                            "submit_p95",
                            "total_p50",
                            "total_p95",
                            "stream_bytes",
                        ),
                        map(float, values),
                    )
                )
                metrics.update(
                    {
                        k: float(v)
                        for k, v in re.findall(
                            r"(images|labels|dirty|mesh_bytes|patched|writes|edited|patch_bytes|direct|mask_passes)=(\d+)",
                            details,
                        )
                    }
                )
                with (out / f"{case}.csv").open(encoding="utf-8") as trace:
                    frames = list(csv.DictReader(trace))
                if len(frames) != 121:
                    raise ValueError("missing frame samples")
                metrics.update(phase_summary(frames))
                if args.traces:
                    args.traces.mkdir(exist_ok=True, parents=True)
                    (args.traces / f"{index:02}-{mode}-{case}.csv").write_bytes(
                        (out / f"{case}.csv").read_bytes()
                    )
                if mode == "xrack":
                    if (
                        metrics["images"] != 121
                        or metrics["labels"] != 121
                        or metrics["mesh_bytes"] != 0
                    ):
                        raise ValueError(f"{case} missed warm replay {metrics}")
                    edits = {
                        "mixed": 0,
                        "mixed-many": 121 * 8,
                        "mixed-ltr": 121 * 8,
                        "mixed-bidi": 121 * 8,
                    }.get(case, 121)
                    if metrics["dirty"] != edits or metrics["edited"] != edits:
                        raise ValueError(f"{case} unexpected label edits {metrics}")
                    if (
                        metrics["patch_bytes"] != metrics["patched"] * 32
                        or sum(int(f["patch_bytes"]) for f in frames)
                        != metrics["patch_bytes"]
                    ):
                        raise ValueError("incorrect glyph traffic")
                    if sum(int(f["direct"]) for f in frames) != metrics["direct"]:
                        raise ValueError("incorrect directly drawn slot count")
                    if case == "mixed-many" and any(
                        int(f["mask_passes"]) > 1
                        or int(f["writes"]) != 8
                        or not 0 < int(f["patch_bytes"]) <= 8 * 4 * 32
                        for f in frames
                    ):
                        raise ValueError(
                            "multi-label update exceeded the expected dirty ranges or mask passes"
                        )
                    if case == "mixed-glyph" and any(
                        int(f["patch_bytes"]) + 32 * int(f["direct"]) > 32
                        or int(f["writes"]) > 1
                        for f in frames
                    ):
                        raise ValueError(
                            "more than one glyph updated per measured frame"
                        )
                    if case == "mixed-edit" and any(
                        int(f["patch_bytes"]) != 64 or int(f["writes"]) != 1
                        for f in frames
                    ):
                        raise ValueError(
                            "expected one contiguous pair of glyphs per frame"
                        )
                runs[case][mode] = metrics
        for case, results in runs.items():
            if set(results) != set(modes) or any(
                not math.isfinite(m["total_p50"]) or m["total_p50"] <= 0
                for m in results.values()
            ):
                raise ValueError("incomplete run")
            actual = (root / "xrack" / f"{case}.rgba").read_bytes()
            if (
                args.baseline
                and actual != (root / "before" / f"{case}.rgba").read_bytes()
            ):
                raise ValueError(f"{case} changed XRack pixels")
            results["qt"]["different_text_pixels"] = float(
                verify_pixels(
                    actual,
                    (root / "qt" / f"{case}.rgba").read_bytes(),
                    case in ("mixed-ltr", "mixed-bidi"),
                )
            )
    return runs


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--qt-dir", type=Path, required=True)
    parser.add_argument("--qt-lib", type=Path)
    parser.add_argument("--output", type=Path, required=True)
    parser.add_argument(
        "--xrack", type=Path, default=Path("bazel-bin/benchmarks/paint_nodes_benchmark")
    )
    parser.add_argument("--baseline", type=Path)
    parser.add_argument("--worker", action="store_true")
    parser.add_argument("--traces", type=Path, help="Keep XRack per-frame CSV files")
    parser.add_argument("--rounds", type=int, default=12)
    args = parser.parse_args()
    period = 6 if args.baseline else 2
    if args.rounds < period or args.rounds % period:
        parser.error(f"rounds must be a positive multiple of {period}")
    runs = [sample(args, i) for i in range(args.rounds)]
    summary = {
        case: {
            mode: {
                key: statistics.median(r[case][mode][key] for r in runs)
                for key in sample_values
            }
            for mode, sample_values in modes.items()
        }
        for case, modes in runs[0].items()
    }
    args.output.parent.mkdir(exist_ok=True, parents=True)
    args.output.write_text(
        json.dumps(
            dict(
                rounds=len(runs),
                worker=args.worker,
                frames=121,
                warmup=24,
                units="ms",
                baseline_verified=bool(args.baseline),
                qt_non_text_equal=True,
                summary=summary,
                runs=runs,
            ),
            indent=2,
        )
        + "\n",
        encoding="utf-8",
    )
    print(summary)


if __name__ == "__main__":
    main()
