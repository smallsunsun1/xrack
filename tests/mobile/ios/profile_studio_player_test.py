import unittest
import tempfile
from pathlib import Path
from profile_studio_player import report


class CaptureTest(unittest.TestCase):
    def test_warmup_missing_frames_resolution_and_stalls(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            file = Path(tmp) / "stream.csv"
            lines = [
                "kind,frame,time_us,width,height,raster_width,raster_height,samples,scale_switches,creation_ns\n"
            ]
            lines.extend(
                f"submit,{i + 1},{4000000 + round(i * 1_000_000 / 60)},1179,2556,1179,1839,1,0,3500000000\n"
                for i in range(422)
            )
            file.write_text("".join(lines))
            result = report(file, 5, 2)
            self.assertEqual(result["frames"], 300)
            self.assertEqual(result["startup_pipeline_ms"], 3500)
            self.assertEqual(result["p95_ms"], 16.667)
            self.assertTrue(result["passes_60hz_p95"])
            self.assertEqual(result["over_60hz_budget"], 0)
            for corrupt in [
                lines[:-5],
                lines[:150] + lines[151:],
                lines[:125] + [lines[125].replace("1839", "919")] + lines[126:],
            ]:
                file.write_text("".join(corrupt))
                with self.assertRaises(ValueError):
                    report(file, 5, 2)


if __name__ == "__main__":
    unittest.main()
