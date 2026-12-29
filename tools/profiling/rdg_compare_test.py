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


class CompareTest(unittest.TestCase):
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
