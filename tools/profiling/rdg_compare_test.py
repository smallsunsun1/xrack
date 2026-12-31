import io
import json
import tempfile
import unittest
from contextlib import redirect_stderr
from pathlib import Path

import rdg_compare


def fixture(first=0):
    lines = ["device=Test adapter backend=Vulkan size=1280x720"]
    for i, (a, b) in enumerate([(100, 200), (1000, 800), (3000, 2000), (2000, 2000)]):
        for j in range(2):
            arm = (i + j + first) % 2
            gpu = (a, b)[arm]
            bloom, ao = (13, 2) if not arm else (9, 1)
            lines.append(f"view,{i},{arm},300,3500,{gpu},{bloom},{ao},18")
    lines.append("settled=1 choice=local winners")
    lines.append("view-coverage shadow=[true, true] joint={}")
    lines.extend(f"view-check {i} max_delta=0" for i in range(6))
    lines.append("test result: ok. 1 passed; 0 failed; 0 ignored;")
    return "\n".join(lines)


def filter_fixture() -> str:
    lines = [
        "filter plan arm=0 passes=13 payload=96 private=0 image_copies=6",
        "filter plan arm=1 passes=8 payload=48 private=32 image_copies=2",
        (
            "filter device=GPU api=Dx12 size=1280x720 load=2 reference=materialized "
            "pipeline=live independent=true timed=true"
        ),
        "filter decision=2 calibration=17",
        "filter profile=deadbeef restored=false samples=16 times=[100,50,40]",
    ]
    for frame in range(3):
        for offset in range(6):
            arm = (frame + offset) % 6
            if frame == 1 and arm == 4:
                lines.append("filter-missing,1,4")
            else:
                cost = [100000, 75000, 60000, 40000, 80000, 90000][arm]
                lines.append(f"filter,{frame},{arm},{cost},10000,20000,0,8000,140000")
            if (frame == 0 and arm) or frame == 2:
                lines.append(f"filter-check,{frame},{arm},0")
    lines.extend(
        ["filter complete=2 rounds=3 arms=6", "test result: ok. 1 passed; 0 failed;"]
    )
    return "\n".join(lines)


def sampled_fixture() -> str:
    lines = [
        "test sampled ... sampled_device,Vulkan,Test GPU,1280x720,private=7372800,transfers=(3686400, 0)"
    ]
    for i in range(8, 32):
        times = "1000,800,3000,2700" if i < 20 else "2000,1900,4000,4050"
        lines.append(f"sampled_pair,{i},{times}")
    for arm, (p50, p95) in enumerate(
        [(1000, 2000), (800, 1900), (3000, 4000), (2700, 4050)]
    ):
        lines.append(
            f"sampled_ab,arm={arm},samples=24,gpu_p50_ns={p50},gpu_p95_ns={p95}"
        )
    lines.append("test result: ok. 1 passed; 0 failed;")
    return "\n".join(lines)


