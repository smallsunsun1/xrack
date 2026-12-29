"""Cross-platform XRack GPU lab. Every workload runs in a fresh headless process."""

from __future__ import annotations

import argparse
import csv
import hashlib
import html
import json
import math
import os
from pathlib import Path
import platform
import statistics
import subprocess
import sys
from typing import Any

SCENES = ("shadow", "reflection", "indirect", "lod", "ironwood", "study")
MODES = ("off", "compute", "auto", "query", "wave", "path-query", "path-compute")
SCHEMA = 1
Json = dict[str, Any]


def csv_choice(raw: str, choices: tuple[str, ...]) -> list[str]:
    items = raw.split(",")
    if (
        not items
        or len(set(items)) != len(items)
        or any(item not in choices for item in items)
    ):
        raise argparse.ArgumentTypeError(
            f"Choose unique values from {', '.join(choices)}"
        )
    return items


def environment(args: argparse.Namespace, mode: str) -> dict[str, str]:
    env = {
        k: v
        for k, v in os.environ.items()
        if not k.startswith(
            (
                "XRACK_RT_",
                "XRACK_PT_",
                "XRACK_UPSCALER",
                "XRACK_GPU_",
                "XRACK_RAY_TRACING",
                "XRACK_XRG",
                "XRACK_RENDER_SCALE",
                "XRACK_RENDER_QUALITY",
                "WGPU_BACKEND",
            )
        )
    }
    if args.backend != "auto":
        env["WGPU_BACKEND"] = args.backend
        env["XRACK_GPU_BACKEND"] = args.backend
    if args.backend == "dx12":
        env["WGPU_DX12_COMPILER"] = "dxc"
    if args.adapter is not None:
        env["XRACK_GPU_ADAPTER"] = args.adapter
    env["XRACK_GPU_POWER"] = args.power
    require = args.require
    if mode in ("off", "compute", "path-compute") and require in ("query", "dedicated"):
        require = "hardware"
    upscaler = getattr(args, "upscaler", "native")
    if upscaler == "dlss-rr":
        env.update(
            XRACK_DLSS_RR="1",
            XRACK_DLSS_PROFILE="quality",
            XRACK_RT_MOTION="1",
            XRACK_RT_ADAPTIVE="0",
        )
    else:
        env.pop("XRACK_DLSS_RR", None)
    env.update(
        XRACK_GPU_REQUIRE=require,
        XRACK_RAY_TRACING="query" if mode == "wave" else mode.removeprefix("path-"),
        XRACK_RT_MODE="path" if mode.startswith("path-") else "hybrid",
        XRACK_PT_BOUNCES=str(getattr(args, "bounces", 3)),
        XRACK_PT_DENOISE="0" if getattr(args, "no_denoise", False) else "1",
        XRACK_RT_TEMPORAL="0"
        if mode.startswith("path-") and getattr(args, "no_denoise", False)
        else "1",
        XRACK_UPSCALER="dlss" if upscaler == "dlss-rr" else upscaler,
        XRACK_RT_STRIDE=str(args.stride),
        XRACK_RT_REFIT="0" if args.no_refit else "1",
        XRACK_RT_WAVEFRONT="1" if mode == "wave" else "0",
        XRACK_GPU_REPORT="1",
        XRACK_ASYNC_PROGRAMS="1" if args.async_programs else "0",
    )
    return env


def compiler_count() -> int | None:
    """Best-effort context for noisy timings. Never record process arguments."""
    try:
        names = {
            "rustc",
            "clippy-driver",
            "clang",
            "clang++",
            "ld.lld",
            "rust-lld",
            "xrack_codegen_driver",
            "cl",
            "link",
        }
        if os.name == "nt":
            lines = subprocess.check_output(
                ["tasklist", "/fo", "csv", "/nh"],
                text=True,
                errors="replace",
                timeout=8,
            )
            processes = [
                r[0].lower().removesuffix(".exe")
                for r in csv.reader(lines.splitlines())
                if r
            ]
        else:
            lines = subprocess.check_output(
                ["ps", "-A", "-o", "comm="], text=True, errors="replace", timeout=8
            )
            processes = [Path(p.strip()).name for p in lines.splitlines()]
        return sum(p in names for p in processes)
    except (OSError, subprocess.SubprocessError):
        return None


