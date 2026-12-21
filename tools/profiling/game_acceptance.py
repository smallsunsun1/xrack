"""Rehearse installed game projects and measure a mixed offscreen workload."""

from __future__ import annotations

import argparse
import csv
import json
import math
import os
from pathlib import Path
import re
import shutil
import subprocess
import sys
import tempfile
from typing import Any

ROOT = Path(__file__).resolve().parents[2]
TARGETS = [
    "//:studio",
    "//examples/game-editor:editor",
    "//examples/ironwood:game_host",
    "//crates/xrack-game:room_bench",
    "//crates/xrack-game:room_server",
    "//tests:city_gpu_bench",
]


def run(executable: Path, *args: str | Path) -> str:
    program = executable.with_suffix(".exe") if os.name == "nt" else executable
    return subprocess.check_output([program, *args], cwd=ROOT, text=True, timeout=600)


def frame_metrics(path: Path, frames: int) -> dict[str, Any]:
    with path.open(encoding="utf-8", newline="") as data:
        rows = list(csv.DictReader(data))
    if len(rows) != frames or any(
        int(row["frame"]) != 36 + i for i, row in enumerate(rows)
    ):
        raise ValueError(f"Missing or reordered frame in {path}")
    result: dict[str, Any] = {}
    for name in (
        "interval",
        "completed",
        "gpu",
        "input_to_done",
        "gameplay",
        "simulation_to_done",
    ):
        values = sorted(int(v) for row in rows if (v := row[name + "_ns"]))
        if (
            name == "simulation_to_done"
            and not values
            and not any(int(r["gameplay_ns"]) for r in rows)
        ):
            result[name] = None
            continue
        if len(values) != frames and name != "gpu":
            raise ValueError(f"Missing {name} timing in {path}")
        if not values:
            result[name] = None
            continue
        result[name] = {
            "samples": len(values),
            "p50_ms": values[math.ceil(len(values) * 0.5) - 1] / 1e6,
            "p95_ms": values[math.ceil(len(values) * 0.95) - 1] / 1e6,
            "p99_ms": values[math.ceil(len(values) * 0.99) - 1] / 1e6,
            "max_ms": values[-1] / 1e6,
            "over_60hz": sum(v * 60 > 1_000_000_000 for v in values),
        }
    result["fps"] = frames * 1e9 / sum(int(row["interval_ns"]) for row in rows)
    return result


