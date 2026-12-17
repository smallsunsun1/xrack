"""Match a city simulation step to its native submission and (if available) presentation."""

from __future__ import annotations

import argparse
import csv
import json
import re
from pathlib import Path
from statistics import median

from window_presentations import Row, percentile, read


def intervals(times: list[int]) -> dict[str, float | int | None]:
    if len(times) < 2 or times[-1] <= times[0]:
        raise ValueError("insufficient timing coverage")
    gaps = [b - a for a, b in zip(times, times[1:])]
    if min(gaps) < 0:
        raise ValueError("out-of-order frames")
    return {
        "hz": len(gaps) * 1e6 / (times[-1] - times[0]),
        "p50_ms": median(gaps) / 1000,
        "p95_ms": percentile(gaps, 0.95),
        "p99_ms": percentile(gaps, 0.99),
        "worst_ms": max(gaps) / 1000,
        "over_33ms": sum(gap > 33_333 for gap in gaps),
    }


def markers(path: Path, frames: list[Row]) -> dict[str, object] | None:
    # The readback is ordered after the window's color pass. Its timestamp
    # measures completion cadence, never shader duration or display latency.
    log = path / "run.log"
    if not log.exists():
        return None
    text = log.read_text()
    finished = {
        int(i): int(t)
        for i, t in re.findall(
            r"xrack_metal event=gpu_marker frame=(\d+) start_us=\d+ end_us=(\d+)",
            text,
        )
    }
    if not finished:
        return None
    ids = [row["frame"] for row in frames]
    if any(i not in finished for i in ids):
        raise ValueError("partial GPU marker trace")
    return intervals([finished[i] for i in ids])


def drive(
    path: Path, render: list[Row], samples: list[Row], trim: float
) -> dict[str, object]:
    """Check every simulation and upload, even beyond the native frame ring."""
    if not render or len(render) != min(4096, len(samples)):
        raise ValueError("missing native frame records")
    first = len(samples) - len(render)
    if any(r["frame"] != first + i + 1 or not r["draws"] for i, r in enumerate(render)):
        raise ValueError("native draws skipped or out of order")
    start = round(trim * 1e6)
    end = samples[-1]["at_us"] - start
    kept = [i for i, s in enumerate(samples) if start <= s["at_us"] < end]
    if trim < 0 or len(kept) < 2:
        raise ValueError("invalid interval")
    commits: list[dict[str, int | float]] = []
    pending: list[int] = []
    residents = samples[0]["visible_slots"]
    for i, s in enumerate(samples):
        if (
            s["draws"] != i
            or s["visible_slots"] != residents
            or (i and s["tick"] != samples[i - 1]["tick"] + s["steps"])
        ):
            raise ValueError(f"skipped draw, residency or clock reset at {i + 1}")
        if s["tick"] and s["bodies"] != (130 if residents == 113126 else 10):
            raise ValueError("lost physical body")
        if s["applied"]:
            if i <= kept[0] or i + 2 > kept[-1]:
                raise ValueError("edge trimming would exclude a road crossing")
            pending.append(i)
        if s["district"] == len(commits):
            continue
        if (
            s["district"] != len(commits) + 1
            or not pending
            or sum(samples[j]["applied"] for j in pending) != 21706
        ):
            raise ValueError("incomplete section exchange")
        # GPU counters sampled in callback j+1 describe the draw of j.
        amounts = [samples[j + 1]["prior_static_bytes"] for j in pending]
        if any(n <= 0 or n % 80 for n in amounts):
            raise ValueError("missing or misaligned GPU actor upload")
        if not any(samples[j]["reconciled"] for j in pending) and any(
            samples[j]["applied"] * 80 != n for j, n in zip(pending, amounts)
        ):
            raise ValueError("incremental uploads included unrelated slots")
        commit: dict[str, int | float] = {
            "first": pending[0] + 1,
            "last": i + 1,
            "pages_frames": len(pending),
            "static_bytes": sum(amounts),
            "peak_bytes": max(amounts),
            "rebuilds": sum(samples[j]["reconciled"] for j in pending),
            "callback_max_ms": max(samples[j]["callback_us"] for j in pending) / 1000,
            "owner_ms": sum(
                samples[j]["switch_us"]
                + samples[j]["extract_us"] * samples[j]["reconciled"]
                for j in pending
            )
            / 1000,
            "load_observed_ms": s["prepare_us"] / 1000,
        }
        if pending[0] > first:
            commit["submit_gap_ms"] = (
                max(
                    render[j - first]["at_us"] - render[j - first - 1]["at_us"]
                    for j in range(pending[0], i + 3)
                )
                / 1000
            )
        commits.append(commit)
        pending = []
    if (
        pending
        or not commits
        or samples[-1]["center"] != 1
        or samples[-1]["position_mm"] != samples[0]["position_mm"]
    ):
        raise ValueError("incomplete return trip")
    frames = [render[i - first] for i in kept if i >= first]
    if len(frames) < 2:
        raise ValueError("no retained window interval")
    times = [f["presented_us"] for f in frames if "presented_us" in f]
    displayed = sorted(set(times))
    return {
        "drive_frames": len(samples),
        "duration_s": samples[-1]["at_us"] / 1e6,
        "resident_slots": residents,
        "tick": samples[-1]["tick"],
        "dropped_simulation_ms": sum(s["dropped_us"] for s in samples) / 1000,
        "waiting_frames": samples[-1]["waiting_frames"],
        "first_profile_frame": frames[0]["frame"],
        "retained_window_frames": len(frames),
        "surface": sorted({(r["width"], r["height"]) for r in frames}),
        "raster": sorted(
            {(r["raster_width"], r["raster_height"], r["samples"]) for r in frames}
        ),
        "submit": intervals([r["at_us"] for r in frames]),
        "gpu_completion": markers(path, frames),
        "display": intervals(displayed)
        if len(times) == len(frames) and len(displayed) > 1
        else None,
        "callbacks": intervals([samples[i]["at_us"] for i in kept]),
        "actor_bytes": sum(s["prior_actor_bytes"] for s in samples),
        "static_bytes": sum(s["static_bytes"] for s in commits),
        "peak_static_bytes": max(s["peak_bytes"] for s in commits),
        "visible_median": median(samples[i]["visible"] for i in kept),
        "inspected_max": max(s["inspected"] for s in samples),
        "gpu_buffers": sorted({s["buffer_bytes"] for s in samples}),
        "crossings": commits,
    }