def invoke(
    args: argparse.Namespace, program: Path, params: list[str], mode: str, stem: Path
) -> tuple[str, str]:
    try:
        result = subprocess.run(
            [str(program), *params],
            env=environment(args, mode),
            capture_output=True,
            encoding="utf-8",
            errors="replace",
            timeout=args.timeout,
        )
    except subprocess.TimeoutExpired as error:
        raise RuntimeError(f"{stem.name} timed out after {args.timeout}s") from error
    stem.with_suffix(".log").write_text(result.stderr, encoding="utf-8")
    stem.with_suffix(".txt").write_text(result.stdout, encoding="utf-8")
    if result.returncode:
        raise RuntimeError(
            f"{stem.name} exited {result.returncode}: {result.stderr[-800:]}"
        )
    return result.stdout, result.stderr


def fingerprint(adapter: Json) -> Json:
    return {
        k: adapter[k]
        for k in (
            "backend",
            "name",
            "type",
            "vendor",
            "device",
            "pci_bus",
            "driver",
            "driver_info",
        )
    }


def verify_backend(requested: str, mode: str, device: Json) -> None:
    a = device["adapter"]
    rays = device["rays"]
    if requested != "auto" and a["backend"] != requested:
        raise ValueError(f"Expected {requested}, got {a['backend']}")
    acceptable = {
        "off": {"off"},
        "compute": {"compute"},
        "query": {"query"},
        "wave": {"query"},
        "path-query": {"query"},
        "path-compute": {"compute"},
        "auto": {"compute", "query"},
    }
    if rays["active"] not in acceptable[mode] or bool(rays["wave"]) != (mode == "wave"):
        raise ValueError(f"Requested {mode} but got {rays}")
    if mode != "off" and not rays["frames"]:
        raise ValueError("No ray work was recorded")
    if rays["active"] == "query" and not a["enabled"]["ray_query"]:
        raise ValueError("Native queries were not enabled")
    if mode.startswith("path-") and rays.get("path_frames") != rays["frames"]:
        raise ValueError("Path integrator did not run for every ray frame")
    if not device["scene"]["color_draws"]:
        raise ValueError("Empty scene")


def inspect_device(args: argparse.Namespace, program: Path, folder: Path) -> Json:
    inventory = json.loads(
        invoke(args, program, ["--list"], "off", folder / "inventory")[0]
    )
    print(
        "Adapters:",
        [
            (a["index"], a["adapter"]["name"], a["adapter"]["backend"])
            for a in inventory["adapters"]
        ],
        flush=True,
    )
    if not inventory["adapters"]:
        raise ValueError("No adapters for this backend")
    mode = (
        "query"
        if args.require in ("query", "dedicated")
        or {"query", "wave", "path-query"}.intersection(args.modes)
        else "auto"
        if "auto" in args.modes
        else "off"
    )
    result = json.loads(invoke(args, program, [], mode, folder / "probe")[0])
    adapter = result["device"]["adapter"]
    if args.backend != "auto" and adapter["backend"] != args.backend:
        raise ValueError("Probe selected a different graphics backend")
    if args.require != "any" and not adapter["physical"]:
        raise ValueError("Hardware GPU required")
    if args.require == "dedicated" and adapter["dedicated_by_model"] is not True:
        raise ValueError("No confirmed dedicated ray-tracing units")
    if mode == "query" and not (
        result["verified_hit_miss"] and adapter["enabled"]["ray_query"]
    ):
        raise ValueError("Hardware probe did not execute the native triangle query")
    # Pin the selected backend and device for every later subprocess.
    matches = [
        a
        for a in inventory["adapters"]
        if a["adapter"]["backend"] == adapter["backend"]
    ]
    positions = [
        n
        for n, a in enumerate(matches)
        if fingerprint(a["adapter"]) == fingerprint(adapter)
    ]
    if len(positions) != 1:
        raise ValueError(
            "GPU identity is ambiguous. Specify a unique device and backend."
        )
    args.backend = adapter["backend"]
    args.adapter = str(positions[0])
    return result


