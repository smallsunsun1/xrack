"""Replay Ironwood with one renderer and isolated per-process policies."""

import argparse
import csv
import hashlib
import math
import os
import shutil
import sqlite3
import subprocess
from itertools import permutations
from pathlib import Path
from statistics import median
from tempfile import TemporaryDirectory

MODES = ("plain", "off", "order", "receiver", "joint", "offline")
FRAME_MODES = ("plain", "joint", "prepared", "delta", "tune", "auto")
OPTIMIZER_MODES = ("baseline", "static", "automatic")
# Balanced order across six fresh processes per mode and resolution.
ORDER = (0, 1, 5, 2, 4, 3)
HEIGHTS = (720, 2160)
Frame = dict[str, int]


def play(
    args: argparse.Namespace,
    mode: str,
    height: int,
    run: str,
    frames: int,
    capture: Path | None = None,
) -> Path:
    env = {
        k: v
        for k, v in os.environ.items()
        if not k.startswith(
            (
                "XRACK_XRG",
                "XRACK_RENDER_OPTIMIZER",
                "XRACK_RDG_ADAPTIVE",
                "XRACK_FRAME_PROFILE",
                "XRACK_IRONWOOD_INCREMENTAL",
            )
        )
    }
    exe = args.plain if mode == "plain" else args.bench
    if mode == "baseline":
        env["XRACK_RENDER_OPTIMIZER"] = "native"
    elif mode == "static":
        env["XRACK_RDG_ADAPTIVE"] = "0"
    elif mode == "aot":
        exe = args.aot
        env["XRACK_XRG_VIEW"] = "offline"
    elif mode == "off":
        env["XRACK_XRG_VIEW"] = "off"
    elif mode not in ("plain", "automatic"):
        env["XRACK_XRG_VIEW"] = "prepared" if mode == "delta" else mode
    if mode in ("off", "order", "receiver", "joint", "offline", "prepared"):
        env["XRACK_IRONWOOD_INCREMENTAL"] = "0"
    if mode in ("delta", "tune", "auto"):
        env["XRACK_IRONWOOD_INCREMENTAL"] = "1"
    if mode in ("auto", "tune"):
        env["XRACK_XRG_PROFILE_TAG"] = "ironwood-battle-33471"
        if run in ("calibrate", "restore") or (mode == "auto" and capture is None):
            env["XRACK_XRG_PROFILE_CACHE"] = str(args.output / "profiles")
        if run in ("calibrate", "restore"):
            env["XRACK_XRG_TRACE"] = "1"
    cmd = [str(exe), "--skip", "110", "--warmup", "16", "--frames", str(frames)]
    if height == 2160:
        cmd.append("--uhd")
    if capture is not None:
        cmd.extend(["--capture", str(capture), "--profile"])
        env["XRACK_XRG_DUMP"] = "1"
        env["XRACK_XRG_STAGES"] = "1"
        env["XRACK_XRG_TRACE"] = "1"
        if mode == "auto":
            env["XRACK_XRG_FRAME_BUDGET"] = "1048576"
    root = args.output / f"{height}-{run}-{mode}"
    with (
        root.with_suffix(".csv").open("w") as out,
        root.with_suffix(".log").open("w") as log,
    ):
        subprocess.run(cmd, stdout=out, stderr=log, env=env, check=True, timeout=240)
    return root


def rows(root: Path) -> list[Frame]:
    with root.with_suffix(".csv").open() as src:
        return [{k: int(v) for k, v in row.items()} for row in csv.DictReader(src)]


