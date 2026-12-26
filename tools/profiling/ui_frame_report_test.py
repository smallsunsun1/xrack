import csv
import json
from pathlib import Path
from tempfile import TemporaryDirectory
import unittest

import ui_frame_report as report


class FrameReports(unittest.TestCase):
    def setUp(self) -> None:
        root = TemporaryDirectory()
        self.addCleanup(root.cleanup)
        self.path = Path(root.name) / "window-1.csv"
        with self.path.open("w", newline="") as f:
            out = csv.DictWriter(f, fieldnames=report.COLUMNS)
            out.writeheader()
            for frame in (4, 7):
                row = dict.fromkeys(report.COLUMNS, 0)
                row.update(
                    frame=frame,
                    budget_us=16000,
                    work_us=100,
                    draw_us=100,
                    at_us=200 * frame,
                )
                out.writerow(row)

    def test_legacy_and_mismatched_frames(self) -> None:
        self.assertEqual(report.load_capture(self.path)["observations"], {})
        self.path.with_suffix(".pipeline.csv").write_text(
            "frame,handoff_us,render_start_us,queue_submit_us,present_submit_us,overlap_us\n"
            "3,1,2,5,8,1\n7,1100,1110,1300,1400,55\n"
        )
        obs = report.load_capture(self.path)["observations"]
        self.assertEqual(list(obs), [7])
        self.assertNotIn("pressure_us", obs[7]["counters"])

    def test_worker_and_causes(self) -> None:
        self.path.with_suffix(".pipeline.csv").write_text(
            "frame,handoff_us,render_start_us,queue_submit_us,present_submit_us,overlap_us,deferred_redraws,pressure_us\n"
            "7,1100,1110,1300,1400,55,3,92\n"
        )
        self.path.with_suffix(".causes.csv").write_text(
            "frame,phase,kind,target,source,before,after,nanos,bytes,compared,reused,reconciled,truncated\n"
            "7,render,summary,,,,,,,3,100,0,0\n"
            '7,update,read,"root.health","score,text",,,,,,,,\n'
        )
        capture = report.load_capture(self.path)
        row = capture["observations"][7]
        self.assertEqual(row["counters"]["reused"], 100)
        self.assertEqual(row["events"][0]["source"], "score,text")
        trace = self.path.with_suffix(".json")
        report.write_perfetto(trace, [capture])
        events = json.loads(trace.read_text())["traceEvents"]
        deferred = next(e for e in events if e["name"] == "Deferred redraw")
        self.assertEqual((deferred["ts"], deferred["dur"]), (1308, 92))
        self.assertTrue(any(e["name"] == "Observed frame work" for e in events))

    def test_worker_boundary_splits_the_click_without_double_counting(self) -> None:
        self.path.with_suffix(".pipeline.csv").write_text(
            "frame,handoff_us,render_start_us,queue_submit_us,present_submit_us,overlap_us\n"
            "7,1390,1400,1500,1501,0\n"
        )
        self.path.with_suffix(".timeline.csv").write_text(
            "action,frame,kind,name,start_us,end_us\n,7,presented,display,1800,1800\n"
        )
        self.path.with_suffix(".actions.csv").write_text(
            "frame,action,phase,at_us,callback_us,origin,generation,component,element,kind,mounted_item,row_key,source_file,source_line,source_column,handler_file,handler_line,handler_column,input_at_us\n"
            "7,1,click,1210,10,mouse,0,Health,reduce,Button,2,,,,,,,,1200\n"
        )
        data = report.load_capture(self.path)
        segments = data["timelines"][0]["segments"]
        self.assertEqual(segments[-1]["start_us"], 1500)
        self.assertEqual(sum(s["end_us"] - s["start_us"] for s in segments), 600)
        self.assertEqual(
            [s["end_us"] - s["start_us"] for s in segments if s["kind"] == "worker"],
            [10, 100],
        )

    def test_bad_intervals(self) -> None:
        self.path.with_suffix(".pipeline.csv").write_text(
            "frame,handoff_us,render_start_us,queue_submit_us,present_submit_us,overlap_us\n"
            "7,500,400,600,700,30\n"
        )
        with self.assertRaisesRegex(ValueError, "out-of-order"):
            report.load_capture(self.path)


if __name__ == "__main__":
    unittest.main()
