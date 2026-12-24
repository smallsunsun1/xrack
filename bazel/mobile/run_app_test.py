"""Contract tests for the mobile launchers, including failed rebuilds."""

from __future__ import annotations

import hashlib
import io
import json
import os
from pathlib import Path
import plistlib
import subprocess
import tarfile
import tempfile
from unittest import TestCase, main
from unittest.mock import Mock, patch

from build_loop import (
    RunError,
    build,
    run_builds,
    snapshot_package,
    sources,
    target_path,
    wait_for_save,
)
from run_app import (
    Android,
    Apple,
    Device,
    android_config,
    android_devices,
    choose,
    install_simulator,
    launcher,
    save_screenshot,
    simulators,
    wait_for_android,
)
from live_device import LiveDevice, validate_bundle


class LiveTest(TestCase):
    def test_ui_only_save_does_not_rebuild_the_host_and_rust_edits_do(self) -> None:
        rs, xr = Path("main.rs"), Path("main.xr")
        initial = {rs: (1, 0, 1), xr: (2, 0, 1)}
        edited = {**initial, xr: (3, 0, 2)}
        rust = {**edited, rs: (4, 0, 2)}
        builds: list[tuple[str, str | None]] = []

        def fake_build(
            workspace: Path,
            target: str,
            config: str,
            flags: list[str],
            output: Path,
            bundle: str | None,
        ) -> str:
            builds.append((target, bundle))
            output.with_suffix(".tar").write_bytes(
                b"first" if len(builds) == 1 else b"edited"
            )
            return str(len(builds))

        install, reload = Mock(), Mock()
        with (
            patch("build_loop.build", side_effect=fake_build),
            patch("build_loop.sources", side_effect=[initial, initial, edited, rust]),
            patch(
                "build_loop.wait_for_save",
                side_effect=[edited, rust, KeyboardInterrupt],
            ),
            self.assertRaises(KeyboardInterrupt),
        ):
            run_builds(
                Path.cwd(),
                "//:android_app_live",
                "android",
                [],
                install,
                [Path.cwd()],
                None,
                reload,
            )
        full = ("//:android_app_live", "//:app_live_bundle")
        self.assertEqual(builds, [full, ("//:app_live_bundle", None), full])
        self.assertEqual(install.call_count, 2)
        reload.assert_called_once()

    def test_reject_links_and_non_resource_paths(self) -> None:
        for name, link in [
            ("XRackResources.bundle/../escape", False),
            ("ui.mlir", True),
            ("/file", False),
        ]:
            with (
                self.subTest(name=name),
                tarfile.open(fileobj=io.BytesIO(), mode="w") as archive,
            ):
                item = tarfile.TarInfo(name)
                if link:
                    item.type = tarfile.SYMTYPE
                archive.addfile(item)
                with self.assertRaises(RunError):
                    validate_bundle(archive)

    def test_generation_acknowledgement_is_required_before_reporting_success(
        self,
    ) -> None:
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            package = root / "ui.tar"
            with tarfile.open(package, "w") as archive:
                for name in (
                    "ui.mlir",
                    "ui.json",
                    "XRackResources.bundle/assets/a.txt",
                ):
                    item = tarfile.TarInfo(name)
                    item.size = 1
                    archive.addfile(item, io.BytesIO(b"x"))
            live = LiveDevice("sim", "dev.xr.app.live", cache=root)
            initial = live.stage(package, initial=True)
            self.assertEqual(
                (root / initial / "XRackResources.bundle/assets/a.txt").read_bytes(),
                b"x",
            )
            self.assertEqual((root / "current").read_text(), initial)
            with (
                patch("live_device.secrets.token_hex", return_value="b" * 32),
                patch.object(
                    live,
                    "reply",
                    side_effect=[initial + "\nok", "b" * 32 + "\ninterface changed"],
                ),
                self.assertRaisesRegex(RunError, "interface changed"),
            ):
                live.reload(package)
            self.assertEqual((root / "current").read_text(), initial)
            with self.assertRaisesRegex(RunError, "separate"):
                LiveDevice("sim", "dev.xr.app", cache=root).stage(package, initial=True)