def verify(args: argparse.Namespace, height: int) -> None:
    """Keep two captures in memory, retain the full channel hashes and last PNG."""
    with (
        (args.output / f"pixels-{height}.csv").open("w", newline="") as f,
        TemporaryDirectory() as tmp,
    ):
        out = csv.writer(f)
        out.writerow(["mode", "tick", "bytes", "sha256", "identical"])
        for mode in args.modes:
            sub = Path(tmp) / mode
            root = play(args, mode, height, "check", args.check, sub)
            log = root.with_suffix(".log").read_text()
            if (
                mode
                in (
                    "joint",
                    "receiver",
                    "offline",
                    "prepared",
                    "delta",
                    "auto",
                    "tune",
                    "aot",
                    "mlir",
                    "static",
                    "automatic",
                )
                and args.require_receiver
                and "xrg-receiver single-word PCF16" not in log
                and "xrg-receiver adaptive PCF16" not in log
            ):
                raise ValueError(f"no specialized receiver in {root}")
            if mode in ("offline", "aot") and (
                "xrg-view offline" not in log or "xrg-view MLIR" in log
            ):
                raise ValueError(f"expected a precompiled XRG schedule in {root}")
            if mode == "baseline" and "xrg-view MLIR" in log:
                raise ValueError(f"unexpected live optimization in {root}")
            if mode in ("mlir", "static", "automatic") and (
                "xrg-view MLIR" not in log or "xrg-view offline" in log
            ):
                raise ValueError(f"missing MLIR plan or unexpected fallback in {root}")
            if mode in ("joint", "mlir") and "xrg.receiver_taps" not in log:
                raise ValueError(f"missing MLIR receiver plan in {root}")
            for tick in range(127, 127 + args.check):
                item = sub / f"{tick}.rgba"
                image = item.read_bytes()
                if len(image) != (height * 16 // 9) * height * 4:
                    raise ValueError(f"bad capture {item}")
                same = image == (Path(tmp) / args.modes[0] / item.name).read_bytes()
                out.writerow(
                    [
                        mode,
                        tick,
                        len(image),
                        hashlib.sha256(image).hexdigest(),
                        int(same),
                    ]
                )
                if not same:
                    raise ValueError(f"pixel mismatch at {height} {mode} {tick}")
                if mode != args.modes[0]:
                    item.unlink()
            shutil.copyfile(sub / f"{126 + args.check}.png", root.with_suffix(".png"))
            print("checked", root.name, flush=True)


def summarize(out: Path, modes: tuple[str, ...] = MODES) -> None:
    stats: list[dict[str, object]] = []
    for height in HEIGHTS:
        samples: dict[str, list[list[Frame]]] = {}
        for mode in modes:
            paths = sorted(out.glob(f"{height}-r[0-9]*-{mode}.csv"))
            if not paths:
                raise ValueError(f"missing {height} {mode} rows")
            samples[mode] = [rows(p) for p in paths]

        def identity(run: list[Frame]) -> list[tuple[int, ...]]:
            return [
                tuple(
                    x[k]
                    for k in (
                        "tick",
                        "warm",
                        "units",
                        "enemies",
                        "draws",
                        "instances",
                        "ao",
                        "soft",
                        "shadow",
                    )
                )
                for x in run
            ]

        reference = identity(samples[modes[0]][0])
        if (
            not reference
            or not any(x[3] for x in reference)
            or not any(x[6] for x in reference)
        ):
            raise ValueError("missing battle or ambient occlusion")

        def totals(runs: list[list[Frame]]) -> list[int]:
            return [sum(x["total_ns"] for x in run if not x["warm"]) for run in runs]

        base = totals(samples[modes[0]])
        for mode, runs in samples.items():
            if len(runs) != len(base) or any(
                identity(run) != reference for run in runs
            ):
                raise ValueError(f"different simulation or scene work for {mode}")
            total = totals(runs)
            hot = [x for run in runs for x in run if not x["warm"]]
            ms = sorted(x["total_ns"] / 1e6 for x in hot)
            per = [100 * (1 - a / b) for a, b in zip(total, base, strict=True)]
            stats.append(
                {
                    "height": height,
                    "mode": mode,
                    "runs": len(runs),
                    "frames": len(hot),
                    "first_ms": median(run[0]["total_ns"] for run in runs) / 1e6,
                    "update_ms": median(x["update_ns"] for x in hot) / 1e6,
                    "record_ms": median(x["record_ns"] for x in hot) / 1e6,
                    "wait_ms": median(x["wait_ns"] for x in hot) / 1e6,
                    "focus_ms": median(x["total_ns"] for x in hot if x["tick"] == 134)
                    / 1e6,
                    "focus_record_ms": median(
                        x["record_ns"] for x in hot if x["tick"] == 134
                    )
                    / 1e6,
                    "p50_ms": median(ms),
                    "p95_ms": ms[math.ceil(len(ms) * 0.95) - 1],
                    "total_ms": median(total) / 1e6,
                    "saving": 100 * (1 - median(total) / median(base)),
                    "paired_pct": median(per),
                    "wins": sum(d > 0 for d in per),
                    "worst_pct": min(per),
                    "best_pct": max(per),
                }
            )
    with (out / "summary.csv").open("w", newline="") as f:
        writer = csv.DictWriter(f, fieldnames=stats[0].keys())
        writer.writeheader()
        writer.writerows(stats)


def archive(out: Path, database: Path) -> None:
    """Import a completed suite atomically. The measured device and raw
    simulation sequence are recorded even when a run has the same settings."""
    from contextlib import closing

    with closing(sqlite3.connect(database)) as db, db:
        db.executescript("""
        CREATE TABLE IF NOT EXISTS adapter(id TEXT PRIMARY KEY, descriptor TEXT NOT NULL);
        CREATE TABLE IF NOT EXISTS replay(id TEXT PRIMARY KEY, adapter TEXT NOT NULL, height INTEGER, mode TEXT, series TEXT, trace TEXT, FOREIGN KEY(adapter) REFERENCES adapter(id));
        CREATE TABLE IF NOT EXISTS sample(replay TEXT, tick INTEGER, warm INTEGER, update_ns INTEGER, record_ns INTEGER, wait_ns INTEGER, total_ns INTEGER, units INTEGER, enemies INTEGER, PRIMARY KEY(replay,tick), FOREIGN KEY(replay) REFERENCES replay(id));
        CREATE INDEX IF NOT EXISTS by_workload ON replay(adapter,height,mode);
        """)
        for p in sorted(out.glob("*.csv")):
            if not p.stem.split("-")[0].isdecimal():
                continue
            h, series, mode = p.stem.split("-")
            log = p.with_suffix(".log").read_text()
            device = next(
                row for row in log.splitlines() if row.startswith("adapter=")
            ).partition(" size=")[0]
            key = hashlib.sha256(device.encode()).hexdigest()
            uid = hashlib.sha256(
                key.encode() + p.name.encode() + p.read_bytes()
            ).hexdigest()
            db.execute("INSERT OR IGNORE INTO adapter VALUES(?,?)", (key, device))
            db.execute(
                "INSERT OR IGNORE INTO replay VALUES(?,?,?,?,?,?)",
                (uid, key, int(h), mode, series, log),
            )
            db.executemany(
                "INSERT OR IGNORE INTO sample VALUES(?,?,?,?,?,?,?,?,?)",
                (
                    (
                        uid,
                        *(
                            r[k]
                            for k in (
                                "tick",
                                "warm",
                                "update_ns",
                                "record_ns",
                                "wait_ns",
                                "total_ns",
                                "units",
                                "enemies",
                            )
                        ),
                    )
                    for r in rows(p)
                ),
            )


def main() -> None:
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument(
        "--plain",
        type=Path,
        help="Saved baseline. Defaults to --bench with automatic optimization.",
    )
    p.add_argument("--bench", type=Path, required=True)
    p.add_argument("--output", type=Path, required=True)
    p.add_argument(
        "--optimizer",
        action="store_true",
        help="Compare baseline execution, static MLIR and automatic MLIR with the same executable.",
    )
    p.add_argument(
        "--aot",
        type=Path,
        help="Compare a saved baseline, precompiled XRG schedules and the live compiler.",
    )
    p.add_argument(
        "--quiet",
        action="store_true",
        help="Retry complete groups when compilation overlaps.",
    )
    p.add_argument("--frames", type=int, default=48)
    p.add_argument("--check", type=int, default=16)
    p.add_argument("--require-receiver", action="store_true")
    p.add_argument(
        "--frame-profile",
        action="store_true",
        help="Calibrate whole frames and verify persistent device choices.",
    )
    p.add_argument(
        "--database",
        type=Path,
        help="Append raw timings to the device comparison database.",
    )
    args = p.parse_args()
    args.modes = FRAME_MODES if args.frame_profile else MODES
    if args.optimizer:
        if args.aot or args.frame_profile or args.plain:
            p.error("--optimizer uses one --bench and its own baseline")
        args.modes = OPTIMIZER_MODES
    args.plain = args.plain or args.bench
    if args.aot:
        if args.frame_profile:
            p.error("--aot and --frame-profile select different experiments")
        args.modes = ("plain", "aot", "mlir")
    if args.frames < 16 or args.check < 1:
        p.error("at least 16 timed frames and 1 capture required")
    args.output.mkdir(parents=True, exist_ok=False)
    for height in HEIGHTS:
        verify(args, height)
    if args.frame_profile:
        for height in HEIGHTS:
            for run, mode in (("calibrate", "tune"), ("restore", "auto")):
                root = play(args, mode, height, run, 96)
                log = root.with_suffix(".log").read_text()
                expected = (
                    "xrg-frame-decision" if mode == "tune" else "xrg-frame-restored"
                )
                if args.require_receiver and expected not in log:
                    raise ValueError(f"Missing frame profile proof in {root}")
                print(run, root.name, flush=True)
    if len(args.modes) == 3:
        orders = list(permutations(args.modes))
    else:
        orders = [
            tuple(args.modes[(i + j) % len(args.modes)] for j in ORDER)
            for i in range(len(args.modes))
        ]
    for i, modes in enumerate(orders):
        for height in HEIGHTS[:: 1 if i % 2 == 0 else -1]:

            def group(
                h: int = height, run: str = f"r{i}", order: tuple[str, ...] = modes
            ) -> None:
                for mode in order:
                    root = play(args, mode, h, run, args.frames)
                    print(root.name, flush=True)

            if args.quiet:
                from culling import quiet_group

                quiet_group(args.output, f"{height}-r{i}", True, group)
            else:
                group()
    summarize(args.output, args.modes)
    if args.frame_profile or args.database:
        archive(args.output, args.database or args.output / "frames.sqlite3")


if __name__ == "__main__":
    main()
