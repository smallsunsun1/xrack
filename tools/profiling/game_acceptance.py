"""Rehearse installed game projects and measure a mixed offscreen workload."""

from __future__ import annotations

import argparse
import csv
import hashlib
from itertools import zip_longest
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
import wave

ROOT = Path(__file__).resolve().parents[2]
TARGETS = [
    "//:studio",
    "//examples/game-editor:editor",
    "//examples/ironwood:game_host",
    "//crates/xrack-game:room_bench",
    "//crates/xrack-game:room_server",
    "//benchmarks:city_gpu_bench",
]


def run(executable: Path, *args: str | Path) -> str:
    program = executable.with_suffix(".exe") if os.name == "nt" else executable
    return subprocess.check_output([program, *args], cwd=ROOT, text=True, timeout=600)


def timing_summary(values: list[int]) -> dict[str, int | float] | None:
    if not values:
        return None
    ordered = sorted(values)
    return {
        "samples": len(ordered),
        "p50_ms": ordered[math.ceil(len(ordered) * 0.5) - 1] / 1e6,
        "p95_ms": ordered[math.ceil(len(ordered) * 0.95) - 1] / 1e6,
        "p99_ms": ordered[math.ceil(len(ordered) * 0.99) - 1] / 1e6,
        "max_ms": ordered[-1] / 1e6,
        "over_60hz": sum(v * 60 > 1_000_000_000 for v in ordered),
    }


def cadence(durations_ns: list[int], start: int) -> dict[str, Any]:
    """Sequential deadline runs, including runs that cross report windows."""
    if not durations_ns or min(durations_ns) < 0 or not sum(durations_ns):
        raise ValueError("Invalid frame intervals")
    longest = current = 0
    first: int | None = None
    for offset, duration in enumerate(durations_ns):
        current = current + 1 if duration * 60 > 1_000_000_000 else 0
        if current > longest:
            first = start + offset + 1 - current
            longest = current
    return {
        "longest_miss_run": longest,
        "first_frame_of_longest_run": first,
        "excess_ms": sum(max(0, t * 60 - 1_000_000_000) for t in durations_ns) / 60e6,
        "over_33ms": sum(t * 30 > 1_000_000_000 for t in durations_ns),
        "meets_every_deadline": longest == 0,
    }


def queue_summary(runs: list[dict[str, Any]]) -> dict[str, Any]:
    """Recommend only configurations with a complete, pixel-equivalent run."""
    if not runs or len({r["frame_hash"] for r in runs}) != 1:
        raise ValueError("Queue runs produced different final 4K images")
    if len({(r["adapter"], r["agents"], r["frames"]) for r in runs}) != 1:
        raise ValueError("Cannot compare different adapters or workloads")
    strategies: dict[str, list[dict[str, Any]]] = {}
    for run_info in runs:
        strategies.setdefault(run_info["policy"], []).append(run_info)
    expected = {"serial", "overlap", "late"}
    if (
        set(strategies) != expected
        or len({len(group) for group in strategies.values()}) != 1
    ):
        raise ValueError("Incomplete queue comparison")
    summary: dict[str, Any] = {}
    for name, group in strategies.items():
        if any(
            r["input_to_done"]["samples"] != r["frames"]
            or r["interval"]["samples"] != r["frames"]
            for r in group
        ):
            raise ValueError("Incomplete latency or cadence coverage")
        summary[name] = {
            "worst_p95_input_to_gpu_ms": max(
                r["input_to_done"]["p95_ms"] for r in group
            ),
            "worst_p99_input_to_gpu_ms": max(
                r["input_to_done"]["p99_ms"] for r in group
            ),
            "worst_p95_interval_ms": max(r["interval"]["p95_ms"] for r in group),
            "worst_p99_interval_ms": max(r["interval"]["p99_ms"] for r in group),
            "lowest_fps": min(r["fps"] for r in group),
            "misses": sum(r["interval"]["over_60hz"] for r in group),
            "longest_miss_run": max(r["cadence"]["longest_miss_run"] for r in group),
        }
    passing = [name for name in sorted(summary) if not summary[name]["misses"]]
    best = min(
        passing,
        key=lambda name: summary[name]["worst_p95_input_to_gpu_ms"],
        default=None,
    )
    return {
        "matched_final_image": runs[0]["frame_hash"],
        "endpoint": "offscreen_gpu_retirement",
        "presentation": None,
        "policies": summary,
        "lowest_latency_with_no_misses": best,
    }


