"""Check that the AAR paths match the ELF ABI of each runtime."""

from __future__ import annotations

from io import BytesIO
from pathlib import Path
from tempfile import TemporaryDirectory
from unittest import TestCase, main
from xml.etree import ElementTree
from zipfile import ZipFile

from bindings.sdk.package_sdk import (
    ANDROID,
    NATIVE_LIBRARY,
    assemble_aar,
    check_aar,
    check_gradle_consumer_dex,
    dependency_pom,
    include_android_sources,
    include_swift_package,
    package_android,
    swift_manifest,
)


def elf_header(machine: int) -> bytes:
    return (
        b"\x7fELF\x02\x01"
        + bytes(10)
        + b"\x03\x00"
        + machine.to_bytes(2, "little")
        + bytes(44)
    )


def host_aar(
    path: Path,
    *,
    authentication_exported: bool = False,
    picker_exported: bool = False,
    camera_exported: bool = False,
    share_exported: bool = False,
    reminders_exported: bool = False,
    missing_class: str | None = None,
) -> None:
    jar = BytesIO()
    with ZipFile(jar, "w") as classes:
        for name in (
            "XRackAppLinks",
            "XRackAppShortcuts",
            "XRackBrowserAuthorization",
            "XRackBrowserAuthorizationNative",
            "XRackCalendar",
            "XRackBarcodeReader",
            "XRackSpeechSynthesizer",
            "XRackApplicationLifecycle",
            "XRackActivity",
            "XRackAnchoredWebView",
            "XRackAuthenticationActivity",
            "XRackCamera",
            "XRackCameraProvider",
            "XRackCapturedPhoto",
            "XRackContactPicker",
            "XRackCredentialStore",
            "XRackDateTimePicker",
            "XRackDeviceAuthentication",
            "XRackDocumentDirectory",
            "XRackDocumentPicker",
            "XRackDocumentPreview",
            "XRackDownloads",
            "XRackShareInbox",
            "XRackOpenDocument",
            "XRackImageClipboard",
            "XRackLocalNotifications",
            "XRackLocationClient",
            "XRackMediaPermissions",
            "XRackMotionSensors",
            "XRackPowerMonitor",
            "XRackNotifications",
            "XRackPhotoLibrary",
            "XRackPdfPrinting",
            "XRackPhotoPicker",
            "XRackScreenAwakeRequest",
            "XRackPickerActivity",
            "XRackSdk",
            "XRackShareSheet",
            "XRackShareSheetReceiver",
            "XRackStateStore",
            "XRackStateWriter",
            "XRackStateWriter$Completion",
            "XRackStateWriteOutcome",
            "XRackSurfaceView",
            "XRackSurfaceView$Global",
            "XRackProperty",
            "XRackMutableProperty",
            "XRackRowKey",
            "XRackReadOnlyRecordModel",
            "XRackMutableRecordModel",
            "XRackVoiceCapture",
            "XRackVoicePlayback",
            "XRackVoiceRecorder",
            "XRackVoiceNative",
            "XRackServices",
            "XRackFrameProfiler",
            "XRackDeliveryInbox",
            "XRackVoiceJitterBuffer",
            "XRackAudioFocus",
            "XRackColor",
            "XRackLength",
            "XRackNativeColor",
            "XRackColorScheme",
            "XRackNativeColorScheme",
            "XRackNativeLength",
            "XRackNativeDate",
            "XRackNativeTime",
        ):
            if name != missing_class:
                classes.writestr(f"dev/xrack/platform/{name}.class", b"class")
    exported = str(authentication_exported).lower()
    with ZipFile(path, "w") as aar:
        aar.writestr(
            "AndroidManifest.xml",
            f'<manifest xmlns:android="{ANDROID}"><application>'
            '<activity android:name="dev.xrack.platform.XRackAuthenticationActivity" '
            f'android:exported="{exported}"/>'
            '<activity android:name="dev.xrack.platform.XRackPickerActivity" '
            f'android:exported="{str(picker_exported).lower()}"/>'
            '<provider android:name="dev.xrack.platform.XRackCameraProvider" '
            f'android:exported="{str(camera_exported).lower()}" android:grantUriPermissions="true"/>'
            '<receiver android:name="dev.xrack.platform.XRackShareSheetReceiver" '
            f'android:exported="{str(share_exported).lower()}"/>'
            '<receiver android:name="dev.xrack.platform.XRackNotifications" '
            f'android:exported="{str(reminders_exported).lower()}"/></application></manifest>',
        )
        aar.writestr("classes.jar", jar.getvalue())


