import tempfile
import unittest
from pathlib import Path

from frame_hotspots import analyze
from window_presentations import ENCODING_FIELDS, STAGES


class FrameHotspots(unittest.TestCase):
    def setUp(self) -> None:
        scratch = tempfile.TemporaryDirectory()
        self.addCleanup(scratch.cleanup)
        self.path = Path(scratch.name) / "replay.log"
        self.path.write_text(
            "".join(
                f"producer,{i},100,{i - 1},300000,10000,6200000,1,{int(i == 3)},2000000,{int(i == 3) * 2000000}\n"
                for i in range(1, 6)
            )
            + "".join(f"retire,{i},100,{i - 1},12300000\n" for i in range(2, 6))
        )

    def test_queue_and_drain(self) -> None:
        for depth in (1, 2, 3):
            with self.subTest(depth=depth):
                result = analyze(self.path, depth, 90)
                self.assertEqual(result["creations"], 1)
                events = result["events"]
                self.assertIsInstance(events, list)
                self.assertEqual(events[0]["record_frame"], 1 + depth)
                self.assertEqual(events[0]["update_frame"], 2 + depth)
                self.assertIsNone(events[-1]["update_frame"])
                if depth == 2:
                    self.assertIn("pipeline_creation", events[0]["observations"])
                    self.assertIsNone(events[-1]["record_frame"])

    def test_overlapping_gpu_time_is_counted_once(self) -> None:
        timeline = self.path.with_suffix(".gpu.csv")
        timeline.write_text(
            "frame,domain,start_ns,end_ns,truncated\n"
            "2,scene,0,9000000,0\n"
            "2,ui,6000000,10000000,0\n"
            "3,scene,0,50000000,1\n"
        )
        events = analyze(self.path, 2, 90, timeline)["events"]
        self.assertEqual(events[0]["gpu"]["overlap_ns"], 3000000)
        self.assertNotIn("gpu_span", events[0]["observations"])
        self.assertIsNone(events[1]["gpu"])

    def test_exclusive_stages_and_missing_cpu_clock(self) -> None:
        base = (
            self.path.read_text()
            + "encoding_fields,"
            + ",".join(ENCODING_FIELDS)
            + "\n"
        )
        rows = []
        for i in range(1, 6):
            wall = [10] * len(STAGES)
            wall[STAGES.index("ui")] = i * 100
            cpu = [""] * len(STAGES) if i == 4 else ["5"] * len(STAGES)
            rows.append(
                f"encoding,{i},7,1," + ",".join(list(map(str, wall)) + cpu) + "\n"
            )
        self.path.write_text(base + "".join(rows))
        r = analyze(self.path, 2, 90)
        self.assertEqual(r["encoding"]["worst"]["frame"], 5)
        self.assertEqual(r["encoding"]["ui_group_hits"], 35)
        self.assertEqual(r["events"][0]["encoding"]["gap_ns"], 325)
        self.assertIsNone(r["events"][1]["encoding"]["thread_ns"])
        self.assertIsNone(r["events"][-1]["encoding"])
        for bad in (
            rows[:-1],
            rows + [rows[0]],
            [rows[0].replace(",5,5", ",,5")] + rows[1:],
        ):
            self.path.write_text(base + "".join(bad))
            with self.assertRaises(ValueError):
                analyze(self.path, 2, 90)

    def test_duplicate_or_missing_events_fail(self) -> None:
        original = self.path.read_text()
        for bad in (original + "retire,2,100,1,0\n", original.split("\n", 1)[1]):
            self.path.write_text(bad)
            with self.assertRaises(ValueError):
                analyze(self.path, 2, 90)


if __name__ == "__main__":
    unittest.main()
