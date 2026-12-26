"""Negative controls for the game checks. These run without building Studio."""

from __future__ import annotations

from importlib.util import module_from_spec, spec_from_file_location
import io
from pathlib import Path
import struct
import tempfile
import unittest
from unittest.mock import patch
import wave

import game_reliability as gate


def load_rehearsal():
    source = gate.ROOT / "examples/game-editor/acceptance/rehearse.py"
    spec = spec_from_file_location("watchtower", source)
    module = module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


watchtower = load_rehearsal()


class RehearsalTests(unittest.TestCase):
    def test_every_sample_matters_including_the_last_stereo_channel(self):
        def pcm(sample, last):
            buffer = io.BytesIO()
            with wave.open(buffer, "wb") as sound:
                sound.setparams((2, 2, 48000, 0, "NONE", "not compressed"))
                sound.writeframes(
                    struct.pack("<h", sample) * 76799 + struct.pack("<h", last)
                )
            return buffer.getvalue()

        dry, other = pcm(120, 120), pcm(20, 20)
        watchtower.check_audio(dry, pcm(70, 71), other)
        with self.assertRaisesRegex(ValueError, "frame 38399, channel 1"):
            watchtower.check_audio(dry, pcm(70, 73), other)
        with self.assertRaisesRegex(ValueError, "distinct"):
            watchtower.check_audio(dry, dry, other)

    def test_agreement_alone_cannot_confirm_an_encounter(self):
        changes = [
            [1, 4, "Health", 96],
            [1, 4, "Target", 2],
            [1, 1, "Shield", 16],
            [121, 1, "Shield", 0],
            [161, 1, "Shield", 16],
            [166, 4, "Shield", 6],
        ]
        tape = {
            "scene": "arena",
            "mode": "gameplay",
            "ticks": 175,
            "checks": list(range(175)),
            "diagnostics": {"through": 175, "changes": changes},
        }
        watchtower.check_trial("arena", tape)
        changes[3][0] = 120
        with self.assertRaisesRegex(ValueError, "tick 120, actor #1 Shield"):
            watchtower.check_trial("arena", tape)
        tape["diagnostics"]["through"] = 174
        with self.assertRaisesRegex(ValueError, "incomplete"):
            watchtower.check_trial("arena", tape)

    def test_movement_must_stop_after_release(self):
        def bits(x):
            return struct.unpack("<Q", struct.pack("<d", x))[0]

        changes = [[t, 1, "X", bits(-11.25 + t * 0.096)] for t in range(1, 13)]
        runs = [
            dict(ticks=n, held=h, pressed=p, released=r)
            for n, h, p, r in [(1, 1, 1, 0), (11, 1, 0, 0), (1, 0, 0, 1), (7, 0, 0, 0)]
        ]
        tape = {
            "scene": "platform",
            "mode": "gameplay",
            "ticks": 20,
            "checks": list(range(20)),
            "channels": [{"actor": 1, "input": {"names": ["right"], "runs": runs}}],
            "diagnostics": {"through": 20, "changes": changes},
        }
        watchtower.check_trial("platform", tape)
        changes.append([13, 1, "X", bits(-10.0)])
        with self.assertRaisesRegex(ValueError, "tick 13"):
            watchtower.check_trial("platform", tape)
        runs[2]["released"] = 0
        with self.assertRaisesRegex(ValueError, "release"):
            watchtower.check_trial("platform", tape)

    def test_keep_only_fixture_data_and_preserve_original_error(self):
        with tempfile.TemporaryDirectory() as temp:
            root = Path(temp)
            out = root / "evidence"
            (root / "trace.jsonl").write_text("bad frame", encoding="utf-8")
            (root / "unrelated.json").write_text("private", encoding="utf-8")
            with patch.dict("os.environ", {"TEST_UNDECLARED_OUTPUTS_DIR": str(out)}):
                with (
                    self.assertRaisesRegex(ValueError, "mismatch"),
                    watchtower.retain_failure(root, root),
                ):
                    raise ValueError("mismatch")
            self.assertEqual(
                {p.name for p in (out / "watchtower").iterdir()},
                {"failure.txt", "trace.jsonl"},
            )

    def test_compare_first_bad_check_and_non_check_data(self):
        source = {"checks": [1, 2, 3], "orders": []}
        watchtower.compare_tapes("scene", source, source.copy())
        with self.assertRaisesRegex(ValueError, "tick 2"):
            watchtower.compare_tapes(
                "scene", source, {"checks": [1, 8, 9], "orders": []}
            )
        with self.assertRaisesRegex(ValueError, "orders"):
            watchtower.compare_tapes(
                "scene", source, {"checks": [1, 2, 3], "orders": [1]}
            )


class GateTests(unittest.TestCase):
    def test_detect_changes_even_when_files_stay_dirty(self):
        with tempfile.TemporaryDirectory() as temp:
            root = Path(temp)
            file = root / "game.xr"
            file.write_text("move", encoding="utf-8")
            with patch.object(
                gate.subprocess, "check_output", side_effect=[b"same", b"game.xr\0"] * 2
            ):
                first = gate.snapshot(root)
                file.write_text("stop", encoding="utf-8")
                changed = gate.snapshot(root)
            self.assertFalse(gate.compare_sources(first, first))
            self.assertIn("game.xr", gate.compare_sources(first, changed)[0])
            self.assertIn("HEAD", gate.compare_sources(first, ("next", first[1]))[0])
            self.assertIn("game.xr", gate.compare_sources(first, ("same", {}))[0])

    def test_no_pass_on_retry_missing_run_cache_or_failure(self):
        def event(run, attempt=1, **extra):
            return {
                "id": {
                    "testResult": {
                        "label": "//demo:test",
                        "run": run,
                        "attempt": attempt,
                    }
                },
                "testResult": {"status": "PASSED", **extra},
            }

        def issues(*events):
            return gate.audit(events, ["//demo:test"], 2)[1]

        self.assertFalse(issues(event(2), event(1)))
        self.assertTrue(issues(event(1)))
        self.assertTrue(issues(event(1), event(2), event(2)))
        self.assertTrue(issues(event(1, status="FAILED"), event(2)))
        self.assertTrue(issues(event(1), event(2, attempt=2)))
        self.assertTrue(issues(event(1), event(2, cachedLocally=True)))
        self.assertTrue(
            issues(event(1), event(2, executionInfo={"cachedRemotely": True}))
        )


if __name__ == "__main__":
    unittest.main()
