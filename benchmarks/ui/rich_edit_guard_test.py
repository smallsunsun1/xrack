"""Exercise the performance gate without a GPU or a peer SDK."""

import copy
import unittest

import rich_edit_guard as guard


def capture(timing="requested"):
    plan = {
        "runs": [0, 1, 2],
        "cases": {"grid:48": ["xrack"]},
        "gpu_passes": timing != "off",
        "frames": 19,
        "warmup": 1,
    }
    data = []
    for i in plan["runs"]:
        frames = []
        for op in guard.OPS:
            for tick in range(1 if op == "load" else 20):
                warm = tick == 0 and op != "load"
                delay = 100 if warm else 1
                frame = {
                    "serial": len(frames) + 1,
                    "op": op,
                    "warm": warm,
                    "tick": tick,
                    "submitted": True,
                    "total": delay + 1,
                    "change": 0.1,
                    "prepare": 0.2,
                    "submit": 0.7,
                    "wait": delay,
                }
                if timing == "requested":
                    frame.update(gpu_busy=0.12, gpu_span=0.32, gpu_passes=2)
                frames.append(frame)
        data.append(
            {
                "name": "xrack",
                "gpuTiming": timing,
                "engine": "XRack",
                "gpu": "adapter",
                "driver": [1, 2, "d", "driver"],
                "api": "Dx12",
                "ink": {"enabled": True},
                "run": i,
                "case": "grid:48",
                "frames": frames,
                "memory_metric": "private",
                "geometry": {"rows": 10, "height": 240, "utf16": 200},
                "binary_sha256": "a" * 64,
                "source_sha256": "c" * 64,
                "memory": dict(
                    zip(guard.BARRIERS, [2**20, 3 * 2**20, 6 * 2**20, 2**20, 4 * 2**20])
                ),
                "process_cpu_seconds": dict(
                    zip(guard.BARRIERS, [1, 1.1, 1.2, 1.25, 1.29])
                ),
            }
        )
    return plan, data


