#!/usr/bin/env python3
"""Run serial Metal comparisons for the Pilot 3D viewport and full cockpit."""

import argparse
import hashlib
import json
import re
import shutil
import statistics
import subprocess
from pathlib import Path
from typing import Any

BENCHMARK = Path(__file__).resolve().parent
ROOT = BENCHMARK.parents[1]
EXAMPLE = ROOT / "examples/driving_sim"
DENSE_CASES = ("dense-48", "dense-96", "dense-192")
QT_ENGINES = ("qt", "qt-instanced")
REVIEW_CASES = ("city-review", "cockpit-city-review")
PARKING_COCKPIT = "cockpit-parking-matched"
VIEWPORT_CASES = (
    "orbit",
    "traffic",
    "intersection",
    "parking",
    "city-review",
    *DENSE_CASES,
)
SCENARIO_CASES = (
    "intersection",
    "parking",
    PARKING_COCKPIT,
    *REVIEW_CASES,
    *DENSE_CASES,
)


def run(*args: str | Path) -> None:
    subprocess.run(args, cwd=ROOT, check=True)


def import_scene(qt: Path, output: Path, *, vehicle: Path | None = None) -> Path:
    scene = output / "qml"
    scene.mkdir(exist_ok=True)
    assets = scene / "assets"
    assets.mkdir(exist_ok=True)
    for kind in ("Road", "Vehicle", "Trajectory", "Block", "Pedestrian", "Cyclist"):
        asset = assets / kind
        asset.mkdir(exist_ok=True)
        run(
            qt / "bin" / "balsam",
            "-o",
            asset,
            vehicle
            if kind == "Vehicle" and vehicle is not None
            else EXAMPLE / "assets" / f"{kind.lower()}.glb",
        )
    activate_asset_parameters(assets)
    shutil.copyfile(BENCHMARK / "Scenario.qml", scene / "Scenario.qml")
    return Path(shutil.copyfile(BENCHMARK / "Pilot.qml", scene / "Pilot.qml"))


def activate_tint(asset: Path) -> None:
    qml = asset.read_text()
    lines = qml.splitlines(keepends=True)
    root = next(
        index for index, line in enumerate(lines) if re.fullmatch(r"\w+ \{\s*", line)
    )
    lines.insert(
        root + 1,
        """    property color tint: "white"
    function tinted(color: color): color {
        return Qt.rgba(color.r * tint.r, color.g * tint.g, color.b * tint.b, color.a)
    }
""",
    )

    def tint_material(match: re.Match[str]) -> str:
        material, count = re.subn(
            r'baseColor: ("#[0-9a-fA-F]+"|Qt.rgba\([^\n]+\))',
            r"baseColor: node.tinted(\1)",
            match[0],
        )
        if count == 0:
            if re.search(r"(?m)^\s*baseColor:", material):
                raise ValueError(f"Unsupported Balsam baseColor in {asset}")
            # Balsam omits the default white base color.
            material = material.replace(
                "PrincipledMaterial {",
                "PrincipledMaterial {\n        baseColor: node.tint",
                1,
            )
        return material

    qml, count = re.subn(
        r"(?ms)^    PrincipledMaterial \{.*?^    \}", tint_material, "".join(lines)
    )
    if count == 0:
        raise ValueError(f"Balsam output contains no materials in {asset}")
    asset.write_text(qml)


def activate_asset_parameters(assets: Path) -> None:
    for kind in ("Vehicle", "Block"):
        activate_tint(assets / kind / f"{kind}.qml")

    route = assets / "Trajectory" / "Trajectory.qml"
    lines = route.read_text().splitlines(keepends=True)
    root = next(
        index for index, line in enumerate(lines) if re.fullmatch(r"\w+ \{\s*", line)
    )
    lines.insert(
        root + 1,
        "    property real leftWeight: 0\n    property real rightWeight: 0\n",
    )
    qml = "".join(lines)
    # Balsam preserves the two glTF targets in order. Each target needs a
    # replayable weight even when Balsam omitted the default zero assignment.
    weights = iter(("leftWeight", "rightWeight"))

    def morph_weight(match: re.Match[str]) -> str:
        block = re.sub(r"(?m)^\s*weight: [^\n]+\n", "", match[1])
        return f"MorphTarget {{\n        weight: node.{next(weights)}{block}}}"

    qml, count = re.subn(r"MorphTarget\s*\{([^{}]*)\}", morph_weight, qml)
    if count != 2:
        raise ValueError(f"Expected two Balsam glTF morph targets, found {count}")
    route.write_text(qml)


