"""Exercise packing and editor restores without GitHub or a GPU."""

import hashlib
import json
from pathlib import Path
import tempfile
import unittest
import zipfile

from tools.example_assets.pack import build
from tools.example_assets.prepare import restore


class PackTest(unittest.TestCase):
    def setUp(self) -> None:
        folder = tempfile.TemporaryDirectory()
        self.addCleanup(folder.cleanup)
        root = Path(folder.name)
        self.example = root / "demo"
        self.source = self.example / "assets" / "tree.glb"
        self.manifest = self.source.with_name("SOURCES.json")
        self.output = root / "demo-v1.zip"
        self.editor = root / "checkout" / "assets"
        self.source.parent.mkdir(parents=True)
        self.source.write_bytes(b"mesh")
        (self.example / "CREDITS.md").write_text("Artist", encoding="utf-8")
        digest = hashlib.sha256(self.source.read_bytes()).hexdigest()
        self.manifest.write_text(
            json.dumps({"schema": 1, "assets": {"tree.glb": {"sha256": digest}}}),
            encoding="utf-8",
        )

    def test_reproducible_archive_excludes_local_files(self) -> None:
        self.source.with_name("notes.txt").write_text("local", encoding="utf-8")
        digest = build(self.example, self.output, {".glb"})
        second = self.output.with_name("demo-v2.zip")
        self.assertEqual(digest, build(self.example, second, {".glb"}))
        with zipfile.ZipFile(self.output) as pack:
            self.assertEqual(
                set(pack.namelist()),
                {"assets/SOURCES.json", "assets/tree.glb", "CREDITS.md"},
            )
            self.assertEqual(pack.read("assets/tree.glb"), b"mesh")
        with self.assertRaises(FileExistsError):
            build(self.example, self.output, {".glb"})

    def test_unreviewed_or_corrupt_files_are_rejected(self) -> None:
        extra = self.source.with_name("new.glb")
        extra.write_bytes(b"unknown")
        with self.assertRaisesRegex(ValueError, "unlisted"):
            build(self.example, self.output, {".glb"})
        extra.unlink()
        self.source.write_bytes(b"mismatch")
        with self.assertRaisesRegex(ValueError, "unreviewed"):
            build(self.example, self.output, {".glb"})
        with self.assertRaisesRegex(ValueError, "checksum"):
            restore(self.editor, self.manifest, [self.source])
        self.assertFalse((self.editor / "tree.glb").exists())
        self.assertFalse(self.output.exists())

    def test_digest_cannot_be_omitted_or_null(self) -> None:
        for entry in [{}, {"sha256": None}]:
            self.manifest.write_text(
                json.dumps({"schema": 1, "assets": {"tree.glb": entry}}),
                encoding="utf-8",
            )
            with self.assertRaises((KeyError, ValueError)):
                build(self.example, self.output, {".glb"})
            self.assertFalse(self.output.exists())

    def test_restore_preserves_editor_changes(self) -> None:
        restore(self.editor, self.manifest, [self.source])
        local = self.editor / "tree.glb"
        self.assertEqual(local.read_bytes(), b"mesh")
        original = local.stat().st_mtime_ns
        restore(self.editor, self.manifest, [self.source])
        self.assertEqual(local.stat().st_mtime_ns, original)
        local.write_bytes(b"local work")
        with self.assertRaisesRegex(ValueError, "differs"):
            restore(self.editor, self.manifest, [self.source])
        self.assertEqual(local.read_bytes(), b"local work")


if __name__ == "__main__":
    unittest.main()
