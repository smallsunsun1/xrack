"""Fail on incomplete SDK declarations before invoking a platform toolchain."""

import json
import unittest

import host_types


class HostTypes(unittest.TestCase):
    def setUp(self) -> None:
        self.types = json.loads(
            (host_types.HOST / "types.json").read_text(encoding="utf-8")
        )
        self.contract = json.loads(
            (host_types.HOST / "capabilities.json").read_text(encoding="utf-8")
        )

    def test_registry_and_c_signatures_agree(self) -> None:
        host_types.validate(self.types, self.contract)
        self.types[0]["c"] = "int8_t"
        with self.assertRaisesRegex(ValueError, "C ABI signature mismatch"):
            host_types.validate(self.types, self.contract)

    def test_rejects_reserved_tags_duplicates_and_unsupported_targets(self) -> None:
        for field, value in [
            ("kind", 6),
            ("kind", self.types[1]["kind"]),
            ("variant", self.types[1]["variant"]),
            ("model", "false"),
            ("cpp", None),
        ]:
            with self.subTest(field=field, value=value):
                modified = [{**self.types[0], field: value}, *self.types[1:]]
                with self.assertRaises(ValueError):
                    host_types.validate(modified, self.contract)
        self.contract["optional"]["AsyncVoid"][1].append("jvm")
        with self.assertRaisesRegex(ValueError, "unknown target"):
            host_types.validate(self.types, self.contract)

    def test_globals_are_qualified_and_never_leak_sibling_window_members(self) -> None:
        components = {
            "Main": {"global": False, "properties": {"count": {"writable": True}}},
            "Other": {"global": False, "properties": {"private": {"writable": True}}},
            "Schedule": {"global": True, "properties": {"count": {"writable": False}}},
        }
        self.assertEqual(
            host_types.host_members(components, "Main", "properties"),
            [
                ("count", "count", {"writable": True}),
                ("schedule-count", "Schedule.count", {"writable": False}),
            ],
        )


if __name__ == "__main__":
    unittest.main()