def grid(
    path: Path, render: list[Row], samples: list[Row], trim: float
) -> dict[str, object]:
    """Join the complete two-source tour to counters sampled one draw later."""
    if len(render) != len(samples) or len(samples) < 4:
        raise ValueError("incomplete grid capture")
    if any(r["frame"] != i or not r["draws"] for i, r in enumerate(render, 1)):
        raise ValueError("missing grid render")
    if not any(max(s["source_dx"], s["source_dz"]) >= 9 for s in samples):
        raise ValueError("streaming sources never separated")
    if not any(s["rebase"] for s in samples):
        raise ValueError("no grid origin change")
    if (
        any(
            samples[0][k] != samples[-1][k]
            for k in ["near", "medium", "far", "instances", "shards"]
        )
        or samples[-1]["deferred"]
    ):
        raise ValueError("grid failed to return to initial residency")
    for i, s in enumerate(samples):
        if (
            s["rows"] > 5200
            or s["commits"] > 8
            or s["launched"] > 6
            or s["cache_bytes"] > 144 << 20
            or (i and s["tick"] < samples[i - 1]["tick"])
        ):
            raise ValueError(f"grid budget or clock violation at {i + 1}")
    start = round(trim * 1e6)
    end = samples[-1]["at_us"] - start
    ids = [i for i, s in enumerate(samples[:-1]) if start <= s["at_us"] < end]
    if (
        trim < 0
        or len(ids) < 2
        or any(s["rebase"] for s in samples[: ids[0]] + samples[ids[-1] + 1 :])
    ):
        raise ValueError("invalid grid interval or omitted rebase")
    frames = [render[i] for i in ids]
    times = sorted({f["presented_us"] for f in frames if "presented_us" in f})
    complete = all("presented_us" in f for f in frames) and len(times) > 1
    # Bytes written through Queue or GPU scatter. The latter adds a u32 index.
    payload = [samples[i + 1]["prior_upload_bytes"] for i in ids]
    indices = [samples[i + 1].get("prior_index_bytes", 0) for i in ids]
    if any(n % 80 or b % 4 or b > n // 20 for n, b in zip(payload, indices)):
        raise ValueError("invalid actor or destination byte count")
    return {
        "frames": len(ids),
        "surface": sorted({(r["width"], r["height"]) for r in frames}),
        "raster": sorted(
            {(r["raster_width"], r["raster_height"], r["samples"]) for r in frames}
        ),
        "submit": intervals([r["at_us"] for r in frames]),
        "display": intervals(times) if complete else None,
        "gpu_completion": markers(path, frames),
        "peak_instances": max(s["instances"] for s in samples),
        "peak_shards": max(s["shards"] for s in samples),
        "peak_reserved_buffers": max(s["gpu_bytes"] for s in samples),
        "peak_cache": max(s["cache_bytes"] for s in samples),
        "rebases": sum(s["rebase"] for s in samples),
        "rebase_max_ms": max(s["grid_us"] for s in samples if s["rebase"]) / 1000,
        "grid_p99_ms": percentile([samples[i]["grid_us"] for i in ids], 0.99),
        "read_bytes": sum(samples[i]["read_bytes"] for i in ids),
        "upload_bytes": sum(payload) + sum(indices),
        "index_bytes": sum(indices),
        "peak_upload_bytes": max(n + b for n, b in zip(payload, indices)),
        "extra_rows": sum(
            max(0, n // 80 - samples[i]["rows"] - 2) for i, n in zip(ids, payload)
        ),
        "waiting_ms": sum(samples[i]["dt_us"] for i in ids if samples[i]["deferred"])
        / 1000,
        "peak_deferred": max(s["deferred"] for s in samples),
        "throttled_frames": sum(s["row_limit"] < 5200 for s in samples),
        "prefetched": sum(s.get("prefetched", 0) for s in samples),
        "dropped_ms": sum(s["dropped_us"] for s in samples) / 1000,
        "start_end_instances": [samples[0]["instances"], samples[-1]["instances"]],
    }


def summarize(path: Path, trim: float = 1.0) -> dict[str, object]:
    render = read(path)
    with (path / "city.csv").open() as f:
        samples: list[Row] = [
            {k: int(v) for k, v in row.items()} for row in csv.DictReader(f)
        ]
    if samples and "origin_x" in samples[0]:
        return grid(path, render, samples, trim)
    if samples and samples[0].get("center"):
        return drive(path, render, samples, trim)
    if not samples or len(render) != len(samples):
        raise ValueError("incomplete capture or frame recorder capacity exceeded")
    # Draw counters are sampled before the current callback's submission.
    for i, (frame, sample) in enumerate(zip(render, samples), 1):
        if frame["frame"] != i or sample["draws"] + 1 != i or not frame["draws"]:
            raise ValueError(f"mismatched viewport at frame {i}")
    start = round(trim * 1e6)
    end = samples[-1]["at_us"] - start
    kept = [i for i, row in enumerate(samples) if start <= row["at_us"] < end]
    if trim < 0 or len(kept) < 2:
        raise ValueError("invalid measurement interval")
    cuts = [i for i, row in enumerate(samples) if row["switch_us"]]
    if any(i <= kept[0] or i + 2 > kept[-1] for i in cuts):
        raise ValueError("edge trimming would exclude a district transition")
    if len(cuts) != samples[-1]["district"]:
        raise ValueError("missing district")
    steps = [samples[i] for i in kept]
    frames = [render[i] for i in kept]
    if any(row["visible_slots"] != 100_000 for row in steps):
        raise ValueError("missing residents")
    times = [f["presented_us"] for f in frames if "presented_us" in f]
    displayed = sorted(set(times))
    complete = len(times) == len(frames) and len(displayed) > 1
    switches: list[dict[str, float | int]] = []
    for i in cuts:
        item: dict[str, float | int] = {
            "frame": i + 1,
            "district": samples[i]["district"],
            "switch_ms": samples[i]["switch_us"] / 1000,
            "admit_ms": samples[i]["admit_us"] / 1000,
            "late_ms": samples[i]["late_us"] / 1000,
        }
        # Include both in-flight buffers so a stall cannot shift out of view.
        for name in ["at_us", "presented_us"] if complete else ["at_us"]:
            item["submit_gap_ms" if name == "at_us" else "display_gap_ms"] = (
                max(render[j][name] - render[j - 1][name] for j in range(i, i + 3))
                / 1000
            )
        switches.append(item)
    return {
        "frames": len(frames),
        "surface": sorted({(r["width"], r["height"]) for r in frames}),
        "raster": sorted(
            {(r["raster_width"], r["raster_height"], r["samples"]) for r in frames}
        ),
        "first_draw_ms": render[0]["draw_us"] / 1000,
        "submit": intervals([r["at_us"] for r in frames]),
        "gpu_completion": markers(path, frames),
        "presentation_samples": len(times),
        "display": intervals(displayed) if complete else None,
        "switches": switches,
        "dropped_simulation_ms": sum(s["dropped_us"] for s in steps) / 1000,
        "simulation_tick_p95_ms": percentile(
            [s["simulation_us"] for s in steps if s["steps"] == 1], 0.95
        ),
        "extract_p95_ms": percentile([s["extract_us"] for s in steps], 0.95),
        "inspected_max": max(s["inspected"] for s in steps),
        "visible_median": median(s["visible"] for s in steps),
        "gpu_buffers": sorted({s["buffer_bytes"] for s in steps}),
    }


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("directories", nargs="+", type=Path)
    parser.add_argument("--trim", type=float, default=1.0)
    options = parser.parse_args()
    result = {str(p): summarize(p, options.trim) for p in options.directories}
    print(json.dumps(result, indent=2))


if __name__ == "__main__":
    main()
