"""Check the generated Python host types against the shared binding fixture."""

import runpy
import sys
import tempfile
import unittest
from pathlib import Path

from xrack.stubgen import generate


class GeneratedRecordsTest(unittest.TestCase):
    def test_nested_records_and_enum_payloads(self) -> None:
        with tempfile.TemporaryDirectory() as dirname:
            runtime, stub = generate(Path(sys.argv[1]), Path(dirname) / "ui.py")
            self.assertIn("def rows(self) -> list[SearchRow]", stub.read_text(encoding="utf-8"))
            generated = runpy.run_path(str(runtime))
            ui = generated["HostProbe"]()
            place = generated["Place"]("Shenzhen", ["desktop", "UI"])
            row = generated["SearchRow"]("XRack", place, 0.75)
            ui.rows = [row]
            self.assertEqual(ui.rows, [row])
            self.assertEqual(ui.count, 1)
            self.assertEqual(ui.echo(row), row)
            ready = generated["State_Ready"](place)
            ui.state = ready
            self.assertEqual(ui.state, ready)
            failed = generated["State_Failed"]("network", True)
            ui.state = failed
            self.assertEqual(ui.state, failed)
            with self.assertRaises(AttributeError):
                ui.count = 9
            with self.assertRaisesRegex(RuntimeError, "score"):
                ui.rows = [generated["SearchRow"]("wrong", place, "not a number")]
            with self.assertRaises(TypeError):
                ui.rows = [place]
            seen: list[str] = []
            ui.on_search(seen.append)
            ui.search("XRack")
            self.assertEqual(seen, ["XRack"])


if __name__ == "__main__":
    unittest.main(argv=[sys.argv[0]])