class TestGuard(unittest.TestCase):
    def test_uses_separate_clocks_excludes_warm_frames_and_accounts_for_all_rotations(
        self,
    ):
        summary = guard.summarize(*capture(), require_gpu=True)
        metrics = summary["cases"]["grid:48"]["median"]
        self.assertEqual(metrics["memory_growth_mib"], 5)
        self.assertEqual(metrics["memory_mib"], 6)
        self.assertEqual(metrics["scroll.frame_ms.p95"], 2)
        self.assertEqual(metrics["scroll.host_ms.p50"], 1)
        self.assertEqual(metrics["scroll.gpu_busy_ms.p95"], 0.12)
        self.assertAlmostEqual(metrics["scroll.process_cpu_ms"], 2.5)
        self.assertEqual(guard.compare(summary, summary), [])

    def test_regression_needs_an_absolute_and_relative_excess(self):
        plan, rows = capture()
        old = guard.summarize(plan, rows)
        for row in rows[:2]:
            row["memory"]["loaded"] *= 10
            row["process_cpu_seconds"]["complete"] += 1
            row["frames"][-1].update(wait=7, total=8, gpu_busy=0.31)
        new = guard.summarize(plan, rows)
        failed = {f["metric"] for f in guard.compare(new, old)}
        self.assertTrue(
            {
                "width.frame_ms.p95",
                "width.gpu_busy_ms.p95",
                "width.process_cpu_ms",
                "memory_growth_mib",
            }
            <= failed
        )
        self.assertNotIn("width.frame_ms.p50", failed)
        self.assertEqual(guard.compare(new, old, percent=10000), [])
        self.assertEqual(
            guard.compare(new, old, floor_ms=100, cpu_ms=100, floor_mib=100), []
        )

    def test_reject_partial_or_noncomparable_trials(self):
        plan, rows = capture()
        for field, value in (
            ("api", "Vulkan"),
            ("run", 0),
            ("binary_sha256", "e" * 64),
            ("gpu", "b"),
            ("memory_metric", "rss"),
        ):
            changed = copy.deepcopy(rows)
            changed[-1][field] = value
            with self.subTest(field=field), self.assertRaises(ValueError):
                guard.summarize(plan, changed)
        with self.assertRaises(ValueError):
            guard.summarize(plan, rows[:-1])
        old = guard.summarize(plan, copy.deepcopy(rows))
        for row in rows:
            row["geometry"]["height"] += 1
        with self.assertRaises(ValueError):
            guard.compare(guard.summarize(plan, rows), old)
        with self.assertRaises(ValueError):
            guard.compare(old, old, percent=float("nan"))

    def test_corrupt_frames_and_missing_timestamps_fail_closed(self):
        for key, value in (
            ("serial", 0),
            ("warm", True),
            ("total", float("inf")),
            ("submitted", False),
            ("gpu_busy", 0),
            ("gpu_span", 0.1),
            ("gpu_busy", None),
            ("prepare", 0),
        ):
            plan, rows = capture()
            rows[0]["frames"][-1][key] = value
            with self.subTest(key=key, value=value), self.assertRaises(ValueError):
                guard.summarize(plan, rows)
        plan, rows = capture()
        rows[1]["frames"].pop()
        with self.assertRaises(ValueError):
            guard.summarize(plan, rows)

    def test_frame_budget_catches_repeated_single_frame_stalls(self):
        plan, rows = capture()
        for index in (0, 1):
            rows[index]["frames"][-1].update(wait=40, total=41)
            summary = guard.summarize(plan, rows)
            over = guard.frame_budget(summary, 16.67)
            self.assertEqual(len(over), index)
        self.assertEqual(over[0]["metric"], "width.frame_ms.worst")
        self.assertEqual(over[0]["runs"], [0, 1])
        self.assertEqual(guard.frame_budget(summary, 41.0), [])
        for invalid in (-1, 0, float("nan"), float("inf")):
            with self.assertRaises(ValueError):
                guard.frame_budget(summary, invalid)

    def test_paired_comparison_checks_both_workers_and_rotations(self):
        plan, rows = capture()
        with self.assertRaises(ValueError):
            guard.summarize(plan, rows, worker="before")
        plan["cases"]["grid:48"].append("before")
        pairs = []
        for row in rows:
            old = copy.deepcopy(row)
            old.update(name="before", binary_sha256="b" * 64)
            pairs.extend([old, row] if row["run"] % 2 else [row, old])
        new = guard.summarize(plan, pairs)
        old = guard.summarize(plan, pairs, worker="before")
        self.assertEqual(guard.compare(new, old), [])
        pairs[1]["frames"][-1].pop("gpu_busy")
        with self.assertRaises(ValueError):
            guard.summarize(plan, pairs, worker="before")

    def test_compact_uses_a_confirmed_second_worker_and_catches_latency_regressions(
        self,
    ):
        plan, rows = capture()
        plan["cases"]["grid:48"].append("compact")
        pairs = []
        for row in rows:
            row["memoryHint"] = "performance"
            compact = copy.deepcopy(row)
            compact.update(name="compact", memoryHint="compact")
            compact["memory"] = {phase: v // 2 for phase, v in row["memory"].items()}
            compact["frames"][-1].update(wait=9, total=10)
            pairs.extend([compact, row] if row["run"] % 2 else [row, compact])
        normal = guard.summarize(plan, pairs)
        compact = guard.summarize(plan, pairs, worker="compact")
        self.assertEqual(compact["cases"]["grid:48"]["median"]["memory_mib"], 3)
        self.assertEqual(
            [x["metric"] for x in guard.compare(compact, normal)],
            ["width.frame_ms.p95"],
        )
        pairs[1]["memoryHint"] = "performance"
        with self.assertRaises(ValueError):
            guard.summarize(plan, pairs, worker="compact")

    def test_unsupported_is_never_zero(self):
        for timing in ("off", "unsupported"):
            summary = guard.summarize(*capture(timing))
            self.assertNotIn(
                "edit.gpu_busy_ms.p95", summary["cases"]["grid:48"]["median"]
            )
            with self.assertRaises(ValueError):
                guard.summarize(*capture(timing), require_gpu=True)
            with self.assertRaises(ValueError):
                guard.compare(summary, guard.summarize(*capture()))


if __name__ == "__main__":
    unittest.main()