class DeviceTest(TestCase):
    def test_an_online_emulator_can_still_be_booting(self) -> None:
        device = Mock(side_effect=["", "0", "1\n"])
        with patch("run_app.time.sleep") as sleep:
            wait_for_android(device, "emulator-5554")
        self.assertEqual(sleep.call_count, 2)
        self.assertEqual(device.call_count, 3)
        device.assert_called_with("shell", "getprop", "sys.boot_completed")
        with (
            patch("run_app.time.monotonic", side_effect=[0, 181]),
            self.assertRaisesRegex(RunError, "SN"),
        ):
            wait_for_android(Mock(return_value="0"), "SN")

    def test_android_requires_a_unique_online_device_and_uses_primary_supported_abi(
        self,
    ) -> None:
        devices = android_devices(
            "List of devices attached\nold\toffline\n"
            "a\tunauthorized\nemulator-5554 device product:foo model:Pixel_7\n"
        )
        self.assertEqual(choose(devices, "").name, "Pixel 7")
        for serial in ("missing", "a", "old"):
            with self.subTest(serial=serial), self.assertRaises(RunError):
                choose(devices, serial)
        devices.append(Device("another", "Pixel 7", "device"))
        with self.assertRaisesRegex(RunError, "Select a device"):
            choose(devices, "")
        self.assertEqual(choose(devices, "another").identifier, "another")
        self.assertEqual(android_config("arm64-v8a,armeabi-v7a"), "android")
        self.assertEqual(android_config("x86_64,arm64-v8a"), "android-x86_64")
        with self.assertRaises(RunError):
            android_config("x86,armeabi-v7a")

    def test_ios_selects_the_booted_simulator_and_handles_versioned_names(self) -> None:
        phone = {"name": "Phone", "udid": "one", "state": "Booted"}
        devices = simulators(
            json.dumps(
                {
                    "devices": {
                        "test.iOS-18-2": [
                            phone,
                            dict(phone, udid="gone", isAvailable=False),
                        ],
                        "test.iOS-27-2-iPhone19-4": [
                            dict(phone, udid="two", state="Shutdown")
                        ],
                        "test.tvOS-18-2": [phone],
                    }
                }
            )
        )
        self.assertEqual(len(devices), 2)
        self.assertEqual(choose(devices, "").identifier, "one")
        self.assertEqual(choose(devices, "Phone", "27.2").identifier, "two")
        with self.assertRaises(RunError):
            choose(devices, "Phone")
        with self.assertRaises(RunError):
            choose(devices, "one", "27.2")
        with self.assertRaises(RunError):
            choose(devices + [Device("three", "Pad", "Booted", "18.2")], "")

    def test_use_actual_launcher_and_never_uninstall_to_resolve_an_install_error(
        self,
    ) -> None:
        info = "package: name='dev.xr.app' versionCode='1'\nlaunchable-activity: name='dev.xr.Start'"
        self.assertEqual(launcher(info), ("dev.xr.app", "dev.xr.Start"))
        with self.assertRaises(RunError):
            launcher("package: name='dev.xr.app'")
        with patch(
            "run_app.command", side_effect=[info, "Failure [signature mismatch]"]
        ) as run:
            with self.assertRaisesRegex(RunError, "signature mismatch"):
                Android("adb", "aapt2", "SN").install(Path("app.apk"), None)
        self.assertEqual(run.call_count, 2)
        self.assertEqual(
            run.call_args.args, ("adb", "-s", "SN", "install", "-r", "app.apk")
        )

    def test_failed_activity_launch_is_not_reported_as_success(self) -> None:
        info = "package: name='dev.xr.app'\nlaunchable-activity: name='dev.xr.Start'"
        with patch(
            "run_app.command", side_effect=[info, "Success", "Error type 3"]
        ) as run:
            with self.assertRaisesRegex(RunError, "launch failed"):
                Android("adb", "aapt2", "SN").install(Path("app.apk"), None)
        self.assertEqual(run.call_args.args[-1], "dev.xr.app/dev.xr.Start")

    def test_ios_device_requires_device_build_and_uses_its_bundle_id(self) -> None:
        with tempfile.TemporaryDirectory() as root, patch("run_app.command") as run:
            app = Path(root) / "unpacked/Payload/Field Notes.app"
            app.mkdir(parents=True)
            package = Path(root) / "app.ipa"
            plist = app / "Info.plist"

            def metadata(platform: str) -> None:
                plist.write_bytes(
                    plistlib.dumps(
                        {
                            "CFBundleIdentifier": "dev.xr.notes",
                            "DTPlatformName": platform,
                        }
                    )
                )

            physical = Apple("ABC", True, False)
            metadata("iphonesimulator")
            with self.assertRaisesRegex(RunError, "iphoneos"):
                physical.install(package, None)
            self.assertEqual(run.call_count, 1)
            metadata("iphoneos")
            with self.assertRaisesRegex(RunError, "iphonesimulator"):
                Apple("SIM", False, True).install(package, None)
            run.reset_mock()
            physical.install(package, None)
            self.assertEqual(run.call_args_list[1].args[-2:], ("ABC", str(app)))
            self.assertEqual(
                run.call_args.args[-3:], ("--device", "ABC", "dev.xr.notes")
            )

    def test_same_size_replacement_checks_the_installed_binary_before_launch(
        self,
    ) -> None:
        with tempfile.TemporaryDirectory() as root:
            app = Path(root) / "Source.app"
            installed = Path(root) / "Installed.app"
            app.mkdir()
            installed.mkdir()
            (app / "Notes").write_bytes(b"new")
            (installed / "Notes").write_bytes(b"old")
            os.utime(app / "Notes", (1, 1))
            with patch("run_app.command", side_effect=["", str(installed)]):
                with self.assertRaisesRegex(RunError, "different executable"):
                    install_simulator("SIM", app, "dev.xr.notes", "Notes")
            self.assertGreater((app / "Notes").stat().st_mtime, 1)
            (installed / "Notes").write_bytes(b"new")
            with patch("run_app.command", side_effect=["", str(installed)]):
                install_simulator("SIM", app, "dev.xr.notes", "Notes")

    def test_android_waits_for_this_launch_and_this_process(self) -> None:
        info = "package: name='dev.xr.app'\nlaunchable-activity: name='dev.xr.Start'"
        token = "b" * 32
        with (
            patch("run_app.secrets.token_hex", return_value=token),
            patch("run_app.time.sleep"),
            patch("run_app.first_frame") as submitted,
            patch(
                "run_app.command",
                side_effect=[
                    info,
                    "Success",
                    "Status: ok",
                    "71",
                    "a" * 32,
                    "71",
                    token,
                ],
            ) as run,
        ):
            Android("adb", "aapt2", "SN").install(Path("app.apk"), None)
        self.assertIn(token, run.call_args_list[2].args)
        self.assertIn("--pid=71", run.call_args.args)
        self.assertEqual(run.call_count, 7)
        self.assertEqual(submitted.call_args.args[:3], ("dev.xr.app", "SN", "71"))

    def test_timed_out_launch_leaves_the_previous_screenshot(self) -> None:
        with tempfile.TemporaryDirectory() as root:
            directory = Path(root)
            app = directory / "unpacked/Payload/Demo.app"
            app.mkdir(parents=True)
            (app / "Info.plist").write_bytes(
                plistlib.dumps(
                    {
                        "CFBundleIdentifier": "dev.xr.app",
                        "DTPlatformName": "iphonesimulator",
                        "CFBundleExecutable": "Demo",
                    }
                )
            )
            tmp = directory / "tmp"
            tmp.mkdir()
            (tmp / ".xrack-frame-71").write_bytes(b"old process")
            image = directory / "capture.png"
            image.write_bytes(b"prior")
            with (
                patch(
                    "run_app.command",
                    side_effect=["", "", str(directory), "dev.xr.app: 71"],
                ),
                patch("run_app.os.kill"),
                patch("run_app.install_simulator"),
                patch("run_app.time.monotonic", side_effect=[1, 62]),
                self.assertRaisesRegex(RunError, "No XRack frame"),
            ):
                Apple("SIM", False, True).install(directory / "app.ipa", image)
            self.assertFalse((tmp / ".xrack-await-frame").exists())
            self.assertEqual(image.read_bytes(), b"prior")

    def test_simulator_capture_handles_both_display_layouts(self) -> None:
        for primary in (True, False):
            with self.subTest(primary=primary), tempfile.TemporaryDirectory() as root:
                image = Path(root) / "capture.png"

                def capture(*args: str) -> str:
                    if not primary and "--display=primary" in args:
                        raise RunError("Device does not have a 'primary' display port")
                    Path(args[-1]).write_bytes(b"\x89PNG\r\n\x1a\nframe")
                    return ""

                with (
                    patch("run_app.time.sleep"),
                    patch("run_app.command", side_effect=capture) as run,
                ):
                    Apple("SIM", False, True).capture(image)
                self.assertEqual(run.call_count, 1 if primary else 2)
                self.assertIn("--display=primary", run.call_args_list[0].args)
                self.assertEqual(image.read_bytes(), b"\x89PNG\r\n\x1a\nframe")

    def test_capture_preserves_unrelated_simulator_errors(self) -> None:
        with (
            patch("run_app.time.sleep"),
            patch(
                "run_app.command", side_effect=RunError("Simulator disconnected")
            ) as run,
        ):
            with self.assertRaisesRegex(RunError, "disconnected"):
                Apple("SIM", False, True).capture(Path("unused.png"))
        self.assertEqual(run.call_count, 1)

    def test_preserve_previous_capture_when_command_returns_invalid_data(self) -> None:
        with tempfile.TemporaryDirectory() as root:
            image = Path(root) / "capture.png"
            image.write_bytes(b"prior")
            with self.assertRaisesRegex(RunError, "PNG"):
                save_screenshot(image, b"not a PNG")
            self.assertEqual(image.read_bytes(), b"prior")