def projects(bin_dir: Path, out: Path, scratch: Path) -> None:
    editor = bin_dir / "examples/game-editor/editor"
    studio = bin_dir / "crates/xrack-game-editor/xrack-studio"
    arena = scratch / "arena.xrgame"
    game = ROOT / "examples/ironwood/samples/linked-project"
    run(editor, "--new", arena, "--template", "arena")
    relocated = scratch / "relocated.xrgame"
    shutil.copytree(arena, relocated)
    team = scratch / "team-cache"
    local = scratch / "local-cache"
    for phase, project, cache, extra, field in [
        ("build", arena, team, (), "builds"),
        ("promote", relocated, local, ("--shared", team), "shared_hits"),
        ("offline", relocated, local, (), "local_hits"),
    ]:
        raw = run(
            studio, "prepare-assets", "--project", project, "--cache", cache, *extra
        )
        (out / f"cache-{phase}.json").write_text(raw, encoding="utf-8")
        stats = json.loads(raw)["recipes"]
        if not stats[field] or (phase != "build" and stats["builds"]):
            raise ValueError(f"Unexpected {phase} cache results: {stats}")

    def check(
        tag: str, tool: Path, project: Path, required: set[str], *args: str | Path
    ) -> None:
        destination = out / f"{tag}.json"
        try:
            text = run(tool, "preflight", "--project", project, *args)
        except subprocess.CalledProcessError as exc:
            if exc.stdout:
                destination.write_text(exc.stdout, encoding="utf-8")
            raise
        destination.write_text(text, encoding="utf-8")
        report = json.loads(text)
        if not report["ready"] or not report["levels"]:
            raise ValueError(f"Invalid {tag} report")
        for level in report["levels"]:
            done = {
                c["stage"]
                for c in report["checks"]
                if c.get("level") == level and "error" not in c
            }
            if required - done:
                raise ValueError(f"{tag}/{level} did not run {required - done}")

    release = scratch / "desktop"
    check(
        "arena",
        editor,
        arena,
        {"studio_frame", "simulate_and_restore"},
        "--ticks",
        "120",
        "--render",
        "--export",
        release,
    )
    run(release / "xrack-player", "--check", "120")
    check(
        "mobile",
        editor,
        arena,
        {"suspend_and_restart", "simulate_and_restore"},
        "--ticks",
        "120",
        "--target",
        "mobile-bundle",
    )
    inputs = out / "trial-input.json"
    inputs.write_text(
        json.dumps(
            [
                {
                    "steps": 4,
                    "events": [{"type": "order", "x": 585, "y": 320, "queued": False}],
                },
                {
                    "steps": 4,
                    "events": [{"type": "order", "x": 740, "y": 410, "queued": True}],
                },
                {"steps": 4, "events": []},
            ],
            indent=2,
        )
        + "\n",
        encoding="utf-8",
    )
    check(
        "ironwood",
        studio,
        game,
        {"host_frame", "host_trial_replay"},
        "--ticks",
        "12",
        "--game-host",
        bin_dir / "examples/ironwood/game_host",
        "--verify-trial",
        "--trial-input",
        inputs,
    )
    trial = json.loads((out / "ironwood.json").read_text(encoding="utf-8"))
    if trial["trial_batches"] != 3 or trial["trial_events"] != 2:
        raise ValueError("The installed trial did not use the requested input sequence")


def standalone_room(bin_dir: Path, out: Path) -> None:
    server = bin_dir / "crates/xrack-game/room_server"
    if os.name == "nt":
        server = server.with_suffix(".exe")
    with subprocess.Popen(
        [
            server,
            "--listen",
            "127.0.0.1:0",
            "--players",
            "16",
            "--hz",
            "60",
            "--ticks",
            "480",
        ],
        stdout=subprocess.PIPE,
        text=True,
        cwd=ROOT,
    ) as proc:
        try:
            if proc.stdout is None:
                raise RuntimeError("Missing motion room output")
            ready = re.fullmatch(
                r"XRack motion room on (127\.0\.0\.1:\d+)",
                proc.stdout.readline().strip(),
            )
            if not ready:
                raise RuntimeError("Motion room did not publish a loopback endpoint")
            data = run(
                bin_dir / "crates/xrack-game/room_bench",
                "--connect",
                ready[1],
                "--clients",
                "16",
                "--ticks",
                "48",
                "--csv",
                out / "external.csv",
            )
            (out / "external.log").write_text(data, encoding="utf-8")
            if "late_joined=8 replaced=1 verified_pairs=960 " not in data:
                raise ValueError("Incomplete multi-process state comparison")
        finally:
            if proc.poll() is None:
                proc.terminate()


