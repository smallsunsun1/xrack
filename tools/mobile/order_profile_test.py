"""Regression coverage for embedded phase attribution and paired runs."""

from pathlib import Path
from tempfile import TemporaryDirectory
from unittest import TestCase, main

from motion_profile import touch, validate

from order_profile import COLUMNS, parse
from order_report import write_report


class FrameTests(TestCase):
    def fixture(self) -> str:
        return (
            ",".join(COLUMNS)
            + "\n"
            + "".join(
                f"{step},4000,1,9000," + ",".join(["1000"] * 9) + "\n"
                for step in range(72)
            )
        )

    def test_requires_ordered_non_overlapping_submitted_samples(self) -> None:
        text = self.fixture()
        self.assertEqual(len(parse(text)), 72)
        for bad in [
            text.replace("4000,1", "4000,0", 1),
            text.replace("9000", "12000", 1),
            text.replace("1000", "-1000", 1),
            text.replace("\n0,", "\n1,", 1),
            "\n".join(text.splitlines()[:-1]),
        ]:
            with self.assertRaises(ValueError):
                parse(bad)

    def test_motion_requires_input_and_complete_submissions(self) -> None:
        rows = [line.split(",", 2)[-1] for line in self.fixture().splitlines()]
        text = "\n".join(rows) + "\ndone 64 72"
        count, frames = validate("MotionDrag", text)
        self.assertEqual((count, len(frames)), (64, 72))
        for bad in [
            text.replace("done 64", "done 0"),
            text.replace("64 72", "64 71"),
            text.replace("1,9000", "0,9000"),
            text.replace("1,9000", "1,12000", 1),
        ]:
            with self.assertRaises(ValueError):
                validate("MotionDrag", bad)

    def test_motion_strokes_use_the_current_viewport(self) -> None:
        calls: list[tuple[str, ...]] = []
        for scene in ("MotionList", "MotionCards", "MotionDrag"):
            touch(scene, 360, 720, lambda *args: calls.append(args))
        self.assertEqual(
            calls,
            [
                ("180", "540", "180", "180"),
                ("180", "540", "180", "180"),
                ("60", "360", "300", "360"),
                ("300", "360", "60", "360"),
            ],
        )

    def test_report_excludes_warmup_and_requires_pairs(self) -> None:
        with TemporaryDirectory() as temp:
            folder = Path(temp)
            report = folder / "report.html"
            for os in ("android", "ios"):
                for version in ("base", "fast"):
                    (folder / f"{version}-{os}-1.csv").write_text(self.fixture())
            write_report(folder, report, parse, 1)
            html = report.read_text()
            self.assertNotIn("DATA_HERE", html)
            self.assertEqual(html.count('"step":8,'), 4)
            self.assertNotIn('"step":7,', html)
            with self.assertRaises(FileNotFoundError):
                write_report(folder, report, parse, 2)


if __name__ == "__main__":
    main()
