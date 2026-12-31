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
        "read_bytes": 0,
        "write_bytes": 256,
        "causes": [],
        "recorded": False,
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
        "format": "xrack.rdg.v4",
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
            "commands": [],
            "command_error": None,
            "timing_id": 7,
            "policy": "Overlap",
            "independent": True,
            "intervals": [{"compute": [2, 15], "graphics": [0, 10], "join": [10, 18]}],
            "compute_ns": 13,
            "graphics_ns": 10,
            "gpu_ns": 20,
            "overlap_ns": 8,
        }
        plan = {
            "type": "queue_plan",
            "timing_id": 7,
            "independent": True,
            "policy": "Overlap",
            "segments": [{"producers": [2], "joins": [8]}],
        }
        frame["events"] += [
            dict(
                plan,
                timing_id=8,
                policy="Serial",
                independent=False,
                segments=[{"producers": [6], "joins": []}],
            ),
            plan,
            sample,
            dict(
                sample,
                timing_id=8,
                policy="Serial",
                independent=False,
                intervals=[
                    {"compute": [0, 12], "graphics": [12, 19], "join": [19, 19]}
                ],
                compute_ns=12,
                graphics_ns=7,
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
        self.assertEqual(first["args"]["timing_id"], 8)
        self.assertEqual(compute["args"]["passes"]["producers"], [2])
        sample["intervals"][0]["join"][1] = 100
        with self.assertRaises(ValueError):
            rdg_trace.export(frame)

    def test_two_forks_never_count_gaps_as_busy_time(self):
        frame = capture()
        windows = [
            {"compute": [2, 15], "graphics": [0, 10], "join": [10, 18]},
            {"compute": [24, 37], "graphics": [22, 32], "join": [32, 40]},
        ]
        sample = {
            "type": "queues",
            "commands": [],
            "command_error": None,
            "timing_id": 7,
            "policy": "GraphicsFirst",
            "independent": True,
            "intervals": windows,
            "compute_ns": 26,
            "graphics_ns": 20,
            "overlap_ns": 16,
            "gpu_ns": 50,
        }
        plan = {
            "type": "queue_plan",
            "timing_id": 7,
            "policy": "GraphicsFirst",
            "independent": True,
            "segments": [
                {"producers": [0], "joins": [2]},
                {"producers": [3], "joins": [5]},
            ],
        }
        frame["events"].extend([plan, sample])
        events = [
            e
            for e in rdg_trace.export(frame)["traceEvents"]
            if e.get("cat") == "xrack.queue"
        ]
        self.assertEqual(len(events), 6)
        self.assertEqual([e["args"]["interval"] for e in events], [1, 1, 1, 2, 2, 2])
        self.assertEqual(events[0]["tid"], events[3]["tid"])
        self.assertEqual(events[3]["ts"], 0.024)
        self.assertEqual(events[3]["args"]["passes"]["joins"], [5])
        self.assertAlmostEqual(
            sum(e["dur"] for e in events if e["name"] == "Compute"), 0.026
        )
        for bad in (
            dict(sample, overlap_ns=20),
            dict(sample, intervals=[]),
            dict(sample, intervals=[windows[0]] * 2),
            dict(sample, independent=False),
        ):
            with self.subTest(sample=bad), self.assertRaises(ValueError):
                frame["events"] = [plan, bad]
                rdg_trace.export(frame)
        for invalid in (
            [sample],
            [plan, plan, sample],
            [plan, sample, sample],
            [plan, dict(sample, timing_id=8)],
            [plan, dict(sample, policy="Serial")],
            [dict(plan, segments=[]), sample],
        ):
            frame["events"] = invalid
            with self.assertRaises(ValueError):
                rdg_trace.export(frame)
        frame["events"] = [
            plan,
            {"type": "rejected_clock", "timing_id": 7, "reason": "invalid clock"},
        ]
        self.assertFalse(
            any(
                e.get("cat") == "xrack.queue"
                for e in rdg_trace.export(frame)["traceEvents"]
            )
        )

    def test_pending_and_rejected_clocks_keep_their_own_submissions(self):
        frame = capture()
        submitted = {"type": "queue_plan", "timing_id": 11}
        failed = {
            "type": "rejected_clock",
            "timing_id": 11,
            "reason": "interval 1 · graphics span has zero duration",
        }
        frame["events"] = [submitted, dict(submitted, timing_id=12), failed]
        frame["pending_timings"] = 1
        trace = rdg_trace.export(frame)["traceEvents"]
        report = next(e for e in trace if e.get("cat") == "xrack.report")
        self.assertEqual(report["args"]["pending_timings"], 1)
        self.assertIn(failed, report["args"]["events"])
        self.assertFalse(any(e.get("cat") == "xrack.queue" for e in trace))
        for invalid in (0, 2, -1, True, "1"):
            frame["pending_timings"] = invalid
            with self.subTest(count=invalid), self.assertRaises(ValueError):
                rdg_trace.export(frame)
        frame["pending_timings"] = 1
        failed.pop("reason")
        with self.assertRaises(ValueError):
            rdg_trace.export(frame)

    def test_command_groups_join_uses_and_dependencies_on_their_own_submission(self):
        frame = capture()
        graph = frame["graphs"][0]
        graph["scope"] = "queue submission"
        plan = graph["plan"]
        plan["timing_id"] = 22
        plan["metrics"]["path"] = {"tasks": [2, 8, 9], "groups": [1, 2], "work_ns": 8}
        plan["resources"][0].update(bytes=256, slot=0)
        a, b = plan["tasks"]
        a.update(queue="Compute", pipe="Compute", label="dispatch")
        b.update(queue="Primary")
        plan["tasks"].append(dict(b, id=9, label="outline", dependencies=[2, 8]))
        first = {
            "queue": "Compute",
            "pipe": "Compute",
            "start_ns": 2,
            "end_ns": 7,
            "passes": [2],
            "labels": ["dispatch"],
        }
        last = {
            "queue": "Primary",
            "pipe": "Graphics",
            "start_ns": 9,
            "end_ns": 12,
            "passes": [8, 9],
            "labels": ["blit", "outline"],
        }
        policy = {
            "type": "queue_plan",
            "timing_id": 22,
            "policy": "Overlap",
            "independent": True,
            "segments": [{"producers": [2], "joins": [8]}],
        }
        sample = {
            "type": "queues",
            "timing_id": 22,
            "policy": "Overlap",
            "independent": True,
            "gpu_ns": 15,
            "compute_ns": 5,
            "graphics_ns": 6,
            "overlap_ns": 4,
            "intervals": [{"compute": [2, 7], "graphics": [0, 6], "join": [6, 8]}],
            "commands": [first, last],
            "command_error": None,
        }
        frame["events"] = [policy, sample]
        events = rdg_trace.export(frame)["traceEvents"]
        commands = [e for e in events if e.get("cat") == "xrack.command"]
        self.assertEqual([e["name"] for e in commands], ["dispatch", "blit + outline"])
        self.assertEqual(commands[1]["args"]["predecessors"], [2])
        self.assertEqual(commands[1]["args"]["write_bytes"], 512)
        self.assertTrue(all(e["args"]["weighted_path"] for e in commands))
        for invalid in (
            {"groups": [1, 2, 2]},
            {"groups": [1, 3]},
            {"work_ns": 11},
            {"tasks": [2, 9]},
            {"groups": [2, 1]},
        ):
            path = plan["metrics"]["path"]
            plan["metrics"]["path"] = dict(path, **invalid)
            with self.subTest(path=invalid), self.assertRaises(ValueError):
                rdg_trace.export(frame)
            plan["metrics"]["path"] = path
        self.assertEqual(len([e for e in events if e["ph"] == "s"]), 1)
        usage = next(e for e in events if e.get("cat") == "xrack.resource")
        self.assertEqual(usage["args"]["observed_passes"], [2, 8, 9])
        self.assertEqual(usage["dur"], 0.01)
        for invalid in (
            dict(last, end_ns=16),
            dict(last, labels=["outline"]),
            dict(last, labels=["outline", "blit"]),
            dict(last, passes=[8, 8]),
            dict(last, passes=[8, 11]),
            dict(last, queue="Compute"),
            dict(last, pipe="Copy"),
        ):
            sample["commands"] = [first, invalid]
            with self.subTest(command=invalid), self.assertRaises(ValueError):
                rdg_trace.export(frame)
        sample["commands"] = [first, last]
        plan["timing_id"] = 23
        with self.assertRaises(ValueError):
            rdg_trace.export(frame)
        plan["timing_id"] = 22
        frame["graphs"].append(graph)
        with self.assertRaises(ValueError):
            rdg_trace.export(frame)

    def test_frame_filter_and_unique_track_ids(self):
        history = {"format": "xrack.history.v4", "frames": [capture(15), capture(101)]}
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

    def test_cpu_threads_use_real_spans_including_out_of_order_chunks(self):
        frame = capture()
        group = {
            "type": "recording",
            "mode": "physical groups",
            "thread": "window",
            "threads": 2,
            "elapsed_ns": 64,
            "ranges": [[0, 2], [2, 5], [5, 6]],
            "spans": [
                {"worker": 0, "start_ns": 31, "end_ns": 53},
                {"worker": 1, "start_ns": 19, "end_ns": 52, "name": "opaque"},
                {"worker": 0, "start_ns": 6, "end_ns": 21},
            ],
        }
        frame["events"].append(group)
        cpu = [
            e
            for e in rdg_trace.export(frame)["traceEvents"]
            if e.get("cat") == "xrack.cpu"
        ]
        self.assertEqual([e["name"] for e in cpu], ["Chunk 3", "opaque", "Chunk 1"])
        self.assertEqual([e["ts"] for e in cpu], [0.006, 0.019, 0.031])
        self.assertEqual(cpu[0]["tid"], cpu[2]["tid"])
        self.assertNotEqual(cpu[0]["tid"], cpu[1]["tid"])
        self.assertNotEqual(cpu[0]["pid"], gpu_events(frame)[0]["pid"])
        self.assertEqual(cpu[1]["args"]["end_exclusive"], 5)
        self.assertEqual(cpu[1]["args"]["origin"], "window")
        for bad in (
            dict(group, elapsed_ns=52),
            dict(group, threads=1),
            dict(group, ranges=[[1, 2]]),
        ):
            with self.subTest(sample=bad), self.assertRaises(ValueError):
                frame["events"] = [bad]
                rdg_trace.export(frame)
        frame["events"] = [group]
        group["spans"][0]["start_ns"] = 20
        with self.assertRaises(ValueError):
            rdg_trace.export(frame)

    def test_window_threads_reuse_one_clock_and_keep_exact_pass_links(self):
        frame = capture()
        plan = frame["graphs"][0]["plan"]
        plan["plan_key"] = "scene"
        group = {
            "type": "recording",
            "mode": "window scene",
            "plan_key": "scene",
            "offset_ns": 2000,
            "threads": 1,
            "elapsed_ns": 250,
            "ranges": [[0, 1]],
            "spans": [
                {
                    "worker": 0,
                    "thread_id": "T7",
                    "start_ns": 50,
                    "end_ns": 150,
                    "tasks": [2, 8],
                }
            ],
        }
        frame["events"] = [group, dict(group, offset_ns=1000)]
        spans = [
            e
            for e in rdg_trace.export(frame)["traceEvents"]
            if e.get("cat") == "xrack.cpu"
        ]
        self.assertEqual([s["ts"] for s in spans], [1.05, 2.05])
        self.assertEqual(spans[0]["pid"], spans[1]["pid"])
        self.assertEqual(spans[0]["tid"], spans[1]["tid"])
        self.assertEqual(spans[0]["args"]["pass_ids"], [2, 8])
        self.assertEqual(
            spans[0]["args"]["labels"], [t["label"] for t in plan["tasks"]]
        )
        for bad in [
            dict(group, offset_ns=-2),
            dict(group, spans=[dict(group["spans"][0], tasks=[8, 8])]),
            dict(group, spans=[dict(group["spans"][0], tasks=[123])]),
            dict(group, spans=[dict(group["spans"][0], thread_id=False)]),
        ]:
            with self.subTest(value=bad), self.assertRaises(ValueError):
                frame["events"] = [bad]
                rdg_trace.export(frame)

    def test_invalid_input(self):
        with self.assertRaises(ValueError):
            rdg_trace.export({"format": "xrack.rdg.v2"})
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