def build_qt(qt: Path, output: Path) -> Path:
    build = output / "qt-build"
    run(
        "cmake",
        "-S",
        BENCHMARK,
        "-B",
        build,
        "-DCMAKE_BUILD_TYPE=Release",
        "-DCMAKE_OSX_ARCHITECTURES=arm64",
        f"-DCMAKE_PREFIX_PATH={qt}",
    )
    run("cmake", "--build", build, "--parallel")
    return build / "pilot_qt_benchmark"


def validate_review_trace(path: Path) -> None:
    trace = json.loads(path.read_bytes())
    ticks = [marker["tick"] for marker in trace["review_events"]]
    if len(ticks) != 6 or ticks != sorted(set(ticks)):
        raise ValueError(f"Invalid event order in {path}")
    states: set[str] = set()
    retained_ranges: set[int] = set()
    preceding_range: int | None = None
    last_observed_tick = ticks[3] - 1
    for frame in [trace["first"], *trace["frames"]]:
        review = frame["review"]
        state = review["tracking_state"]
        if "last_seen_tag" in review and state != "occluded":
            raise ValueError(
                f"Last-seen marker outside occlusion at tick {review['tick']} in {path}"
            )
        detections = [row for row in frame["objects"] if row["id"] == "city-neighbor"]
        if review["selected"] != "city-neighbor" or len(detections) != int(
            state != "occluded"
        ):
            raise ValueError(
                f"Wrong C-01 identity or visibility at tick {review['tick']} in {path}"
            )
        if detections and detections[0]["asset"] != "vehicle":
            raise ValueError(f"C-01 changed mesh identity in {path}")
        if state == "occluded":
            if review["report_age_ticks"] != review["tick"] - last_observed_tick:
                raise ValueError(
                    f"Wrong C-01 observation age at tick {review['tick']} in {path}"
                )
            retained_ranges.add(review["observed_range"])
        elif (
            review["report_age_ticks"] != 0
            or review["observed_range"] != review["target_range"]
        ):
            raise ValueError(
                f"Stale C-01 observation at tick {review['tick']} in {path}"
            )
        if review["tick"] == last_observed_tick:
            preceding_range = review["target_range"]
        states.add(state)
    if len(retained_ranges) != 1 or (
        preceding_range is not None and preceding_range not in retained_ranges
    ):
        raise ValueError(
            f"C-01 changed its last observed range during occlusion in {path}"
        )
    if states != {"adjacent", "cut-in", "occluded", "reacquired"}:
        raise ValueError(f"Replay missed tracking events in {path}")


def validate_parking_trace(path: Path) -> None:
    trace = json.loads(path.read_bytes())
    if not trace.get("parking_cockpit") or trace.get("views") != 2:
        raise ValueError(f"Missing dual-view parking cockpit in {path}")
    statuses = set()
    for frame in [trace["first"], *trace["frames"]]:
        review = frame["review"]
        statuses.add(review["status"])
        for meter, width in zip(review["meters"], (82, 112, 76), strict=True):
            if not 0 < meter["length"] <= width or meter["color"] not in {
                "#328a68",
                "#af773f",
                "#bd5b49",
            }:
                raise ValueError(f"Invalid parking clearance in {path}")
    if statuses != {
        "R · Reverse demo",
        "Pedestrian crossing · Pause reverse",
        "P · Parking complete",
    }:
        raise ValueError(f"Parking replay missed a phase in {path}")


def workload_options(case: str) -> tuple[str, list[str]]:
    if case == PARKING_COCKPIT:
        return "parking", ["--matched-parking"]
    return case.removeprefix("cockpit-"), []


def sample(
    xrack: Path,
    qt: Path,
    qml: Path,
    sample_dir: Path,
    case: str,
    engine: str,
    frames: int,
    replay_options: list[str],
) -> None:
    output = sample_dir / engine
    if engine in QT_ENGINES:
        scene = qml.with_name("Scenario.qml") if case in SCENARIO_CASES else qml
        flags = ["--instance-vehicles"] if engine == "qt-instanced" else []
        run(qt, scene, sample_dir.parent / "trace" / "trace.json", output, *flags)
        return
    profile = "viewport" if case in VIEWPORT_CASES else "cockpit"
    workload, match_options = workload_options(case)
    backend, _, cache_mode = engine.partition("-")
    options = ["--cache", str(cache_mode == "cached").lower()] if cache_mode else []
    options.extend([*match_options, *replay_options])
    run(
        xrack,
        "--output",
        output,
        "--backend",
        backend,
        "--profile",
        profile,
        "--workload",
        workload,
        "--frames",
        str(frames),
        *options,
    )
    if profile == "viewport" or case in REVIEW_CASES or case == PARKING_COCKPIT:
        baseline = sample_dir.parent / "trace" / "trace.json"
        if (output / "trace.json").read_bytes() != baseline.read_bytes():
            raise ValueError(f"Pose, camera or light trace changed in {output}")


