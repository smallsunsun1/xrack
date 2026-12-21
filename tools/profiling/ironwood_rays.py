"""Measure a deterministic Ironwood replay. Keep GPU readback outside timed runs."""

import argparse
import csv
import json
import math
import os
from pathlib import Path
import statistics
import subprocess


def summarize(samples: list[float]) -> dict[str, float]:
    ordered = sorted(samples)
    return {
        "mean_ms": statistics.mean(samples),
        "p50_ms": statistics.median(samples),
        "p95_ms": ordered[math.ceil(len(samples) * 0.95) - 1],
        "over_16ms_pct": 100 * sum(x > 1000 / 60 for x in samples) / len(samples),
    }


def differences(reference: Path, candidate: Path) -> dict[str, float]:
    before = reference.read_bytes()
    after = candidate.read_bytes()
    if len(before) != 3840 * 2160 * 4 or len(before) != len(after):
        raise ValueError("Expected two unpadded 3840x2160 RGBA8 frames")
    total = changed = visible = peak = 0
    for a, b, c, d, e, f in zip(
        before[0::4], before[1::4], before[2::4], after[0::4], after[1::4], after[2::4]
    ):
        r, g, b = abs(a - d), abs(b - e), abs(c - f)
        delta = max(r, g, b)
        total += r + g + b
        changed += delta > 0
        visible += delta >= 8
        peak = max(peak, delta)
    pixels = len(before) // 4
    return {
        "changed_pct": changed * 100 / pixels,
        "delta_ge_8_pct": visible * 100 / pixels,
        "rgb_mae": total / (pixels * 3),
        "peak": peak,
    }


VARIANTS: dict[str, dict[str, str]] = {
    "wave": {"XRACK_RT_WAVEFRONT": "1"},
    "slots": {"XRACK_RT_SLOTS": "1"},
    "combined": {"XRACK_RT_WAVEFRONT": "1", "XRACK_RT_SLOTS": "1"},
    "restir-gi": {"XRACK_RT_RESTIR_GI": "1"},
}


def game_environment(opts: argparse.Namespace, mode: str) -> dict[str, str]:
    environment = {
        k: v
        for k, v in os.environ.items()
        if not k.startswith(
            ("XRACK_RT_", "XRACK_XRG", "XRACK_RENDER_SCALE", "XRACK_RAY_TRACING")
        )
    }
    environment.update(
        XRACK_RAY_TRACING="off" if mode == "off" else opts.backend,
        XRACK_RT_STRIDE=str(opts.stride),
        XRACK_RT_EFFECTS=opts.effects,
    )
    if mode in VARIANTS:
        environment.update(VARIANTS[mode])
    return environment


def compare_windows(opts: argparse.Namespace) -> dict:
    """Compare actual presentation intervals, never crossing process boundaries."""
    from window_presentations import read, report

    root: Path = opts.output
    root.mkdir(parents=True, exist_ok=False)
    results: dict = {}
    modes = ["before", "after"] if opts.baseline else ["off", "after"]
    samples: dict[str, list[float]] = {}
    for index in range(opts.rounds):
        order = modes if index % 2 == 0 else list(reversed(modes))
        if index == 0 and opts.baseline:
            order = ["off", *order]
        for mode in order:
            dest = root / f"{mode}-{index + 1}"
            dest.mkdir()
            env = game_environment(opts, mode)
            env.update(
                XRACK_FRAME_PROFILE_DIR=str(dest.absolute()), XRACK_RT_STATS="all"
            )
            exe = opts.baseline if mode == "before" else opts.binary
            log = dest / "session.log"
            with log.open("w") as stream:
                subprocess.run(
                    [
                        str(exe.absolute()),
                        "--quality",
                        "native",
                        "--window-bench",
                        "14",
                        "--battle-size",
                        str(opts.units),
                        "--gpu-timing",
                    ],
                    stdout=stream,
                    stderr=subprocess.STDOUT,
                    check=True,
                    timeout=120,
                    env=env,
                )
            trace = [
                line
                for line in log.read_text().splitlines()
                if line.startswith("XRack RT backend=")
            ]
            if (mode == "off" and trace) or (
                mode != "off"
                and not any(f"backend={opts.backend} " in line for line in trace)
            ):
                raise ValueError(f"Unexpected ray backend in {log}")
            metrics = report(dest, 3.0, 9.0, 60)
            rows = read(dest)
            selected = [
                r
                for r in rows
                if 3_000_000 <= r["at_us"] - rows[0]["at_us"] < 12_000_000
                and r.get("presented_us")
            ]
            metrics["scene_cpu_p50_ms"] = (
                statistics.median(r["scene_cpu_ns"] for r in selected) / 1e6
            )
            if metrics["raster"] != [(3840, 2160, 4)]:
                raise ValueError(f"Unexpected render settings in {dest}")
            times = sorted({r["presented_us"] for r in selected})
            samples.setdefault(mode, []).extend(
                (b - a) / 1000 for a, b in zip(times, times[1:])
            )
            (dest / "summary.json").write_text(json.dumps(metrics, indent=2) + "\n")
            print(
                dest.name,
                {
                    k: metrics[k]
                    for k in (
                        "fps",
                        "interval_p95_ms",
                        "surface",
                        "raster",
                        "scene_cpu_p50_ms",
                        "unmatched",
                    )
                },
                flush=True,
            )
    for name, intervals in samples.items():
        results[name] = {
            "fps": 1000 / statistics.mean(intervals),
            **summarize(intervals),
        }
    return results


