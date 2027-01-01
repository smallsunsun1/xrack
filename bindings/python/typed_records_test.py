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
                export struct Child { label: string, numbers: [int], dates: [Date] }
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
            data = generated["Parent"]([generated["Child"]("one", [], [])])
            ui.data = data
            self.assertEqual(ui.data, data)
            self.assertEqual(ui.echo(data), data)
            invalid = xrack.Record(
                "Child", {"label": 123, "numbers": [1], "dates": [xrack.Date(2028, 2, 29)]}
            )
            parent = xrack.Record("Parent", {"children": xrack.RecordList("Child", [invalid])})
            with self.assertRaisesRegex(RuntimeError, r"children\[0\]\.label"):
                ui.set("data", parent)
            self.assertEqual(ui.data, data)

    def test_typed_global_members_and_live_models(self) -> None:
        with tempfile.TemporaryDirectory() as dirname:
            runtime, stub = generate(Path(sys.argv[1]), Path(dirname) / "schedule.py")
            generated = runpy.run_path(str(runtime))
            api = stub.read_text(encoding="utf-8")
            self.assertIn("def schedule_holidays(self) -> list[xrack.Date]", api)
            self.assertNotIn("schedule_count.setter", api)
            self.assertNotIn("on_schedule_confirm", api)
            ui = generated["HostProbe"]()
            other = generated["HostProbe"]()
            day = xrack.Date(2028, 2, 29)
            meetings = [
                generated["Appointment"]("Spring", [day], [9, 13]),
                generated["Appointment"]("Open", [], []),
            ]
            ui.schedule_events = meetings
            self.assertEqual(ui.schedule_events, meetings)
            ui.schedule_day = day
            ui.schedule_alarm = xrack.Time(23, 58, 59)
            ui.schedule_scheme = xrack.ColorScheme.Dark
            self.assertEqual(ui.schedule_day, day)
            self.assertEqual(ui.schedule_alarm.second, 59)
            self.assertEqual(ui.schedule_scheme, xrack.ColorScheme.Dark)
            self.assertNotEqual(other.schedule_day, day)
            ui.schedule_holidays = [day]
            self.assertEqual(ui.schedule_count, 1)
            with self.assertRaises(AttributeError):
                ui.schedule_count = 20
            ui.schedule_holidays = []
            self.assertEqual(ui.schedule_holidays, [])
            self.assertEqual(ui.schedule_count, 0)
            self.assertEqual(ui.schedule_next_day(day), day)
            ui.on_schedule_next_day(lambda d: xrack.Date(d.year, 3, 1))
            self.assertEqual(ui.schedule_next_day(day), xrack.Date(2028, 3, 1))
            seen: list[xrack.Date] = []
            sub = ui.connect_schedule_changed(seen.append)
            ui.schedule_confirm()
            sub.disconnect()
            ui.schedule_confirm()
            self.assertEqual(seen, [day])
            ui.string_model("Schedule.notes").append("memo")
            self.assertEqual(ui.schedule_notes, ["memo"])
            item = generated["SearchRow"]("Match", generated["Place"]("Local", []), 2.5)
            ui.schedule_saved = [item]
            model = ui.record_model("Schedule.saved")
            model.append(model[0])
            self.assertEqual(ui.schedule_saved, [item, item])
            key = model.key(0)
            model.move_row(0, 1)
            self.assertEqual(model.index_of(key), 1)
            del model[-1]
            self.assertIsNone(model.index_of(key))
            previous = model[0]
            ui.schedule_saved = []
            self.assertEqual(len(model), 0)
            model.insert(0, previous)
            self.assertEqual(ui.schedule_saved, [item])
            orphan = other.record_model("Schedule.saved")
            del other
            with self.assertRaisesRegex(RuntimeError, "closed"):
                orphan.append(previous)
            with self.assertRaises(RuntimeError):
                ui.get("HostProbe.count")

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
