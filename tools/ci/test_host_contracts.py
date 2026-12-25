"""Keep fixture setup independent of the host running these tests."""

from __future__ import annotations

import unittest
from unittest.mock import Mock, patch
from urllib.error import HTTPError
from urllib.request import urlopen

import host_contracts as contracts


class HostContractTests(unittest.TestCase):
    def test_android_dispatcher_matches_only_the_focused_touchable_window(self) -> None:
        import sys
        sys.path.insert(0, str(contracts.ROOT))
        from examples.android.simulator_ui_test import Emulator, Screen

        focus: str = "42 app/dev.xrack.platform.XRackActivity"
        screen: Screen = Screen(b"", 1080, 2400, [])
        device: Mock = Mock(spec=Emulator)
        for name, ready in [(focus, True), (f"'{focus}'", True), ("24 app/dev.xrack.platform.XRackActivity", False)]:
            report: str = (
                "FocusedWindows:\n"
                + f"  displayId=0, name='{focus}'\n"
                + f"1: name={name}, id=7, displayId=0, inputConfig=0x0, touchableRegion=[0,0][1080,2400],"
            )
            device.call.return_value = report.encode()
            self.assertEqual(Emulator.window_accepts_touch(device, screen, "app/dev.xrack.platform.XRackActivity"), ready)
            device.call.return_value = report.replace("inputConfig=0x0,", "inputConfig=NOT_TOUCHABLE,").encode()
            self.assertFalse(Emulator.window_accepts_touch(device, screen, "app/dev.xrack.platform.XRackActivity"))

    def test_photo_fixture_serves_only_the_named_image(self) -> None:
        with contracts.photo_server() as port:
            base: str = f"http://127.0.0.1:{port}"
            with urlopen(f"{base}/photo.png", timeout=5) as response:
                self.assertEqual(response.headers["Content-Type"], "image/png")
                self.assertEqual(response.read(8), b"\x89PNG\r\n\x1a\n")
            for path in ["/missing.png", "/Cargo.toml"]:
                with self.assertRaises(HTTPError) as error:
                    urlopen(base + path, timeout=5)
                self.assertEqual(error.exception.code, 404)
                error.exception.close()

    def test_missing_fixture_failure_cannot_be_masked_by_other_successes(self) -> None:
        labels: list[str] = [
            contracts.NETWORK_PHOTO,
            "//examples/ios:simulator_ui_test",
        ]
        with (
            patch.object(contracts, "ios_targets", return_value=labels),
            patch.object(contracts, "run_tests", side_effect=[3, 0]) as run,
        ):
            self.assertEqual(contracts.ios([], "iPhone 16 Pro", "18.2"), 3)
        network, ordinary = run.call_args_list
        self.assertEqual(network.args[0], [contracts.NETWORK_PHOTO])
        self.assertTrue(
            any("NETWORK_PHOTO_TEST_PORT=" in flag for flag in network.args[1:])
        )
        self.assertEqual(ordinary.args[0], [labels[1]])
        self.assertFalse(
            any("NETWORK_PHOTO_TEST_PORT=" in flag for flag in ordinary.args[1:])
        )

    def test_native_media_gets_its_own_backend(self) -> None:
        label: str = "//examples/mobile-video-picker:ios_ui_test"
        with (
            patch.object(contracts, "ios_targets", return_value=[label]),
            patch.object(contracts, "run_tests", return_value=0) as run,
        ):
            self.assertEqual(contracts.ios([label], "", ""), 0)
        self.assertIn("--config=mobile-media", run.call_args.args)
        run.assert_called_once()

    def test_no_silent_pass_with_empty_or_unknown_device_suite(self) -> None:
        with patch.object(contracts, "ios_targets", return_value=[]):
            for labels in [[], ["//missing:ui_test"]]:
                with self.assertRaises(ValueError):
                    contracts.ios(labels, "", "")
