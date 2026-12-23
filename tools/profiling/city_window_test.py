"""Backend-independent checks for the native camera and GPU timeline join."""

from __future__ import annotations

import tempfile
import unittest
import json
from pathlib import Path

from city_window import (
    check_deadlines,
    input_latency,
    input_wakes,
    intervals,
    route_clock,
    sampled_gpu,
    write_html,
)


class WindowClock(unittest.TestCase):
    def test_quantized_frame_intervals_do_not_split_late_runs_incorrectly(self) -> None:
        sample = intervals([0, 16667, 33667, 51667, 67667, 87667])
        self.assertEqual(sample["longest_miss_run"], 2)
        self.assertEqual(sample["first_miss_offset_of_longest_run"], 2)
        self.assertIsNone(
            intervals([0, 16667, 33333])["first_miss_offset_of_longest_run"]
        )

    def test_overlapping_passes_use_submission_order_and_preserve_missing_samples(
        self,
    ) -> None:
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            (root / "window-test.gpu.csv").write_text(
                "frame,renderer_frame,domain,pass,start_ns,end_ns,truncated\n"
                "7,8,scene,viewport,3000000,11000000,0\n"
                "7,8,scene,shadow,1000000,5000000,0\n"
                "7,8,ui,compose,10000000,12000000,0\n"
                "8,9,scene,broken,0,10000000,1\n"
                "99,100,scene,irrelevant,0,100,0\n"
            )
            (root / "window-test.passes.csv").write_text(
                "frame,pass,span_ns,gpu_ns,truncated\n"
                "7,shadow,10000000,4000000,0\n"
                "7,viewport,10000000,8000000,0\n"
            )
            observed, report = sampled_gpu(root, {6, 7, 8})
            self.assertEqual(list(observed), [7])
            self.assertEqual(observed[7]["covered_ns"], 11000000)
            self.assertEqual(report["recorded"], 1)
            self.assertEqual(report["unmeasured"], 2)
            self.assertEqual(report["overlap"]["p95_ms"], 1.0)
            self.assertEqual(report["viewport"]["viewport_span"]["p95_ms"], 10.0)
            self.assertEqual(report["scene"]["p50_ms"], 10.0)

    def test_report_keeps_unmeasured_intervals_and_cpu_rows_empty(self) -> None:
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            (root / "run.log").write_text(
                "xrack_metal event=presented frame=1 time_us=100\n"
                "xrack_metal event=presented frame=2 time_us=25100\n"
                "xrack_metal event=gpu_marker frame=2 start_us=8 end_us=12000\n"
                "xrack_metal event=gpu_marker frame=3 start_us=12 end_us=26100\n"
            )
            (root / "city.csv").write_text(
                "tick,district,applied,simulation_us,extract_us,switch_us,translated\n"
                "0,1,0,0,1,0,0\n1,1,3,2,5,100,40\n2,2,0,1,4,0,18\n"
            )
            (root / "window-test.render.csv").write_text("frame,draw_us\n3,74\n")
            (root / "window-test.timeline.csv").write_text("frame,kind,start_us\n")
            summary = route_clock(root, [0, 1, 2], [{}, {}, {}])
            report = root / "report.html"
            write_html(root, {"route_clock": summary}, report)
            data = (
                report.read_text().split('id="capture">', 1)[1].split("</script>", 1)[0]
            )
            sample = json.loads(data)["rows"]
            self.assertEqual(sample[1][:4], [2, 25000, None, None])
            self.assertEqual(sample[2][1:3], [None, 14100])
            self.assertEqual(sample[1][11:], [None, None, 40])
            self.assertEqual(sample[2][11], 74)
            with self.assertRaises(FileExistsError):
                write_html(root, {"route_clock": summary}, report)

    def test_only_intentional_waits_contribute_to_wake_percentiles(self) -> None:
        self.assertIsNone(input_wakes([{"gate_us": 15000}]))
        with self.assertRaises(ValueError):
            input_wakes([{"input_defer_us": 1}])
        sample = input_wakes(
            [
                {"input_defer_us": 0, "input_overshoot_us": 0, "gate_us": 15000},
                {"input_defer_us": 1300, "input_overshoot_us": 2200},
                {"input_defer_us": 2000, "input_overshoot_us": 10},
            ]
        )
        assert sample
        self.assertEqual(sample["deferred"], 2)
        self.assertEqual(sample["over_jitter_budget"], 1)
        self.assertEqual(sample["overshoot_p95_ms"], 2.2)
        self.assertEqual(sample["requested_p50_ms"], 1.3)

    def test_partial_markers_and_unavailable_display_are_not_zero(self) -> None:
        with tempfile.TemporaryDirectory() as d:
            path = Path(d)
            frames = [{"frame": 1, "at_us": 110}, {"frame": 2, "at_us": 230}]
            samples = [
                {
                    "simulation_start_us": 60,
                    "camera_input_us": 40,
                    "camera_sample_us": 90,
                    "input_hz": 120,
                },
                {
                    "simulation_start_us": 170,
                    "camera_input_us": 150,
                    "camera_sample_us": 180,
                    "input_hz": 120,
                },
            ]
            log = path / "run.log"
            log.write_text(
                "xrack_metal event=submit frame=1 time_us=10100 media_us=10000 profile_us=100\nxrack_metal event=gpu_marker frame=1 start_us=10090 end_us=10120\n"
            )
            summary = input_latency(path, frames, samples)
            assert summary is not None
            self.assertEqual(summary["gpu_samples"], 1)
            self.assertIsNone(summary["input_to_gpu_p95_ms"])
            self.assertIsNone(summary["input_to_display_p95_ms"])
            with log.open("a") as writer:
                writer.write(
                    "xrack_metal event=submit frame=2 time_us=10200 media_us=10100 profile_us=200\nxrack_metal event=gpu_marker frame=2 start_us=10230 end_us=10300\n"
                )
            frames[0]["presented_us"] = 300
            frames[1]["presented_us"] = 500
            summary = input_latency(path, frames, samples)
            assert summary is not None
            self.assertEqual(summary["input_to_gpu_p95_ms"], 0.25)
            self.assertEqual(summary["input_to_display_p95_ms"], 0.35)
            samples[1]["camera_input_us"] = 200
            with self.assertRaises(ValueError):
                input_latency(path, frames, samples)

    def test_full_route_needs_unique_gpu_and_presentation_stamps(self) -> None:
        with tempfile.TemporaryDirectory() as root:
            path = Path(root)
            log = path / "run.log"

            def sample(times: list[int]) -> dict[str, object]:
                log.write_text(
                    "".join(
                        f"xrack_metal event=gpu_marker frame={i} start_us=10 end_us={10000 * i}\n"
                        for i in [1, 2, 3]
                    )
                    + "".join(
                        f"xrack_metal event=presented frame={i} time_us={t}\n"
                        for i, t in enumerate(times, 1)
                    )
                )
                return {
                    "raster": [(3840, 2160, 1)],
                    "route_clock": route_clock(path, [0, 1, 2], [{}, {}, {}]),
                }

            check_deadlines(sample([10000, 26667, 43333]))
            for times in [[10000, 26667], [10000, 26667, 26667], [10000, 30000, 40000]]:
                with self.assertRaises(ValueError):
                    check_deadlines(sample(times))

    def test_native_route_input_uses_milliseconds(self) -> None:
        with tempfile.TemporaryDirectory() as directory:
            path = Path(directory)
            (path / "run.log").write_text(
                "".join(
                    f"xrack_metal event=submit frame={i} time_us={t} media_us={t} profile_us={t - 100}\nxrack_metal event=presented frame={i} time_us={t + 20000}\n"
                    for i, t in enumerate([1100, 11100], 1)
                )
            )
            result = route_clock(
                path,
                [0, 1],
                [{"input_hz": 120, "camera_input_us": t} for t in [1000, 11000]],
            )
            assert result and isinstance(result["display"], dict)
            self.assertEqual(result["display"]["camera_p95_ms"], 20)

    def test_clock_boundaries(self) -> None:
        self.assertEqual(intervals([0, 16666, 33333])["over_60hz"], 1)
        with self.assertRaises(ValueError):
            intervals([100, 90, 120])

    def test_slowest_interval_joins_thread_time_and_respects_the_ring(self) -> None:
        from window_presentations import STAGES

        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            (root / "run.log").write_text(
                "".join(
                    f"xrack_metal event=gpu_marker frame={key} start_us=8 end_us={t}\n"
                    for key, t in enumerate([100, 150, 500, 560, 631], 1)
                )
            )
            samples = [
                {"tick": i, "callback_us": 3000, "switch_us": 0} for i in range(5)
            ]
            record = {
                "frame": 3,
                "ui_group_hits": 0,
                "ui_group_builds": 1,
                **{s + "_ns": 0 for s in STAGES},
                **{s + "_cpu_ns": 0 for s in STAGES},
                "scene_submit_ns": 34690000,
                "scene_submit_cpu_ns": 3740000,
            }
            last = {k: v for k, v in record.items() if "cpu" not in k}
            last["frame"] = 4
            summary = route_clock(root, [1, 2, 3, 4], samples, [record, last])
            assert summary and isinstance(summary["gpu"], dict)
            prior, stall, after = summary["gpu"]["worst_window"]
            self.assertEqual(summary["gpu"]["worst_frame"], 3)
            self.assertFalse(prior["render_recorded"])
            self.assertIsNone(prior["interval_ms"])
            self.assertEqual(
                (stall["tick"], stall["interval_ms"], stall["longest"]),
                (2, 0.35, "scene_submit"),
            )
            self.assertEqual(
                stall["encoding"]["scene_submit"],
                {"wall_ms": 34.69, "thread_ms": 3.74, "gap_ms": 30.95},
            )
            self.assertIsNone(after["encoding"]["scene_submit"]["thread_ms"])
            self.assertIsNone(after["encoding"]["scene_submit"]["gap_ms"])


if __name__ == "__main__":
    unittest.main()