def startup_metrics(log: str) -> dict[str, float]:
    """Per-process initialization, first CPU-observed retirement and end of warmup."""
    line = re.search(r"^startup (.+)$", log, re.MULTILINE)
    if line is None:
        raise ValueError("Missing startup timings")
    ns = {key: int(value) for key, value in re.findall(r"(\w+)_ns=(\d+)", line[1])}
    if (
        set(ns) != {"device", "city", "configure", "first_retired", "warmup_end"}
        or ns["device"] + ns["city"] + ns["configure"] > ns["first_retired"]
        or ns["first_retired"] > ns["warmup_end"]
    ):
        raise ValueError("Invalid startup timings")
    return {key + "_ms": value / 1e6 for key, value in ns.items()}


def compare_queues(
    executable: Path,
    output: Path,
    frames: int,
    agents: int,
    repeats: int,
    *,
    parallel: bool = False,
    pipeline: bool = False,
    workers: int | None = None,
) -> dict[str, Any]:
    """Round-robin the same camera and simulation with one or two submissions."""
    if not 1 <= repeats <= 12 or not 1 <= frames <= 36000 or not 1 <= agents <= 1024:
        raise ValueError("Invalid queue benchmark parameters")
    if workers is not None and (not parallel or not 1 <= workers <= 256):
        raise ValueError(
            "Character workers require a parallel batch and a limit from 1 to 256"
        )
    output.mkdir(parents=True, exist_ok=False)
    policies = [
        ("serial", ["--in-flight", "1"]),
        ("overlap", ["--in-flight", "2"]),
        ("late", ["--in-flight", "2", "--late-input"]),
    ]
    shared = [
        "--enhanced",
        "--fixed-route",
        "--input-hz",
        "120",
        "--frames",
        str(frames),
        "--warmup",
        "36",
        "--shadow-size",
        "2048",
        "--lights",
        "128",
        "--gameplay-agents",
        str(agents),
        "--drop-every",
        "7",
        "--terrain",
        "--supported-stairs",
    ]
    if parallel:
        shared.append("--parallel-characters")
        if workers is not None:
            shared.extend(["--character-workers", str(workers)])
    if pipeline:
        shared.append("--overlap-simulation")
    runs: list[dict[str, Any]] = []
    for i in range(repeats):
        offset = i % len(policies)
        for policy, options in policies[offset:] + policies[:offset]:
            tag = output / f"{i + 1:02d}-{policy}"
            image = tag.with_suffix(".png")
            data = tag.with_suffix(".csv")
            args = shared + options
            log = run(executable, *args, "--csv", data, "--png", image)
            tag.with_suffix(".log").write_text(log, encoding="utf-8")
            adapter = re.search(
                r'^adapter="(.*?)" output=3840x2160 population=100000 lights=128 ',
                log,
                re.MULTILINE,
            )
            if (
                not adapter
                or "fixed_route=true" not in log
                or (
                    workers is not None
                    and f"character_workers={workers}" not in log.splitlines()
                )
                or "shadow_proxy=false probe_shadows=false lod_scale=1" not in log
                or f"shadow_casters=100000 shadow_passes={3 * frames}" not in log
                or f"simulation_agents={agents}" not in log
            ):
                raise ValueError(
                    f"{tag} did not execute the full geometry and shadow workload"
                )
            pixels = image.read_bytes()
            if (
                pixels[:8] != b"\x89PNG\r\n\x1a\n"
                or int.from_bytes(pixels[16:20], "big") != 3840
                or int.from_bytes(pixels[20:24], "big") != 2160
            ):
                raise ValueError(f"{tag} did not produce a native 4K image")
            metrics = frame_metrics(data, frames)
            metrics["startup"] = startup_metrics(log)
            metrics.update(
                policy=policy,
                repeat=i + 1,
                frames=frames,
                agents=agents,
                adapter=adapter[1],
                arguments=args,
                frame_hash=hashlib.sha256(pixels).hexdigest(),
            )
            runs.append(metrics)
            tag.with_suffix(".json").write_text(
                json.dumps(metrics, indent=2) + "\n", encoding="utf-8"
            )
            print(tag.name, metrics["interval"], flush=True)
    summary = queue_summary(runs)
    summary.update(
        adapter=runs[0]["adapter"],
        frames_per_run=frames,
        repeats=repeats,
        arguments=shared,
    )
    (output / "comparison.json").write_text(
        json.dumps(summary, indent=2) + "\n", encoding="utf-8"
    )
    return summary