def verify_rendering(
    args: argparse.Namespace, scene: str, mode: str, size: list[int], device: Json
) -> None:
    rays = device["rays"]
    rr = args.upscaler == "dlss-rr"
    if scene == "layers":
        expected = [960 * args.scale, 540 * args.scale]
        if size != expected:
            raise ValueError("Layered viewport output changed")
        if args.upscaler == "native" and device["scene"]["raster"] != size:
            raise ValueError("Native output used a reduced raster")
    if rr:
        # This fixture draws exactly one full viewport on every tick.
        count = args.frames + args.warmup
        for key in ("frames", "path_frames", "dlss_frames", "dlss_rr_frames"):
            if rays.get(key) != count:
                raise ValueError(f"Incomplete Ray Reconstruction counter {key}")
        if device["scene"].get("reconstruction_history_frames") != count - 1:
            raise ValueError("Reconstruction history was interrupted during the sweep")
        if device["scene"]["raster"] != [n * 2 // 3 for n in size]:
            raise ValueError("Expected the DLSS Quality input resolution")
        if rays.get("denoised_frames") != 0:
            raise ValueError("The engine filter ran alongside Ray Reconstruction")
    elif args.upscaler == "dlss" and not rays.get("dlss_frames"):
        raise ValueError("DLSS was requested but no NGX frame ran")
    if mode.startswith("path-"):
        if rays.get("path_bounces") != args.bounces:
            raise ValueError("Incorrect path bounce count")
        if not rr and bool(rays.get("denoised_frames")) == args.no_denoise:
            raise ValueError("Incorrect path denoiser selection")


def run_scene(
    args: argparse.Namespace,
    bin_dir: Path,
    fixture: Path,
    scene: str,
    mode: str,
    folder: Path,
    expected: Json,
) -> Json:
    folder.mkdir()
    capture = folder / "image"
    samples: list[float] = []
    peaks: dict[str, int] = {}
    for round_id in range(args.rounds):
        params = ["--frames", str(args.frames), "--warmup", str(args.warmup)]
        stem = folder / f"run-{round_id}"
        if scene == "ironwood":
            exe = (
                bin_dir
                / "examples/ironwood"
                / ("frame_bench.exe" if os.name == "nt" else "frame_bench")
            )
            common = [
                "--window-replay",
                "--uhd",
                "--quality",
                "native",
                "--battle-size",
                str(args.units),
                "--skip",
                "100",
            ]
            stdout, stderr = invoke(args, exe, [*common, *params], mode, stem)
            log = [
                line.removeprefix("XRACK_GPU_REPORT ")
                for line in stderr.splitlines()
                if line.startswith("XRACK_GPU_REPORT ")
            ]
            if len(log) != 1:
                raise ValueError("Expected exactly one Ironwood GPU report")
            device = json.loads(log[0])
            rows = list(csv.DictReader(stdout.splitlines()))
            ticks = [int(row["tick"]) for row in rows]
            if ticks != list(range(101, 101 + args.frames + args.warmup)):
                raise ValueError("Unexpected Ironwood simulation ticks")
            intervals = [int(row["total_ns"]) for row in rows if row["warm"] == "0"]
            size = [3840, 2160]
            if device["scene"]["raster"] != size:
                raise ValueError("Expected native 4K raster")
            cold = int(rows[0]["total_ns"])
            memory = device["memory"]
            if round_id == 0:
                capture.mkdir()
                _, caplog = invoke(
                    args,
                    exe,
                    [
                        *common,
                        "--warmup",
                        str(args.warmup + args.frames - 1),
                        "--frames",
                        "1",
                        "--capture",
                        str(capture),
                    ],
                    mode,
                    folder / "readback",
                )
                marker = [
                    line.removeprefix("XRACK_GPU_REPORT ")
                    for line in caplog.splitlines()
                    if line.startswith("XRACK_GPU_REPORT ")
                ]
                if len(marker) != 1:
                    raise ValueError("Missing capture GPU report")
                cap = json.loads(marker[0])
                verify_backend(args.backend, mode, cap)
                if fingerprint(cap["adapter"]) != expected:
                    raise ValueError("GPU changed during capture")
                for ext in ("rgba", "png"):
                    (capture / f"{ticks[-1]}.{ext}").rename(capture / f"frame.{ext}")
        else:
            dest = capture if round_id == 0 else folder / f"image-{round_id}"
            info = json.loads(
                invoke(
                    args,
                    fixture,
                    [
                        "--scene",
                        scene,
                        "--output",
                        str(dest),
                        "--scale",
                        str(args.scale),
                        *params,
                    ],
                    mode,
                    stem,
                )[0]
            )
            size = info["output"]
            device = info["device"]
            cold = info["cold_ns"]
            intervals = info["sample_ns"]
            memory = info["peak_bytes"]
        verify_backend(args.backend, mode, device)
        verify_rendering(args, scene, mode, size, device)
        if fingerprint(device["adapter"]) != expected:
            raise ValueError("Adapter or driver changed between runs")
        if len(intervals) != args.frames or any(
            not math.isfinite(t) or t <= 0 for t in intervals
        ):
            raise ValueError(f"Incomplete timing for {folder.name}")
        samples.extend(t / 1e6 for t in intervals)
        if round_id == 0:
            first_device = device
            first_cold = cold
            first_size = size
        elif (
            size != first_size
            or device["rays"]["active"] != first_device["rays"]["active"]
        ):
            raise ValueError("Workload changed between rounds")
        for key, value in memory.items():
            if value is not None:
                peaks[key] = max(peaks.get(key, 0), value)
    pixels = (capture / "frame.rgba").read_bytes()
    if (
        len(pixels) != 4 * first_size[0] * first_size[1]
        or not (capture / "frame.png").is_file()
    ):
        raise ValueError(f"Missing or truncated capture for {folder.name}")
    if (
        len(set(pixels[::4])) < 2
        and len(set(pixels[1::4])) < 2
        and len(set(pixels[2::4])) < 2
    ):
        raise ValueError(f"Blank capture for {folder.name}")
    ordered = sorted(samples)
    return {
        "scene": scene,
        "mode": mode,
        "active": first_device["rays"]["active"],
        "output": first_size,
        "raster": first_device["scene"]["raster"],
        "samples": first_device["scene"]["samples"],
        "sha256": hashlib.sha256(pixels).hexdigest(),
        "cold_ms": first_cold / 1e6,
        "fps": 1000 / statistics.mean(samples),
        "p50_ms": statistics.median(samples),
        "p95_ms": ordered[math.ceil(0.95 * len(samples)) - 1],
        "p99_ms": ordered[math.ceil(0.99 * len(samples)) - 1],
        "over_60hz_budget": sum(t * 60 > 1000 for t in samples),
        "sample_ms": samples,
        "resource_bytes": peaks,
        "reconstruction_history_frames": first_device["scene"].get(
            "reconstruction_history_frames"
        ),
        "rays": first_device["rays"],
    }


def image_delta(a: bytes, b: bytes) -> dict[str, float]:
    if not a or len(a) != len(b) or len(a) % 4:
        raise ValueError("Mismatched RGBA8 buffers")
    if a == b:
        return {"mae": 0.0, "changed_pct": 0.0, "peak": 0}
    count = peak = total = 0
    for i in range(0, len(a), 4):
        diff = [abs(x - y) for x, y in zip(a[i : i + 4], b[i : i + 4])]
        error = max(diff)
        total += sum(diff)
        peak = max(peak, error)
        count += int(error >= 8)
    return {"mae": total / len(a), "changed_pct": count * 400 / len(a), "peak": peak}


def check_refit(current: Json, reference: Json) -> list[str]:
    """Compare deterministic work for the animated reflection fixture."""
    key = "reflection-compute"
    if not reference.get("no_refit") or current.get("no_refit"):
        raise ValueError("Refit requires a --no-refit baseline and an enabled run")
    if fingerprint(current["adapter"]) != fingerprint(reference["adapter"]):
        raise ValueError("Refit comparison requires the same adapter and driver")
    before = reference["cases"][key]["rays"]
    after = current["cases"][key]["rays"]
    frames = before["frames"]
    full = before["tree_upload_bytes"]
    uploaded = after["tree_upload_bytes"]
    if (
        frames < 3
        or frames != after["frames"]
        or before["tlas_refits"] != 0
        or full <= 0
        or any(before[k] != after[k] for k in ("instances", "triangles", "active"))
        or after["active"] != "compute"
    ):
        raise ValueError("Invalid compute BVH control or mismatched geometry")
    current["cases"][key]["comparison"]["tree_upload_bytes_pct"] = 100 * (
        uploaded / full - 1
    )
    if after["tlas_refits"] < frames // 2 or uploaded <= 0 or uploaded * 2 > full:
        return [f"{key}: insufficient refits or BVH upload regression"]
    return []


def compare(
    current: Json,
    reference: Json,
    folder: Path,
    baseline: Path,
    args: argparse.Namespace,
) -> list[str]:
    if reference["schema"] != SCHEMA or reference.get("status") != "passed":
        raise ValueError("Invalid or incomplete baseline")
    if (
        reference["workload"] != current["workload"]
        or reference["cases"].keys() != current["cases"].keys()
    ):
        raise ValueError("Mismatched workloads or case sets")
    if not args.quality_only and (
        fingerprint(current["adapter"]) != fingerprint(reference["adapter"])
        or current.get("os") != reference.get("os")
    ):
        raise ValueError(
            "Different GPU, driver or OS. Use --quality-only for an image comparison."
        )
    errors = []
    for key, case in current["cases"].items():
        old = reference["cases"][key]
        if any(case[t] != old[t] for t in ("output", "raster", "samples", "active")):
            raise ValueError(f"Rendering mode or dimensions differ for {key}")
        raw = Path(key) / "image" / "frame.rgba"
        before = (baseline / raw).read_bytes()
        if hashlib.sha256(before).hexdigest() != old["sha256"]:
            raise ValueError(f"Corrupt baseline for {key}")
        delta = image_delta(before, (folder / raw).read_bytes())
        case["comparison"] = {"pixels": delta}
        if delta["mae"] > args.mae or delta["changed_pct"] > args.pixel_pct:
            errors.append(f"{key}: image drift")
        if args.quality_only:
            continue
        for field in ("p50_ms", "p95_ms"):
            a, b = old[field], case[field]
            if not math.isfinite(a) or a <= 0:
                raise ValueError(f"Invalid baseline timing for {key}")
            case["comparison"][field + "_pct"] = 100 * (b / a - 1)
            if b > a * (1 + args.time_pct / 100):
                errors.append(f"{key}: {field} regression")
        for category, amount in old["resource_bytes"].items():
            new = case["resource_bytes"].get(category)
            if new is None or new > amount * (1 + args.memory_pct / 100):
                errors.append(f"{key}: {category} memory regression or unavailable")
    if args.check_refit:
        errors.extend(check_refit(current, reference))
    return errors


def write_report(folder: Path, result: Json) -> None:
    def escape(v: object) -> str:
        return html.escape(str(v))

    (folder / "summary.json").write_text(
        json.dumps(result, indent=2, allow_nan=False) + "\n", encoding="utf-8"
    )
    content = [
        """<!doctype html><html lang="en"><meta charset="utf-8">
<meta name="viewport" content="width=device-width,initial-scale=1">
<title>XRack GPU regression report</title>
<style>body{margin:0 auto;max-width:1240px;padding:26px;font:16px/1.5 system-ui;color:#182731;background:#f5f7f8}
small{letter-spacing:.12em}h1{margin:6px 0}table{border-collapse:collapse;text-align:right;width:100%;white-space:nowrap;background:white}
th,td{padding:10px;border-bottom:1px solid #dce1e5}th:first-child,td:first-child{text-align:left}
a{color:#155481}summary{cursor:pointer;font-weight:600}article{background:white;margin-top:20px;padding:18px}
img{width:100%;height:auto;max-height:460px;object-fit:contain;background:#111c23}section{display:grid;grid-template-columns:repeat(auto-fit,minmax(min(350px,100%),1fr));gap:18px}
.fail{color:#992518}.pass{color:#096758}.wrap{overflow:auto}li{overflow-wrap:anywhere}</style>"""
    ]
    status = escape(result["status"])
    content.append(
        f'<small>XRACK / OFFSCREEN GPU LAB</small><h1 class="{"pass" if status == "passed" else "fail"}">{status.upper()}</h1>'
    )
    if any(v for v in result["compiler_counts"].values()):
        content.append(
            '<p class="fail">Compiler processes were active at a case boundary. Repeat under controlled load before attributing a timing change to the renderer.</p>'
        )
    a = result.get("adapter")
    if a:
        content.append(
            f"<p>{escape(a['name'])} · {escape(a['backend'])} · {escape(a['driver'])} {escape(a['driver_info'])} · Dedicated RT by model {escape(a['dedicated_by_model'])}</p>"
        )
    content.append(
        '<ul class="fail">'
        + "".join("<li>" + escape(e) + "</li>" for e in result["errors"])
        + "</ul>"
    )
    content.append(
        '<p>Serial frame completion including CPU updates and GPU wait. Image readback and memory sampling are excluded. Resource figures track engine categories, not total VRAM. <a href="summary.json">JSON</a></p>'
    )
    content.append(
        '<div class="wrap"><table><thead><tr><th>Scene / preset</th>'
        "<th>Active</th><th>Offscreen FPS</th><th>P50 ms</th><th>P95 ms</th>"
        "<th>P99 ms</th><th>Over 1/60 s</th><th>P95 change</th>"
        "<th>Ray history + queues MiB</th><th>Pixels Δ ≥ 8</th></tr></thead><tbody>"
    )
    cards = []
    for name, case in result["cases"].items():
        comp = case.get("comparison", {})
        drift = f"{comp['p95_ms_pct']:+.1f}%" if "p95_ms_pct" in comp else "—"
        pixels = f"{comp['pixels']['changed_pct']:.4f}%" if comp else "—"
        memory = case["resource_bytes"]
        size = (memory["ray_history"] + memory["ray_queues"]) / 1048576
        content.append(
            f'<tr><td><a href="#{name}">{name}</a></td>'
            f'<td>{escape(case["active"])}</td><td>{case["fps"]:.2f}</td>'
            f'<td>{case["p50_ms"]:.2f}</td><td>{case["p95_ms"]:.2f}</td>'
            f'<td>{case["p99_ms"]:.2f}</td>'
            f'<td>{case["over_60hz_budget"]} / {len(case["sample_ms"])}</td>'
            f"<td>{drift}</td><td>{size:.2f}</td><td>{pixels}</td></tr>"
        )
        raster = " × ".join(map(str, case["raster"]))
        output = " × ".join(map(str, case["output"]))
        rr = case["rays"].get("dlss_rr_frames", 0)
        rr_label = ""
        if rr:
            history = escape(case["reconstruction_history_frames"])
            corrected = escape(case["rays"].get("dlss_rr_highlight_frames", 0))
            rr_label = (
                f" · {escape(rr)} RR evaluations · {history} with valid history"
                f" · {corrected} highlight corrections in round one including warmup"
            )
        cards.append(
            f'<article id="{name}"><h3>{name}</h3>'
            f"<p>{escape(raster)} raster · {escape(output)} output{rr_label}</p>"
            f'<a href="{name}/image/frame.png"><img alt="{name}" '
            f'loading="lazy" src="{name}/image/frame.png"></a>'
            "<details><summary>Resource bytes and ray counters</summary>"
            f'<pre>{escape(json.dumps([memory, case["rays"]], indent=2))}</pre>'
            "</details></article>"
        )
    content.append(
        "</tbody></table></div><section>" + "".join(cards) + "</section></html>"
    )
    (folder / "index.html").write_text("".join(content), encoding="utf-8")


def arguments() -> argparse.Namespace:
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument(
        "--bin-dir",
        type=Path,
        default=Path("bazel-bin"),
        help="Directory printed by bazel info bazel-bin",
    )
    p.add_argument("--output", type=Path, required=True, help="New report directory")
    p.add_argument(
        "--backend", choices=("auto", "metal", "dx12", "vulkan"), default="auto"
    )
    p.add_argument(
        "--adapter",
        help="Visible index or unique case-insensitive adapter name fragment",
    )
    p.add_argument("--power", choices=("high", "low", "none"), default="high")
    p.add_argument(
        "--require",
        choices=("any", "hardware", "query", "dedicated"),
        default="hardware",
    )
    p.add_argument(
        "--scenes",
        type=lambda s: csv_choice(s, (*SCENES, "layers")),
        default=list(SCENES),
        help="Comma-separated scenes. Add layers for the moving material comparison.",
    )
    p.add_argument(
        "--modes",
        type=lambda s: csv_choice(s, MODES),
        default=["off", "compute", "auto"],
    )
    p.add_argument(
        "--scale",
        type=int,
        choices=range(1, 5),
        default=1,
        help="Fixture scale. Ironwood always renders at native 4K.",
    )
    p.add_argument(
        "--upscaler",
        choices=("auto", "native", "temporal", "dlss", "dlss-rr"),
        default="native",
    )
    p.add_argument("--bounces", type=int, choices=range(1, 9), default=3)
    p.add_argument("--no-denoise", action="store_true")
    p.add_argument("--stride", type=int, choices=range(1, 5), default=2)
    p.add_argument(
        "--units", type=int, choices=range(8, 97), default=24, metavar="8..96"
    )
    p.add_argument("--warmup", type=int, default=8)
    p.add_argument("--frames", type=int, default=32)
    p.add_argument("--rounds", type=int, default=1)
    p.add_argument(
        "--timeout", type=int, default=120, help="Per-process deadline in seconds"
    )
    p.add_argument(
        "--baseline", type=Path, help="A previous completed report directory"
    )
    p.add_argument(
        "--quality-only",
        action="store_true",
        help="Compare pixels across GPUs or driver versions",
    )
    p.add_argument(
        "--async-programs",
        action="store_true",
        help="Exercise async compilation instead of deterministic synchronous pipeline creation",
    )
    p.add_argument(
        "--require-idle",
        action="store_true",
        help="Reject runs where compiler processes are observed at case boundaries",
    )
    refit = p.add_mutually_exclusive_group()
    refit.add_argument("--no-refit", action="store_true", help="Force BVH rebuilds")
    refit.add_argument(
        "--check-refit",
        action="store_true",
        help="Require compute reflection refits and at least 50% fewer BVH upload bytes",
    )
    p.add_argument("--time-pct", type=float, default=20.0)
    p.add_argument("--memory-pct", type=float, default=10.0)
    p.add_argument("--pixel-pct", type=float, default=0.1)
    p.add_argument("--mae", type=float, default=0.5)
    args = p.parse_args()
    if args.frames < 2 or args.warmup < 1 or args.rounds < 1 or args.timeout < 1:
        p.error("Use positive warmup, rounds, timeout and at least two measured frames")
    if args.check_refit and (
        not args.baseline
        or "reflection" not in args.scenes
        or "compute" not in args.modes
    ):
        p.error("--check-refit requires --baseline and the reflection-compute case")
    if args.upscaler == "dlss" and (
        not set(args.scenes).issubset({"study", "layers"}) or args.scale < 3
    ):
        p.error("Use study or layers with --scale 3 or 4 for DLSS validation")
    if args.upscaler == "dlss-rr" and (
        args.scenes != ["layers"]
        or args.backend not in ("auto", "vulkan")
        or any(not mode.startswith("path-") for mode in args.modes)
        or args.stride != 1
        or args.no_denoise
    ):
        p.error(
            "Ray Reconstruction needs the layers viewport, Vulkan, "
            "path tracing and --stride 1 with denoising enabled"
        )
    if args.quality_only and not args.baseline:
        p.error("--quality-only requires a baseline")
    if any(
        not math.isfinite(x) or x < 0
        for x in (args.mae, args.time_pct, args.memory_pct, args.pixel_pct)
    ):
        p.error("Thresholds must be finite and nonnegative")
    return args


def check_path_pixels(cases: Json) -> None:
    """Catch a retained TLAS which reports work but produces only misses."""
    for scene in ("study", "layers"):
        off = cases.get(f"{scene}-off")
        if off is None:
            continue
        for mode in ("path-compute", "path-query"):
            path = cases.get(f"{scene}-{mode}")
            if path is not None and path["sha256"] == off["sha256"]:
                raise ValueError(f"{scene} {mode} output is identical to raster")


def benchmark_program(exe: Path, upscaler: str) -> Path:
    """Prefer an explicitly installed runtime, then Bazel's matching package."""
    if upscaler not in ("dlss", "dlss-rr") or exe.suffix.lower() != ".exe":
        return exe
    if (exe.parent / "xrack_ngx.dll").is_file():
        return exe
    staged = exe.parent / f"{exe.stem}.dlss" / exe.name
    if not staged.is_file():
        return exe
    # A later ordinary build can leave an older .dlss directory in bazel-bin.
    if exe.is_file():
        with exe.open("rb") as current, staged.open("rb") as bundle:
            while True:
                chunk = current.read(1024 * 1024)
                if bundle.read(1024 * 1024) != chunk:
                    raise ValueError(
                        "The staged DLSS benchmark differs from the current executable. "
                        "Rebuild //benchmarks:gpu_bench with --config=dlss."
                    )
                if not chunk:
                    break
    return staged


def main() -> int:
    args = arguments()
    out = args.output.absolute()
    try:
        out.mkdir(parents=True, exist_ok=False)
    except OSError as error:
        print(error, file=sys.stderr)
        return 2
    result: Json = {
        "schema": SCHEMA,
        "status": "failed",
        "os": platform.platform(),
        "cases": {},
        "compiler_counts": {},
        "errors": [],
        "require": args.require,
        "quality_only": args.quality_only,
        "no_refit": args.no_refit,
        "check_refit": args.check_refit,
        "thresholds": {
            k: vars(args)[k] for k in ("time_pct", "memory_pct", "mae", "pixel_pct")
        },
        "workload": {
            k: vars(args)[k]
            for k in (
                "scale",
                "stride",
                "bounces",
                "no_denoise",
                "upscaler",
                "units",
                "warmup",
                "frames",
                "rounds",
                "async_programs",
            )
        },
    }
    if args.upscaler == "dlss-rr":
        result["workload"]["rr_highlights"] = (
            os.environ.get("XRACK_DLSS_RR_HIGHLIGHTS") != "0"
        )
    try:
        exe = (
            args.bin_dir.absolute()
            / "benchmarks"
            / ("gpu_bench.exe" if os.name == "nt" else "gpu_bench")
        )
        exe = benchmark_program(exe, args.upscaler)
        probe = inspect_device(args, exe, out)
        result["adapter"] = probe["device"]["adapter"]
        result["verified_hit_miss"] = probe["verified_hit_miss"]
        print("Selected", result["adapter"]["name"], args.backend, flush=True)
        for scene in args.scenes:
            for mode in args.modes:
                key = f"{scene}-{mode}"
                count = compiler_count()
                result["compiler_counts"][key] = count
                if args.require_idle and count != 0:
                    raise RuntimeError(
                        f"Cannot establish idle conditions for {key}. Observed compiler count {count}"
                    )
                case = run_scene(
                    args,
                    args.bin_dir.absolute(),
                    exe,
                    scene,
                    mode,
                    out / key,
                    fingerprint(result["adapter"]),
                )
                result["cases"][key] = case
                print(key, case["active"], f"{case['fps']:.2f} FPS", flush=True)
        check_path_pixels(result["cases"])
        if args.baseline:
            baseline = json.loads(
                (args.baseline / "summary.json").read_text(encoding="utf-8")
            )
            result["errors"] = compare(result, baseline, out, args.baseline, args)
        if not result["errors"]:
            result["status"] = "passed"
    except (
        OSError,
        RuntimeError,
        ValueError,
        KeyError,
        TypeError,
        IndexError,
        StopIteration,
        subprocess.SubprocessError,
    ) as error:
        result["errors"].append(f"{type(error).__name__}: {error}")
    write_report(out, result)
    for error in result["errors"]:
        print(error, file=sys.stderr)
    print(out / "index.html")
    return int(bool(result["errors"]))


if __name__ == "__main__":
    sys.exit(main())
