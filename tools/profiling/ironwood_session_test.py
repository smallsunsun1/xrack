"""Stream consistency and presentation accounting regressions."""

from pathlib import Path
import tempfile
import unittest
from ironwood_session import analyze


class SessionTest(unittest.TestCase):
    def setUp(self) -> None:
        d = tempfile.TemporaryDirectory()
        self.addCleanup(d.cleanup)
        self.dir = Path(d.name)
        self.p = self.dir / "window-9-1.stream.csv"
        self.header = "kind,frame,time_us," + ",".join(["f"] * 18) + "\n"
        self.rows = [
            f"submit,{i},{(i - 1) * 10000},{i},3456,2168,3840,2160,4,5,3000,100,5400,3,33,0,0,5300000,4500000,0,0\n"
            for i in range(1, 5)
        ]

    def test_callback_order_and_missing_timestamp(self) -> None:
        self.p.write_text(
            self.header
            + "present,4,1030000\n"
            + "".join(self.rows)
            + "present,1,1000000\npresent,3,1020000\nlost,0,0\n"
        )
        report = analyze(self.dir, warmup=0)
        full = report["full"]
        self.assertEqual(full["unmatched"], 1)
        self.assertEqual(full["over"], 1)
        self.assertEqual(full["worst_ms"], 20)
        self.assertAlmostEqual(full["fps"], 2 / 0.03)
        self.assertEqual(full["rasters"], [(3840, 2160, 4)])

    def test_missing_receipts_do_not_invent_fps(self) -> None:
        self.p.write_text(self.header + "".join(self.rows) + "lost,3,0\n")
        result = analyze(self.dir, warmup=0)
        self.assertIsNone(result["full"]["fps"])
        self.assertEqual(result["lost"], 3)

    def test_reject_truncated_and_invalid_streams(self) -> None:
        for tail in [
            "",
            "present,1,10\npresent,1,11\nlost,0,0\n",
            "lost,0,0\nsubmit,1,0\n",
            self.rows[0] + "lost,0,0\n",
        ]:
            self.p.write_text(self.header + "".join(self.rows) + tail)
            with self.assertRaises(ValueError):
                analyze(self.dir, warmup=0)


if __name__ == "__main__":
    unittest.main()
