"""Exercise report gates without a graphics device."""

import argparse
import copy
import hashlib
import os
from pathlib import Path
from tempfile import TemporaryDirectory
import unittest
from unittest.mock import patch

import gpu_bench as lab


class GpuLab(unittest.TestCase):
    def setUp(self) -> None:
        temp = TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.root = Path(temp.name)
        pixels = bytes([10, 20, 30, 255] * 8)
        self.source = self.root / "baseline"
        self.out = self.root / "current"
        for directory in (self.source, self.out):
            image = directory / "lod-query" / "image"
            image.mkdir(parents=True)
            (image / "frame.rgba").write_bytes(pixels)
        self.options = argparse.Namespace(
            mae=0.5,
            pixel_pct=1.0,
            time_pct=10.0,
            memory_pct=10.0,
            quality_only=False,
            check_refit=False,
            no_refit=False,
            require="query",
            stride=2,
            async_programs=False,
            adapter="Apple",
            power="high",
            backend="metal",
        )
        self.baseline = {
            "schema": 1,
            "status": "passed",
            "workload": {"frames": 10},
            "adapter": {
                k: k
                for k in (
                    "name",
                    "type",
                    "vendor",
                    "device",
                    "pci_bus",
                    "driver",
                    "driver_info",
                    "backend",
                )
            },
            "cases": {
                "lod-query": {
                    "output": [4, 2],
                    "raster": [4, 2],
                    "samples": 1,
                    "active": "query",
                    "p50_ms": 4.0,
                    "p95_ms": 5.0,
                    "sha256": hashlib.sha256(pixels).hexdigest(),
                    "resource_bytes": {"mesh": 100},
                }
            },
        }
        self.current = copy.deepcopy(self.baseline)
        self.case = self.current["cases"]["lod-query"]

    def compare(self) -> list[str]:
        return lab.compare(
            self.current, self.baseline, self.out, self.source, self.options
        )

    def test_identical_reports_and_failure_thresholds(self) -> None:
        self.assertEqual(self.compare(), [])
        self.case.update(p50_ms=4.5, p95_ms=7.0)
        self.case["resource_bytes"]["mesh"] = 115
        (self.out / "lod-query/image/frame.rgba").write_bytes(bytes(32))
        failures = self.compare()
        self.assertEqual(len(failures), 4)
        self.assertTrue(any("image" in f for f in failures))
        self.assertTrue(any("memory" in f for f in failures))

    def test_driver_and_workload_checks(self) -> None:
        self.current["adapter"]["driver"] = "changed"
        with self.assertRaises(ValueError):
            self.compare()
        self.options.quality_only = True
        self.case["p95_ms"] = 10.0
        self.assertEqual(self.compare(), [])
        self.current["workload"]["frames"] = 3
        with self.assertRaises(ValueError):
            self.compare()

    def test_incomplete_baselines_and_stale_images(self) -> None:
        self.baseline["status"] = "failed"
        with self.assertRaises(ValueError):
            self.compare()
        self.baseline["status"] = "passed"
        self.baseline["cases"]["lod-query"]["sha256"] = "stale"
        with self.assertRaises(ValueError):
            self.compare()
        with self.assertRaises(ValueError):
            lab.image_delta(b"", b"")

    def test_mismatch_and_unexpected_fallback(self) -> None:
        report = {
            "adapter": {"backend": "metal", "enabled": {"ray_query": False}},
            "rays": {"active": "compute", "frames": 1, "wave": False},
            "scene": {"color_draws": 1},
        }
        lab.verify_backend("metal", "auto", report)
        with self.assertRaises(ValueError):
            lab.verify_backend("dx12", "auto", report)
        with self.assertRaises(ValueError):
            lab.verify_backend("metal", "query", report)
        report["rays"]["active"] = "query"
        with self.assertRaises(ValueError):
            lab.verify_backend("metal", "query", report)
        report["adapter"]["enabled"]["ray_query"] = True
        with self.assertRaises(ValueError):
            lab.verify_backend("metal", "wave", report)
        lab.verify_backend("metal", "query", report)
        with self.assertRaises(ValueError):
            lab.verify_backend("metal", "path-query", report)
        report["rays"]["path_frames"] = 1
        lab.verify_backend("metal", "path-query", report)
        with self.assertRaises(ValueError):
            lab.verify_backend("metal", "path-compute", report)
        env = lab.environment(self.options, "path-query")
        self.assertEqual(env["XRACK_RT_MODE"], "path")
        self.assertEqual(env["XRACK_RAY_TRACING"], "query")

    def test_recorded_path_work_requires_visible_hits(self) -> None:
        baseline = {"sha256": "raster"}
        with self.assertRaises(ValueError):
            lab.check_path_pixels({"study-off": baseline, "study-path-query": baseline})
        lab.check_path_pixels(
            {"study-off": baseline, "study-path-query": {"sha256": "lit"}}
        )

    def test_rr_rejects_partial_fallback_and_wrong_resolution(self) -> None:
        with patch(
            "sys.argv",
            (
                "gpu_bench --output scratch --scenes layers --scale 4 --backend vulkan "
                "--modes path-query --stride 1 --upscaler dlss-rr --frames 16 --warmup 4"
            ).split(),
        ):
            args = lab.arguments()
        with patch.dict(os.environ, {"XRACK_DLSS_PROFILE": "performance"}):
            env = lab.environment(args, "path-query")
        self.assertEqual(env["XRACK_UPSCALER"], "dlss")
        self.assertEqual(env["XRACK_DLSS_PROFILE"], "quality")
        self.assertEqual(env["XRACK_DLSS_RR"], "1")
        self.assertEqual(env["XRACK_RT_MOTION"], "1")
        self.assertEqual(env["XRACK_RT_STRIDE"], "1")
        device = {
            "scene": {
                "raster": [2560, 1440],
                "reconstruction_history_frames": 19,
            },
            "rays": {
                "dlss_frames": 20,
                "dlss_rr_frames": 20,
                "frames": 20,
                "path_frames": 20,
                "path_bounces": 3,
                "denoised_frames": 0,
            },
        }

        def check() -> None:
            lab.verify_rendering(args, "layers", "path-query", [3840, 2160], device)

        check()
        for name in ("dlss_frames", "dlss_rr_frames", "path_frames", "frames"):
            with self.subTest(counter=name), patch.dict(device["rays"], {name: 19}):
                with self.assertRaisesRegex(ValueError, name):
                    check()
        with patch.dict(device["rays"], denoised_frames=1):
            with self.assertRaisesRegex(ValueError, "engine filter"):
                check()
        with patch.dict(device["scene"], reconstruction_history_frames=18):
            with self.assertRaisesRegex(ValueError, "interrupted"):
                check()
        with patch.dict(device["scene"], raster=[1920, 1080]):
            with self.assertRaisesRegex(ValueError, "Quality"):
                check()
        args.upscaler = "native"
        with patch.dict(os.environ, {"XRACK_DLSS_RR": "1"}):
            self.assertNotIn("XRACK_DLSS_RR", lab.environment(args, "path-query"))
        with self.assertRaisesRegex(ValueError, "reduced raster"):
            check()
        with patch.dict(device["scene"], raster=[3840, 2160]):
            with patch.dict(device["rays"], denoised_frames=20):
                check()

    def test_only_explicit_dlss_uses_the_matching_bazel_bundle(self) -> None:
        exe = self.root / "gpu_bench.exe"
        package = self.root / "gpu_bench.dlss" / exe.name
        exe.write_bytes(b"current")
        self.assertEqual(lab.benchmark_program(exe, "dlss-rr"), exe)
        package.parent.mkdir()
        package.write_bytes(exe.read_bytes())
        for preset in ("native", "auto", "temporal"):
            self.assertEqual(lab.benchmark_program(exe, preset), exe)
        for preset in ("dlss", "dlss-rr"):
            self.assertEqual(lab.benchmark_program(exe, preset), package)
        # Same size and modification time must not hide a content change.
        stamp = package.stat().st_mtime_ns
        package.write_bytes(b"earlier")
        os.utime(package, ns=(stamp, stamp))
        with self.assertRaisesRegex(ValueError, "--config=dlss"):
            lab.benchmark_program(exe, "dlss-rr")
        (exe.parent / "xrack_ngx.dll").touch()
        self.assertEqual(lab.benchmark_program(exe, "dlss-rr"), exe)

    def test_layers_is_opt_in_and_requires_visible_path_work(self) -> None:
        with patch("sys.argv", ["gpu_bench", "--output", "scratch"]):
            self.assertNotIn("layers", lab.arguments().scenes)
        same = {"sha256": "same"}
        with self.assertRaisesRegex(ValueError, "layers"):
            lab.check_path_pixels({"layers-off": same, "layers-path-query": same})

    def test_layered_rr_command_rejects_an_incompatible_route(self) -> None:
        argv = "gpu_bench --output scratch --upscaler dlss-rr --scenes layers".split()
        for flags in (
            "--stride 1 --modes off",
            "--stride 1 --modes path-query --backend dx12",
            "--stride 2 --modes path-query",
        ):
            with self.subTest(flags=flags), patch("sys.argv", argv + flags.split()):
                with patch("sys.stderr"), self.assertRaises(SystemExit) as exit_code:
                    lab.arguments()
                self.assertEqual(exit_code.exception.code, 2)

    def test_compute_refit_requires_work_and_a_matching_full_upload(self) -> None:
        self.options.no_refit = True
        self.assertEqual(
            lab.environment(self.options, "compute")["XRACK_RT_REFIT"], "0"
        )
        self.options.no_refit = False
        self.assertEqual(
            lab.environment(self.options, "compute")["XRACK_RT_REFIT"], "1"
        )
        key = "reflection-compute"
        for report in (self.current, self.baseline):
            report["cases"][key] = {
                "comparison": {},
                "rays": dict(
                    active="compute",
                    frames=8,
                    tlas_refits=0,
                    instances=24,
                    triangles=1024,
                    tree_upload_bytes=800,
                ),
            }
        with self.assertRaises(ValueError):
            lab.check_refit(self.current, self.baseline)
        self.baseline["no_refit"] = True
        rays = self.current["cases"][key]["rays"]
        rays["tree_upload_bytes"] = 100
        self.assertTrue(lab.check_refit(self.current, self.baseline))
        rays["tlas_refits"] = 7
        self.assertFalse(lab.check_refit(self.current, self.baseline))
        for n in (0, 401):
            rays["tree_upload_bytes"] = n
            self.assertTrue(lab.check_refit(self.current, self.baseline))
        rays["triangles"] = 13
        with self.assertRaises(ValueError):
            lab.check_refit(self.current, self.baseline)

    def test_clean_environment_and_mode_selection(self) -> None:
        with patch.dict(
            os.environ,
            {
                "XRACK_XRG": "live-mlir",
                "XRACK_RT_LOD_BIAS": "3",
                "XRACK_RENDER_SCALE": "auto",
                "WGPU_BACKEND": "vulkan",
            },
        ):
            env = lab.environment(self.options, "wave")
            self.assertEqual(env["XRACK_RAY_TRACING"], "query")
            self.assertEqual(env["XRACK_RT_WAVEFRONT"], "1")
            self.assertEqual(env["XRACK_ASYNC_PROGRAMS"], "0")
            self.assertEqual(env["WGPU_BACKEND"], "metal")
            self.assertEqual(env["XRACK_GPU_REQUIRE"], "query")
            for k in ("XRACK_XRG", "XRACK_RT_LOD_BIAS", "XRACK_RENDER_SCALE"):
                self.assertNotIn(k, env)
            self.assertEqual(
                lab.environment(self.options, "off")["XRACK_GPU_REQUIRE"], "hardware"
            )


if __name__ == "__main__":
    unittest.main()