def frame_metrics(path: Path, frames: int) -> dict[str, Any]:
    with path.open(encoding="utf-8", newline="") as data:
        rows = list(csv.DictReader(data))
    if len(rows) != frames or any(
        int(row["frame"]) != 36 + i for i, row in enumerate(rows)
    ):
        raise ValueError(f"Missing or reordered frame in {path}")
    result: dict[str, Any] = {}
    result["cadence"] = cadence([int(r["interval_ns"]) for r in rows], 36)
    phases = (
        "worker_dispatch",
        "ecs",
        "physics",
        "replication",
        "audio",
        "pose_upload",
    )
    if "ecs_ns" in rows[0]:
        for row in rows:
            if not row["simulation_to_done_ns"]:
                continue
            parts = [int(row[key + "_ns"]) for key in phases]
            if min(parts) < 0 or sum(parts[1:]) != int(row["gameplay_ns"]):
                raise ValueError("Incomplete simulation phase timings")
    for extra in ("update", "encode", "wait", "pacing", "input_age", *phases):
        values = [int(s) for r in rows if (s := r.get(extra + "_ns"))]
        result[extra] = timing_summary(values)
    if "gpu_frame" in rows[0]:
        stamps = [int(v) for r in rows if (v := r["gpu_frame"])]
        if any(b <= a for a, b in zip(stamps, stamps[1:])):
            raise ValueError("Duplicate or reordered GPU timing samples")
        result["gpu_coverage"] = len(stamps) / frames
    for name in (
        "interval",
        "completed",
        "gpu",
        "viewport",
        "shadow",
        "voxel",
        "gi",
        "pose",
        "input_to_done",
        "gameplay",
        "simulation_to_done",
    ):
        values = [int(v) for row in rows if (v := row[name + "_ns"])]
        if (
            name == "simulation_to_done"
            and not values
            and not any(int(r["gameplay_ns"]) for r in rows)
        ):
            result[name] = None
            continue
        if len(values) != frames and name not in {
            "gpu",
            "viewport",
            "shadow",
            "voxel",
            "gi",
            "pose",
        }:
            raise ValueError(f"Missing {name} timing in {path}")
        result[name] = timing_summary(values)
    # A full-run percentile can hide a congested crowd near the end of a
    # drive. Keep the tail window even if it has fewer than 600 frames.
    windows: list[dict[str, Any]] = []
    for start in range(0, frames, 600):
        block = rows[start : start + 600]
        windows.append(
            {
                "first": int(block[0]["frame"]),
                "last": int(block[-1]["frame"]),
                **{
                    name: timing_summary(
                        [int(s) for r in block if (s := r.get(name + "_ns"))]
                    )
                    for name in (
                        "interval",
                        "gameplay",
                        "gpu",
                        "encode",
                        "wait",
                        "pacing",
                        "input_to_done",
                        *phases,
                    )
                },
            }
        )
    result["windows"] = windows
    slow = max(range(frames), key=lambda i: int(rows[i]["interval_ns"]))
    result["slow_frame"] = [
        {
            k: int(v) if v else None
            for k, v in rows[i].items()
            if k
            in {
                "frame",
                "interval_ns",
                "gpu_ns",
                "viewport_ns",
                "shadow_ns",
                "gameplay_ns",
                *[phase + "_ns" for phase in phases],
                "encode_ns",
                "wait_ns",
            }
        }
        for i in range(max(0, slow - 1), min(frames, slow + 2))
    ]
    result["fps"] = frames * 1e9 / sum(int(row["interval_ns"]) for row in rows)
    return result


def lighting_images(executable: Path, out: Path, bins: int | None) -> None:
    """Compare the entire deterministic 4K image against exhaustive lamp checks."""
    out.mkdir()
    offsets = ("0", "1.75", "3.5", "5.25", "7", "8.75", "11", "14.2")
    results: list[dict[str, str | int | bool]] = []
    for offset in offsets:
        captures: list[bytes] = []
        for name, flags in [
            ("reference", ["--all-lights", "--color-shadow-indices"]),
            ("candidate", [] if bins is None else ["--shadow-bins", str(bins)]),
        ]:
            prefix = out / f"frame-{offset}-{name}"
            image = Path(f"{prefix}.png")
            log = run(
                executable,
                "--offset",
                offset,
                "--warmup",
                "9",
                "--frames",
                "6",
                "--enhanced",
                "--in-flight",
                "2",
                "--png",
                image,
                *flags,
            )
            Path(f"{prefix}.log").write_text(log, encoding="utf-8")
            pixels = image.read_bytes()
            if (
                not pixels.startswith(b"\x89PNG\r\n\x1a\n")
                or int.from_bytes(pixels[16:20], "big") != 3840
                or int.from_bytes(pixels[20:24], "big") != 2160
                or "population=100000 lights=128" not in log
            ):
                raise ValueError(f"Incomplete 4K lamp comparison at {offset} s")
            captures.append(pixels)
        results.append(
            {
                "offset_seconds": offset,
                "shadow_bins": 12 if bins is None else bins,
                "identical_png": captures[0] == captures[1],
                "reference_sha256": hashlib.sha256(captures[0]).hexdigest(),
                "candidate_sha256": hashlib.sha256(captures[1]).hexdigest(),
            }
        )
    (out / "comparisons.json").write_text(
        json.dumps(results, indent=2) + "\n", encoding="utf-8"
    )
    if any(not row["identical_png"] for row in results):
        raise ValueError(f"4K lighting mismatch. Inspect {out}")
    print(f"Exact 4K lighting matches {len(results)}/{len(offsets)}", flush=True)


