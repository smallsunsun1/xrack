"""Local game packaging, incremental installation and rollback regressions."""

import json
import os
import random
import unittest
import zlib
from collections.abc import Iterator
from pathlib import Path
from tempfile import TemporaryDirectory
from typing import BinaryIO
from unittest.mock import patch

import game_bundle as bundle
import game_bundle_action as action


class BundleTest(unittest.TestCase):
    def setUp(self) -> None:
        fixture = TemporaryDirectory()
        self.addCleanup(fixture.cleanup)
        self.root = Path(fixture.name)
        self.source = self.root / "工作目录"
        self.audio = self.source / "语音" / "第一幕.wav"
        self.audio.parent.mkdir(parents=True)
        self.audio.write_bytes(
            random.Random(42).randbytes(bundle.BLOCK) + b"sound" * 200
        )
        (self.audio.parent / "private.notes").write_bytes(b"unused")
        (self.source / "player.exe").write_bytes(b"game")
        (self.source / "runtime.dll").write_bytes(b"runtime")
        (self.source / "license.txt").write_bytes(b"")
        (self.source / "intro.mp4").write_bytes(b"frame" * 300)
        self.recipe: bundle.Record = {
            "target": "windows-x86_64",
            "build": "day1",
            "entry": "player.exe",
            "required": ["runtime.dll", "license.txt"],
            "chunks": {
                "core": ["player.exe", "runtime.dll", "license.txt"],
                "voice": [{"tree": "语音", "extensions": [".wav"]}],
                "movies": ["intro.mp4"],
            },
        }
        self.full = self.root / "delivery"
        self.base = self.root / "initial"
        self.patch = self.root / "delta"
        self.latest = self.root / "relocated" / "版本 2"

    def test_build_receipt_matches_bytes_not_paths_or_timestamps(self) -> None:
        player = self.source / "player.exe"
        art = self.source / "material"
        art.write_bytes(b"0.73")
        meta = art.stat()
        refs = {"mesh/violin.glb": art}
        outputs = {"play.exe": player}
        first = bundle.player_receipt(refs, outputs)
        self.assertNotIn(str(self.source), bundle.encode(first).decode())
        art.write_bytes(b"0.59")
        os.utime(art, ns=(meta.st_atime_ns, meta.st_mtime_ns))
        second = bundle.player_receipt(refs, outputs)
        self.assertNotEqual(first["sources"], second["sources"])
        self.assertEqual(first["artifacts"], second["artifacts"])
        player.write_bytes(b"new!")
        self.assertNotEqual(
            second["artifacts"], bundle.player_receipt(refs, outputs)["artifacts"]
        )

    def test_build_receipt_rejects_ambiguous_or_escaping_names(self) -> None:
        player = self.source / "player.exe"
        for src, artifacts in [
            ({"../wrong": player}, {"play.exe": player}),
            ({"a": player, "A": player}, {"play.exe": player}),
            ({"a": player}, {"content/art": player}),
            ({"a": player}, {}),
        ]:
            with self.assertRaises(ValueError):
                bundle.player_receipt(src, artifacts)

    def test_declared_files_produce_identical_full_and_incremental_bundles(
        self,
    ) -> None:
        inputs = self.root / "mapping.json"
        recipe = self.root / "recipe.json"
        files = {
            name: str(self.source / name)
            for name in bundle.inventory(self.source, self.recipe)
        }
        inputs.write_text(json.dumps(files), encoding="utf8")
        recipe.write_text(json.dumps(self.recipe), encoding="utf8")
        first = self.root / "first.xrpkg"
        first.mkdir()
        manifest = self.root / "first.release.json"
        action.build(inputs, recipe, first, manifest, True, None)
        self.assertEqual(manifest.read_bytes(), (first / bundle.INDEX).read_bytes())
        bundle.pack(self.source, self.recipe, self.full, content_defined=True)
        for path in self.full.iterdir():
            self.assertEqual(path.read_bytes(), (first / path.name).read_bytes())
        bundle.install(first, self.base)
        # A downstream action needs only the small index from the previous rule.
        for path in first.iterdir():
            path.unlink()
        self.audio.write_bytes(b"header" + self.audio.read_bytes())
        self.recipe["build"] = "day2"
        recipe.write_text(json.dumps(self.recipe), encoding="utf8")
        action.build(
            inputs, recipe, self.patch, self.root / "next.json", False, manifest
        )
        self.assertEqual(bundle.release(self.patch)["version"], 2)
        bundle.install(self.patch, self.latest, self.base)
        self.assertEqual(
            self.audio.read_bytes(), (self.latest / "语音/第一幕.wav").read_bytes()
        )

    def test_parallel_compression_matches_serial_through_patch_and_repair(self) -> None:
        self.audio.write_bytes(b"tone" * bundle.BLOCK + self.audio.read_bytes())
        other = self.root / "serial"
        serial = bundle.pack(
            self.source, self.recipe, other, content_defined=True, compression_level=3
        )
        parallel = bundle.pack(
            self.source,
            self.recipe,
            self.full,
            content_defined=True,
            workers=4,
            compression_level=3,
        )
        self.assertEqual(serial, parallel)
        for item in other.iterdir():
            self.assertEqual(item.read_bytes(), (self.full / item.name).read_bytes())
        bundle.install(self.full, self.base)
        self.audio.write_bytes(b"intro" + self.audio.read_bytes())
        self.recipe["build"] = "day2"
        bundle.pack(
            self.source,
            self.recipe,
            self.patch,
            self.full,
            workers=3,
            compression_level=2,
        )
        bundle.install(self.patch, self.latest, self.base)
        raw = self.root / "uncompressed"
        index = bundle.pack(
            self.source,
            self.recipe,
            raw,
            content_defined=True,
            workers=2,
            compression_level=0,
        )
        for item in index["files"].values():
            for _, _, stored, size in bundle.extents(item, 2):
                self.assertEqual(size, stored)
        (self.latest / "runtime.dll").write_bytes(b"broken")
        healthy = self.root / "repaired"
        bundle.install(raw, healthy, repair_from=self.latest)
        self.assertEqual((healthy / "runtime.dll").read_bytes(), b"runtime")
        bundle.verify(healthy, raw)

    def test_worker_failure_does_not_publish_a_release(self) -> None:
        with (
            patch.object(
                bundle, "compress_block", side_effect=OSError("failed to compress")
            ),
            self.assertRaisesRegex(OSError, "failed to compress"),
        ):
            bundle.pack(self.source, self.recipe, self.full, workers=2)
        self.assertFalse(self.full.exists())
        for workers, level in [(0, 1), (17, 1), (1, 10), (1, -1)]:
            with self.assertRaises(ValueError):
                bundle.pack(
                    self.source,
                    self.recipe,
                    self.full,
                    workers=workers,
                    compression_level=level,
                )
            self.assertFalse(self.full.exists())

    def test_compact_action_writes_a_full_publisher_manifest(self) -> None:
        inputs = self.root / "inputs.json"
        recipe = self.root / "recipe.json"
        files = {
            k: str(self.source / k) for k in bundle.inventory(self.source, self.recipe)
        }
        inputs.write_bytes(bundle.encode(files))
        recipe.write_bytes(bundle.encode(self.recipe))
        manifest = self.root / "original.json"
        action.build(inputs, recipe, self.full, manifest, False, None)
        bundle.install(self.full, self.base)
        (self.source / "runtime.dll").write_bytes(b"new")
        self.recipe["build"] = "day2"
        recipe.write_bytes(bundle.encode(self.recipe))
        second = self.root / "second.json"
        action.build(
            inputs,
            recipe,
            self.patch,
            second,
            False,
            manifest,
            workers=3,
            compression_level=3,
            compact_update=True,
        )
        self.assertFalse((self.patch / bundle.INDEX).exists())
        self.assertEqual(
            set(bundle.load(self.patch / bundle.UPDATE)["changes"]), {"runtime.dll"}
        )
        self.assertEqual(set(bundle.load(second)["files"]), set(files))
        bundle.install(self.patch, self.latest, self.base)
        self.assertEqual(
            bundle.verify(self.latest)["content_id"],
            bundle.content_id(bundle.load(second)),
        )
        self.recipe["build"] = "day3"
        recipe.write_bytes(bundle.encode(self.recipe))
        action.build(
            inputs,
            recipe,
            self.root / "day3",
            self.root / "third.json",
            False,
            second,
            compact_update=True,
        )
        bundle.install(self.root / "day3", self.root / "last", self.latest)
        self.assertEqual((self.root / "last/runtime.dll").read_bytes(), b"new")
        with self.assertRaisesRegex(ValueError, "previous release"):
            action.build(
                inputs,
                recipe,
                self.root / "invalid",
                self.root / "none.json",
                True,
                None,
                compact_update=True,
            )

    def test_matching_files_skip_boundary_scan_but_same_size_edits_do_not(self) -> None:
        bundle.pack(self.source, self.recipe, self.full, content_defined=True)
        movie = self.source / "intro.mp4"
        original = movie.stat()
        movie.write_bytes(b"paint" * 300)
        os.utime(movie, ns=(original.st_atime_ns, original.st_mtime_ns))
        self.assertEqual(movie.stat().st_size, original.st_size)
        scanned: list[str] = []
        split = bundle.pieces

        def observe(source: BinaryIO, version: int) -> Iterator[bytes]:
            scanned.append(Path(source.name).name)
            return split(source, version)

        with patch.object(bundle, "pieces", observe):
            bundle.pack(self.source, self.recipe, self.patch, self.full, workers=2)
        self.assertIn("intro.mp4", scanned)
        self.assertNotIn(self.audio.name, scanned)
        bundle.install(self.full, self.base)
        bundle.install(self.patch, self.latest, self.base)
        self.assertEqual((self.latest / "intro.mp4").read_bytes(), b"paint" * 300)
        self.assertEqual(
            (self.latest / "语音/第一幕.wav").read_bytes(), self.audio.read_bytes()
        )

    def test_compact_update_survives_a_different_installation_route(self) -> None:
        dropped = self.audio.with_name("retired.wav")
        dropped.write_bytes(b"retired")
        full = bundle.pack(self.source, self.recipe, self.full, content_defined=True)
        legacy = self.root / "old-v1"
        classic = bundle.pack(self.source, self.recipe, legacy)
        self.assertEqual(bundle.content_id(classic), bundle.content_id(full))
        bundle.install(legacy, self.base)
        dropped.unlink()
        self.audio.with_name("added.wav").write_bytes(b"added")
        (self.source / "runtime.dll").write_bytes(b"updated")
        self.recipe["build"] = "day2"
        second = self.root / "second"
        bundle.pack(self.source, self.recipe, second, content_defined=True)
        bundle.pack(self.source, self.recipe, self.patch, self.full)
        out = self.root / "transfer"
        info = bundle.compact(self.patch, self.full, out)
        self.assertEqual(info["removed_files"], 1)
        self.assertEqual(info["changed_files"], 2)
        self.assertLess(info["compact_index_bytes"], info["original_index_bytes"])
        self.assertFalse((out / bundle.INDEX).exists())
        manifest = bundle.load(out / bundle.UPDATE)
        self.assertNotIn("player.exe", manifest["changes"])
        self.assertNotIn("语音/第一幕.wav", manifest["changes"])
        bundle.install(out, self.latest, self.base, resume=True)
        self.assertFalse((self.latest / "语音/retired.wav").exists())
        self.assertEqual((self.latest / "语音/added.wav").read_bytes(), b"added")
        self.assertEqual(
            bundle.verify(self.latest, second)["content_id"], info["content_id"]
        )
        bundle.verify(self.latest, out, base=self.base)
        # Chain another publisher patch to a compact installation.
        self.recipe["build"] = "day3"
        self.audio.write_bytes(b"caption" + self.audio.read_bytes())
        patch3 = self.root / "third-update"
        bundle.pack(self.source, self.recipe, patch3, self.patch)
        installed3 = self.root / "third-installed"
        bundle.install(patch3, installed3, self.latest)
        self.assertEqual(
            (installed3 / "语音/第一幕.wav").read_bytes(), self.audio.read_bytes()
        )

    def test_compact_update_preserves_optional_groups_and_rejects_bad_bases(
        self,
    ) -> None:
        bundle.pack(self.source, self.recipe, self.full, content_defined=True)
        bundle.install(self.full, self.base, chunks=["core"])
        self.recipe["build"] = "day2"
        bundle.pack(self.source, self.recipe, self.patch, self.full)
        transport = self.root / "transfer"
        info = bundle.compact(self.patch, self.full, transport)
        self.assertEqual(info["changed_files"], 0)
        with self.assertRaisesRegex(ValueError, "previous installation"):
            bundle.install(transport, self.latest)
        with self.assertRaises(ValueError):
            bundle.install(transport, self.latest, self.base)
        partial = self.root / "core-only"
        bundle.install(transport, partial, self.base, chunks=["core"])
        self.assertEqual(
            set(bundle.verify(partial, self.patch)["not_installed"]),
            {"voice", "movies"},
        )
        with self.assertRaisesRegex(ValueError, "wrong compact update base"):
            bundle.install(transport, self.latest, partial, chunks=["core"])
        (self.base / "player.exe").write_bytes(b"evil")
        with self.assertRaisesRegex(
            ValueError, "block|corrupt|changed|verification|damaged"
        ):
            bundle.install(transport, self.latest, self.base, chunks=["core"])
        self.assertFalse(self.latest.exists())

    def test_compact_update_checks_manifest_before_publication(self) -> None:
        bundle.pack(self.source, self.recipe, self.full, content_defined=True)
        bundle.install(self.full, self.base)
        self.recipe["build"] = "day2"
        (self.source / "runtime.dll").write_bytes(b"new runtime")
        bundle.pack(self.source, self.recipe, self.patch, self.full)
        transport = self.root / "transport"
        bundle.compact(self.patch, self.full, transport)
        marker = transport / bundle.UPDATE
        original = bundle.load(marker)
        for change in [
            {"remove": ["../sibling"]},
            {"format": "future"},
            {"remove": ["runtime.dll"]},
            {"changes": {}},
            {"remove": ["license.txt", "license.txt"]},
            {"id": "bad"},
        ]:
            altered = {**original, **change}
            if "id" not in change:
                altered["id"] = bundle.fingerprint(altered)
            marker.write_bytes(bundle.encode(altered))
            with self.assertRaises(ValueError):
                bundle.install(transport, self.latest, self.base)
            self.assertFalse(self.latest.exists())
        marker.write_bytes(bundle.encode(original))
        (transport / bundle.INDEX).write_bytes((self.patch / bundle.INDEX).read_bytes())
        with self.assertRaisesRegex(ValueError, "ambiguous"):
            bundle.install(transport, self.latest, self.base)
        self.assertFalse(self.latest.exists())

    def test_declared_inputs_cannot_expand_into_ambient_files(self) -> None:
        files = {
            name: self.source / name
            for name in bundle.inventory(self.source, self.recipe)
        }
        self.audio.with_name("ambient.wav").write_bytes(b"private")
        groups = bundle.inventory(files, self.recipe)
        self.assertNotIn("语音/ambient.wav", groups)
        extra = {**files, "other.txt": self.source / "player.exe"}
        with self.assertRaisesRegex(ValueError, "no install group"):
            bundle.inventory(extra, self.recipe)
        del files["license.txt"]
        with self.assertRaisesRegex(ValueError, "missing declared game input"):
            bundle.inventory(files, self.recipe)
        del files["语音/第一幕.wav"]
        with self.assertRaises(ValueError):
            bundle.inventory(files, self.recipe)

    def test_resume_keeps_whole_blocks_and_replaces_torn_writes(self) -> None:
        source = self.source / "intro.mp4"
        source.write_bytes(random.Random(84).randbytes(bundle.BLOCK * 3 + 73))
        bundle.pack(self.source, self.recipe, self.full)
        parts = self.root / "partial"
        chunks = ["movies"]
        original = bundle.read_block

        def interrupt(stream: BinaryIO, offset: int, stored: int, size: int) -> bytes:
            if (
                Path(stream.name).name == bundle.stored_chunk("movies")
                and offset >= 3 * bundle.BLOCK
            ):
                raise OSError("disconnected")
            return original(stream, offset, stored, size)

        with (
            patch.object(bundle, "read_block", interrupt),
            self.assertRaisesRegex(OSError, "disconnected"),
        ):
            bundle.install(self.full, parts, chunks=chunks, resume=True)
        self.assertFalse(parts.exists())
        work = bundle.resume_directory(parts)
        staged = work / "tree" / "intro.mp4"
        self.assertEqual(staged.stat().st_size, 3 * bundle.BLOCK)
        with staged.open("r+b") as f:
            f.seek(bundle.BLOCK + 35)
            f.write(b"damaged")
            f.truncate(3 * bundle.BLOCK + 3)
        with self.assertRaisesRegex(ValueError, "different installation"):
            bundle.install(self.full, parts, resume=True)
        with self.assertRaisesRegex(ValueError, "budget"):
            bundle.install(self.full, parts, chunks=chunks, limit=3, resume=True)
        with patch.object(bundle, "read_block", wraps=original) as reads:
            result = bundle.install(self.full, parts, chunks=chunks, resume=True)
        offsets = [
            item.args[1]
            for item in reads.call_args_list
            if Path(item.args[0].name).name == bundle.stored_chunk("movies")
        ]
        self.assertEqual(offsets, [bundle.BLOCK, 3 * bundle.BLOCK])
        self.assertGreaterEqual(
            result["resume"]["verified_staged_bytes"], 2 * bundle.BLOCK
        )
        self.assertFalse(work.exists())
        self.assertEqual(source.read_bytes(), (parts / source.name).read_bytes())
        self.assertEqual(bundle.verify(parts, self.full)["not_installed"], ["voice"])

    def test_resume_checks_receipt_and_recovers_publication_of_a_patch(self) -> None:
        bundle.pack(self.source, self.recipe, self.full, content_defined=True)
        bundle.install(self.full, self.base)
        self.audio.write_bytes(b"header" + self.audio.read_bytes())
        self.recipe["build"] = "day2"
        bundle.pack(self.source, self.recipe, self.patch, base=self.full)
        publish = bundle.publish

        def interrupt(src: Path, dest: Path) -> None:
            if dest == self.latest:
                raise OSError("not published")
            publish(src, dest)

        with (
            patch.object(bundle, "publish", interrupt),
            self.assertRaisesRegex(OSError, "not published"),
        ):
            bundle.install(self.patch, self.latest, self.base, resume=True)
        self.assertFalse(self.latest.exists())
        work = bundle.resume_directory(self.latest)
        (work / "tree" / bundle.RECEIPT).write_bytes(b"{")
        with self.assertRaisesRegex(ValueError, "missing patch base"):
            bundle.install(self.patch, self.latest, resume=True)
        with self.assertRaisesRegex(ValueError, "different installation"):
            bundle.install(self.full, self.latest, resume=True)
        for group in self.recipe["chunks"]:
            (self.patch / bundle.stored_chunk(group)).unlink()
        stats = bundle.install(self.patch, self.latest, self.base, resume=True)
        self.assertEqual(stats["resume"]["container_bytes_read"], 0)
        self.assertEqual(stats["resume"]["written_bytes"], 0)
        bundle.verify(self.latest, self.patch)
        bundle.verify(self.base, self.full)
        self.assertFalse(work.exists())

    def test_resume_rejects_links_unlisted_content_and_overlapping_writers(
        self,
    ) -> None:
        idx = bundle.pack(self.source, self.recipe, self.full)
        args = (self.latest, idx, set(self.recipe["chunks"]), idx["files"], True)
        with (
            self.assertRaisesRegex(RuntimeError, "interrupted"),
            bundle.install_tree(*args) as (root, _),
        ):
            with self.assertRaises(OSError):
                bundle.install(self.full, self.latest, resume=True)
            (root / "foreign.dll").write_bytes(b"extra")
            raise RuntimeError("interrupted")
        with self.assertRaisesRegex(ValueError, "unexpected staged"):
            bundle.install(self.full, self.latest, resume=True)
        (root / "foreign.dll").unlink()
        player = root / "player.exe"
        player.write_bytes(b"oversized staged player")
        with self.assertRaisesRegex(ValueError, "oversized staged"):
            bundle.install(self.full, self.latest, resume=True)
        player.unlink()
        player.hardlink_to(self.source / "player.exe")
        with self.assertRaisesRegex(ValueError, "private staged file"):
            bundle.install(self.full, self.latest, resume=True)
        self.assertEqual((self.source / "player.exe").read_bytes(), b"game")
        self.assertFalse(self.latest.exists())

    def test_resume_repair_rechecks_previous_work(self) -> None:
        index = bundle.pack(self.source, self.recipe, self.full, content_defined=True)
        bundle.install(self.full, self.base)
        with (
            self.assertRaises(RuntimeError),
            bundle.install_tree(
                self.latest, index, set(self.recipe["chunks"]), index["files"], True
            ) as (root, _),
        ):
            (root / "player.exe").write_bytes(b"game")
            (root / "runtime.dll").write_bytes(b"BAD")
            raise RuntimeError("interrupted")
        (self.base / "player.exe").write_bytes(b"BAD")
        (self.full / bundle.stored_chunk("core")).unlink()
        report = bundle.install(
            self.full, self.latest, repair_from=self.base, resume=True
        )
        self.assertEqual(report["resume"]["verified_staged_bytes"], 4)
        self.assertEqual(report["repair"]["container_bytes_read"], 0)
        bundle.verify(self.latest, self.full)
        self.assertEqual((self.base / "player.exe").read_bytes(), b"BAD")

    def test_deterministic_and_optional_install(self) -> None:
        a = bundle.pack(self.source, self.recipe, self.full)
        self.recipe["chunks"]["core"].reverse()
        b = bundle.pack(self.source, self.recipe, self.patch)
        self.assertEqual(a, b)
        for path in self.full.iterdir():
            self.assertEqual(path.read_bytes(), (self.patch / path.name).read_bytes())
        self.assertNotIn("private.notes", str(a))
        (self.full / "movies.xrc").unlink()
        bundle.install(self.full, self.base, chunks=["voice"])
        report = bundle.verify(self.base, self.full)
        self.assertEqual(set(report["chunks"]), {"voice", "core"})
        self.assertFalse((self.base / "intro.mp4").exists())
        self.assertEqual(
            (self.base / "语音/第一幕.wav").read_bytes(), self.audio.read_bytes()
        )
        with self.assertRaises(OSError):
            bundle.install(self.full, self.latest)
        self.assertFalse(self.latest.exists())
        self.assertFalse(list(self.latest.parent.glob(".xrack-build-*")))

    def test_repair_reads_only_bad_ranges_and_retains_the_old_install(self) -> None:
        index = bundle.pack(self.source, self.recipe, self.full)
        bundle.install(self.full, self.base)
        (self.full / "core.xrc").unlink()
        track = self.base / "语音/第一幕.wav"
        with track.open("r+b") as stream:
            stream.seek(bundle.BLOCK + 12)
            stream.write(b"!")
        damaged = track.read_bytes()
        (self.base / "intro.mp4").unlink()
        report = bundle.install(self.full, self.latest, repair_from=self.base)
        repaired = report["repair"]
        tail = index["files"]["语音/第一幕.wav"]["blocks"][1]
        movie = index["files"]["intro.mp4"]["blocks"][0]
        self.assertEqual(repaired["container_bytes_read"], tail[2] + movie[2])
        self.assertEqual(repaired["restored_bytes"], 1000 + 1500)
        self.assertGreaterEqual(repaired["verified_local_bytes"], bundle.BLOCK)
        self.assertEqual(track.read_bytes(), damaged)
        self.assertFalse((self.base / "intro.mp4").exists())
        self.assertEqual(
            (self.latest / "语音/第一幕.wav").read_bytes(), self.audio.read_bytes()
        )
        bundle.verify(self.latest, self.full)

    def test_repair_preserves_omissions_and_adds_optional_groups_after_patch(
        self,
    ) -> None:
        bundle.pack(self.source, self.recipe, self.full)
        bundle.install(self.full, self.base, chunks=["core"])
        self.recipe["build"] = "day2"
        (self.source / "player.exe").write_bytes(b"game2")
        bundle.pack(self.source, self.recipe, self.patch, base=self.full)
        target = self.root / "updated"
        bundle.install(self.patch, target, base=self.base, chunks=["core"])
        full2 = self.root / "full2"
        bundle.pack(self.source, self.recipe, full2, content_defined=True)
        with self.assertRaises(ValueError):
            bundle.install(self.full, self.latest, repair_from=target)
        with self.assertRaises(ValueError):
            bundle.install(self.patch, self.latest, repair_from=target)
        with self.assertRaises(ValueError):
            bundle.install(full2, target / "nested/output", repair_from=target)
        self.assertFalse((target / "nested").exists())
        (full2 / "core.xrc").unlink()
        (full2 / "movies.xrc").unlink()
        with self.assertRaises(ValueError):
            bundle.install(
                full2, self.latest, repair_from=target, chunks=["voice"], limit=10
            )
        report = bundle.install(
            full2, self.latest, repair_from=target, chunks=["voice"]
        )
        self.assertEqual(report["not_installed"], ["movies"])
        self.assertEqual(report["repair"]["restored_bytes"], self.audio.stat().st_size)
        bundle.verify(self.latest, full2)
        self.assertFalse((self.latest / "intro.mp4").exists())
        (full2 / "voice.xrc").unlink()
        kept = self.root / "back-up"
        result = bundle.install(full2, kept, repair_from=self.latest)
        self.assertEqual(result["repair"]["container_bytes_read"], 0)
        self.assertEqual(result["not_installed"], ["movies"])
        bundle.verify(kept, self.patch)

    def test_failed_repair_never_publishes_partial_data(self) -> None:
        bundle.pack(self.source, self.recipe, self.full, content_defined=True)
        bundle.install(self.full, self.base)
        track = self.base / "语音/第一幕.wav"
        track.write_bytes(b"short")
        source = self.full / "voice.xrc"
        with source.open("r+b") as stream:
            first = stream.read(1)
            stream.seek(0)
            stream.write(bytes([first[0] ^ 1]))
        with self.assertRaises((ValueError, zlib.error)):
            bundle.install(self.full, self.latest, repair_from=self.base)
        self.assertEqual(track.read_bytes(), b"short")
        self.assertFalse(self.latest.exists())
        self.assertFalse(list(self.latest.parent.glob(".xrack-build-*")))

    def test_optional_files_leave_declared_empty_directories_and_inventory(
        self,
    ) -> None:
        self.recipe["directories"] = ["语音"]
        bundle.pack(self.source, self.recipe, self.full)
        bundle.install(self.full, self.base, chunks=["core"])
        self.assertEqual(list((self.base / "语音").iterdir()), [])
        self.assertEqual(
            bundle.verify(self.base, self.full)["not_installed"], ["movies", "voice"]
        )
        (self.base / "语音").rmdir()
        with self.assertRaises(FileNotFoundError):
            bundle.verify(self.base, self.full)
        with self.assertRaises(ValueError):
            bundle.check_names(["name"], ["name"])

    def make_patch(self) -> None:
        bundle.pack(self.source, self.recipe, self.full)
        bundle.install(self.full, self.base)
        with self.audio.open("r+b") as stream:
            stream.seek(-7, os.SEEK_END)
            stream.write(b"changed")
        del self.recipe["chunks"]["movies"]
        self.recipe["build"] = "day2"
        bundle.pack(self.source, self.recipe, self.patch, self.full)

    def test_changed_tail_and_removed_file_keep_previous_playable(self) -> None:
        self.make_patch()
        self.assertEqual((self.patch / "core.xrc").stat().st_size, 0)
        self.assertLess((self.patch / "voice.xrc").stat().st_size, 1000)
        stats = bundle.install(self.patch, self.latest, self.base)
        self.assertEqual(stats["chunks"]["voice"]["reused_bytes"], bundle.BLOCK)
        self.assertEqual(
            (self.latest / "语音/第一幕.wav").read_bytes(), self.audio.read_bytes()
        )
        self.assertFalse((self.latest / "intro.mp4").exists())
        bundle.verify(self.latest, self.patch)
        bundle.verify(self.base, self.full)
        with self.assertRaises(ValueError):
            bundle.install(self.patch, self.base, self.base)
        with self.assertRaises(ValueError):
            bundle.verify(self.base, self.patch)
        (self.latest / "player.exe").write_bytes(b"fail")
        with self.assertRaises(ValueError):
            bundle.verify(self.latest, self.patch)
        bundle.verify(self.base, self.full)

    def test_patch_chain_accepts_a_base_installed_via_a_different_route(self) -> None:
        self.make_patch()
        bundle.install(self.patch, self.latest, self.base)
        day2 = self.root / "day2-full"
        full_index = bundle.pack(self.source, self.recipe, day2)
        patch_index = bundle.release(self.patch)
        self.assertNotEqual(full_index["id"], patch_index["id"])
        self.assertEqual(bundle.content_id(full_index), bundle.content_id(patch_index))
        bundle.verify(self.latest, day2)
        self.recipe["build"] = "day3"
        (self.source / "player.exe").write_bytes(b"new executable")
        next_patch = self.root / "day3-delta"
        bundle.pack(self.source, self.recipe, next_patch, base=day2)
        fresh = self.root / "day3-installed"
        bundle.install(next_patch, fresh, base=self.latest)
        bundle.verify(fresh, next_patch)
        self.assertEqual((fresh / "player.exe").read_bytes(), b"new executable")
        self.assertEqual(
            (fresh / "语音/第一幕.wav").read_bytes(), self.audio.read_bytes()
        )
        bundle.verify(self.latest, day2)
        with self.assertRaises(ValueError):
            bundle.install(next_patch, self.root / "wrong", base=self.base)

    def test_shifted_media_keeps_matching_blocks_across_install_routes(self) -> None:
        original = random.Random(180).randbytes(5 * bundle.BLOCK)
        self.audio.write_bytes(original)
        classic = self.root / "fixed"
        v1 = bundle.pack(self.source, self.recipe, classic)
        first = bundle.pack(self.source, self.recipe, self.full, content_defined=True)
        self.assertEqual(first["version"], 2)
        self.assertEqual(bundle.content_id(first), bundle.content_id(v1))
        repeated = bundle.pack(
            self.source, self.recipe, self.root / "repeat", content_defined=True
        )
        self.assertEqual(first, repeated)
        bundle.install(classic, self.base)
        bundle.verify(self.base, self.full)
        upgrade = self.root / "upgrade"
        bundle.pack(self.source, self.recipe, upgrade, classic, content_defined=True)
        migrated = self.root / "migrated"
        installed = bundle.install(upgrade, migrated, self.base)
        self.assertEqual(installed["chunks"]["voice"]["reused_bytes"], len(original))
        bundle.verify(migrated, self.full)
        shifted = b"new header" + original
        self.audio.write_bytes(shifted)
        self.recipe["build"] = "day2"
        delta = bundle.pack(self.source, self.recipe, self.patch, self.full)
        self.assertEqual(delta["version"], 2)
        stats = bundle.install(self.patch, self.latest, self.base)
        self.assertGreater(stats["chunks"]["voice"]["reused_bytes"], 4 * bundle.BLOCK)
        self.assertEqual((self.latest / "语音/第一幕.wav").read_bytes(), shifted)
        # A further removal must reference the second assembled file,
        # including pieces that were reused in the first update.
        self.audio.write_bytes(shifted[97:])
        self.recipe["build"] = "day3"
        update = self.root / "patch2"
        bundle.pack(self.source, self.recipe, update, self.patch)
        installed = self.root / "third"
        report = bundle.install(update, installed, self.latest)
        self.assertGreater(report["chunks"]["voice"]["reused_bytes"], 4 * bundle.BLOCK)
        self.assertEqual((installed / "语音/第一幕.wav").read_bytes(), shifted[97:])
        bundle.verify(installed, update)
        bundle.verify(self.base, classic)

    def test_content_defined_boundaries_and_invalid_extents(self) -> None:
        from io import BytesIO

        for n in (
            0,
            1,
            bundle.MIN_BLOCK - 1,
            bundle.MIN_BLOCK,
            bundle.BLOCK,
            bundle.BLOCK + 31,
        ):
            data = bytes(n)
            blocks = list(bundle.pieces(BytesIO(data), 2))
            self.assertEqual(b"".join(blocks), data)
            self.assertTrue(all(0 < len(b) <= bundle.BLOCK for b in blocks))
        prefix = bytes(bundle.MIN_BLOCK - len(bundle.ANCHOR)) + bundle.ANCHOR
        data = prefix * 17 + b"x"
        self.assertEqual(list(bundle.pieces(BytesIO(data), 2)), [prefix] * 17 + [b"x"])
        bundle.pack(self.source, self.recipe, self.full, content_defined=True)
        bundle.install(self.full, self.base)
        data_index = bundle.pack(self.source, self.recipe, self.patch, self.full)
        part = data_index["files"]["player.exe"]["blocks"][0]
        for size in (0, 1, bundle.BLOCK + 1, True, -1):
            part[3] = size
            data_index["id"] = bundle.fingerprint(data_index)
            with self.assertRaises(ValueError):
                bundle.validate(data_index)
        part[3] = 4
        part[2] = 2
        data_index["id"] = bundle.fingerprint(data_index)
        (self.patch / bundle.INDEX).write_bytes(bundle.encode(data_index))
        with self.assertRaisesRegex(ValueError, "invalid base range"):
            bundle.install(self.patch, self.latest, self.base)
        self.assertFalse(self.latest.exists())
        bundle.verify(self.base, self.full)

    def test_reject_missing_base_wrong_target_and_partial_patch(self) -> None:
        self.make_patch()
        for options in [
            {},
            {"base": self.base, "target": "linux"},
            {"base": self.base, "limit": 5},
            {"base": self.base, "chunks": ["missing"]},
        ]:
            with self.assertRaises(ValueError):
                bundle.install(self.patch, self.latest, **options)
            self.assertFalse(self.latest.exists())
        (self.base / "runtime.dll").write_bytes(b"changed")
        with self.assertRaises(ValueError):
            bundle.install(self.patch, self.latest, self.base)
        self.assertFalse(self.latest.exists())
        (self.base / "runtime.dll").write_bytes(b"runtime")
        package = self.patch / "voice.xrc"
        package.write_bytes(bytes(package.stat().st_size))
        with self.assertRaises((ValueError, zlib.error)):
            bundle.install(self.patch, self.latest, self.base)
        self.assertFalse(self.latest.exists())
        bundle.verify(self.base, self.full)

    def test_reject_aliases_missing_dependencies_and_invalid_recipe(self) -> None:
        for pair in [["A/sub", "a/other"], ["a", "a/sub"], ["e\u0301.wav", "é.wav"]]:
            with self.assertRaises(ValueError):
                bundle.check_names(pair)
        for name in [
            "C:/temp",
            "/temp",
            "../escape",
            "x//y",
            "a\\b",
            "NUL.wav",
            "x/COM1",
            "x.",
            "x ",
            bundle.RECEIPT,
        ]:
            with self.assertRaises(ValueError):
                bundle.portable(name)
        self.recipe["chunks"]["movies"].append("player.exe")
        with self.assertRaises(ValueError):
            bundle.pack(self.source, self.recipe, self.full)
        self.recipe["chunks"]["movies"].pop()
        self.recipe["chunks"]["core"].remove("license.txt")
        with self.assertRaises(ValueError):
            bundle.pack(self.source, self.recipe, self.full)
        self.assertFalse(self.full.exists())

    def test_corrupt_catalog_and_oversized_compressed_block(self) -> None:
        index = bundle.pack(self.source, self.recipe, self.full)
        index["files"]["intro.mp4"]["blocks"][0][1] = 1
        index["id"] = bundle.fingerprint(index)
        (self.full / bundle.INDEX).write_text(json.dumps(index), encoding="utf8")
        with self.assertRaises(ValueError):
            bundle.install(self.full, self.base)
        self.assertFalse(self.base.exists())
        (self.full / bundle.INDEX).write_text(
            '{"id":"first","id":"last"}', encoding="utf8"
        )
        with self.assertRaises(ValueError):
            bundle.release(self.full)
        data = zlib.compress(b"x" * 100000)
        path = self.root / "payload"
        path.write_bytes(data)
        with path.open("rb") as stream, self.assertRaises(ValueError):
            bundle.read_block(stream, 0, len(data), 2000)

    def test_transient_windows_rename_and_competing_destination(self) -> None:
        error = PermissionError("busy")
        error.winerror = 5
        with patch.object(Path, "rename", side_effect=[error, None]) as rename:
            bundle.publish(self.source, self.latest)
            self.assertEqual(rename.call_count, 2)
        with (
            patch.object(Path, "rename", side_effect=error) as rename,
            patch.object(
                bundle.time,
                "sleep",
                side_effect=lambda _: self.latest.mkdir(parents=True),
            ),
        ):
            with self.assertRaises(ValueError):
                bundle.publish(self.source, self.latest)
            self.assertEqual(rename.call_count, 1)
        self.assertTrue(self.source.is_dir())
        self.assertTrue(self.latest.is_dir())

    def test_do_not_follow_links(self) -> None:
        shortcut = self.audio.parent / "other.wav"
        try:
            shortcut.symlink_to(self.source / "player.exe")
        except OSError:
            self.skipTest("symlink creation unavailable")
        with self.assertRaises(ValueError):
            bundle.pack(self.source, self.recipe, self.full)
        self.assertFalse(self.full.exists())


if __name__ == "__main__":
    unittest.main()
