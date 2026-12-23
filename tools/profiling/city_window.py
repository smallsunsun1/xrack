"""Match a city simulation step to its native submission and (if available) presentation."""

from __future__ import annotations

import argparse
import csv
import json
import re
from pathlib import Path
from statistics import median

from window_presentations import (
    STAGES,
    Row,
    encoding_details,
    gpu_passes,
    gpu_timeline,
    percentile,
    read,
)


def intervals(times: list[int]) -> dict[str, float | int | None]:
    if len(times) < 2 or times[-1] <= times[0]:
        raise ValueError("insufficient timing coverage")
    gaps = [b - a for a, b in zip(times, times[1:])]
    if min(gaps) < 0:
        raise ValueError("out-of-order frames")
    # Metal stamps are integer microseconds. Keep the old strict count
    # but account for the last fractional microsecond in the deadline test.
    late = [gap for gap in gaps if gap > 16667]
    longest = length = 0
    start: int | None = None
    for index, gap in enumerate(gaps, 1):
        length = length + 1 if gap > 16667 else 0
        if length > longest:
            longest = length
            start = index - length + 1
    return {
        "samples": len(gaps),
        "missed_deadlines": len(late),
        "longest_miss_run": longest,
        "first_miss_offset_of_longest_run": start,
        "worst_frame_offset": 1 + gaps.index(max(gaps)),
        "hz": len(gaps) * 1e6 / (times[-1] - times[0]),
        "p50_ms": median(gaps) / 1000,
        "p95_ms": percentile(gaps, 0.95),
        "p99_ms": percentile(gaps, 0.99),
        "worst_ms": max(gaps) / 1000,
        "over_60hz": sum(gap * 60 > 1_000_000 for gap in gaps),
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


def completion_clock(path: Path) -> dict[int, int]:
    log = path / "run.log"
    if not log.is_file():
        return {}
    text = log.read_text()
    offsets = {
        int(frame): int(host) - int(media)
        for frame, media, host in re.findall(
            r"xrack_metal event=submit frame=(\d+) time_us=\d+ media_us=(\d+) profile_us=(\d+)",
            text,
        )
    }
    if not offsets:
        return {}
    return {
        int(frame): int(end) + offsets[int(frame)]
        for frame, end in re.findall(
            r"xrack_metal event=gpu_marker frame=(\d+) start_us=\d+ end_us=(\d+)", text
        )
        if int(frame) in offsets
    }


def frame_context(frame: int, sample: Row, render: Row | None) -> dict[str, object]:
    """Join a fixed-step callback to its native frame without guessing a missing CPU clock."""
    data: dict[str, object] = {"frame": frame}
    for key in (
        "tick",
        "steps",
        "district",
        "center",
        "applied",
        "terrain_tiles",
        "prior_actor_bytes",
        "prior_static_bytes",
    ):
        if key in sample:
            data[key] = sample[key]
    for key in ("simulation_us", "extract_us", "admit_us", "switch_us", "callback_us"):
        if key in sample:
            data[key[:-3] + "_ms"] = sample[key] / 1000
    data["render_recorded"] = render is not None
    if render is not None:
        for key in (
            "gate_us",
            "input_defer_us",
            "input_overshoot_us",
            "acquire_us",
            "drawable_us",
            "drawable_wait_us",
            "prepare_us",
            "draw_us",
        ):
            if key in render:
                data[key[:-3] + "_ms"] = render[key] / 1000
        if all(f"{s}_ns" in render for s in STAGES):
            timing = encoding_details(render)
            data["longest"] = timing["longest"]
            stages: dict[str, dict[str, float | None]] = {}
            for stage in STAGES:
                wall = render[stage + "_ns"]
                thread = render.get(stage + "_cpu_ns")
                stages[stage] = {
                    "wall_ms": wall / 1e6,
                    "thread_ms": None if thread is None else thread / 1e6,
                    "gap_ms": None if thread is None else max(0, wall - thread) / 1e6,
                }
            data["encoding"] = stages
    return data


def metal_clocks(text: str) -> tuple[dict[int, int], dict[int, int], dict[int, int]]:
    """Keep the three original clocks independent, using common frame IDs."""

    def stamps(pattern: str) -> dict[int, int]:
        rows: dict[int, int] = {}
        for key, value in re.findall(pattern, text):
            if int(key) in rows:
                raise ValueError(f"Duplicate Metal sample for frame {key}")
            rows[int(key)] = int(value)
        return rows

    display = stamps(r"xrack_metal event=presented frame=(\d+) time_us=(\d+)")
    completed = stamps(
        r"xrack_metal event=gpu_marker frame=(\d+) start_us=\d+ end_us=(\d+)"
    )
    offsets = {
        int(frame): int(profile) - int(media)
        for frame, media, profile in re.findall(
            r"xrack_metal event=submit frame=(\d+) time_us=\d+ media_us=(\d+) profile_us=(\d+)",
            text,
        )
    }

    return display, completed, offsets


def sampled_gpu(
    path: Path, selected: set[int]
) -> tuple[dict[int, Row], dict[str, object]]:
    """Match timestamps by submission ID, independently of the retained CPU ring."""
    timelines = list(path.glob("window-*.gpu.csv"))
    if not timelines:
        return {}, {}
    if len(timelines) != 1:
        raise ValueError("Expected a single GPU capture")
    gpu = timelines[0]
    rows = gpu_timeline(gpu, selected)
    metrics: dict[str, object] = {
        "recorded": len(rows),
        "unmeasured": len(selected) - len(rows),
    }
    for key in ("span_ns", "covered_ns", "scene_ns", "ui_ns", "overlap_ns"):
        times = sorted(row[key] for row in rows.values() if key in row)
        if times:
            metrics[key[:-3]] = {
                "samples": len(times),
                "p50_ms": median(times) / 1e6,
                "p95_ms": times[(95 * len(times) - 1) // 100] / 1e6,
                "max_ms": times[-1] / 1e6,
            }
    passes = gpu.with_name(gpu.name.removesuffix(".gpu.csv") + ".passes.csv")
    if passes.exists():
        metrics["viewport"] = gpu_passes(passes, selected)
    return rows, metrics


def route_clock(
    path: Path, kept: list[int], samples: list[Row], render: list[Row] | None = None
) -> dict[str, object] | None:
    """Use the raw Metal clock across the entire tour, beyond the CSV ring."""
    log = path / "run.log"
    if not log.exists():
        return None
    text = log.read_text()
    ids = [i + 1 for i in kept]
    retained = {row["frame"]: row for row in render or []}

    display, completed, offsets = metal_clocks(text)
    if not display and not completed:
        return None
    samples_gpu, work = sampled_gpu(path, set(ids))

    def measure(clock: dict[int, int]) -> dict[str, object]:
        times = [clock[key] for key in ids if key in clock]
        result: dict[str, object] = {
            "recorded": len(times),
            "missing": len(ids) - len(times),
        }
        if len(times) != len(ids):
            return result
        # The interval must use the original clock. Anchor conversions are
        # for input latency only and would add rounding noise between frames.
        cadence = intervals(times)
        result["cadence"] = cadence
        worst = 1 + max(range(len(times) - 1), key=lambda i: times[i + 1] - times[i])
        result["worst_frame"] = ids[worst]
        context = []
        for index in range(worst - 1, min(len(ids), worst + 2)):
            key = ids[index]
            row = frame_context(key, samples[key - 1], retained.get(key))
            if key in samples_gpu:
                row["gpu_work_ms"] = {
                    name[:-3]: ns / 1e6 for name, ns in samples_gpu[key].items()
                }
            row["interval_ms"] = (
                None if index == 0 else (times[index] - times[index - 1]) / 1000
            )
            context.append(row)
        result["worst_window"] = context
        result["repeated_timestamps"] = len(times) - len(set(times))
        if samples[0].get("input_hz") and all(key in offsets for key in ids):
            latencies = [
                clock[k] + offsets[k] - samples[k - 1]["camera_input_us"] for k in ids
            ]
            if min(latencies) < 0:
                raise ValueError("Metal event precedes its input")
            result["camera_p95_ms"] = percentile(latencies, 0.95)
        return result

    return {
        "first": ids[0],
        "last": ids[-1],
        "gpu": measure(completed),
        "display": measure(display),
        **({"gpu_work": work} if work else {}),
    }


def check_deadlines(sample: dict[str, object]) -> None:
    route = sample.get("route_clock")
    if sample.get("raster") != [(3840, 2160, 1)] or not isinstance(route, dict):
        raise ValueError("Expected a 3840x2160 driving route with Metal timestamps")
    for name in ("gpu", "display"):
        clock = route[name]
        if clock["missing"] or clock["repeated_timestamps"]:
            raise ValueError(f"Incomplete or repeated {name} timestamps")
        timing = clock["cadence"]
        if timing["missed_deadlines"] or timing["hz"] < 60:
            raise ValueError(
                f"{name} missed 60 Hz at frame {clock['worst_frame']}, worst interval {timing['worst_ms']} ms"
            )


def input_latency(
    path: Path, frames: list[Row], samples: list[Row]
) -> dict[str, object] | None:
    """Compare scripted camera timestamps with the same native frame's clock."""
    hz = samples[0].get("input_hz", 0)
    if not hz:
        return None
    submitted: list[int] = []
    presented: list[int] = []
    markers = completion_clock(path)
    completed: list[int] = []
    updates: list[int] = []
    for frame in frames:
        sample = samples[frame["frame"] - 1]
        start, event, sampled = (
            sample[k]
            for k in ("simulation_start_us", "camera_input_us", "camera_sample_us")
        )
        end = frame["at_us"]
        if (
            sample["input_hz"] != hz
            or not (start <= sampled <= end and event <= sampled)
            or (sampled - event - 1) * hz >= 1_000_000
        ):
            raise ValueError(
                f"Invalid simulation or camera clock at frame {frame['frame']}"
            )
        if frame["frame"] in markers:
            done = markers[frame["frame"]]
            if done < event:
                raise ValueError("Completion marker precedes camera input")
            completed.append(done - event)
        submitted.append(end - event)
        updates.append(end - start)
        if "presented_us" in frame:
            if frame["presented_us"] < event:
                raise ValueError("Presentation precedes its input")
            presented.append(frame["presented_us"] - event)
    return {
        "source": "synthetic_camera",
        "gpu_samples": len(completed),
        "input_to_gpu_p50_ms": percentile(completed, 0.5)
        if len(completed) == len(frames)
        else None,
        "input_to_gpu_p95_ms": percentile(completed, 0.95)
        if len(completed) == len(frames)
        else None,
        "hz": hz,
        "samples": len(submitted),
        "update_to_submit_p95_ms": percentile(updates, 0.95),
        "input_to_submit_p50_ms": percentile(submitted, 0.5),
        "input_to_submit_p95_ms": percentile(submitted, 0.95),
        "input_to_submit_p99_ms": percentile(submitted, 0.99),
        "input_to_display_p95_ms": percentile(presented, 0.95)
        if len(presented) == len(frames)
        else None,
    }


def input_wakes(frames: list[Row]) -> dict[str, object] | None:
    """Summarize intentional delays only, excluding ordinary GPU slot waits."""
    if not any(
        "input_defer_us" in row or "input_overshoot_us" in row for row in frames
    ):
        return None
    waits: list[int] = []
    late: list[int] = []
    for row in frames:
        requested = row.get("input_defer_us")
        overshoot = row.get("input_overshoot_us")
        if requested is None or overshoot is None or min(requested, overshoot) < 0:
            raise ValueError("Incomplete or negative input timing")
        if requested > 0:
            waits.append(requested)
            late.append(overshoot)
    return {
        "frames": len(frames),
        "deferred": len(waits),
        "requested_p50_ms": percentile(waits, 0.5),
        "overshoot_p95_ms": percentile(late, 0.95),
        "overshoot_max_ms": percentile(late, 1.0),
        "over_jitter_budget": sum(t > 1500 for t in late),
    }


def drive(
    path: Path, render: list[Row], samples: list[Row], trim: float
) -> dict[str, object]:
    """Check every simulation and upload, even beyond the native frame ring."""
    # Some window backends submit a final unchanged frame during close.
    # Require explicit confirmation that every batch completed the route.
    closing = bool(render) and render[-1]["frame"] == len(samples) + 1
    if closing:
        log = path / "run.log"
        if (
            not log.exists()
            or f"road_complete frames={len(samples)}"
            not in log.read_text().splitlines()
        ):
            raise ValueError("unconfirmed extra native frame")
    if not render or len(render) != min(4096, len(samples) + int(closing)):
        raise ValueError("missing native frame records")
    if closing:
        render = render[:-1]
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
    tiles = samples[0].get("terrain_tiles", 0)
    for i, s in enumerate(samples):
        if (
            s["draws"] != i
            or s["visible_slots"] != residents
            or (i and s["tick"] != samples[i - 1]["tick"] + s["steps"])
        ):
            raise ValueError(f"skipped draw, residency or clock reset at {i + 1}")
        if s.get("terrain_tiles", 0) != tiles:
            raise ValueError("Terrain residency changed along the route")
        if (
            s["tick"]
            and s["bodies"] != (130 if residents - tiles == 113126 else 10) + tiles
        ):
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
        "closing_frame": closing,
        "route_clock": route_clock(path, kept, samples, frames),
        "terrain_tiles": tiles,
        "presentation_samples": len(times),
        "camera": input_latency(path, frames, samples),
        "input_wakes": input_wakes(frames),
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


def geometry(
    path: Path, render: list[Row], samples: list[Row], trim: float
) -> dict[str, object]:
    """A geometry callback observes counters up to the preceding draw."""
    if not render or len(render) != len(samples):
        raise ValueError("incomplete geometry capture")
    for i, (s, f) in enumerate(zip(samples, render)):
        if (
            s["prior_draws"] != i
            or f["frame"] != i + 1
            or not f["draws"]
            or s["failures"]
        ):
            raise ValueError(f"incomplete geometry draw at {i + 1}")
        if not (
            0
            <= s.get("predicted_hits", 0)
            <= s.get("predicted_uploads", 0)
            <= s["uploads"]
            and 0
            <= s.get("predicted_read_hits", 0)
            <= s.get("predicted_reads", 0)
            <= s["reads"]
        ):
            raise ValueError("invalid prediction accounting")
        if s["resident_pages"] * 192 * 112 > s["cache_bytes"]:
            raise ValueError("physical geometry pool exceeded")
        depth = s.get("depth_builds", 0)
        hidden = s.get("hidden_clusters", 0)
        shadows = s.get("virtual_shadow_draws", 0)
        if (
            min(hidden, depth, shadows) < 0
            or hidden > s.get("cluster_nodes", 0)
            or (hidden and not depth)
        ):
            raise ValueError("invalid cluster occlusion feedback")
        if i and (
            depth < samples[i - 1].get("depth_builds", 0)
            or shadows < samples[i - 1].get("virtual_shadow_draws", 0)
        ):
            raise ValueError("cluster pass counters reset")
        if i:
            prev = samples[i - 1]
            n = s["uploads"] - prev["uploads"]
            b = s["upload_bytes"] - prev["upload_bytes"]
            if n < 0 or b < 0 or b % 336 or not n * 336 <= b <= n * 192 * 112:
                raise ValueError("inconsistent page or byte counters")
    start = round(trim * 1e6)
    end = samples[-1]["at_us"] - start
    ids = [i for i, r in enumerate(samples[:-1]) if start <= r["at_us"] < end]
    if trim < 0 or len(ids) < 2 or end <= 14_000_000 or start > 2_000_000:
        raise ValueError("missing part of the camera tour")
    frames = [render[i] for i in ids]
    # GPU visibility/LOD readbacks are asynchronous. These counts describe
    # successive sampled observations, not an exact camera-frame timestamp.
    seen = [samples[i + 1] for i in ids]
    streaming = bool(samples[-1]["cache_bytes"])
    if streaming and not (samples[-1]["uploads"] and samples[-1]["geometry_feedback"]):
        raise ValueError("no geometry transfers")
    if not streaming and any(s["uploads"] for s in samples):
        raise ValueError("unexpected geometry uploads")
    feedback = [s for s in seen if s["geometry_feedback"]]
    demand = sum(s.get("demanded_instances", 0) for s in feedback)
    fallback = sum(s["fallback_instances"] for s in feedback)
    if demand and fallback > demand:
        raise ValueError("invalid fallback count")
    clustered = any(s.get("cluster_nodes", 0) > 0 for s in seen)
    selected = sum(s.get("selected", 0) for s in seen)
    mixed = sum(s.get("mixed", 0) for s in seen)
    missing = sum(s.get("missing_splits", 0) for s in seen)
    # A tour may mix resident, whole-level and clustered batches. Only
    # visible clustered instances can contribute to the selected cut.
    cluster_demand = 0
    if clustered:
        for s in seen:
            visible = s.get("cluster_demand", s["demanded_instances"])
            cluster_demand += visible
            if (
                not 0 <= s["mixed"] <= visible <= s["demanded_instances"]
                or s["missing_splits"] > s["selected"]
                or s.get("max_shard_pages", 0) > s["resident_pages"]
                # Actor bounds are conservative. Every individual cluster
                # may still be culled. A mixed cut requires at least two
                # selected nodes per instance and must never be empty.
                or s["selected"] < 2 * s["mixed"]
                or (not s["selected"] and "cluster_demand" not in s)
                or s["selected"] > s["cluster_nodes"]
            ):
                raise ValueError("invalid cluster cut counters")
        if not cluster_demand or not selected:
            raise ValueError("missing cluster demand")
    ready = next(
        (
            s["at_us"] / 1000
            for s in samples
            if (s["resident_levels"] or s.get("selected", 0))
            and not s["fallback_instances"]
        ),
        None,
    )
    displayed = sorted({f["presented_us"] for f in frames if "presented_us" in f})
    complete = all("presented_us" in f for f in frames) and len(displayed) > 1
    return {
        "frames": len(ids),
        "raster": sorted(
            {(r["raster_width"], r["raster_height"], r["samples"]) for r in frames}
        ),
        "surface": sorted({(r["width"], r["height"]) for r in frames}),
        "submit": intervals([r["at_us"] for r in frames]),
        "display": intervals(displayed) if complete else None,
        "gpu_completion": markers(path, frames),
        "first_draw_ms": render[0]["draw_us"] / 1000,
        "clustered": clustered,
        "cluster_nodes": max(s.get("cluster_nodes", 0) for s in samples),
        "selected_per_frame": selected / len(seen),
        "empty_cluster_cut_samples": sum(
            bool(s.get("cluster_demand")) and not s["selected"] for s in seen
        ),
        "hidden_per_frame": sum(s.get("hidden_clusters", 0) for s in seen) / len(seen),
        "depth_builds": samples[-1].get("depth_builds", 0),
        "virtual_shadow_draws": samples[-1].get("virtual_shadow_draws", 0),
        "mixed_instance_pct": 100 * mixed / cluster_demand if cluster_demand else None,
        "unresolved_selected_pct": 100 * missing / selected
        if clustered and selected
        else None,
        "peak_shard_pages": max(s.get("max_shard_pages", 0) for s in samples),
        "predicted_reads": samples[-1].get("predicted_reads", 0),
        "predicted_read_hits": samples[-1].get("predicted_read_hits", 0),
        "predicted_uploads": samples[-1].get("predicted_uploads", 0),
        "predicted_hits": samples[-1].get("predicted_hits", 0),
        "fine_pages_read": samples[-1]["reads"],
        "fine_pages_uploaded": samples[-1]["uploads"],
        "fine_upload_bytes": samples[-1]["upload_bytes"],
        "pool_bytes": max(s["cache_bytes"] for s in samples),
        "evicted": samples[-1]["evicted"],
        "first_observed_ready_ms": ready,
        "fallback_sample_pct": 100 * fallback / demand if demand else None,
        "fallback_observations": sum(s["fallback_instances"] > 0 for s in seen),
        "peak_pages": max(s["resident_pages"] for s in seen),
        "peak_levels": max(s["resident_levels"] for s in seen),
        "sampled_triangles_mean": sum(s["prior_triangles"] for s in seen) / len(seen),
        "sampled_visible_mean": sum(s["prior_visible"] for s in seen) / len(seen),
    }


def summarize(path: Path, trim: float = 1.0) -> dict[str, object]:
    render = read(path)
    with (path / "city.csv").open() as f:
        samples: list[Row] = [
            {k: int(v) for k, v in row.items()} for row in csv.DictReader(f)
        ]
    if samples and "prior_triangles" in samples[0]:
        return geometry(path, render, samples, trim)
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


def write_html(path: Path, summary: dict[str, object], output: Path) -> None:
    """Publish a portable timeline, preserving missing or overwritten rows."""
    route = summary.get("route_clock")
    if not isinstance(route, dict):
        raise ValueError("An HTML timeline requires a native Metal route")
    first, last = int(route["first"]), int(route["last"])
    presented, finished, offsets = metal_clocks((path / "run.log").read_text())
    render = {row["frame"]: row for row in read(path)}
    rows: list[list[int | None]] = []

    def gap(table: dict[int, int], frame: int) -> int | None:
        if frame == first or frame not in table or frame - 1 not in table:
            return None
        return table[frame] - table[frame - 1]

    with (path / "city.csv").open(newline="", encoding="utf-8") as file:
        for frame, sample in enumerate(csv.DictReader(file), 1):
            if not first <= frame <= last:
                continue
            view = render.get(frame, {})
            latency = None
            if (
                frame in presented
                and frame in offsets
                and int(sample.get("input_hz", "0"))
            ):
                latency = (
                    presented[frame] + offsets[frame] - int(sample["camera_input_us"])
                )
                if latency < 0:
                    raise ValueError("Presentation precedes camera input")
            rows.append(
                [
                    frame,
                    gap(presented, frame),
                    gap(finished, frame),
                    latency,
                    int(sample["tick"]),
                    int(sample["district"]),
                    int(sample["applied"]),
                    int(sample["simulation_us"]),
                    int(sample["extract_us"]),
                    int(sample["switch_us"]),
                    view.get("drawable_wait_us"),
                    view.get("draw_us"),
                    view.get("gate_us"),
                    int(sample["translated"]) if sample.get("translated") else None,
                ]
            )
    if len(rows) != last - first + 1 or len(rows) < 2:
        raise ValueError("Incomplete city samples")
    measured, _ = sampled_gpu(path, set(range(first, last + 1)))
    payload = json.dumps(
        {
            "route": route,
            "samples": measured,
            "rows": rows,
            "surface": summary.get("surface"),
            "raster": summary.get("raster"),
        },
        separators=(",", ":"),
        allow_nan=False,
    ).replace("<", "\\u003c")
    template = Path(__file__).with_name("city_window.html").read_text(encoding="utf-8")
    if template.count("__ROUTE_JSON__") != 1:
        raise ValueError("Invalid timeline template")
    with output.open("x", encoding="utf-8") as file:
        file.write(template.replace("__ROUTE_JSON__", payload))


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("directories", nargs="+", type=Path)
    parser.add_argument("--trim", type=float, default=1.0)
    parser.add_argument(
        "--html", type=Path, help="Write a new standalone report for one native route"
    )
    parser.add_argument(
        "--require-display",
        action="store_true",
        help="Fail if any capture lacks complete presentation timestamps.",
    )
    parser.add_argument(
        "--require-4k60",
        action="store_true",
        help="Require 4K raster, complete GPU and display traces, and 60 Hz deadlines throughout the trimmed driving route.",
    )
    options = parser.parse_args()
    if options.html is not None and len(options.directories) != 1:
        parser.error("--html accepts one route directory")
    result = {str(p): summarize(p, options.trim) for p in options.directories}
    if options.html is not None:
        write_html(options.directories[0], next(iter(result.values())), options.html)
    print(json.dumps(result, indent=2))
    if options.require_4k60:
        for sample in result.values():
            try:
                check_deadlines(sample)
            except ValueError as error:
                raise SystemExit(str(error)) from error

    def has_display(sample: dict[str, object]) -> bool:
        route = sample.get("route_clock")
        if isinstance(route, dict):
            return (
                "cadence" in route["display"]
                and not route["display"]["repeated_timestamps"]
            )
        return bool(sample.get("display"))

    if options.require_display and not all(
        has_display(sample) for sample in result.values()
    ):
        raise SystemExit(
            "No complete display trace. Check that the display is unlocked and the window is visible."
        )


if __name__ == "__main__":
    main()