def scene_audio(editor: Path, source: Path, installed: Path, out: Path) -> None:
    """Replay each installed level from its own fresh state, without an audio device."""
    catalog = json.loads((source / "scenes.json").read_bytes())
    packaged = json.loads((installed / "scenes.json").read_bytes())
    if (catalog["names"], catalog["entry"]) != (packaged["names"], packaged["entry"]):
        raise ValueError("Installed level list or entry scene differs from the source")
    results: list[dict[str, Any]] = []
    with tempfile.TemporaryDirectory(prefix="xrack-pcm-") as tmp:
        for slot, level in enumerate(catalog["names"]):
            reference = Path(tmp) / f"source-{slot}.wav"
            capture = out / f"installed-{slot}.wav"
            reports: list[dict[str, Any]] = []
            for project, target in [(source, reference), (installed, capture)]:
                raw = run(
                    editor,
                    "soundtrack",
                    "--project",
                    project,
                    "--scene",
                    str(slot),
                    "--ticks",
                    "120",
                    "--output",
                    target,
                )
                reports.append(json.loads(raw))
            result = reports[0]
            if (
                reports[1] != result
                or result["frames"] != 115200
                or result["sample_rate"] != 48000
                or result["scene"] != slot
                or reference.read_bytes() != capture.read_bytes()
            ):
                raise ValueError(f"Installed soundtrack mismatch in level {level}")
            results.append({"level": level, **result, "wav": capture.name})
    (out / "installed-audio.json").write_text(
        json.dumps(results, indent=2) + "\n", encoding="utf-8"
    )


def scene_replay(
    editor: Path, source: Path, installed: Path, tape: Path, out: Path
) -> None:
    """Check input, sampled images, every observed step and its PCM block."""
    if tape.stat().st_size > 8 * 1024 * 1024:
        raise ValueError("Input replay exceeds 8 MiB")
    recording = json.loads(tape.read_bytes())
    if recording.get("format") != 3 or recording.get("mode") not in (
        "input", "gameplay", "strict"
    ):
        raise ValueError("Select a Studio action recording from local Play")
    scene = recording["scene"]
    ticks: int = recording["ticks"]
    if type(ticks) is not int or not 1 <= ticks <= 36000:
        raise ValueError("Invalid local replay length")
    levels = json.loads((source / "scenes.json").read_bytes())["names"]
    slot = levels.index(scene)
    # Keep the final step and cover the entire track with integral strides.
    frames = next(n for n in range(8, 0, -1) if ticks % n == 0)
    stride = ticks // frames
    samples: list[dict[str, Any]] = []
    with tempfile.TemporaryDirectory(prefix="replay-", dir=out) as tmp:
        reference, candidate = Path(tmp) / "source", Path(tmp) / "installed"
        for dest, root in [(reference, source), (candidate, installed)]:
            checked = run(editor, "--project", root, "--verify-replay", tape)
            if checked.strip() != f"verified through tick {ticks}":
                raise ValueError(f"Unexpected {dest.name} replay clock")
            report = json.loads(
                run(
                    editor,
                    "snapshot",
                    "--project",
                    root,
                    "--view",
                    "play",
                    "--scene",
                    str(slot),
                    "--replay",
                    tape,
                    "--frames",
                    str(frames),
                    "--stride",
                    str(stride),
                    "--audio",
                    "--trace",
                    "--output",
                    dest,
                )
            )
            if (
                report["scene"] != scene
                or report["fixed_hz"] != 50
                or report["first_tick"] != stride
                or report["last_tick"] != ticks
                or report["frames"] != frames
                or report["stride"] != stride
                or min(report["width"], report["height"]) <= 0
                or report["audio"]["frames"] != 960 * ticks
                or report["trace"]["steps"] != ticks
            ):
                raise ValueError(f"Incomplete {dest.name} replay capture")
        compare_replay_streams(reference, candidate, ticks)
        for index in range(frames):
            name = f"frame-{index:06d}.png"
            image = (reference / name).read_bytes()
            step = (index + 1) * stride
            if image != (candidate / name).read_bytes() or not image.startswith(
                b"\x89PNG\r\n\x1a\n"
            ):
                raise ValueError(
                    f"Installed action replay differs in scene {scene} at step {step}"
                )
            samples.append({"tick": step, "sha256": hashlib.sha256(image).hexdigest()})
        for item in [reference, candidate]:
            shutil.copyfile(
                item / f"frame-{frames - 1:06d}.png", out / f"replay-{item.name}.png"
            )
        for name in ["audio.wav", "trace.jsonl"]:
            shutil.copyfile(candidate / name, out / f"replay-{name}")
    result = {
        "scene": scene,
        "ticks": ticks,
        "actors": len(recording["channels"]),
        "orders": len(recording["orders"]),
        "identical_png": True,
        "sha256": samples[-1]["sha256"],
        "images": samples,
        "trace_steps": ticks,
        "stereo_frames": ticks * 960,
    }
    (out / "installed-replay.json").write_text(
        json.dumps(result, indent=2) + "\n", encoding="utf-8"
    )
    print("action_replay", result, flush=True)


