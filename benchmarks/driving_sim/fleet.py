"""Compare a full grid of 10,000 moving helicopters on the same Metal adapter."""

import argparse
import hashlib
import json
import shutil
from pathlib import Path
from typing import Any

import compare
import helicopter


def validate_trace(path: Path, frames: int) -> str:
    data = path.read_bytes()
    trace = json.loads(data)
    if (
        len(trace["frames"]) != frames
        or not trace["warm_replay"]
        or trace["samples"] != 4
    ):
        raise ValueError("Expected a complete warm replay")
    for frame in [trace["first"], *trace["frames"]]:
        objects = frame["objects"]
        if len(objects) != 10000 or any(row["asset"] != "vehicle" for row in objects):
            raise ValueError("Missing helicopter instances")
    return hashlib.sha256(data).hexdigest()


def check_grid(directory: Path, uhd: bool = False) -> None:
    # Check that neither framework silently dropped a row, column or table.
    # Grid pitch is 2.6 x 1.8 world units; motion stays within each cell.
    width, height, span = (3840, 2160, 192) if uhd else (2348, 1100, 156)
    for name in ("initial.rgba", "midpoint.rgba"):
        pixels = (directory / name).read_bytes()
        background = pixels[:4]
        for i in range(10000):
            x = round(width / 2 + (i % 125 - 62) * 2.6 * height / span)
            y = round(height / 2 - (i // 125 - 39.5) * 1.8 * height / span)
            if all(
                pixels[j : j + 4] == background
                for row in range(y - 3, y + 4)
                for j in range((row * width + x - 7) * 4, (row * width + x + 7) * 4, 4)
            ):
                raise ValueError(f"Empty cell {i} in {directory / name}")


def qt_variation(directory: Path, reference: dict[str, bytes]) -> dict[str, int]:
    # Qt can shade a few samples differently across processes. Require identical
    # coverage and alpha, and expose the actual color variation in the report.
    changed = peak = 0
    for name in ("initial.rgba", "midpoint.rgba"):
        image = (directory / name).read_bytes()
        first = reference.setdefault(name, image)
        if image == first:
            continue
        if image[3::4] != first[3::4]:
            raise ValueError("Qt snapshot alpha changed")
        background = first[:4]
        for offset, (a, b) in enumerate(
            zip(memoryview(first).cast("I"), memoryview(image).cast("I"), strict=True)
        ):
            if a == b:
                continue
            start = 4 * offset
            old, new = first[start : start + 4], image[start : start + 4]
            if background in (old, new):
                raise ValueError("Qt silhouette changed")
            changed += 1
            peak = max(peak, max(abs(x - y) for x, y in zip(old, new, strict=True)))
    return {"changed_pixels": changed, "max_rgb_delta": peak}


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--qt", type=Path, required=True)
    parser.add_argument("--output", type=Path, required=True)
    parser.add_argument(
        "--xrack",
        type=Path,
        default=compare.ROOT / "bazel-bin/benchmarks/driving_sim_bench",
    )
    parser.add_argument(
        "--baseline", type=Path, help="Optional pre-change driving_sim_bench"
    )
    parser.add_argument("--frames", type=int, default=48)
    parser.add_argument("--repeats", type=int, default=3)
    parser.add_argument(
        "--uhd",
        action="store_true",
        help="Use a 3840 x 2160 target and a wider vertical field",
    )
    args = parser.parse_args()
    expected_size = [3840, 2160] if args.uhd else [2348, 1100]
    if args.frames < 3 or args.repeats < 1:
        parser.error("Need at least three frames and one repeat")
    out = args.output.resolve()
    out.mkdir(parents=True, exist_ok=False)
    source = out / "fleet.xr"
    shutil.copyfile(compare.BENCHMARK / "fleet.xr", source)
    model = out / "vehicle.glb"
    triangles = helicopter.generate(model)
    qml = compare.import_scene(args.qt.resolve(), out, vehicle=model).with_name(
        "Scenario.qml"
    )
    qt = compare.build_qt(args.qt.resolve(), out)
    binaries = {"xrack": args.xrack.resolve()}
    if args.baseline:
        binaries["baseline"] = args.baseline.resolve()
    order = [*binaries, "qt"]
    samples: dict[str, list[dict[str, Any]]] = {key: [] for key in order}
    trace = out / "xrack/trace.json"
    qt_images: dict[str, bytes] = {}
    digest = None
    identity = None
    for i in range(args.repeats):
        for engine in order[i % len(order) :] + order[: i % len(order)]:
            print(f"{i + 1}/{args.repeats} {engine}", flush=True)
            folder = out / engine
            if engine == "qt":
                compare.run(qt, qml, trace, folder, "--instance-vehicles")
            else:
                # Reuse the general scenario trace format, without the car-count presets.
                compare.run(
                    binaries[engine],
                    "--source",
                    source,
                    "--backend",
                    "interpreter",
                    "--workload",
                    "intersection",
                    "--pixel-ratio",
                    "2",
                    "--warm-replay",
                    *(["--uhd"] if args.uhd else []),
                    "--frames",
                    str(args.frames),
                    "--output",
                    folder,
                )
                current = validate_trace(folder / "trace.json", args.frames)
                if digest is not None and current != digest:
                    raise ValueError("Transforms, camera or lighting changed")
                digest = current
            record = compare.record(
                folder, "qt-instanced" if engine == "qt" else "interpreter"
            )
            match = (record["adapter"], record["backend"], record["size"])
            if match[1:] != ("Metal", expected_size) or (
                identity and match != identity
            ):
                raise ValueError(f"Unmatched device or target: {match}")
            identity = match
            if engine == "qt" and not record["vehicle_instancing"]:
                raise ValueError("Qt did not use an instance table")
            if record["rgba"]["initial"] == record["rgba"]["midpoint"]:
                raise ValueError("No visible camera-relative motion")
            check_grid(folder, args.uhd)
            if engine == "qt":
                record["snapshot_variation"] = qt_variation(folder, qt_images)
            # The general replay preset has no built-in density. Use the
            # count checked against the actual trace and image grid above.
            record["dense_vehicles"] = 10000
            samples[engine].append(record)
            if samples.get("baseline"):
                if samples["baseline"][-1]["rgba"] != samples["xrack"][-1]["rgba"]:
                    raise ValueError("XRack snapshots changed")
            (out / "samples.json").write_text(json.dumps(samples, indent=2))
    result = {
        "triangles_per_model": triangles,
        "trace_sha256": digest,
        "engines": {
            k: compare.summarize_timings(v) if k == "qt" else compare.summarize(v)
            for k, v in samples.items()
        },
        "qt_snapshot_variation": [v["snapshot_variation"] for v in samples["qt"]],
    }
    (out / "summary.json").write_text(json.dumps(result, indent=2) + "\n")
    for k, row in result["engines"].items():
        print(k, "render P50/P95 (ms)", row["render_p50_ms"], row["render_p95_ms"])


if __name__ == "__main__":
    main()
