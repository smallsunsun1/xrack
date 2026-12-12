"""Check the generated Python host types against the shared binding fixture."""

import runpy
import sys
import tempfile
import unittest
from pathlib import Path

import xrack
from xrack.stubgen import generate


class GeneratedRecordsTest(unittest.TestCase):
    def test_generated_contract_rejects_reordered_enum_on_open(self) -> None:
        with tempfile.TemporaryDirectory() as directory:
            source = Path(directory) / "entry.xr"
            text = """
                export enum Status { Idle, Ready }
                export component App inherits Window {
                    in-out property <Status> state: Status::Idle;
                }
            """
            source.write_text(text, encoding="utf-8")
            runtime, _ = generate(source, source.with_suffix(".py"))
            generated = runpy.run_path(str(runtime))
            self.assertIsInstance(generated["App"]().state, generated["Status_Idle"])
            source.write_text(text.replace("Idle, Ready", "Ready, Idle"), encoding="utf-8")
            with self.assertRaisesRegex(RuntimeError, "public interface differs"):
                generated["App"]()

    def test_nested_collections_validate_values_and_preserve_empty_int_lists(self) -> None:
        with tempfile.TemporaryDirectory() as directory:
            source = Path(directory) / "entry.xr"
            source.write_text(
                """
                export struct Child { label: string, numbers: [int] }
                export struct Parent { children: [Child] }
                export component App inherits Window {
                    in-out property <Parent> data;
                    pure callback echo(Parent) -> Parent;
                    echo(value) => { value }
                }
                """,
                encoding="utf-8",
            )
            runtime, _ = generate(source, source.with_suffix(".py"))
            generated = runpy.run_path(str(runtime))
            ui = generated["App"]()
            data = generated["Parent"]([generated["Child"]("one", [])])
            ui.data = data
            self.assertEqual(ui.data, data)
            self.assertEqual(ui.echo(data), data)
            invalid = xrack.Record("Child", {"label": 123, "numbers": [1]})
            parent = xrack.Record("Parent", {"children": xrack.RecordList("Child", [invalid])})
            with self.assertRaisesRegex(RuntimeError, r"children\[0\]\.label"):
                ui.set("data", parent)
            self.assertEqual(ui.data, data)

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