def compare_replay_streams(reference: Path, candidate: Path, ticks: int) -> None:
    """Compare the streams in time order with a bounded working set."""
    with (
        (reference / "trace.jsonl").open("rb") as left,
        (candidate / "trace.jsonl").open("rb") as right,
        wave.open(str(reference / "audio.wav")) as a,
        wave.open(str(candidate / "audio.wav")) as b,
    ):
        for track in [a, b]:
            if (
                track.getnchannels(),
                track.getsampwidth(),
                track.getframerate(),
                track.getnframes(),
            ) != (2, 2, 48000, ticks * 960):
                raise ValueError("Invalid stereo replay soundtrack")
        count = 0
        for step, (x, y) in enumerate(zip_longest(left, right), 1):
            if step > ticks or x is None or x != y or json.loads(x)["tick"] != step:
                raise ValueError(f"Installed gameplay trace differs at step {step}")
            pcm = a.readframes(960)
            if len(pcm) != 3840 or pcm != b.readframes(960):
                raise ValueError(f"Installed replay audio differs at step {step}")
            count = step
        if count != ticks:
            raise ValueError(f"Incomplete replay trace after step {count}")


def projects(
    bin_dir: Path,
    out: Path,
    scratch: Path,
    custom: Path | None,
    replay: Path | None = None,
) -> None:
    editor = bin_dir / "examples/game-editor/editor"
    studio = bin_dir / "crates/xrack-game-editor/xrack-studio"
    arena = scratch / "arena.xrgame"
    game = ROOT / "examples/ironwood/samples/linked-project"
    run(editor, "--new", arena, "--template", "arena")
    for view in ("data", "play"):
        output = out / f"arena-{view}.png"
        capture = run(
            editor,
            "snapshot",
            "--project",
            arena,
            "--view",
            view,
            "--output",
            output,
            "--ticks",
            "30" if view == "play" else "0",
        )
        result = json.loads(capture)
        if not output.is_file() or result["width"] <= 0 or result["height"] <= 0:
            raise ValueError(f"Invalid Studio {view} snapshot")
    relocated = scratch / "relocated.xrgame"
    shutil.copytree(arena, relocated)
    team = scratch / "team-cache"
    local = scratch / "local-cache"
    for phase, cache_project, cache, extra, field in [
        ("build", arena, team, (), "builds"),
        ("promote", relocated, local, ("--shared", team), "shared_hits"),
        ("offline", relocated, local, (), "local_hits"),
    ]:
        raw = run(
            studio,
            "prepare-assets",
            "--project",
            cache_project,
            "--cache",
            cache,
            *extra,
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
    if custom is not None:
        install = scratch / "custom-content"
        check(
            "custom",
            editor,
            custom,
            {"studio_frame", "simulate_and_restore"},
            "--ticks",
            "120",
            "--render",
            "--target",
            "content",
            "--export",
            install,
        )
        scene_audio(editor, custom, install, out)
        if replay is not None:
            scene_replay(editor, custom, install, replay, out)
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


def field_kit(bin_dir: Path, out: Path, scratch: Path) -> None:
    """Exercise editable gameplay, trace relocation and data-only asset reuse."""
    editor = bin_dir / "examples/game-editor/editor"
    root = scratch / "field.xrgame"
    installed = scratch / "field-installed"
    other = scratch / "other.xrgame"
    run(editor, "new", root, "--template", "field-kit")
    run(editor, "new", other, "--template", "empty")
    plan = out / "field-paths.json"
    plan.write_text(
        json.dumps([{"from": "assets/prism.gltf", "to": "models/prism.gltf"}]) + "\n",
        encoding="utf-8",
    )
    preview = json.loads(run(editor, "asset-paths", "--project", root, "--plan", plan))
    if (
        preview["applied"]
        or preview["affected"] != ["prism.gltf"]
        or (root / "models").exists()
    ):
        raise ValueError("Relocation preview changed the project or its logical keys")
    run(editor, "asset-paths", "--project", root, "--plan", plan, "--apply")
    pack = scratch / "field-pack"
    run(
        editor,
        "pack-assets",
        "--project",
        root,
        "--keys",
        "beacon.obj,prism.gltf",
        "--output",
        pack,
    )
    reused = json.loads(
        run(
            editor,
            "import-assets",
            "--project",
            other,
            "--pack",
            pack,
            "--namespace",
            "field",
            "--apply",
        )
    )
    if not reused["published"] or sorted(reused["keys"]) != [
        "field.beacon.obj",
        "field.prism.gltf",
    ]:
        raise ValueError("Asset pack did not retain both keys")
    run(editor, "--project", other, "--check", "1")
    report = json.loads(
        run(
            editor,
            "preflight",
            "--project",
            root,
            "--target",
            "content",
            "--ticks",
            "120",
            "--render",
            "--export",
            installed,
        )
    )
    keys = {item["file"] for item in report["inputs"]}
    if (
        not report["ready"]
        or len(report["levels"]) != 4
        or not {"play.json", "ui/hud.xr", "ui/i18n/catalog.toml"} <= keys
    ):
        raise ValueError("Incomplete gameplay package")
    kit = scratch / "local-player-kit"
    distribution = scratch / "field-desktop"
    metadata = json.loads(run(editor, "player-kit", "--output", kit))
    assembly = json.loads(
        run(
            editor,
            "assemble-player",
            "--kit",
            kit,
            "--project",
            root,
            "--output",
            distribution,
            "--arch",
            metadata["architecture"],
            "--target",
            metadata["platform"],
            "--ticks",
            "120",
        )
    )
    if (
        assembly["target_executed"]
        or assembly["kit"] != metadata
        or assembly["checked_on"] != metadata["platform"]
        or assembly["levels"] != len(report["levels"])
        or assembly["ticks_per_level"] != 120
    ):
        raise ValueError("Unexpected local player assembly")
    player = distribution / "xrack-player"
    run(player, "--check", "120")
    report["desktop_assembly"] = assembly
    report["desktop_player_checked"] = True
    traces: list[bytes] = []
    shots: list[bytes] = []
    for label, program, source in [
        ("authoring", editor, root),
        ("installed", editor, installed),
        ("standalone", player, distribution / "content.xrgame"),
    ]:
        log = out / f"field-{label}.jsonl"
        trace = json.loads(
            run(
                program,
                "debug-actor",
                "--project",
                source,
                "--scene",
                "2",
                "--actor",
                "1",
                "--ticks",
                "60",
                "--output",
                log,
            )
        )
        if trace["last_tick"] != 60 or trace["samples"] < 61:
            raise ValueError("Partial actor trace")
        traces.append(log.read_bytes())
        photo = out / f"field-{label}.png"
        run(
            program,
            "snapshot",
            "--project",
            source,
            "--scene",
            "2",
            "--ticks",
            "60",
            "--view",
            "play",
            "--output",
            photo,
        )
        shots.append(photo.read_bytes())
    if not traces[0] or len(set(traces)) != 1 or not shots[0] or len(set(shots)) != 1:
        raise ValueError("The installed game changed the script trace or board frame")
    report["installed_trace_bytes"] = len(traces[1])
    report["installed_png_bytes"] = len(shots[1])
    report["reused_assets"] = reused["keys"]
    (out / "field-kit.json").write_text(
        json.dumps(report, indent=2) + "\n", encoding="utf-8"
    )


def paced_room(bin_dir: Path, out: Path, clients: int) -> None:
    """Run a real-time authority independently of delayed client replication."""
    frames = out / "paced-room.csv"
    log = run(
        bin_dir / "crates/xrack-game/room_bench",
        "--clients",
        str(clients),
        "--ticks",
        "120",
        "--paced-hz",
        "60",
        "--latency-ms",
        "18",
        "--jitter-ms",
        "12",
        "--csv",
        frames,
    )
    (out / "paced-room.log").write_text(log, encoding="utf-8")
    counters = {key: int(v) for key, v in re.findall(r"(\w+)=(\d+)", log)}
    with frames.open(encoding="utf-8", newline="") as data:
        rows = list(csv.DictReader(data))
    if (
        counters["verified_pairs"] != clients * clients
        or counters["ticks"] != 120 + counters["lead_ticks"] - 1
        or len(rows) != counters["ticks"]
        or any(
            int(row["clients"]) != clients
            or int(row["tick"]) != int(rows[0]["tick"]) + index
            or int(row["all_confirmed_us"]) < int(row["server_us"])
            for index, row in enumerate(rows)
        )
    ):
        raise ValueError("Incomplete paced room replication")
    (out / "paced-room.json").write_text(
        json.dumps(counters, indent=2) + "\n", encoding="utf-8"
    )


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
    shadow_bins: int | None = None,
    late_input: bool = False,
    speed: int = 128,
) -> None:
    """Drive the installed city in a real window, preserving native traces."""
    city = bin_dir / "benchmarks/city_window"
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
            str(speed),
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
        if late_input:
            args.append("--late-input")
        if shadow_bins is not None:
            args.extend(["--shadow-bins", str(shadow_bins)])
        (folder / "settings.json").write_text(
            json.dumps(
                {
                    "quality": quality,
                    "shadow_bins": (
                        12
                        if shadow_bins is None and quality == "enhanced"
                        else shadow_bins
                    ),
                    "segments": segments,
                    "speed_mps": speed,
                    "input_hz": 120,
                    "max_frames_in_flight": 2,
                    "late_prepare": True,
                    "late_input": late_input,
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
                # Two traversals of 128 m cells, plus startup and headroom.
                timeout=max(600, 180 + math.ceil(2 * (2 * segments * 128) / speed)),
            )
    command = [sys.executable, ROOT / "tools/profiling/city_window.py", folder]
    if sys.platform == "darwin":
        command.extend(["--html", str(folder / "frames.html")])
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
        "--compare-lighting",
        action="store_true",
        help="Compare six 4K city frames with all 128 lights against accelerated visibility.",
    )
    parser.add_argument(
        "--studio-project",
        type=Path,
        help="Also verify a saved local Studio project and compare installed scene audio.",
    )
    parser.add_argument(
        "--studio-replay",
        type=Path,
        help="Verify local Play input on both copies of --studio-project and compare the final image.",
    )
    parser.add_argument(
        "--parallel-characters",
        action="store_true",
        help="Step large character groups simultaneously using the ECS Tokio pool.",
    )
    parser.add_argument(
        "--character-workers",
        type=int,
        help="Limit the participants in each parallel character batch, including the simulation thread.",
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
        "--window-late-input",
        action="store_true",
        help="Use Metal completion feedback to defer camera sampling on the native drive.",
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
        "--window-speed",
        type=int,
        choices=range(1, 129),
        metavar="MPS",
        help="Travel speed for the native drive in metres per second (1–128, default 128).",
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
    parser.add_argument(
        "--shadow-bins",
        type=int,
        choices=[0, *range(4, 17)],
        metavar="N",
        help="Conservative shadow bins per cube face axis. Enhanced defaults to 12, zero disables the bounds.",
    )
    parser.add_argument(
        "--enhanced",
        action="store_true",
        help="Use the full surface response and per-pixel soft shadows offscreen.",
    )
    parser.add_argument(
        "--paced-clients",
        type=int,
        choices=range(1, 257),
        metavar="N",
        default=32,
        help="Run N TCP replicas with 18–30 ms of delay per direction at 60 Hz.",
    )
    parser.add_argument(
        "--compare-queues",
        type=int,
        choices=range(1, 13),
        metavar="REPEATS",
        help="Compare serial, overlap and late input on the same full-quality 4K route.",
    )
    parser.add_argument(
        "--queues-only",
        action="store_true",
        help="Only build and run the matched queue comparison. Requires --compare-queues.",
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
    if opts.character_workers is not None and (
        not opts.parallel_characters or not 1 <= opts.character_workers <= 256
    ):
        parser.error(
            "--character-workers requires --parallel-characters and a limit from 1 to 256"
        )
    if not (1 <= opts.agents <= 1024 and 1 <= opts.frames <= 36000) or (
        opts.max_slow_frames is not None and opts.max_slow_frames < 0
    ):
        parser.error(
            "Select 1..1024 agents, 1..36000 frames and a nonnegative miss budget"
        )
    if opts.window_quality == "cached" and opts.shadow_bins is not None:
        parser.error("--shadow-bins cannot be combined with cached probe shadows")
    if opts.window_quality != "standard" and opts.window_span is None:
        parser.error("--window-quality requires --window-span")
    if opts.window_speed is not None and opts.window_span is None:
        parser.error("--window-speed requires --window-span")
    if opts.window_late_input and opts.window_span is None:
        parser.error("--window-late-input requires --window-span")
    if opts.window_late_input and sys.platform != "darwin":
        parser.error("--window-late-input requires a macOS Metal window")
    if opts.require_display and opts.window_span is None:
        parser.error("--require-display requires --window-span")
    if opts.require_4k60 and (
        opts.window_quality != "enhanced" or opts.window_span is None
    ):
        parser.error(
            "--require-4k60 requires --window-span and --window-quality enhanced"
        )
    if opts.queues_only and (
        not opts.compare_queues
        or opts.require_4k60
        or opts.window_span is not None
        or opts.studio_project
        or opts.studio_replay
        or opts.compare_lighting
        or opts.compare_stairs
    ):
        parser.error(
            "Specify --compare-queues and omit other project or window tests with --queues-only"
        )
    targets = ["//benchmarks:city_gpu_bench"] if opts.queues_only else [*TARGETS]
    if opts.window_span is not None:
        targets.append("//benchmarks:city_window")
    out = opts.output.resolve()
    project = opts.studio_project.resolve() if opts.studio_project else None
    replay = opts.studio_replay.resolve() if opts.studio_replay else None
    if replay is not None and (project is None or not replay.is_file()):
        parser.error("--studio-replay requires an existing file and --studio-project")
    if project and (
        not (project / "scenes.json").is_file()
        or (project / "game.json").exists()
        or out == project
        or out.is_relative_to(project)
    ):
        parser.error(
            "Use a local Studio catalog and place the report outside the project"
        )
    out.mkdir(parents=True, exist_ok=False)
    subprocess.run(
        ["bazel", "build", "--config=fast-ui", *targets], cwd=ROOT, check=True
    )
    bin_dir = Path(
        subprocess.check_output(
            ["bazel", "info", "bazel-bin"], cwd=ROOT, text=True
        ).strip()
    )
    if opts.compare_queues:
        compare_queues(
            bin_dir / "benchmarks/city_gpu_bench",
            out / "queues",
            opts.frames,
            opts.agents,
            opts.compare_queues,
            parallel=opts.parallel_characters,
            pipeline=opts.overlap_simulation,
            workers=opts.character_workers,
        )
    if opts.queues_only:
        return
    with tempfile.TemporaryDirectory(prefix="xrack-release-") as tmp:
        projects(bin_dir, out, Path(tmp), project, replay)
        field_kit(bin_dir, out, Path(tmp))
    if opts.compare_lighting:
        lighting_images(
            bin_dir / "benchmarks/city_gpu_bench", out / "lighting", opts.shadow_bins
        )
    standalone_room(bin_dir, out)
    paced_room(bin_dir, out, opts.paced_clients)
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
        if opts.enhanced or opts.require_4k60:
            args.append("--enhanced")
        if opts.shadow_bins is not None:
            args.extend(["--shadow-bins", str(opts.shadow_bins)])
        if name == "render" or not opts.immediate_input:
            args.append("--late-input")
        if name != "render":
            args.extend(["--gameplay-agents", str(opts.agents), "--drop-every", "7"])
            if opts.terrain:
                args.append("--terrain")
            if opts.parallel_characters:
                args.append("--parallel-characters")
                if opts.character_workers is not None:
                    args.extend(["--character-workers", str(opts.character_workers)])
            if opts.overlap_simulation:
                args.append("--overlap-simulation")
        if name.startswith("stairs"):
            args.append("--stair-sweeps")
        elif name.startswith("supported"):
            args.append("--supported-stairs")
        data = out / f"{name}.csv"
        log = run(bin_dir / "benchmarks/city_gpu_bench", *args, "--csv", data)
        (out / f"{name}.log").write_text(log, encoding="utf-8")
        metrics = frame_metrics(data, opts.frames)
        metrics["startup"] = startup_metrics(log)
        metrics["arguments"] = args
        bins_used = re.search(r"^enhanced=\w+ shadow_bins=(\d+)", log, re.MULTILINE)
        if bins_used is not None:
            metrics["shadow_bins"] = int(bins_used.group(1))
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
            require_4k60=opts.require_4k60,
            shadow_bins=opts.shadow_bins,
            late_input=opts.window_late_input,
            speed=opts.window_speed or 128,
        )
    if failed:
        raise SystemExit(
            "Offscreen frame interval budget exceeded. Inspect timings.json."
        )


if __name__ == "__main__":
    main()
