"""Validate queued 4K output and measure complete Ironwood replay throughput."""

import argparse
import csv
import hashlib
import os
import subprocess
from pathlib import Path
from statistics import median
from tempfile import TemporaryDirectory

from culling import quiet_group
from ironwood import rows

# Each option occurs once in each position over four runs.
MODES = ("serial", "fast3", "aot2", "aot3", "mlir3")
ORDER = (0, 1, 3, 2)


def run(
    args: argparse.Namespace,
    mode: str,
    root: Path,
    skip: int,
    capture: Path | None = None,
) -> float:
    env = {
        k: v
        for k, v in os.environ.items()
        if not k.startswith(
            (
                "XRACK_XRG",
                "XRACK_RENDER_OPTIMIZER",
                "XRACK_IRONWOOD",
                "XRACK_FRAME_PROFILE",
            )
        )
    }
    binary = {
        "reference": args.reference,
        "fast3": args.fast,
        "mlir3": args.bench,
    }.get(mode, args.aot)
    depth = 0 if mode in ("serial", "reference") else int(mode[-1])
    if mode == "mlir3":
        env["XRACK_XRG_VIEW"] = "mlir"
    elif mode != "reference":
        env["XRACK_XRG_VIEW"] = "offline"
    count = args.check if capture else args.frames
    cmd = [
        str(binary),
        "--uhd",
        "--skip",
        str(skip),
        "--warmup",
        "16",
        "--frames",
        str(count),
    ]
    if depth:
        cmd.extend(["--queue-depth", str(depth)])
    if capture:
        cmd.extend(["--capture", str(capture)])
        env["XRACK_XRG_DUMP"] = "1"
    with (
        root.with_suffix(".csv").open("w") as out,
        root.with_suffix(".log").open("w") as log,
    ):
        subprocess.run(cmd, env=env, stdout=out, stderr=log, check=True, timeout=240)
    if capture:
        if mode == "mlir3":
            trace = root.with_suffix(".log").read_text()
            if (
                "xrg-view offline" in trace
                or "xrg-view MLIR" not in trace
                or "xrg.single_shadow" not in trace
            ):
                raise ValueError(f"optional specialization missing in {root}")
        return 0.0
    if not depth:
        series = [r for r in rows(root) if not r["warm"]]
        if len(series) != count or series[-1]["tick"] != skip + 16 + count:
            raise ValueError(f"incomplete replay {root}")
        return sum(r["total_ns"] for r in series) / 1e6
    with root.with_suffix(".csv").open() as stream:
        (line,) = csv.DictReader(stream)
    if int(line["frames"]) != count or int(line["depth"]) != depth:
        raise ValueError(f"invalid queue depth or frame count in {root}")
    return int(line["elapsed_ns"]) / 1e6


def verify(args: argparse.Namespace) -> None:
    with (args.output / "pixels.csv").open("w", newline="") as stream:
        out = csv.writer(stream)
        out.writerow(["mode", "tick", "sha256", "equal"])
        # Camera cut and the first battle with more than 32 lights.
        for skip in (110, 188):
            reference: dict[int, str] = {}
            for mode in ("reference", *MODES):
                with TemporaryDirectory() as tmp:
                    root = args.output / f"check-{skip}-{mode}"
                    run(args, mode, root, skip, Path(tmp))
                    for tick in range(skip + 17, skip + 17 + args.check):
                        path = Path(tmp) / f"{tick}.rgba"
                        if path.stat().st_size != 3840 * 2160 * 4:
                            raise ValueError(f"unexpected RGBA size at {root} {tick}")
                        with path.open("rb") as file:
                            digest = hashlib.file_digest(file, "sha256").hexdigest()
                        if mode == "reference":
                            reference[tick] = digest
                        ok = reference[tick] == digest
                        out.writerow([mode, tick, digest, int(ok)])
                        if not ok:
                            raise ValueError(f"pixel mismatch at {root} {tick}")
                print("verified", root.name, flush=True)


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    for option in ("reference", "fast", "aot", "bench", "output"):
        parser.add_argument("--" + option, type=Path, required=True)
    parser.add_argument("--quiet", action="store_true")
    parser.add_argument("--frames", type=int, default=144)
    parser.add_argument("--check", type=int, default=16)
    args = parser.parse_args()
    if args.frames < 84 or args.check < 8:
        parser.error("measure through step 210 and capture at least eight frames")
    args.output.mkdir(parents=True, exist_ok=False)
    verify(args)
    samples: dict[str, list[float]] = {m: [] for m in MODES}
    # Separate the serial reference from the four queued configurations.
    for i in range(4):
        modes = [MODES[1 + (i + j) % 4] for j in ORDER]
        modes.insert(0 if i % 2 == 0 else len(modes), "serial")
        times: dict[str, float] = {}

        def group(
            index: int = i, order: list[str] = modes, result: dict[str, float] = times
        ) -> None:
            for mode in order:
                root = args.output / f"r{index}-{mode}"
                result[mode] = run(args, mode, root, 110)
                print(root.name, round(result[mode], 2), flush=True)

        quiet_group(args.output, f"r{i}", args.quiet, group)
        for mode in MODES:
            samples[mode].append(times[mode])
    with (args.output / "summary.csv").open("w", newline="") as file:
        writer = csv.writer(file)
        writer.writerow(
            [
                "mode",
                "frames",
                "ms_per_frame",
                "fps",
                "min_fps",
                "max_fps",
                "runs_above_60",
                "run_ms",
            ]
        )
        for mode, values in samples.items():
            period = median(values) / args.frames
            fps = [args.frames * 1000 / v for v in values]
            writer.writerow(
                [
                    mode,
                    args.frames,
                    period,
                    1000 / period,
                    min(fps),
                    max(fps),
                    sum(f >= 60 for f in fps),
                    values,
                ]
            )


if __name__ == "__main__":
    main()
