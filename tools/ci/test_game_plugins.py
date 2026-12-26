"""Exercise the Cargo plugin index without building any external code."""

import io
import json
from pathlib import Path
import sys
import tarfile
from tempfile import TemporaryDirectory
import unittest

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "release"))
import game_plugins as packages


class PluginArchiveTests(unittest.TestCase):
    def setUp(self) -> None:
        temp = TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.root = Path(temp.name)

    def package(
        self, name: str, requires: str = "", api: int = 1, extra: str = ""
    ) -> Path:
        base = f"{name}-1.0.0"
        path = self.root / f"{base}.crate"
        manifest = f'[package]\nname="{name}"\nversion="1.0.0"\n[package.metadata.xrack]\napi={api}\nmodule="test.{name}"\n'
        if requires:
            manifest += f'requires={{"test.{requires}"=1}}\n'
        files = {"Cargo.toml": manifest, "src/lib.rs": "pub struct Example;"}
        if extra:
            files[extra] = "extra"
        with tarfile.open(path, "w:gz") as archive:
            for filename, contents in files.items():
                member = tarfile.TarInfo(f"{base}/{filename}")
                data = contents.encode()
                member.size = len(data)
                archive.addfile(member, io.BytesIO(data))
        return path

    def test_dependency_order_and_integrity(self) -> None:
        self.package("meter", "power")
        with self.assertRaisesRegex(ValueError, "needs"):
            packages.catalog(self.root)
        self.package("power")
        index = packages.catalog(self.root)
        self.assertEqual(
            [entry["module"] for entry in index["modules"]],
            ["test.power", "test.meter"],
        )
        (self.root / "plugins.json").write_text(json.dumps(index))
        self.assertEqual(packages.verify(self.root, self.root / "installed"), index)
        self.assertTrue((self.root / "installed/meter-1.0.0/src/lib.rs").is_file())
        self.package("meter", "power", extra="changed")
        with self.assertRaisesRegex(ValueError, "changed"):
            packages.verify(self.root)

    def test_rejects_cycles_invalid_host_and_parent_entries(self) -> None:
        self.package("first", "second")
        self.package("second", "first")
        with self.assertRaisesRegex(ValueError, "cycle"):
            packages.catalog(self.root)
        with self.assertRaisesRegex(ValueError, "incompatible"):
            packages.inspect_crate(self.package("next", api=2))
        with self.assertRaisesRegex(ValueError, "Unsupported"):
            packages.inspect_crate(self.package("bad", extra="../escape"))