def record(output: Path, engine: str) -> dict[str, Any]:
    report = json.loads(
        (output / ("qt.json" if engine in QT_ENGINES else "xrack.json")).read_bytes()
    )
    report["rgba"] = {}
    for frame in ("initial", "midpoint"):
        data = (output / f"{frame}.rgba").read_bytes()
        width, height = report["size"]
        if len(data) != width * height * 4 or data == data[:4] * (width * height):
            raise ValueError(f"Missing or uniform frame {output / frame}")
        report["rgba"][frame] = hashlib.sha256(data).hexdigest()
    return report


def steady_times(report: dict[str, Any]) -> tuple[float, float, float, float]:
    render = report["render_ms"]
    combined = [a + b for a, b in zip(render, report["prepare_ms"], strict=True)]
    return (
        statistics.median(render),
        statistics.quantiles(render, n=100)[94],
        statistics.median(combined),
        statistics.quantiles(combined, n=100)[94],
    )


def check_cockpit_snapshots(directories: list[Path]) -> dict[str, int]:
    # Qt's antialiased cockpit can differ by one RGB level between processes.
    # Check the actual pixels and require identical alpha.
    maximum_change = maximum_channels = 0
    for frame in ("initial", "midpoint"):
        name = f"{frame}.rgba"
        reference = (directories[0] / name).read_bytes()
        for directory in directories[1:]:
            candidate = (directory / name).read_bytes()
            changed = 0
            for index, (before, after) in enumerate(
                zip(reference, candidate, strict=True)
            ):
                if before == after:
                    continue
                delta = abs(before - after)
                if delta > 1 or index % 4 == 3:
                    raise ValueError(f"Cockpit snapshot changed in {directory / name}")
                changed += 1
                maximum_change = max(maximum_change, delta)
            maximum_channels = max(maximum_channels, changed)
    return {"max_rgb_delta": maximum_change, "max_changed_channels": maximum_channels}


def summarize(
    runs: list[dict[str, Any]], *, qt_cockpit_dirs: list[Path] | None = None
) -> dict[str, object]:
    first = runs[0]
    variation = {}
    if any(sample["rgba"] != first["rgba"] for sample in runs):
        if (
            not qt_cockpit_dirs
            or len(qt_cockpit_dirs) != len(runs)
            or not first.get("qt_version")
        ):
            raise ValueError(
                f"Snapshot pixels changed between runs on {first['adapter']}"
            )
        variation["snapshot_variation"] = check_cockpit_snapshots(qt_cockpit_dirs)
    return {**summarize_timings(runs), **variation}


def summarize_timings(runs: list[dict[str, Any]]) -> dict[str, object]:
    """Aggregate only after the workload has checked its reference images."""
    first = runs[0]
    p50, p95, full_p50, full_p95 = map(
        statistics.median, zip(*map(steady_times, runs), strict=True)
    )
    startup = {
        "setup_median_ms": statistics.median(run["setup_ms"] for run in runs),
        "first_render_median_ms": statistics.median(run["cold_ms"] for run in runs),
        "setup_and_first_frame_median_ms": statistics.median(
            run["setup_ms"] + run["cold_ms"] for run in runs
        ),
    }
    for field in ("entry_to_first_frame", "replay_read"):
        if all(f"{field}_ms" in run for run in runs):
            startup[f"{field}_median_ms"] = statistics.median(
                run[f"{field}_ms"] for run in runs
            )
    if "cold_submit_ms" in first:
        startup["first_submit_median_ms"] = statistics.median(
            run["cold_submit_ms"] for run in runs
        )
    return {
        "adapter": first["adapter"],
        "backend": first["backend"],
        "size": first["size"],
        "logical_size": first.get("logical_size", first["size"]),
        "pixel_ratio": first.get("pixel_ratio", 1),
        "qt_version": first.get("qt_version"),
        "repeats": len(runs),
        "frames_per_run": len(first["render_ms"]),
        "rgba": first["rgba"],
        "render_p50_ms": p50,
        "render_p95_ms": p95,
        "prepare_and_render_p50_ms": full_p50,
        "prepare_and_render_p95_ms": full_p95,
        **startup,
        "stages_p95_ms": {
            key: statistics.median(
                statistics.quantiles(run[key], n=100)[94] for run in runs
            )
            for key in (
                "simulation_step_ms",
                "component_eval_ms",
                "scene_prepare_ms",
                "submit_ms",
                "gpu_completion_wait_ms",
            )
            if key in first
        },
        **{
            key: first[key]
            for key in (
                "viewport_renders",
                "viewport_cache_hits",
                "display_input_cache_hits",
                "viewport_blits",
                "viewport_copies",
                "viewport_frame_aliases",
                "viewport_bundle_hits",
                "viewport_transparent_bundle_hits",
                "instance_upload_bytes",
                "instance_buffer_allocations",
                "color_draws",
                "hdr_resolves",
                "mesh_uploads",
                "dense_vehicles",
                "color_vertex_references",
                "culled_instances",
            )
            if key in first
        },
    }