class SwiftPackageTests(TestCase):
    def test_share_inbox_is_available_as_a_separate_extension_product(self) -> None:
        data = BytesIO()
        with ZipFile(data, "w") as archive:
            include_swift_package(archive, swift_manifest(), plugin=False)
            manifest = archive.read("Package.swift")
            entry = "Sources/XRackShareInbox/XRackShareInbox.swift"
            self.assertIn(entry, archive.namelist())
            self.assertIn(
                "Sources/XRackMobile/XRackDownloads.swift", archive.namelist()
            )
            self.assertIn(
                "Sources/XRackMobile/XRackAppShortcuts.swift", archive.namelist()
            )
            self.assertIn(
                "Sources/XRackMobile/XRackBrowserAuthorization.swift",
                archive.namelist(),
            )
            self.assertIn(
                "Sources/XRackMobile/XRackPdfPrinting.swift", archive.namelist()
            )
            self.assertIn(
                "Sources/XRackMobile/XRackDocumentPreview.swift", archive.namelist()
            )
            self.assertIn(b'.linkedFramework("QuickLook")', manifest)
            self.assertIn("Sources/XRackMobile/XRackCalendar.swift", archive.namelist())
            self.assertIn(b'.linkedFramework("EventKitUI")', manifest)
            self.assertIn(b'.library(name: "XRackShareInbox"', manifest)
            self.assertIn(b'.target(name: "XRackShareInbox")', manifest)
            self.assertNotIn(b"import UIKit", archive.read(entry))

    def test_compiler_plugin_is_only_in_compiler_packages(self) -> None:
        for plugin in (False, True):
            with self.subTest(plugin=plugin), ZipFile(BytesIO(), "w") as archive:
                include_swift_package(archive, "// package fixture", plugin=plugin)
                paths = archive.namelist()
                self.assertEqual(
                    paths.count("Plugins/XRackCompile/XRackCompile.swift"), int(plugin)
                )
                self.assertNotIn("Sources/XRackMobile/XRackCompile.swift", paths)
                self.assertNotIn("Sources/XRackMobile/XRackShareInbox.swift", paths)
                self.assertIn("Sources/XRackMobile/XRackMobile.swift", paths)
                self.assertFalse(
                    any(path.endswith(("App.swift", "UITests.swift")) for path in paths)
                )

    def test_platform_sources_ship_in_the_package(self) -> None:
        data = BytesIO()
        with ZipFile(data, "w") as archive:
            include_swift_package(archive, "// package fixture", plugin=False)
            for source in (
                "XRackBarcodeReader.swift",
                "XRackSpeechSynthesizer.swift",
                "XRackContactPicker.swift",
                "XRackDateTimePicker.swift",
                "XRackOpenDocument.swift",
                "XRackMotionSensors.swift",
                "XRackPowerMonitor.swift",
                "XRackStateWriter.swift",
                "XRackNativeView.swift",
                "XRackDeliveryInbox.swift",
                "XRackBackgroundRefresh.swift",
                "XRackRemoteNotifications.swift",
                "XRackCameraPreview.swift",
                "XRackBluetooth.swift",
                "XRackSystemDestinations.swift",
                "XRackHostedCheckout.swift",
                "XRackVoiceJitterBuffer.swift",
                "XRackFrameProfiler.swift",
            ):
                entry = f"Sources/XRackMobile/{source}"
                self.assertIn(entry, archive.namelist())
                self.assertIn(b"public", archive.read(entry))


