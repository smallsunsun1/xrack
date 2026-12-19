"""Check Ironwood's reviewed asset set offline. Recheck rights at the source on updates."""

import hashlib
import json
from pathlib import Path
import unittest

ROOT: Path = Path(__file__).parent


class AssetLicensesTest(unittest.TestCase):
    def test_reviewed_files_and_sources(self) -> None:
        assets: Path = ROOT / "assets"
        index = json.loads((assets / "SOURCES.json").read_text(encoding="utf-8"))
        credits: str = (ROOT / "CREDITS.md").read_text(encoding="utf-8")
        legal = index["legal_code"]
        self.assertEqual(legal["id"], "CC0-1.0")
        expected: dict[str, str] = {legal["file"]: legal["sha256"]}
        for pack in index["packs"].values():
            self.assertEqual(pack["license"], legal["id"])
            self.assertIn(pack["author"], credits)
            self.assertRegex(pack["commit"], r"^[a-f0-9]{40}$")
            notice = pack["notice"]
            url: str = f"{pack['repository']}/blob/{pack['commit']}/{notice['path']}"
            self.assertIn(url, credits)
            self.assertIn(f"assets/{notice['local']}", credits)
            expected[notice["local"]] = notice["sha256"]
        for filename, entry in index["assets"].items():
            self.assertNotIn(filename, expected)
            expected[filename] = entry["sha256"]
            if filename in {
                "ground.png",
                "commands.png",
                "portraits.png",
                "iron.png",
                "legends.png",
                "maneuvers.png",
                "treasures.png",
            }:
                self.assertEqual(entry["generator"], "OpenAI ImageGen")
                prompts = (ROOT / "ART.md").read_text(encoding="utf-8")
                self.assertIn(f"[{filename}](assets/{filename})", prompts)
                self.assertTrue(entry["origin"])
                continue
            if filename in {
                "ridge.glb",
                "twin_ridge.glb",
                "twin_scree.glb",
                "twin_crossings.glb",
                "twin_underbrush.glb",
                "clash.wav",
                "fall.wav",
                "horn.wav",
                "scree.glb",
                "hearth.glb",
                "reliquary.glb",
                "warden.glb",
                "beacon.glb",
                "spring.glb",
                "caravan.glb",
                "outpost.glb",
                "crossings.glb",
                "pine.glb",
                "fir.glb",
                "underbrush.glb",
                "orders.svg",
                "starfall.svg",
                "arcana.svg",
                "chassis.svg",
            }:
                self.assertTrue(entry["origin"])
                continue
            self.assertIn(entry["pack"], index["packs"])
            self.assertTrue(entry["sources"], filename)
            for source in entry["sources"]:
                self.assertTrue(source["path"], filename)
                self.assertRegex(source["git_blob"], r"^[a-f0-9]{40}$")
        present: set[str] = {
            path.relative_to(assets).as_posix()
            for path in assets.rglob("*")
            if path.is_file()
        }
        downloaded = ROOT / "bundle" / "assets"
        packed = {p.name for p in downloaded.glob("*") if p.is_file()}
        self.assertFalse(packed & present)
        self.assertEqual(present | packed, {"SOURCES.json", *expected})
        for name, digest in expected.items():
            with self.subTest(file=name):
                root = downloaded if name in packed else assets
                actual: str = hashlib.sha256((root / name).read_bytes()).hexdigest()
                self.assertEqual(
                    actual, digest, f"review source and license for {name}"
                )


if __name__ == "__main__":
    unittest.main()