def native_drive(
    bin_dir: Path,
    out: Path,
    segments: int,
    require_display: bool,
    quality: str,
    require_4k60: bool = False,
) -> None:
    """Drive the installed city in a real window, preserving native traces."""
    city = bin_dir / "tests/city_window"
    if os.name == "nt":
        city = city.with_suffix(".exe")
    folder = out / "window"
    folder.mkdir()
    with tempfile.TemporaryDirectory(prefix="xrack-native-city-") as scratch:
        path = Path(scratch) / "route"
        common = [city, "--world", path, "--travel"]
        subprocess.run(
            [*common, "--cook", "--relief"], cwd=ROOT, check=True, timeout=180
        )
        args = [
            *common,
            "--4k",
            "--stress",
            "--span",
            str(segments),
            "--speed",
            "128",
            "--input-hz",
            "120",
            "--in-flight",
            "2",
            "--late-prepare",
            "--report",
            folder,
        ]
        if quality != "standard":
            args.append("--enhanced")
        if quality == "cached":
            args.append("--cached-soft-shadows")
        (folder / "settings.json").write_text(
            json.dumps(
                {
                    "quality": quality,
                    "segments": segments,
                    "input_hz": 120,
                    "max_frames_in_flight": 2,
                    "late_prepare": True,
                },
                indent=2,
            )
            + "\n",
            encoding="utf-8",
        )
        if sys.platform == "darwin":
            args.extend(["--gpu", "--activity"])
        with (folder / "run.log").open("w", encoding="utf-8") as log:
            subprocess.run(
                args,
                cwd=ROOT,
                check=True,
                stdout=log,
                stderr=subprocess.STDOUT,
                timeout=600,
            )
    command = [sys.executable, ROOT / "tools/profiling/city_window.py", folder]
    if require_4k60:
        command.append("--require-4k60")
    if require_display:
        command.append("--require-display")
    with (folder / "summary.json").open("w", encoding="utf-8") as report:
        subprocess.run(command, cwd=ROOT, stdout=report, check=True, timeout=60)
    summary = json.loads((folder / "summary.json").read_text(encoding="utf-8"))[
        str(folder)
    ]
    if (
        summary["raster"] != [[3840, 2160, 1]]
        or summary["terrain_tiles"] != 5
        or len(summary["crossings"]) != segments * 2
        or summary["dropped_simulation_ms"] != 0
        or not summary["camera"]
    ):
        raise ValueError("Native drive missed its clock, route, terrain or resolution")
    print("native_drive", summary["camera"], flush=True)


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument(
        "--output",
        type=Path,
        required=True,
        help="New directory for reports and raw CSV data.",
    )
    parser.add_argument(
        "--parallel-characters",
        action="store_true",
        help="Step large character groups simultaneously using the ECS Tokio pool.",
    )
    parser.add_argument(
        "--terrain",
        action="store_true",
        help="Add gravity, rigid road and raised crossings to each gameplay run.",
    )
    parser.add_argument(
        "--overlap-simulation",
        action="store_true",
        help="Begin the next autonomous step while the current frame is in flight.",
    )
    parser.add_argument(
        "--immediate-input",
        action="store_true",
        help="Disable the extra pacing wait before camera sampling in gameplay runs.",
    )
    parser.add_argument(
        "--window-quality",
        choices=["standard", "enhanced", "cached"],
        default="standard",
        help="Use default shading, per-pixel soft shadows or probe-cached soft shadows on the native drive.",
    )
    parser.add_argument(
        "--window-span",
        type=int,
        choices=range(1, 42),
        metavar="N",
        help="Also drive across N cells each way in a native 4K viewport.",
    )
    parser.add_argument(
        "--require-display",
        action="store_true",
        help="Require complete Metal presentation timestamps for --window-span.",
    )
    parser.add_argument(
        "--require-4k60",
        action="store_true",
        help="Enforce full-quality GPU and display deadlines across the native route.",
    )
    parser.add_argument("--frames", type=int, default=600)
    parser.add_argument("--agents", type=int, default=1024)
    parser.add_argument(
        "--compare-stairs",
        action="store_true",
        help="Measure the default, flat and support-gated stair policies twice each.",
    )
    parser.add_argument(
        "--max-slow-frames",
        type=int,
        help="Set the slow interval budget for flat runs or support-gated terrain runs.",
    )
    opts = parser.parse_args()
    if not (1 <= opts.agents <= 1024 and 1 <= opts.frames <= 36000) or (
        opts.max_slow_frames is not None and opts.max_slow_frames < 0
    ):
        parser.error(
            "Select 1..1024 agents, 1..36000 frames and a nonnegative miss budget"
        )
    if opts.window_quality != "standard" and opts.window_span is None:
        parser.error("--window-quality requires --window-span")
    if opts.require_display and opts.window_span is None:
        parser.error("--require-display requires --window-span")
    if opts.require_4k60 and (
        opts.window_quality != "enhanced" or opts.window_span is None
    ):
        parser.error(
            "--require-4k60 requires --window-span and --window-quality enhanced"
        )
    targets = [*TARGETS]
    if opts.window_span is not None:
        targets.append("//tests:city_window")
    out = opts.output.resolve()
    out.mkdir(parents=True, exist_ok=False)
    subprocess.run(
        ["bazel", "build", "--config=fast-ui", *targets], cwd=ROOT, check=True
    )
    bin_dir = Path(
        subprocess.check_output(
            ["bazel", "info", "bazel-bin"], cwd=ROOT, text=True
        ).strip()
    )
    with tempfile.TemporaryDirectory(prefix="xrack-release-") as tmp:
        projects(bin_dir, out, Path(tmp))
    standalone_room(bin_dir, out)
    log = run(
        bin_dir / "crates/xrack-game/room_bench",
        "--clients",
        "16",
        "--ticks",
        "48",
        "--latency-ms",
        "6",
        "--jitter-ms",
        "3",
        "--csv",
        out / "room.csv",
    )
    (out / "room.log").write_text(log, encoding="utf-8")
    if not re.search(r"\bverified_pairs=256\b", log):
        raise ValueError("Missing 16-client state comparisons in room.log")
    tests = (
        ["render", "stairs1", "flat1", "supported1", "supported2", "flat2", "stairs2"]
        if opts.compare_stairs
        else ["render", "supported1" if opts.terrain else "flat1"]
    )
    reports: dict[str, Any] = {}
    failed = False
    for name in tests:
        args = [
            "--frames",
            str(opts.frames),
            "--warmup",
            "36",
            "--in-flight",
            "2",
            "--input-hz",
            "120",
        ]
        if name == "render" or not opts.immediate_input:
            args.append("--late-input")
        if name != "render":
            args.extend(["--gameplay-agents", str(opts.agents), "--drop-every", "7"])
            if opts.terrain:
                args.append("--terrain")
            if opts.parallel_characters:
                args.append("--parallel-characters")
            if opts.overlap_simulation:
                args.append("--overlap-simulation")
        if name.startswith("stairs"):
            args.append("--stair-sweeps")
        elif name.startswith("supported"):
            args.append("--supported-stairs")
        data = out / f"{name}.csv"
        log = run(bin_dir / "tests/city_gpu_bench", *args, "--csv", data)
        (out / f"{name}.log").write_text(log, encoding="utf-8")
        metrics = frame_metrics(data, opts.frames)
        metrics["arguments"] = args
        if name != "render":
            sample = re.search(r"^gameplay_agents=.*$", log, re.MULTILINE)
            if not sample:
                raise ValueError("Missing gameplay counters")
            counters = {k: int(v) for k, v in re.findall(r"(\w+)=(\d+)", sample[0])}
            if (
                counters["gameplay_agents"] != opts.agents
                or counters["fixed_ticks"] != opts.frames + 36
                or not counters["gpu_pose_updates"]
            ):
                raise ValueError("Gameplay did not update the requested population")
            if opts.terrain and not counters["ground_contacts"]:
                raise ValueError("No contact with the rigid road or crossings")
            if (
                opts.terrain
                and opts.frames >= 300
                and opts.agents == 1024
                and not name.startswith("flat")
                and not counters["crossing_ascents"]
            ):
                raise ValueError("No character ascended a crossing")
            metrics["simulation"] = counters
        if (
            name.startswith("supported" if opts.terrain else "flat")
            and opts.max_slow_frames is not None
        ):
            failed |= metrics["interval"]["over_60hz"] > opts.max_slow_frames
        reports[name] = metrics
        print(name, metrics["interval"], flush=True)
        (out / "timings.json").write_text(
            json.dumps(reports, indent=2) + "\n", encoding="utf-8"
        )
    if opts.window_span is not None:
        native_drive(
            bin_dir,
            out,
            opts.window_span,
            opts.require_display,
            opts.window_quality,
            opts.require_4k60,
        )
    if failed:
        raise SystemExit(
            "Offscreen frame interval budget exceeded. Inspect timings.json."
        )


if __name__ == "__main__":
    main()