class AndroidPackageTests(TestCase):
    def test_maven_bundle_includes_the_gradle_plugin_and_only_sdk_sources(self) -> None:
        with TemporaryDirectory() as directory:
            root = Path(directory)
            host = root / "host.aar"
            arm = root / "arm.so"
            aar = root / "xrack.aar"
            bundle = root / "android.zip"
            host_aar(host)
            arm.write_bytes(elf_header(183))
            assemble_aar(host, [arm], aar)
            sources = Path(__file__).parents[2] / "platforms/android"
            package_android(aar, bundle, "1.2.3", [], None, sources)
            base = "maven/io/github/smallsunsun1/xrack-mobile/1.2.3/xrack-mobile-1.2.3"
            with ZipFile(bundle) as archive:
                self.assertEqual(archive.read(base + ".aar"), aar.read_bytes())
                self.assertIn(
                    b"--mobile-bindings", archive.read(base + "-gradle.gradle")
                )
                with ZipFile(BytesIO(archive.read(base + "-sources.jar"))) as jar:
                    self.assertIn(
                        "dev/xrack/platform/XRackSurfaceView.kt", jar.namelist()
                    )
                    self.assertTrue(
                        all(
                            name.startswith("dev/xrack/platform/")
                            for name in jar.namelist()
                        )
                    )

    def test_platform_sources_keep_their_jvm_paths(self) -> None:
        with ZipFile(BytesIO(), "w") as archive:
            include_android_sources(
                archive, Path(__file__).parents[2] / "platforms/android"
            )
            for path in (
                "XRackActivity.kt",
                "XRackSurfaceView.kt",
                "XRackServices.kt",
                "XRackFileDragView.kt",
                "XRackInputOptions.kt",
                "compose/XRackContent.kt",
            ):
                self.assertIn(f"dev/xrack/platform/{path}", archive.namelist())
            self.assertFalse(any("firebase" in path for path in archive.namelist()))

    def test_color_scheme_getter_is_an_instance_method_returning_an_int(self) -> None:
        xml = (
            '<api><package name="dev.xrack.platform"><class name="XRackAudioFocus">'
            '<method name="audioInterrupted" static="true" native="true" return="void"/>'
            '</class><class name="XRackNativeColorScheme">'
            '<method name="getCode" static="false" native="false" return="int"/>'
            "</class></package></api>"
        )
        # The fixture ends immediately after the getter.
        with self.assertRaisesRegex(ValueError, r"XRackAudioFocus\.acquireVoice"):
            check_gradle_consumer_dex(xml.encode())
        for invalid in (
            xml.replace('return="int"', 'return="long"'),
            xml.replace('static="false"', 'static="true"'),
        ):
            with self.assertRaisesRegex(ValueError, r"XRackNativeColorScheme\.getCode"):
                check_gradle_consumer_dex(invalid.encode())

    def test_shrinker_must_preserve_the_static_native_focus_callback(self) -> None:
        for name, static, native, result in (
            ("lostAudioFocus", "true", "true", "void"),
            ("audioInterrupted", "false", "true", "void"),
            ("audioInterrupted", "true", "false", "void"),
            ("audioInterrupted", "true", "true", "int"),
        ):
            xml = (
                '<api><package name="dev.xrack.platform"><class name="XRackAudioFocus">'
                f'<method name="{name}" static="{static}" native="{native}" return="{result}"/>'
                "</class></package></api>"
            )
            with (
                self.subTest(method=xml),
                self.assertRaisesRegex(
                    ValueError, r"XRackAudioFocus\.audioInterrupted"
                ),
            ):
                check_gradle_consumer_dex(xml.encode())

    def test_pom_provides_the_barcode_decoder_at_runtime(self) -> None:
        namespace: dict[str, str] = {"m": "http://maven.apache.org/POM/4.0.0"}
        pom: ElementTree.Element = ElementTree.fromstring(dependency_pom("1.2.3"))
        decoder: ElementTree.Element | None = pom.find(
            "m:dependencies/m:dependency[m:groupId='com.google.zxing'][m:artifactId='core']",
            namespace,
        )
        self.assertIsNotNone(decoder)
        assert decoder is not None
        self.assertTrue(decoder.findtext("m:version", namespaces=namespace))
        self.assertIn(
            decoder.findtext("m:scope", default="compile", namespaces=namespace),
            ("compile", "runtime"),
        )

    def test_camera_provider_must_be_private(self) -> None:
        with TemporaryDirectory() as directory:
            root = Path(directory)
            host = root / "host.aar"
            arm = root / "arm.so"
            host_aar(host, camera_exported=True)
            arm.write_bytes(elf_header(183))
            with self.assertRaisesRegex(ValueError, "private XRack camera provider"):
                assemble_aar(host, [arm], root / "xrack.aar")

    def test_universal_aar_preserves_both_runtimes(self) -> None:
        with TemporaryDirectory() as directory:
            root = Path(directory)
            host = root / "host.aar"
            arm = root / "arm.so"
            intel = root / "intel.so"
            output = root / "xrack.aar"
            host_aar(host)
            arm.write_bytes(elf_header(183))
            intel.write_bytes(elf_header(62))
            assemble_aar(host, [intel, arm], output)
            with ZipFile(output) as aar:
                self.assertEqual(
                    aar.read(f"jni/arm64-v8a/{NATIVE_LIBRARY}"), arm.read_bytes()
                )
                self.assertEqual(
                    aar.read(f"jni/x86_64/{NATIVE_LIBRARY}"), intel.read_bytes()
                )

    def test_aar_requires_the_global_and_color_scheme_bridges(self) -> None:
        with TemporaryDirectory() as directory:
            root = Path(directory)
            arm = root / "arm.so"
            arm.write_bytes(elf_header(183))
            for missing in ("XRackSurfaceView$Global", "XRackNativeColorScheme"):
                with self.subTest(missing=missing):
                    host = root / "host.aar"
                    host_aar(host, missing_class=missing)
                    with self.assertRaises(KeyError) as error:
                        assemble_aar(host, [arm], root / "xrack.aar")
                    self.assertIn(f"{missing}.class", str(error.exception))

    def test_writer_needs_the_jni_completion_class(self) -> None:
        with TemporaryDirectory() as directory:
            root = Path(directory)
            host = root / "host.aar"
            arm = root / "arm.so"
            host_aar(host, missing_class="XRackStateWriter$Completion")
            arm.write_bytes(elf_header(183))
            with self.assertRaisesRegex(
                KeyError, r"XRackStateWriter\$Completion\.class"
            ):
                assemble_aar(host, [arm], root / "xrack.aar")

    def test_voice_playback_needs_the_audio_focus_bridge(self) -> None:
        with TemporaryDirectory() as directory:
            root = Path(directory)
            host = root / "host.aar"
            arm = root / "arm.so"
            host_aar(host, missing_class="XRackAudioFocus")
            arm.write_bytes(elf_header(183))
            with self.assertRaisesRegex(KeyError, "XRackAudioFocus.class"):
                assemble_aar(host, [arm], root / "xrack.aar")

    def test_duplicate_abi_is_rejected_before_creating_aar(self) -> None:
        with TemporaryDirectory() as directory:
            root = Path(directory)
            arm = root / "arm.so"
            output = root / "xrack.aar"
            arm.write_bytes(elf_header(183))
            with self.assertRaisesRegex(ValueError, "multiple.*arm64-v8a"):
                assemble_aar(root / "host.aar", [arm, arm], output)
            self.assertFalse(output.exists())

    def test_authentication_activity_must_be_private(self) -> None:
        with TemporaryDirectory() as directory:
            root = Path(directory)
            host = root / "host.aar"
            arm = root / "arm.so"
            host_aar(host, authentication_exported=True)
            arm.write_bytes(elf_header(183))
            with self.assertRaisesRegex(
                ValueError, "private XRack authentication Activity"
            ):
                assemble_aar(host, [arm], root / "xrack.aar")

    def test_archive_abi_directory_must_match_elf(self) -> None:
        with TemporaryDirectory() as directory:
            output = Path(directory) / "wrong.aar"
            with ZipFile(output, "w") as aar:
                aar.writestr(f"jni/arm64-v8a/{NATIVE_LIBRARY}", elf_header(62))
            with self.assertRaisesRegex(ValueError, "invalid.*arm64-v8a"):
                check_aar(output)

    def test_picker_activity_must_be_private(self) -> None:
        with TemporaryDirectory() as directory:
            root = Path(directory)
            host = root / "host.aar"
            arm = root / "arm.so"
            host_aar(host, picker_exported=True)
            arm.write_bytes(elf_header(183))
            with self.assertRaisesRegex(ValueError, "private XRack picker Activity"):
                assemble_aar(host, [arm], root / "xrack.aar")

    def test_share_sheet_result_receiver_must_be_private(self) -> None:
        with TemporaryDirectory() as directory:
            root = Path(directory)
            host = root / "host.aar"
            arm = root / "arm.so"
            host_aar(host, share_exported=True)
            arm.write_bytes(elf_header(183))
            with self.assertRaisesRegex(
                ValueError, "private XRack share result receiver"
            ):
                assemble_aar(host, [arm], root / "xrack.aar")

    def test_notification_receiver_must_be_private(self) -> None:
        with TemporaryDirectory() as directory:
            root = Path(directory)
            host = root / "host.aar"
            arm = root / "arm.so"
            host_aar(host, reminders_exported=True)
            arm.write_bytes(elf_header(183))
            with self.assertRaisesRegex(
                ValueError, "private XRack local notification receiver"
            ):
                assemble_aar(host, [arm], root / "xrack.aar")


if __name__ == "__main__":
    main()