def measure(opts: argparse.Namespace) -> dict:
    folder: Path = opts.output
    folder.mkdir(parents=True, exist_ok=False)
    common = [
        "--quality",
        "native",
        "--uhd",
        "--window-replay",
        "--battle-size",
        str(opts.units),
        "--skip",
        str(opts.skip),
        "--warmup",
        str(opts.warmup),
    ]

    def run(mode: str, name: str, extra: list[str]) -> tuple[str, str]:
        env = game_environment(opts, mode)
        binary = opts.baseline if mode == "before" else opts.binary
        if "--capture" in extra:
            env["XRACK_RT_STATS"] = "all" if opts.variant else "1"
        with (
            (folder / f"{name}.csv").open("w") as out,
            (folder / f"{name}.log").open("w") as err,
        ):
            subprocess.run(
                [str(binary.absolute()), *common, *extra],
                env=env,
                stdout=out,
                stderr=err,
                check=True,
                timeout=600,
            )
        return (folder / f"{name}.csv").read_text(), (
            folder / f"{name}.log"
        ).read_text()

    modes = (
        ["reference", opts.variant]
        if opts.variant
        else ["before" if opts.baseline else "off", opts.backend]
    )
    report = {"settings": vars(opts).copy(), "runs": []}
    samples = {mode: [] for mode in modes}
    for idx in range(opts.rounds):
        for mode in modes if idx % 2 == 0 else reversed(modes):
            data, log = run(
                mode,
                f"{mode}-{idx}",
                ["--frames", str(opts.frames), "--queue-depth", "2", "--retire-trace"],
            )
            stats = next(csv.DictReader(data.splitlines()))
            times = [
                int(line.split(",")[-1]) / 1e6
                for line in log.splitlines()
                if line.startswith("retire,")
            ]
            if len(times) != opts.frames - 1:
                raise ValueError("Incomplete completion trace")
            samples[mode].extend(times)
            result = {
                "mode": mode,
                "round": idx + 1,
                "fps": float(stats["fps"]),
                **summarize(times),
            }
            report["runs"].append(result)
            print(result, flush=True)
    for mode in modes:
        runs = [r["fps"] for r in report["runs"] if r["mode"] == mode]
        report[mode] = {
            "fps": statistics.harmonic_mean(runs),
            **summarize(samples[mode]),
        }
    for mode in modes:
        dest = folder / mode
        dest.mkdir()
        _, log = run(mode, mode, ["--frames", "1", "--capture", str(dest.absolute())])
        hits = [
            line for line in log.splitlines() if line.startswith("XRack RT backend=")
        ]
        if (mode == "off" and hits) or (
            mode != "off" and not any(f"backend={opts.backend} " in h for h in hits)
        ):
            raise ValueError(f"Unexpected ray backend in {mode}.log")
        if opts.variant:
            expected = {
                "wave": mode in {"wave", "combined"},
                "restir_gi": mode == "restir-gi",
            }
            if not all(
                f"{field}={str(value).lower()}" in line
                for line in hits
                for field, value in expected.items()
            ):
                raise ValueError(f"Requested ray variant unavailable in {mode}.log")
            if mode in {"slots", "combined"} and not any(
                int(fields["slots"]) > int(fields["instances"])
                or fields.get("top_refit") == "true"
                for fields in (
                    dict(pair.split("=", 1) for pair in line.split() if "=" in pair)
                    for line in hits
                )
            ):
                raise ValueError(
                    "No spare slots or TLAS refits observed in the captured replay"
                )
        report[mode]["trace"] = hits[:2]
    images = [next((folder / m).glob("*.rgba")) for m in modes]
    if images[0].name != images[1].name:
        raise ValueError("Frame IDs differ")
    report["capture_tick"] = int(images[0].stem)
    report["difference"] = differences(*images)
    return report


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument(
        "binary", type=Path, help="Use play for --window, otherwise frame_bench"
    )
    parser.add_argument(
        "--baseline", type=Path, help="Run an earlier binary with the same ray settings"
    )
    parser.add_argument(
        "--window",
        action="store_true",
        help="Use real 14-second Metal window runs and sample seconds 3 through 12",
    )
    parser.add_argument("output", type=Path, help="New output directory")
    parser.add_argument("--backend", choices=["query", "compute"], default="query")
    parser.add_argument(
        "--variant",
        choices=sorted(VARIANTS),
        help="Offscreen only. Compare this option against ordinary ray tracing in the same binary.",
    )
    parser.add_argument("--skip", type=int, default=100)
    parser.add_argument("--units", type=int, default=24)
    parser.add_argument("--stride", type=int, choices=range(1, 5), default=2)
    parser.add_argument("--effects", default="shadow,ao,reflection,gi")
    parser.add_argument("--warmup", type=int, default=12)
    parser.add_argument("--frames", type=int, default=48)
    parser.add_argument("--rounds", type=int, default=2)
    args = parser.parse_args()
    if args.variant and (args.window or args.baseline):
        parser.error("--variant compares settings within one offscreen binary")
    if args.frames < 2 or args.rounds < 1:
        parser.error("Use at least two frames and one round")
    report = compare_windows(args) if args.window else measure(args)
    (args.output / "summary.json").write_text(
        json.dumps(report, default=str, indent=2) + "\n"
    )
    print(report if args.window else report["difference"])


if __name__ == "__main__":
    main()
