"""Check that the AAR paths match the ELF ABI of each runtime."""

from __future__ import annotations

from io import BytesIO
from pathlib import Path
from tempfile import TemporaryDirectory
from unittest import TestCase, main
from zipfile import ZipFile

from package_sdk import ANDROID, NATIVE_LIBRARY, assemble_aar, check_aar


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
) -> None:
    jar = BytesIO()
    with ZipFile(jar, "w") as classes:
        for name in (
            "XRackAppLinks",
            "XRackApplicationLifecycle",
            "XRackActivity",
            "XRackAnchoredWebView",
            "XRackAuthenticationActivity",
            "XRackCamera",
            "XRackCameraProvider",
            "XRackCapturedPhoto",
            "XRackCredentialStore",
            "XRackDeviceAuthentication",
            "XRackDocumentDirectory",
            "XRackDocumentPicker",
            "XRackImageClipboard",
            "XRackLocalNotifications",
            "XRackLocationClient",
            "XRackMediaPermissions",
            "XRackNotifications",
            "XRackPhotoLibrary",
            "XRackPhotoPicker",
            "XRackScreenAwakeRequest",
            "XRackPickerActivity",
            "XRackSdk",
            "XRackShareSheet",
            "XRackShareSheetReceiver",
            "XRackSurfaceView",
            "XRackRowKey",
            "XRackReadOnlyRecordModel",
            "XRackMutableRecordModel",
            "XRackVoiceCapture",
            "XRackVoicePlayback",
            "XRackColor",
            "XRackLength",
            "XRackNativeColor",
            "XRackNativeLength",
        ):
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


class AndroidPackageTests(TestCase):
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
