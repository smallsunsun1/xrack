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
