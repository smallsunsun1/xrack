"""Cross-frame GPU timestamps are comparable only for complete neighbours."""

import unittest
import tempfile
from pathlib import Path
from gpu_pipeline import analyze, PHASES, phase_breakdown

HEADER = "frame,renderer_frame,domain,pass,start_ns,end_ns,truncated"
BASE = 1 << 60


class Timeline(unittest.TestCase):
    def setUp(self) -> None:
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.path = Path(temp.name) / "window.gpu.csv"

    def test_exact_ticks_and_union(self) -> None:
        self.path.write_text(
            f"{HEADER},origin_ticks,tick_ns\n"
            f"1,21,scene,depth,0,12,0,{BASE},2\n"
            f"1,21,scene,depth,8,14,0,{BASE},2\n"
            f"1,21,ui,overlay,16,24,0,{BASE},2\n"
            f"2,22,scene,color,0,10,0,{BASE + 5},2\n"
            f"3,23,scene,color,0,10,0,{BASE + 16},2\n"
        )
        data = analyze(self.path)
        self.assertEqual(data["overlapping_pairs"], 1)
        self.assertEqual(data["start_interval"]["p50_ms"], 16 / 1e6)
        self.assertEqual(data["adjacent_overlap"]["p99_ms"], 8 / 1e6)
        self.assertEqual(data["uncovered_gap"]["p99_ms"], 12 / 1e6)
        self.assertEqual(data["passes"]["scene/depth"]["p50_ms"], 14 / 1e6)
        self.assertEqual(analyze(self.path, 2, 3)["overlapping_pairs"], 0)

    def test_never_bridge_dropped_truncated_or_reset_queries(self) -> None:
        self.path.write_text(
            f"{HEADER},origin_ticks,tick_ns\n"
            "1,1,scene,A,0,5,0,100,1\n"
            "3,3,scene,A,0,5,0,120,1\n"
            "4,4,scene,A,0,5,1,130,1\n"
            "5,5,scene,A,0,5,0,140,1\n"
            "6,6,scene,A,0,5,0,50,1\n"
            "7,7,scene,A,0,5,0,60,2\n"
            "8,8,scene,A,0,5,0,70,2\n"
            "8,8,ui,B,1,6,0,75,2\n"
        )
        data = analyze(self.path)
        self.assertEqual(data["discarded"], 2)
        self.assertEqual(data["start_interval"], {"samples": 0})

    def test_host_overlap_counts_only_retained_rows(self) -> None:
        self.path.write_text(f"{HEADER}\n1,1,scene,A,0,5,0\n4,4,scene,A,0,5,0\n")
        render = self.path.with_suffix(".render.csv")
        render.write_text(
            "frame,gate_us,drawable_us,prepare_ahead,deferred,prefetched\n"
            "3,100,,1,1,0\n4,0,55,0,0,1\n5,40,21,1,1,0\n"
        )
        data = analyze(self.path, last=4, render=render)["host"]
        self.assertEqual(data["frames"], 2)
        self.assertEqual(data["matched_gpu_samples"], 1)
        self.assertEqual(data["deferred"], 1)
        self.assertNotIn("drawable_wakeups", data)
        self.assertEqual(data["timing"]["drawable"]["samples"], 1)
        self.assertEqual(data["timing"]["gate"]["p50_ms"], 0.05)

    def test_async_drawable_delay_is_distinct_from_acquire(self) -> None:
        self.path.write_text(f"{HEADER}\n1,1,scene,A,0,5,0\n2,2,scene,A,0,5,0\n")
        render = self.path.with_suffix(".render.csv")
        render.write_text(
            "frame,acquire_us,drawable_wait_us,prefetched\n1,2,2500,1\n2,18,0,1\n"
        )
        host = analyze(self.path, render=render)["host"]
        self.assertEqual(host["timing"]["acquire"]["p50_ms"], 0.01)
        self.assertEqual(host["timing"]["drawable_wait"]["p50_ms"], 1.25)
        self.assertEqual(host["drawable_wakeups"]["samples"], 1)
        self.assertEqual(host["drawable_wakeups"]["p50_ms"], 2.5)

    def test_submission_intervals_ignore_delivery_order_and_gaps(self) -> None:
        self.path.write_text(f"{HEADER}\n1,1,scene,A,0,5,0\n")
        stream = self.path.with_suffix(".stream.csv")
        events = (
            "kind,frame,time_us,prepare_us,acquire_us,draw_us,gate_us\n"
            "submit,1,100,1,2,3,4\npresent,2,888888\n"
            "submit,2,137,12,2,10,3\nsubmit,4,1024,1,2,3,4\n"
        )
        stream.write_text(events + "lost,1,0\n")
        result = analyze(self.path, stream_file=stream)["submissions"]
        self.assertEqual(result["missing_submissions"], 1)
        self.assertEqual(result["lost_events"], 1)
        self.assertEqual(result["interval"]["samples"], 1)
        self.assertEqual(result["slowest"][0]["remainder_us"], 10)
        stream.write_text(events)
        with self.assertRaises(ValueError):
            analyze(self.path, stream_file=stream)

    def test_exclusive_intervals_skip_missing_frames_and_verify_rounding(self) -> None:
        import csv

        with self.path.open("w", newline="") as out:
            w = csv.writer(out)
            w.writerow(
                ["frame", "time_us"]
                + [k + s for s in ("_ns", "_cpu_ns") for k in PHASES]
            )
            for n, t, ns in [
                (1, 50, 50000),
                (2, 65, 14985),
                (4, 100, 10000),
                (5, 113, 13020),
            ]:
                w.writerow([n, t, ns] + [0] * (len(PHASES) - 1) + [""] * len(PHASES))
        result = phase_breakdown(self.path)
        self.assertEqual(result["intervals"], 2)
        self.assertEqual(result["missing_submissions"], 1)
        self.assertEqual(result["max_rounding_ns"], 20)
        self.assertEqual(result["cpu"], {})
        self.assertEqual(result["slowest"][0]["frame"], 2)
        self.path.write_text(self.path.read_text().replace("14985", "9999"))
        with self.assertRaises(ValueError):
            phase_breakdown(self.path)

    def test_legacy_relative_timestamps_have_no_cross_frame_origin(self) -> None:
        self.path.write_text(f"{HEADER}\n1,1,scene,A,0,5,0\n2,2,scene,A,0,5,0\n")
        data = analyze(self.path)
        self.assertEqual(data["covered"]["samples"], 2)
        self.assertEqual(data["adjacent_overlap"], {"samples": 0})


if __name__ == "__main__":
    unittest.main()
