"""Validate 4K instance LOD and replay throughput on a compute-capable GPU."""

import argparse
import json
import statistics
import subprocess
from pathlib import Path
from typing import Any

import fleet
import helicopter


def source(base: str, automatic: bool, mixed: bool, forced: float | None = None) -> str:
    if automatic:
        base = base.replace(
            '@mesh-url("vehicle.glb")', '@mesh-url("vehicle.glb", auto-lod)'
        )
    if forced is not None:
        base = base.replace(
            "struct Group {", "struct Group {\n    instancing-lod-factor: float,"
        )
        base = base.replace(
            "id: name, mesh:", f"instancing-lod-factor: {forced}, id: name, mesh:"
        )
    if mixed:
        base = base.replace(
            "scale: Vector3D.new(1, 1, 1)",
            "scale: i == 1250 ? Vector3D.new(30, 30, 30) : Vector3D.new(1, 1, 1)",
        )
    return base


def run(binary: Path, path: Path, output: Path, queued: bool) -> dict[str, Any]:
    args = (
        ["--frames", "100", "--queue-depth", "2"]
        if queued
        else ["--frames", "12", "--warm-replay"]
    )
    subprocess.run(
        [
            str(binary),
            "--backend",
            "interpreter",
            "--workload",
            "intersection",
            "--source",
            str(path),
            "--uhd",
            "--pixel-ratio",
            "2",
            "--output",
            str(output),
            *args,
        ],
        check=True,
    )
    return json.loads(
        (output / ("queued.json" if queued else "xrack.json")).read_text()
    )


def coverage(reference: Path, candidate: Path) -> float:
    a, b = reference.read_bytes(), candidate.read_bytes()
    if len(a) != 3840 * 2160 * 4 or len(b) != len(a):
        raise ValueError("Expected full-resolution RGBA")
    hits = union = 0
    background = a[:4]
    for i in range(0, len(a), 4):
        first = a[i : i + 4] != background
        second = b[i : i + 4] != background
        hits += first and second
        union += first or second
    return hits / union


def check_mixed(out: Path) -> None:
    for key in ["initial.rgba", "midpoint.rgba"]:
        frame = (out / "mixed" / key).read_bytes()
        # The four enlarged aircraft sit on the left. Both paths must agree
        # exactly on the grid well to their right, including empty background.
        coarse = (out / "far" / key).read_bytes()
        full = (out / "near" / key).read_bytes()
        if frame == full or frame == coarse:
            raise ValueError("A single mesh level was used for the entire mixed grid")
        if any(
            frame[i : i + 7680] != coarse[i : i + 7680]
            for i in range(7680, len(frame), 15360)
        ):
            raise ValueError(
                "The small-instance half of the mixed image differs from its reference"
            )
        # Sample places where the enlarged aircraft is visible, the regular
        # grid would show background, and proxy and primary disagree. Allow
        # small differences where an overlapping row also changed level.
        grid = (out / "auto" / key).read_bytes()
        background = grid[:4]
        for center in (462, 867, 1272, 1677):
            checked = matches = 0
            for y in range(center - 150, center + 150):
                for x in range(0, 420, 2):
                    i = (y * 3840 + x) * 4
                    a = full[i : i + 4]
                    if (
                        grid[i : i + 4] == background
                        and a != background
                        and a != coarse[i : i + 4]
                    ):
                        checked += 1
                        matches += frame[i : i + 4] == a
            if checked < 5000 or matches < checked * 0.95:
                raise ValueError(
                    f"Large instance at {center} disagrees with full detail: {matches}/{checked}"
                )


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("output", type=Path)
    parser.add_argument(
        "--binary", default=Path("bazel-bin/benchmarks/driving_sim_bench"), type=Path
    )
    parser.add_argument("--baseline", type=Path)
    parser.add_argument("--rounds", type=int, default=3)
    args = parser.parse_args()
    out = args.output.resolve()
    out.mkdir(parents=True, exist_ok=False)
    helicopter.generate(out / "vehicle.glb")
    base = Path(__file__).with_name("fleet.xr").read_text()
    modes = {
        "full": (False, False),
        "auto": (True, False),
        "medium": (True, False, 0.5),
        "coarse": (True, False, 1.0),
        "mixed": (True, True),
        "near": (False, True),
        "far": (True, True, 1.0),
    }
    if args.baseline:
        modes["before"] = (True, False)
    binaries = {
        m: (args.baseline if m == "before" else args.binary).resolve() for m in modes
    }
    results: dict[str, Any] = {}
    for mode, options in modes.items():
        path = out / f"{mode}.xr"
        path.write_text(source(base, *options))
        dest = out / mode
        report = run(binaries[mode], path, dest, False)
        frames = report["viewport_renders"]
        if frames != 12:
            raise ValueError(f"Unexpected render count for {mode}: {frames}")
        if not options[1]:
            fleet.check_grid(dest, True)
            if fleet.validate_trace(dest / "trace.json", 12) != fleet.validate_trace(
                out / "full/trace.json", 12
            ):
                raise ValueError(f"Different motion for {mode}")
        results[mode] = {
            "submitted_triangles": report["color_vertex_references"] / (3 * frames),
            "instance_bytes": report["instance_upload_bytes"] / frames,
            "parent_dispatches": report.get("gpu_parent_dispatches", 0) / frames,
            "parent_instances": report.get("gpu_parent_instances", 0) / frames,
            "parent_bytes": report.get("gpu_parent_bytes", 0) / frames,
            "local_matrix_bytes": report.get("gpu_local_transform_bytes", 0) / frames,
            "gpu_bins": report.get("gpu_lod_batches", 0) / frames,
            "indirect_draws": report.get("gpu_indirect_draws", 0) / frames,
            "prepare_ms": statistics.median(report["prepare_ms"]),
            "submit_ms": statistics.median(report["submit_ms"]),
            "fps": [],
        }
        print(mode, results[mode], flush=True)
    if results["auto"]["submitted_triangles"] >= results["full"]["submitted_triangles"]:
        raise ValueError("The small rigid copies did not select a proxy")
    if results["auto"]["instance_bytes"] >= 720000:
        raise ValueError("The instance stream was fully rewritten")
    auto = results["auto"]
    if auto["parent_dispatches"] != 1 or auto["parent_instances"] != 10_000:
        raise ValueError("Expected GPU parent updates for all four groups")
    if auto["local_matrix_bytes"] or auto["instance_bytes"] > 256:
        raise ValueError("Warm frames must not resend the local pose table")
    if not results["mixed"]["gpu_bins"] or not results["mixed"]["indirect_draws"]:
        raise ValueError("Mixed-size GPU bins were not executed")
    check_mixed(out)
    order = [m for m, o in modes.items() if not o[1]]
    for i in range(args.rounds):
        for mode in order[i % len(order) :] + order[: i % len(order)]:
            report = run(binaries[mode], out / f"{mode}.xr", out / f"{mode}-q{i}", True)
            results[mode]["fps"].append(report["completed_fps"])
            print(i, mode, report["completed_fps"], flush=True)
    for mode in order:
        row = results[mode]
        if row["fps"]:
            row["median_fps"] = statistics.median(row["fps"])
        row["midpoint_iou"] = coverage(
            out / "full/midpoint.rgba", out / mode / "midpoint.rgba"
        )
    (out / "comparison.json").write_text(json.dumps(results, indent=2))


if __name__ == "__main__":
    main()