class BuildTest(TestCase):
    def test_both_devices_use_the_same_host_configuration_for_ui_only_builds(
        self,
    ) -> None:
        with (
            patch("build_loop.shutil.which", return_value="bazel"),
            patch("build_loop.subprocess.run", return_value=Mock(returncode=0)) as run,
            patch("build_loop.snapshot_package", return_value="hash"),
        ):
            for platform in ("android", "ios-sim"):
                build(Path.cwd(), "//:app_live_bundle", platform, [], Path("ui.tar"))
        first, second = run.call_args_list
        self.assertEqual(first.args, second.args)
        self.assertFalse(any(flag.startswith("--config=") for flag in first.args[0]))

    def test_failed_build_does_not_repeat_user_options_or_install_an_old_output(
        self,
    ) -> None:
        with (
            patch("build_loop.shutil.which", return_value="bazel"),
            patch("build_loop.subprocess.run", return_value=Mock(returncode=1)),
            patch("build_loop.snapshot_package") as read_output,
            self.assertRaisesRegex(RunError, "could not build //:android_app") as error,
        ):
            build(
                Path.cwd(),
                "//:android_app",
                "android",
                ["--define=secret=test"],
                Path("app.apk"),
            )
        read_output.assert_not_called()
        self.assertNotIn("secret", str(error.exception))

    def test_only_one_workspace_target_is_allowed(self) -> None:
        self.assertEqual(target_path("//:android_app"), Path("android_app"))
        self.assertEqual(target_path("//demo:ios_app"), Path("demo/ios_app"))
        for invalid in (
            "//...",
            "//app:all",
            "//app:*",
            "//../app:target",
            "///app:target",
            "--output_base=test",
        ):
            with self.subTest(label=invalid), self.assertRaises(RunError):
                target_path(invalid)

    def test_snapshot_uses_only_matching_target_and_validates_bazel_digest(
        self,
    ) -> None:
        with tempfile.TemporaryDirectory() as root:
            apk = Path(root) / "build output.apk"
            apk.write_bytes(b"signed")
            digest = hashlib.sha256(apk.read_bytes()).hexdigest()
            package = {"name": "p/demo.apk", "uri": apk.as_uri(), "digest": digest}
            events = [
                {
                    "id": {"namedSet": {"id": "other"}},
                    "namedSetOfFiles": {"files": [dict(package, digest="ignored")]},
                },
                {
                    "id": {"namedSet": {"id": "0"}},
                    "namedSetOfFiles": {
                        "files": [package, dict(package, name="p/demo_unsigned.apk")]
                    },
                },
                {
                    "id": {"namedSet": {"id": "1"}},
                    "namedSetOfFiles": {"fileSets": [{"id": "0"}]},
                },
                {
                    "id": {"targetCompleted": {"label": "//p:demo"}},
                    "completed": {
                        "success": True,
                        "outputGroup": [
                            {"name": "default", "fileSets": [{"id": "1"}]},
                            {"name": "other", "fileSets": [{"id": "other"}]},
                        ],
                    },
                },
            ]
            report = Path(root) / "build.jsonl"
            report.write_text("".join(json.dumps(event) + "\n" for event in events))
            output = Path(root) / "app.apk"
            self.assertEqual(snapshot_package(report, "//p:demo", output), digest)
            self.assertEqual(output.read_bytes(), b"signed")
            with self.assertRaises(RunError):
                snapshot_package(report, "//p:missing", output)
            apk.write_bytes(b"raced")
            with self.assertRaisesRegex(RunError, "changed after"):
                snapshot_package(report, "//p:demo", output)

    def test_watch_skips_outputs_but_detects_added_deleted_and_atomic_saves(
        self,
    ) -> None:
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            image = root / "capture.png"
            app = root / "main.xr"
            app.write_text("A")
            first = sources([root], image)
            for folder in ("bazel-bin", ".tools", ".xrack-tools", "target"):
                (root / folder).mkdir()
                (root / folder / "file").touch()
            image.touch()
            (root / "MODULE.bazel.lock").touch()
            (root / "rust-project.json").touch()
            (root / "run.log").touch()
            self.assertEqual(sources([root], image), first)
            added = root / "nested/icon.png"
            added.parent.mkdir()
            added.touch()
            self.assertNotEqual(sources([root], image), first)
            added.unlink()
            self.assertEqual(sources([root], image), first)
            other = root / "temp"
            other.write_text("B")
            other.replace(app)
            self.assertNotEqual(sources([root], image), first)

    def test_wait_groups_bursts(self) -> None:
        first = {Path("ui.xr"): (1, 0, 0)}
        final = {Path("ui.xr"): (2, 0, 1)}
        with patch("build_loop.time.sleep"):
            self.assertEqual(
                wait_for_save(Mock(side_effect=[first, final, final, final]), {}), final
            )

    def test_watch_does_not_install_stale_failed_or_unchanged_builds(self) -> None:
        app = Path("main.xr")
        old = {app: (1, 1, 0)}
        new = {app: (1, 1, 1)}
        install = Mock()
        with (
            patch("build_loop.sources", side_effect=[old, old, new, new, new]),
            patch(
                "build_loop.build",
                side_effect=[
                    "A",
                    "stale",
                    subprocess.CalledProcessError(1, "bazel"),
                    "A",
                    "B",
                ],
            ),
            patch(
                "build_loop.wait_for_save",
                side_effect=[old, new, new, new, KeyboardInterrupt],
            ),
            self.assertRaises(KeyboardInterrupt),
        ):
            run_builds(
                Path.cwd(), "//:ios_app", "ios-sim", [], install, [Path.cwd()], None
            )
        self.assertEqual(install.call_count, 2)

    def test_failed_launch_invalidates_the_last_installed_digest(self) -> None:
        install = Mock(side_effect=[None, RunError("failed to start B"), None])
        with (
            patch("build_loop.sources", return_value={}),
            patch("build_loop.build", side_effect=["A", "B", "A"]),
            patch("build_loop.wait_for_save", side_effect=[{}, {}, KeyboardInterrupt]),
            self.assertRaises(KeyboardInterrupt),
        ):
            run_builds(
                Path.cwd(), "//:ios_app", "ios-sim", [], install, [Path.cwd()], None
            )
        self.assertEqual(install.call_count, 3)


class PhysicalDeviceTests(TestCase):
    def test_filter_rejects_simulators_offline_and_unpaired_devices(self) -> None:
        from verify_game import ios_hardware

        def device(key: str, kind: str, state: str, pair: str) -> dict[str, object]:
            return {
                "identifier": key,
                "hardwareProperties": {"platform": "iOS", "reality": kind},
                "connectionProperties": {"pairingState": pair, "tunnelState": state},
            }

        items = [
            device("test", "simulated", "connected", "paired"),
            device("one", "physical", "disconnected", "paired"),
            device("two", "physical", "connected", "unpaired"),
            device("three", "physical", "connected", "paired"),
        ]
        self.assertEqual(ios_hardware(items), ["three"])

    def test_android_only_accepts_authorized_hardware(self) -> None:
        from verify_game import android_hardware

        with (
            patch(
                "verify_game.command",
                return_value="List of devices attached\nemulator-5554 device\nabc unauthorized\nserial device\n",
            ),
            patch("verify_game.Android.call", return_value="0"),
        ):
            self.assertEqual(android_hardware("adb"), ["serial"])


if __name__ == "__main__":
    main()