class CompareTest(unittest.TestCase):
    def test_sampled_output_cli_separates_orders_and_uses_nearest_ranks(self):
        with tempfile.TemporaryDirectory() as temp:
            path = Path(temp) / "paired.txt"
            dest = Path(temp) / "report.json"
            path.write_text(sampled_fixture(), encoding="utf8")
            rdg_compare.main([str(path), "-o", str(dest)])
            a, b = json.loads(dest.read_text(encoding="utf8"))["groups"]
        self.assertEqual(a["mode"], "sampled-compute-first")
        self.assertEqual(b["mode"], "sampled-graphics-first")
        self.assertEqual(a["pairs"], 24)
        self.assertEqual(a["metrics"]["gpu"]["faster_pairs"], 24)
        self.assertEqual(b["metrics"]["gpu"]["faster_pairs"], 12)
        self.assertEqual(a["processes"][0]["missing_groups"], 96)
        self.assertEqual(b["processes"][0]["direct_first"], 12)
        self.assertEqual(a["processes"][0]["output_copy_bytes_avoided"], 3686400)
        self.assertEqual(a["median_of_process_quantiles"]["copy_us"]["p50"], 1.0)
        self.assertAlmostEqual(
            a["median_of_process_quantiles"]["median_reduction_pct"], 20.0
        )
        self.assertEqual(b["metrics"]["gpu"]["direct_us"]["p95"], 4.05)
        batch = rdg_compare.parse_sampled("logs", sampled_fixture())
        a, b = rdg_compare.summarize(batch, start=1, count=1)["groups"]
        self.assertEqual(a["processes"][0]["direct_first"], 0)
        self.assertEqual(b["processes"][0]["direct_first"], 1)
        with self.assertRaises(ValueError):
            rdg_compare.summarize(batch, start=25, count=1)

    def test_sampled_output_rejects_bad_pairs_and_inconsistent_quantiles(self):
        source = sampled_fixture()
        for before, after in (
            ("sampled_pair,9,", "sampled_pair,8,"),
            ("sampled_pair,8,1000", "sampled_pair,8,0"),
            ("sampled_pair,8,1000,", "sampled_pair,8,"),
            ("samples=24", "samples=25"),
            ("arm=3", "arm=2"),
            ("p95_ns=2000", "p95_ns=2001"),
            ("p50_ns=1000", "p50_ns=1500"),
            ("transfers=(3686400, 0)", "transfers=(3686400, 3686400)"),
            ("test result: ok.", "test result: FAILED."),
        ):
            with self.subTest(replacement=after), self.assertRaises(ValueError):
                rdg_compare.parse_sampled("bad", source.replace(before, after, 1))

    def test_two_arm_log_keeps_the_calibrated_policy_and_its_own_group(self):
        lines = [
            line
            for line in filter_fixture().splitlines()
            if not line.startswith(
                (
                    "filter,",
                    "filter-check,",
                    "filter-missing,",
                    "filter complete=",
                    "test result:",
                )
            )
        ]
        for frame in range(3):
            for offset in range(2):
                arm = (0, 2)[(frame + offset) % 2]
                lines.append(f"filter,{frame},{arm},70000,10000,20000,0,8000,140000")
                if (frame == 0 and arm) or frame == 2:
                    lines.append(f"filter-check,{frame},{arm},0")
        lines.extend(
            [
                "filter complete=3 rounds=3 arms=2",
                "test result: ok. 1 passed; 0 failed;",
            ]
        )
        log = "\n".join(lines)
        a = rdg_compare.parse("pair", log)
        b = rdg_compare.parse("six", filter_fixture())
        result = rdg_compare.summarize([a, b])
        self.assertEqual(len(result["groups"]), 2)
        self.assertEqual(a.mode, "filters-2-learned-paired")
        self.assertEqual(a.selected, "compute-first")
        self.assertEqual(a.pairs[1][2], 1)
        rows = (
            log.replace("reference=materialized", "reference=rows")
            .replace("independent=true timed=true", "independent=false timed=false")
            .replace(
                "passes=13 payload=96 private=0 image_copies=6",
                "passes=9 payload=48 private=0 image_copies=2",
            )
            .replace("decision=2 calibration=17", "decision=1 calibration=0")
            .replace("samples=16", "samples=0")
            .replace(",2,70000,", ",1,70000,")
            .replace(",2,0\n", ",1,0\n")
        )
        isolated = rdg_compare.parse("serial", rows)
        self.assertEqual(isolated.mode, "filters-2-rows-fusion")
        self.assertEqual(isolated.selected, "serial")
        for before, after in [
            ("passes=9", "passes=13"),
            ("independent=false", "independent=true"),
            ("pipeline=live", "pipeline=aot"),
            ("calibration=0", "calibration=3"),
        ]:
            with self.subTest(before=before), self.assertRaises(ValueError):
                rdg_compare.parse("serial", rows.replace(before, after))
        for before, after in [
            ("decision=2", "decision=1"),
            ("filter,2,2,", "filter,2,3,"),
            ("filter-check,2,2,0", ""),
            ("arms=2", "arms=6"),
        ]:
            with self.subTest(before=before), self.assertRaises(ValueError):
                rdg_compare.parse("pair", log.replace(before, after, 1))

    def test_single_bloom_requires_exact_handoff_and_an_unchanged_schedule(self):
        lines = [
            "test bench ... bloom device=GPU api=Dx12 size=1280x720 saved=1843200 first=1 fxaa=false",
            "bloom check=0 max_delta=0 bytes=1843200",
        ]
        for frame in range(150):
            for step in range(2):
                arm = (1 + frame + step) % 2
                lines.append(
                    f"pyramid,{frame},{arm},500,9200,{8100 - arm * 100},2000,21"
                )
        lines.extend(
            [
                "bloom check=150 max_delta=0 bytes=1843200",
                "test result: ok. 1 passed; 0 failed;",
            ]
        )
        log = "\n".join(lines)
        run = rdg_compare.parse("single", log)
        group = rdg_compare.summarize([run], 31)["groups"][0]
        self.assertEqual(group["metrics"]["gpu"]["automatic_us"]["p50"], 8)
        self.assertEqual(group["metrics"]["bloom"]["reference_us"]["p50"], 2)
        self.assertEqual(group["processes"][0]["reused_bytes"], 1843200)
        self.assertEqual(group["processes"][0]["automatic_first"], 60)
        hdr = log.replace("fxaa=false", "fxaa=true").replace("1843200", "7372800")
        fxaa = rdg_compare.parse("fxaa", hdr)
        self.assertEqual(fxaa.mode, "fxaa-handoff")
        self.assertEqual(fxaa.reused_bytes, 7372800)
        self.assertEqual(len(rdg_compare.summarize([run, fxaa])["groups"]), 2)
        for before, after in [
            ("fxaa=false", "fxaa=true"),
            ("first=1", "first=0"),
            ("max_delta=0", "max_delta=1"),
            ("saved=1843200", "saved=18432"),
            ("bytes=1843200", "bytes=0"),
            ("pyramid,2,1", "pyramid,2,0"),
            ("8000,2000", "8000,9000"),
            ("2000,21", "2000,22"),
            ("pyramid,149,1", "missing"),
        ]:
            with self.subTest(before=before), self.assertRaises(ValueError):
                rdg_compare.parse("single", log.replace(before, after, 1))

    def test_filter_pairs_follow_calibration_without_picking_a_faster_arm_afterward(
        self,
    ):
        run = rdg_compare.parse("filters", filter_fixture())
        group = rdg_compare.summarize([run])["groups"][0]
        self.assertEqual(group["mode"], "filters-2-learned")
        self.assertEqual(group["pairs"], 2)
        self.assertEqual(group["processes"][0]["missing_groups"], 1)
        self.assertEqual(group["processes"][0]["selected"], "compute-first")
        self.assertEqual(group["metrics"]["gpu"]["automatic_us"]["p50"], 60)
        self.assertEqual(group["metrics"]["gpu"]["median_reduction_pct"], 40)
        with self.assertRaises(ValueError):
            rdg_compare.summarize([run], 2, 1)

    def test_filter_comparison_rejects_invalid_schedule_order_or_missing_samples(self):
        for before, after in [
            ("decision=2", "decision=5"),
            ("restored=false", "restored=true"),
            ("image_copies=6", "image_copies=5"),
            ("filter,1,1,", "filter,1,3,"),
            ("filter-check,2,5,0", "filter-check,2,5,1"),
            ("complete=2", "complete=3"),
        ]:
            with self.subTest(before=before), self.assertRaises(ValueError):
                rdg_compare.parse("filters", filter_fixture().replace(before, after))

    def test_alternating_arms_and_paired_statistics(self):
        runs = [rdg_compare.parse(f"run{i}", fixture(i)) for i in range(2)]
        group = rdg_compare.summarize(runs, start=2, count=3)["groups"][0]
        metric = group["metrics"]["gpu"]
        self.assertEqual(group["pairs"], 6)
        self.assertEqual([p["automatic_first"] for p in group["processes"]], [2, 1])
        self.assertEqual(group["processes"][0]["decision_frame"], 2)
        self.assertEqual(metric["faster_pairs"], 4)
        self.assertEqual(metric["reference_us"]["p50"], 2)
        self.assertEqual(metric["reference_us"]["p90"], 3)
        self.assertEqual(metric["automatic_us"]["p99"], 2)
        self.assertEqual(metric["median_reduction_pct"], 0)
        self.assertEqual(metric["paired_median_reduction_pct"], 20)

    def test_groups_keep_replay_and_resolution_separate(self):
        variants = [
            fixture(),
            fixture().replace("settled=", "restored="),
            fixture().replace("1280x720", "1920x1080"),
        ]
        runs = [rdg_compare.parse(str(i), text) for i, text in enumerate(variants)]
        groups = rdg_compare.summarize(runs)["groups"]
        self.assertEqual(len(groups), 3)
        self.assertTrue(all(group["pairs"] == 4 for group in groups))
        with self.assertRaises(ValueError):
            rdg_compare.summarize(runs, 2, 4)
        with self.assertRaises(ValueError):
            rdg_compare.summarize(runs, 0)

    def test_missing_or_bad_data(self):
        source = fixture()
        for before, after in [
            ("test result: ok.", "test result: FAILED."),
            ("shadow=[true, true]", "shadow=[false, true]"),
            ("max_delta=0", "max_delta=1"),
            ("view,0,1,", "view,0,0,"),
            ("view,2,0,", "view,3,0,"),
            ("view,2,0,300", "view,2,0,-300"),
            ("settled=1", "settled=9"),
            ("view,1,1,300,3500,800,9,1,18\n", ""),
            ("view,3,0,300,3500,2000,13,2,18\n", ""),
        ]:
            with self.subTest(before=before), self.assertRaises(ValueError):
                rdg_compare.parse("bad", source.replace(before, after, 1))

    def test_managed_graph_runs_recompute_ranks_and_validate_the_actual_plan(
        self,
    ) -> None:
        arm = {
            "cpu_ns": [20, 40],
            "gpu_ns": [40, 80],
            "independent": False,
            "compute_set": [0],
        }
        data = {
            "scenario": "Queues",
            "device": "GPU",
            "backend": "Vulkan",
            "size": [1280, 720],
            "output_equal": True,
            "warmup": 8,
            "reverse": False,
            "pairs": 2,
            "quantiles": [50, 95],
            "raw_ns": [[20, 10, 40, 30], [40, 30, 80, 70]],
            "discarded": 0,
            "arms": [arm, dict(arm, cpu_ns=[10, 30], gpu_ns=[30, 70])],
        }
        trial = {
            "candidates": [[0], [1]],
            "active": 0,
            "selected": 1,
            "policy": "Serial",
        }

        def log(record: dict, results: dict) -> str:
            return json.dumps(record) + "\n" + json.dumps(results)

        run = rdg_compare.parse_graph("ok", log(trial, data))
        result = rdg_compare.summarize([run])["groups"][0]
        self.assertEqual(result["pairs"], 2)
        self.assertEqual(
            result["median_of_process_quantiles"]["gpu"]["median_reduction_pct"], 25
        )
        self.assertEqual(result["processes"][0]["trial"]["active"], 0)
        for field, value in [
            ("pairs", 3),
            ("output_equal", False),
            ("raw_ns", [[20, 10, 4, 30], [40, 30, 80, 70]]),
        ]:
            with self.subTest(field=field), self.assertRaises(ValueError):
                rdg_compare.parse_graph("bad", log(trial, dict(data, **{field: value})))
        with self.assertRaisesRegex(ValueError, "queue"):
            rdg_compare.parse_graph("bad", log(dict(trial, active=1), data))

    def test_queue_image_comparison_keeps_the_workload_fixed(self):
        arm = {
            "cpu_ns": [40, 40],
            "gpu_ns": [80, 80],
            "independent": True,
            "compute_set": [0, 1, 2],
            "primary": [],
        }
        row = {
            "scenario": "QueueImages",
            "backend": "Dx12",
            "device": "test",
            "size": [2, 4],
            "warmup": 2,
            "pairs": 1,
            "discarded": 0,
            "output_equal": True,
            "reverse": False,
            "quantiles": [50, 95],
            "raw_ns": [[40, 40, 80, 80]],
            "arms": [dict(arm, private_bytes=96), dict(arm, private_bytes=64)],
        }
        run = rdg_compare.parse_graph("images", json.dumps(row))
        self.assertEqual(run.mode, "rdg-queueimages")
        for key, bad in [
            ("private_bytes", 96),
            ("compute_set", [1, 2]),
            ("independent", False),
        ]:
            with (
                self.subTest(field=key),
                self.assertRaisesRegex(ValueError, "placement"),
            ):
                current = dict(row["arms"][1], **{key: bad})
                rdg_compare.parse_graph(
                    "invalid", json.dumps(dict(row, arms=[row["arms"][0], current]))
                )

    def test_scene_comparison_separates_instrumentation(self):
        def entry(timed, **changes):
            a = [20, 30, 52, 90, 40 if timed else 0]
            b = [18, 25, 45, 82, 44 if timed else 0]
            item = {
                "backend": "Vulkan",
                "device": "test",
                "size": [80, 40],
                "fields": ["ui", "worker", "submit", "retire", "gpu"],
                "timed": timed,
                "quantiles": [50, 95],
                "arms": ["inline", "scene"],
                "pairs": 2,
                "missing": 0,
                "verified": 3,
                "warmup": 12,
                "raw_ns": [[a, b], [a, b]],
                "ns": [[[v, v] for v in arm] for arm in [a, b]],
            }
            return "SCENE_BENCH " + json.dumps(dict(item, **changes)) + "\n"

        runs = rdg_compare.parse_scene_recording(
            "scene", "test ... " + entry(False) + entry(True)
        )
        a, b = rdg_compare.summarize(runs)["groups"]
        self.assertNotIn("gpu", a["metrics"])
        self.assertLess(b["metrics"]["gpu"]["median_reduction_pct"], 0)
        self.assertGreater(a["metrics"]["submit"]["median_reduction_pct"], 0)
        observations = [
            {
                "candidates": i * 2,
                "primary": i,
                "independent": i,
                "rejected": 0,
                "bytes": i * 1024,
                "retired": i,
                "winner": "Serial",
                "medians_ns": [24, 100, 120],
            }
            for i in range(14)
        ]
        trial = {"arms": ["primary", "auto"], "queue": observations}
        queued = rdg_compare.parse_scene_recording(
            "branch", entry(False, **trial) + entry(True, **trial)
        )
        first = rdg_compare.summarize(queued, start=2, count=1)["groups"][0]
        self.assertEqual(first["mode"], "rdg-scene-auto")
        self.assertEqual(first["processes"][0]["queue"]["independent"], 1)
        self.assertEqual(first["processes"][0]["queue"]["bytes"], 1024)
        for broken in [
            {"queue": observations[:-1]},
            {"queue": observations[:-1] + [dict(observations[-1], independent=4)]},
            {"arms": ["primary", "graphics"]},
        ]:
            with self.assertRaises(ValueError):
                rdg_compare.parse_scene_recording(
                    "bad branch",
                    entry(False, **trial) + entry(True, **{**trial, **broken}),
                )
        for invalid in [
            {"missing": 1},
            {"verified": 2},
            {"ns": [[[1, 2]]]},
            {"size": [1, 2]},
        ]:
            with self.subTest(invalid=invalid), self.assertRaises(ValueError):
                rdg_compare.parse_scene_recording(
                    "invalid", entry(False) + entry(True, **invalid)
                )

    def test_cli_preserves_input_and_excludes_duplicate_paths(self):
        with tempfile.TemporaryDirectory() as tmp:
            path = Path(tmp) / "run.log"
            path.write_text(fixture(), encoding="utf-8-sig")
            out = Path(tmp) / "results.json"
            rdg_compare.main([str(path), "--start", "3", "-o", str(out)])
            report = out.read_text(encoding="utf-8")
            self.assertEqual(json.loads(report)["groups"][0]["pairs"], 2)
            with redirect_stderr(io.StringIO()), self.assertRaises(SystemExit):
                rdg_compare.main([str(path), str(path), "-o", str(out)])
            self.assertEqual(out.read_text(encoding="utf-8"), report)
            with redirect_stderr(io.StringIO()), self.assertRaises(SystemExit):
                rdg_compare.main([str(path), "-o", str(path)])
            self.assertEqual(path.read_text(encoding="utf-8-sig"), fixture())


if __name__ == "__main__":
    unittest.main()
