import io
import json
import tempfile
import unittest
from contextlib import redirect_stderr
from pathlib import Path

import rdg_trace


def capture(number=7):
    task = {
        "id": 2,
        "pipe": "Graphics",
        "label": "blit",
        "gpu_ns": 400,
        "wave": 0,
        "uses": [{"resource": 5, "start": 0, "end": 1, "access": "Write"}],
        "waits": [],
        "transitions": [],
        "resolves": [],
        "discard": [],
        "dependencies": [],
    }
    return {
        "format": "xrack.rdg.v2",
        "id": number,
        "graphs": [
            {
                "scope": "frame attachments",
                "plan": {
                    "metrics": {"path": {"work_ns": 1300, "tasks": [2, 8]}},
                    "tasks": [
                        task,
                        dict(task, id=8, dependencies=[2], gpu_ns=900, wave=1),
                    ],
                    "resources": [{"id": 5, "label": "mip"}],
                },
            }
        ],
        "timeline": [
            {"domain": "view", "name": "blit", "start_ns": 100, "end_ns": 500},
            {"domain": "view", "name": "blit", "start_ns": 700, "end_ns": 1600},
        ],
        "events": [{"type": "pso", "requests": 2}],
    }


def gpu_events(frame):
    return [
        e for e in rdg_trace.export(frame)["traceEvents"] if e.get("cat") == "xrack.gpu"
    ]


class TraceTest(unittest.TestCase):
    def test_repeated_labels_preserve_ids_edges_and_submicrosecond_costs(self):
        frame = capture()
        del frame["id"]
        events = rdg_trace.export(frame)["traceEvents"]
        a, b = gpu_events(frame)
        self.assertEqual([a["ts"], a["dur"], b["ts"], b["dur"]], [0.1, 0.4, 0.7, 0.9])
        self.assertEqual(a["tid"], b["tid"])
        self.assertTrue(a["args"]["weighted_path"])
        self.assertEqual(a["args"]["bindings"], ["5 mip Write [0, 1)"])
        self.assertEqual(b["args"]["dependencies"], ["2 blit"])
        self.assertEqual(b["args"]["pass_id"], 8)
        start, end = [e for e in events if e["ph"] in ("s", "f")]
        self.assertEqual((start["id"], start["ts"]), (end["id"], a["ts"]))
        self.assertEqual(end["ts"], b["ts"])

    def test_partial_or_ambiguous_timelines_never_get_inferred_paths(self):
        missing = capture()
        missing["timeline"].pop()
        ambiguous = capture()
        ambiguous["graphs"] *= 2
        wrong = capture()
        wrong["timeline"][0]["name"] = "other"
        untimed = capture()
        untimed["graphs"][0]["plan"]["metrics"]["path"]["work_ns"] = None
        changed = capture()
        changed["timeline"][1]["start_ns"] += 5
        for frame in (missing, wrong, ambiguous, untimed, changed):
            with self.subTest(frame=frame):
                self.assertTrue(all(not e["args"] for e in gpu_events(frame)))
                self.assertFalse(
                    any(
                        e["ph"] in ("s", "f")
                        for e in rdg_trace.export(frame)["traceEvents"]
                    )
                )

    def test_out_of_order_overlaps_stay_on_distinct_tracks(self):
        frame = capture()
        frame["timeline"].append(
            {"domain": "view", "name": "copy", "start_ns": 300, "end_ns": 600}
        )
        frame["timeline"].append(
            {"domain": "view", "name": "zero", "start_ns": 1600, "end_ns": 1600}
        )
        a, b, c, zero = gpu_events(frame)
        self.assertNotEqual(a["tid"], b["tid"])
        self.assertEqual(a["tid"], c["tid"])
        self.assertEqual(zero["ph"], "i")
        self.assertNotIn("dur", zero)

    def test_independent_queues_and_serial_submissions_are_locally_aligned(self):
        frame = capture()
        sample = {
            "type": "queues",
            "policy": "Overlap",
            "independent": True,
            "compute_range": [2, 15],
            "graphics_range": [0, 10],
            "join_range": [10, 18],
            "gpu_ns": 20,
            "overlap_ns": 8,
        }
        frame["events"] += [
            sample,
            dict(
                sample,
                policy="Serial",
                independent=False,
                compute_range=[0, 12],
                graphics_range=[12, 19],
                join_range=[19, 19],
                overlap_ns=0,
            ),
        ]
        compute, draw, join, first, second = [
            e
            for e in rdg_trace.export(frame)["traceEvents"]
            if e.get("cat") == "xrack.queue"
        ]
        self.assertNotEqual(draw["pid"], gpu_events(frame)[0]["pid"])
        self.assertNotEqual(compute["tid"], draw["tid"])
        self.assertEqual(draw["tid"], join["tid"])
        self.assertEqual((join["name"], join["dur"]), ("Join window", 0.008))
        self.assertNotEqual(first["pid"], draw["pid"])
        self.assertEqual(first["tid"], second["tid"])
        self.assertEqual(first["ts"], 0)
        sample["join_range"][1] = 100
        with self.assertRaises(ValueError):
            rdg_trace.export(frame)

    def test_frame_filter_and_unique_track_ids(self):
        history = {"format": "xrack.history.v2", "frames": [capture(15), capture(101)]}
        events = rdg_trace.export(history)["traceEvents"]
        starts = [e for e in events if e["ph"] == "s"]
        self.assertEqual(len(starts), 2)
        for key in ("pid", "tid", "id"):
            self.assertNotEqual(starts[0][key], starts[1][key])
        self.assertEqual(starts[0]["ts"], starts[1]["ts"])
        self.assertIn(
            "Frame 101",
            rdg_trace.export(history, 101)["traceEvents"][0]["args"]["name"],
        )
        with self.assertRaises(ValueError):
            rdg_trace.export(history, 1)
        history["frames"][1]["id"] = 15
        with self.assertRaises(ValueError):
            rdg_trace.export(history)

    def test_invalid_input(self):
        with self.assertRaises(ValueError):
            rdg_trace.export({"format": "xrack.rdg.v1"})
        for start in (-1, 501, 0.5, True):
            frame = capture()
            frame["timeline"][0]["start_ns"] = start
            with self.assertRaises(ValueError):
                rdg_trace.export(frame)

    def test_cli_does_not_overwrite_capture_or_write_on_error(self):
        with tempfile.TemporaryDirectory() as tmp:
            path = Path(tmp) / "frame.json"
            out = Path(tmp) / "trace.json"
            original = json.dumps(capture())
            path.write_text(original, encoding="utf-8")
            with redirect_stderr(io.StringIO()), self.assertRaises(SystemExit):
                rdg_trace.main([str(path), "-o", str(path)])
            self.assertEqual(path.read_text(encoding="utf-8"), original)
            rdg_trace.main([str(path), "-o", str(out), "--frame", "7"])
            before = out.read_text(encoding="utf-8")
            self.assertEqual(json.loads(before), rdg_trace.export(capture()))
            path.write_text("{}", encoding="utf-8")
            with redirect_stderr(io.StringIO()), self.assertRaises(SystemExit):
                rdg_trace.main([str(path), "-o", str(out)])
            self.assertEqual(out.read_text(encoding="utf-8"), before)


if __name__ == "__main__":
    unittest.main()
