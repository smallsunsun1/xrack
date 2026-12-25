"""Exercise release selection and cross-installation checks without a GPU."""

from __future__ import annotations

import json
from pathlib import Path
from tempfile import TemporaryDirectory
from typing import Any
import unittest
from unittest.mock import patch
import wave

import game_acceptance as lab


class Projects(unittest.TestCase):
    def test_distinguishes_one_frame_misses_from_long_stalls(self) -> None:
        timing = lab.cadence(
            [10_000_000, 18_000_000, 19_000_000, 10_000_000, 37_000_000], 635
        )
        self.assertEqual(timing["first_frame_of_longest_run"], 636)
        self.assertEqual(timing["longest_miss_run"], 2)
        self.assertEqual(timing["over_33ms"], 1)
        self.assertFalse(timing["meets_every_deadline"])
        with self.assertRaises(ValueError):
            lab.cadence([0, 0], 0)

    def test_matched_pixels_and_worst_repeat_are_required(self) -> None:
        runs: list[dict[str, Any]] = []
        for policy in ["serial", "overlap", "late"]:
            for n in range(2):
                gap = 20_000_000 if policy == "late" and n else 12_000_000
                runs.append(
                    dict(
                        policy=policy,
                        frames=1,
                        agents=64,
                        adapter="A",
                        fps=1e9 / gap,
                        frame_hash="same",
                        cadence=lab.cadence([gap], 0),
                        interval=lab.timing_summary([gap]),
                        input_to_done=lab.timing_summary(
                            [
                                {"serial": 16, "overlap": 22, "late": 12}[policy]
                                * 1_000_000
                            ]
                        ),
                    )
                )
        self.assertEqual(
            lab.queue_summary(runs)["lowest_latency_with_no_misses"], "serial"
        )
        with self.assertRaises(ValueError):
            lab.queue_summary(runs[:-1])
        runs[0]["frame_hash"] = "different"
        with self.assertRaises(ValueError):
            lab.queue_summary(runs)

    def test_invalid_worker_limit_rejects_before_creating_a_report(self) -> None:
        report = self.root / "invalid"
        for parallel, workers in [(False, 4), (True, 0), (True, 257)]:
            with self.assertRaises(ValueError):
                lab.compare_queues(
                    Path("unused"), report, 1, 1, 1, parallel=parallel, workers=workers
                )
            self.assertFalse(report.exists())

    def test_first_retirement_includes_setup_and_precedes_steady_frames(self) -> None:
        line = "startup device_ns=1000000 city_ns=5000000 configure_ns=4000000 first_retired_ns=25000000 warmup_end_ns=520000000"
        timing = lab.startup_metrics(line)
        self.assertEqual(timing["first_retired_ms"], 25)
        self.assertEqual(timing["city_ms"], 5)
        for bad in (
            "no timing",
            line.replace("25000000", "3"),
            line.replace("520000000", "12"),
        ):
            with self.assertRaises(ValueError):
                lab.startup_metrics(bad)

    def test_simulation_step_excludes_overlapped_worker_dispatch(self) -> None:
        path = self.root / "phases.csv"
        columns = "frame,interval_ns,gameplay_ns,input_to_done_ns,completed_ns,simulation_to_done_ns,gpu_ns,viewport_ns,shadow_ns,voxel_ns,gi_ns,pose_ns,worker_dispatch_ns,ecs_ns,physics_ns,replication_ns,audio_ns,pose_upload_ns\n"
        row = "36,12000000,10000000,20,20,20,,,,,,,1000000,2000000,5000000,1000000,1000000,1000000\n"
        path.write_text(columns + row)
        result = lab.frame_metrics(path, 1)
        self.assertEqual(result["worker_dispatch"]["p95_ms"], 1)
        self.assertEqual(result["physics"]["p95_ms"], 5)
        self.assertEqual(result["windows"][0]["physics"]["p95_ms"], 5)
        self.assertEqual(result["gameplay"]["p95_ms"], 10)
        path.write_text(columns + row.replace("10000000", "11000000"))
        with self.assertRaises(ValueError):
            lab.frame_metrics(path, 1)

    def test_late_congestion_survives_window_aggregation(self) -> None:
        path = self.root / "mixed.csv"
        columns = "frame,interval_ns,gameplay_ns,input_to_done_ns,completed_ns,simulation_to_done_ns,gpu_ns,viewport_ns,shadow_ns,voxel_ns,gi_ns,pose_ns\n"
        path.write_text(
            columns
            + "".join(f"{n + 36},12000000,4000000,10,10,10,,,,,,\n" for n in range(600))
            + "636,22000000,18000000,20,20,20,15000000,,,,,\n"
        )
        metrics = lab.frame_metrics(path, 601)
        a, b = metrics["windows"]
        self.assertEqual(
            (a["first"], a["last"], b["first"], b["last"]), (36, 635, 636, 636)
        )
        self.assertIsNone(a["gpu"])
        self.assertEqual(b["gpu"]["p95_ms"], 15)
        self.assertEqual(metrics["gameplay"]["p95_ms"], 4)
        self.assertEqual(b["gameplay"]["p95_ms"], 18)
        self.assertEqual(b["interval"]["over_60hz"], 1)
        self.assertEqual(sum(v["interval"]["samples"] for v in metrics["windows"]), 601)

    def setUp(self) -> None:
        tmp = TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.root = Path(tmp.name)
        self.custom = self.root / "custom.xrgame"
        self.custom.mkdir()
        self.manifest = self.custom / "scenes.json"
        self.manifest.write_text('{"entry":1,"names":["intro","harbor"]}')
        self.installed = self.root / "custom-content"

    def fake(self, exe: Path, op: str, *args: str | Path) -> str:
        if op == "--new":
            Path(args[0]).mkdir()
        if op == "snapshot":
            Path(args[args.index("--output") + 1]).touch()
            return '{"width":1200,"height":740}'
        if op == "prepare-assets":
            counter = (
                "builds"
                if str(args[args.index("--cache") + 1]).endswith("team-cache")
                else "shared_hits"
                if "--shared" in args
                else "local_hits"
            )
            return json.dumps({"recipes": {"builds": 0, counter: 1}})
        if op == "preflight":
            project = Path(args[args.index("--project") + 1])
            if (
                "--export" in args
                and args[args.index("--export") + 1] == self.installed
            ):
                self.assertEqual(project, self.custom)
                self.installed.mkdir()
                (self.installed / "scenes.json").write_bytes(self.manifest.read_bytes())
            stages = (
                "studio_frame",
                "simulate_and_restore",
                "suspend_and_restart",
                "host_frame",
                "host_trial_replay",
            )
            return json.dumps(
                {
                    "ready": True,
                    "levels": ["intro", "harbor"],
                    "trial_batches": 3,
                    "trial_events": 2,
                    "checks": [
                        {"level": n, "stage": s}
                        for s in stages
                        for n in ("intro", "harbor")
                    ],
                }
            )
        if op == "soundtrack":
            index = int(args[args.index("--scene") + 1])
            Path(args[args.index("--output") + 1]).write_bytes(bytes([index]))
            return json.dumps({"scene": index, "sample_rate": 48000, "frames": 115200})
        self.assertIn(op, ("--new", "--check"))
        return ""

    def test_cache_relocation_preserves_custom_project(self) -> None:
        with patch.object(lab, "run", self.fake):
            lab.projects(self.root, self.root, self.root, self.custom)
        captures = json.loads((self.root / "installed-audio.json").read_bytes())
        self.assertEqual([r["level"] for r in captures], ["intro", "harbor"])
        self.assertEqual((self.root / captures[1]["wav"]).read_bytes(), bytes([1]))

    def test_default_run_never_checks_a_custom_project(self) -> None:
        with patch.object(lab, "run", self.fake):
            lab.projects(self.root, self.root, self.root, None)
        self.assertFalse((self.root / "custom.json").exists())
        self.assertFalse((self.root / "installed-audio.json").exists())

    def test_native_drive_records_the_exact_route_and_pacing_flags(self) -> None:
        invocations: list[list[str | Path]] = []

        def submit(args: list[str | Path], **kwargs: Any) -> None:
            invocations.append(args)
            if "--report" in args:
                self.assertGreater(kwargs["timeout"], 2 * 41 * 128 / 4)
            if "--require-4k60" in args:
                window = self.root / "window"
                json.dump(
                    {
                        str(window): {
                            "raster": [[3840, 2160, 1]],
                            "terrain_tiles": 5,
                            "crossings": [{}] * 82,
                            "dropped_simulation_ms": 0,
                            "camera": {"hz": 120},
                        }
                    },
                    kwargs["stdout"],
                )

        with (
            patch.object(lab.subprocess, "run", submit),
            patch.object(lab.sys, "platform", "darwin"),
        ):
            lab.native_drive(
                self.root,
                self.root,
                41,
                True,
                "enhanced",
                require_4k60=True,
                shadow_bins=14,
                late_input=True,
                speed=4,
            )
        drive = invocations[1]
        for flag, value in [
            ("--span", "41"),
            ("--speed", "4"),
            ("--in-flight", "2"),
            ("--shadow-bins", "14"),
        ]:
            self.assertEqual(drive[drive.index(flag) + 1], value)
        self.assertTrue(
            {"--enhanced", "--late-input", "--gpu", "--activity", "--4k"}.issubset(
                drive
            )
        )
        self.assertIn("--require-display", invocations[-1])
        actual = json.loads((self.root / "window/settings.json").read_bytes())
        self.assertEqual(
            (actual["speed_mps"], actual["segments"], actual["late_input"]),
            (4, 41, True),
        )

    def test_input_replay_compares_both_endpoints_on_the_recorded_level(self) -> None:
        tape = self.root / "harbor.xrreplay"
        tape.write_text(
            '{"format":3,"mode":"gameplay","scene":"harbor","ticks":30,"channels":[{}],"orders":[]}'
        )
        verified: list[Path] = []
        mismatch: str = ""

        def replay(exe: Path, op: str, *args: str | Path) -> str:
            if op == "--project":
                self.assertEqual(args[1:], ("--verify-replay", tape))
                verified.append(Path(args[0]))
                return "verified through tick 30\n"
            self.assertEqual(op, "snapshot")
            self.assertEqual(args[args.index("--scene") + 1], "1")
            self.assertEqual(args[args.index("--frames") + 1], "6")
            self.assertEqual(args[args.index("--stride") + 1], "5")
            self.assertIn("--audio", args)
            self.assertIn("--trace", args)
            self.assertEqual(args[args.index("--replay") + 1], tape)
            folder = Path(args[args.index("--output") + 1])
            folder.mkdir()
            installed = self.installed in args
            for index in range(6):
                changed = installed and mismatch == "image" and index == 2
                (folder / f"frame-{index:06d}.png").write_bytes(
                    b"\x89PNG\r\n\x1a\n" + bytes([index, changed])
                )
            with wave.open(str(folder / "audio.wav"), "wb") as track:
                track.setparams((2, 2, 48000, 0, "NONE", "not compressed"))
                audio = bytearray(30 * 3840)
                if installed and mismatch == "audio":
                    audio[3840 * 3 + 5] = 1
                track.writeframes(audio)
            with (folder / "trace.jsonl").open("w", encoding="utf-8") as trace:
                for step in range(1, 31):
                    if installed and mismatch == "truncated" and step == 30:
                        break
                    trace.write(
                        json.dumps(
                            {
                                "tick": step,
                                "active": installed
                                and mismatch == "trace"
                                and step == 2,
                            }
                        )
                        + "\n"
                    )
            return json.dumps(
                {
                    "scene": "harbor",
                    "first_tick": 5,
                    "last_tick": 30,
                    "fixed_hz": 50,
                    "frames": 6,
                    "stride": 5,
                    "width": 1200,
                    "height": 740,
                    "audio": {"frames": 28800},
                    "trace": {"steps": 30},
                }
            )

        with patch.object(lab, "run", replay):
            lab.scene_replay(self.root, self.custom, self.installed, tape, self.root)
            self.assertEqual(verified, [self.custom, self.installed])
            summary = json.loads((self.root / "installed-replay.json").read_bytes())
            self.assertEqual(
                [f["tick"] for f in summary["images"]], list(range(5, 31, 5))
            )
            self.assertEqual(summary["stereo_frames"], 28800)
            self.assertEqual(
                len((self.root / "replay-trace.jsonl").read_bytes().splitlines()), 30
            )
            for mismatch, message in [
                ("image", "differs in scene harbor at step 15"),
                ("audio", "audio differs at step 4"),
                ("trace", "trace differs at step 2"),
                ("truncated", "trace differs at step 30"),
            ]:
                with (
                    self.subTest(mismatch=mismatch),
                    self.assertRaisesRegex(ValueError, message),
                ):
                    lab.scene_replay(
                        self.root, self.custom, self.installed, tape, self.root
                    )

    def test_mismatched_installation_and_pcm_fail(self) -> None:
        self.installed.mkdir()
        manifest = self.installed / "scenes.json"
        for change in [
            '{"entry":0,"names":["intro","harbor"]}',
            '{"entry":1,"names":["harbor","intro"]}',
        ]:
            manifest.write_text(change)
            with self.assertRaisesRegex(ValueError, "entry scene"):
                lab.scene_audio(self.root, self.custom, self.installed, self.root)
        manifest.write_bytes(self.manifest.read_bytes())

        def different(exe: Path, op: str, *args: str | Path) -> str:
            text = self.fake(exe, op, *args)
            if self.installed in args:
                Path(args[args.index("--output") + 1]).write_bytes(b"changed")
            return text

        with (
            patch.object(lab, "run", different),
            self.assertRaisesRegex(ValueError, "mismatch in level intro"),
        ):
            lab.scene_audio(self.root, self.custom, self.installed, self.root)


if __name__ == "__main__":
    unittest.main()