CASES = (
    ("orbit", ("aot", "qt", "interpreter")),
    ("traffic", ("aot", "qt", "interpreter")),
    ("intersection", ("aot", "qt", "interpreter")),
    ("parking", ("aot", "qt", "interpreter")),
    *((name, ("aot", "qt", "qt-instanced", "interpreter")) for name in REVIEW_CASES),
    *((name, ("aot", "qt", "qt-instanced", "interpreter")) for name in DENSE_CASES),
    ("cockpit-traffic", ("aot", "interpreter")),
    ("cockpit-intersection", ("aot", "interpreter")),
    ("cockpit-parking", ("aot", "interpreter")),
    (PARKING_COCKPIT, ("aot", "qt", "interpreter")),
    ("exposure", ("aot", "interpreter")),
    (
        "telemetry",
        (
            "aot-uncached",
            "aot-cached",
            "interpreter-uncached",
            "interpreter-cached",
        ),
    ),
)


def qt_timing_misses(
    result: dict[str, dict[str, dict[str, Any]]], *, aot_ahead: bool
) -> list[str]:
    if aot_ahead:
        backends = ("aot",)
        metrics = (
            "setup_and_first_frame_median_ms",
            "prepare_and_render_p50_ms",
            "prepare_and_render_p95_ms",
        )
    else:
        backends = ("aot", "interpreter")
        metrics = ("render_p50_ms", "render_p95_ms", "first_render_median_ms")
    misses: list[str] = []
    for case, engines in result.items():
        references = [
            (name, report) for name, report in engines.items() if name in QT_ENGINES
        ]
        if not references:
            continue
        if aot_ahead:
            compared = [engines["aot"], *(report for _, report in references)]
            targets = {
                (
                    report["adapter"],
                    report["backend"],
                    tuple(report["size"]),
                    report["pixel_ratio"],
                )
                for report in compared
            }
            if len(targets) != 1:
                misses.append(
                    f"{case}: AOT and Qt used different adapters or render targets"
                )
                continue
        for backend in backends:
            for metric in metrics:
                actual = engines[backend][metric]
                reference, reference_name = min(
                    (report[metric], name) for name, report in references
                )
                if actual > reference or (aot_ahead and actual == reference):
                    comparison = ">=" if aot_ahead else ">"
                    misses.append(
                        f"{case} {backend} {metric}: {actual:.3f} {comparison} {reference_name} {reference:.3f}"
                    )
    return misses


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--qt", type=Path, required=True, help="Qt macOS SDK prefix")
    parser.add_argument(
        "--xrack",
        type=Path,
        default=ROOT / "bazel-bin/benchmarks/driving_sim_bench",
    )
    parser.add_argument("--output", type=Path, required=True)
    parser.add_argument("--repeats", type=int, default=5)
    parser.add_argument("--frames", type=int, default=144)
    parser.add_argument(
        "--pixel-ratio",
        type=int,
        default=1,
        help="render at an integer device pixel ratio while keeping the logical size",
    )
    parser.add_argument(
        "--warm-replay",
        action="store_true",
        help="warm the full workload before each measured replay",
    )
    parser.add_argument(
        "--copy-target",
        action="store_true",
        help="allow GPU copies into the XRack target",
    )
    performance_gate = parser.add_mutually_exclusive_group()
    performance_gate.add_argument(
        "--require-qt-parity",
        action="store_true",
        help="exit unsuccessfully if either XRack backend exceeds Qt timings",
    )
    performance_gate.add_argument(
        "--require-aot-ahead",
        action="store_true",
        help="require AOT to beat Qt on startup and steady end-to-end P50 and P95",
    )
    parser.add_argument(
        "--reuse-viewport-texture",
        action="store_true",
        help="allow a retained viewport texture to be the offscreen frame",
    )
    parser.add_argument(
        "--case",
        action="append",
        choices=[name for name, _ in CASES],
        help="run only the listed cases, repeat to select multiple workloads",
    )
    args = parser.parse_args()
    if args.require_aot_ahead and not any(
        (not args.case or name in args.case) and "qt" in engines
        for name, engines in CASES
    ):
        parser.error("--require-aot-ahead requires a case with a matching Qt workload")
    replay_options = []
    if args.pixel_ratio < 1:
        parser.error("--pixel-ratio must be positive")
    if args.pixel_ratio != 1:
        replay_options.extend(["--pixel-ratio", str(args.pixel_ratio)])
    if args.warm_replay:
        replay_options.append("--warm-replay")
    if args.copy_target:
        replay_options.append("--copy-target")
    if args.reuse_viewport_texture:
        replay_options.append("--reuse-viewport-texture")
    if args.repeats < 1 or args.frames < 113:
        parser.error(
            "Run at least one repeat and 113 frames to include the full passing vehicle lifecycle"
        )
    output = args.output.resolve()
    output.mkdir(parents=True, exist_ok=True)
    xrack = args.xrack.resolve()
    qml = import_scene(args.qt.resolve(), output)
    qt = build_qt(args.qt.resolve(), output)
    result: dict[str, dict[str, dict[str, Any]]] = {}
    for case, engines in CASES:
        if args.case and case not in args.case:
            continue
        directory = output / case
        if "qt" in engines:
            workload, match_options = workload_options(case)
            run(
                xrack,
                "--output",
                directory / "trace",
                "--workload",
                workload,
                "--profile",
                "viewport" if case in VIEWPORT_CASES else "cockpit",
                "--frames",
                str(args.frames),
                *match_options,
                *replay_options,
            )
            if case == PARKING_COCKPIT:
                validate_parking_trace(directory / "trace" / "trace.json")
            if case in REVIEW_CASES:
                validate_review_trace(directory / "trace" / "trace.json")
        runs: dict[str, list[dict[str, Any]]] = {engine: [] for engine in engines}
        for repeat in range(args.repeats):
            order = engines[repeat % len(engines) :] + engines[: repeat % len(engines)]
            for engine in order:
                sample_dir = directory / str(repeat + 1)
                print(f"{case} {repeat + 1}/{args.repeats} {engine}", flush=True)
                sample(
                    xrack,
                    qt,
                    qml,
                    sample_dir,
                    case,
                    engine,
                    args.frames,
                    replay_options,
                )
                report = record(sample_dir / engine, engine)
                width, height = report.get("logical_size", report["size"])
                if report.get("pixel_ratio", 1) != args.pixel_ratio or report[
                    "size"
                ] != [width * args.pixel_ratio, height * args.pixel_ratio]:
                    raise ValueError(
                        f"Unexpected device pixel scale in {sample_dir / engine}"
                    )
                runs[engine].append(report)
        if (
            len(
                {
                    tuple(report["size"])
                    for samples in runs.values()
                    for report in samples
                }
            )
            != 1
        ):
            raise ValueError(f"Engines rendered different target sizes in {case}")
        result[case] = {
            engine: summarize(
                runs[engine],
                qt_cockpit_dirs=[
                    directory / str(repeat + 1) / engine
                    for repeat in range(args.repeats)
                ]
                if case in ("cockpit-city-review", PARKING_COCKPIT)
                and engine in QT_ENGINES
                else None,
            )
            for engine in engines
        }
        hashes = [
            sample["rgba"]
            for engine, sample in result[case].items()
            if engine not in QT_ENGINES
        ]
        if any(sample != hashes[0] for sample in hashes):
            raise ValueError(
                f"XRack pixel regression across backends or cache settings in {case}"
            )
    (output / "summary.json").write_text(json.dumps(result, indent=2) + "\n")
    if args.require_qt_parity or args.require_aot_ahead:
        misses = qt_timing_misses(result, aot_ahead=args.require_aot_ahead)
        if misses:
            raise SystemExit("\n".join(misses))


if __name__ == "__main__":
    main()
