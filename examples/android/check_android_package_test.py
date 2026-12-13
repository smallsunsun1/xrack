"""Regression cases for the native libraries in a standalone Android app."""

from pathlib import Path
import struct
from tempfile import TemporaryDirectory
from unittest import TestCase, main
from unittest.mock import patch
from zipfile import ZIP_DEFLATED, ZipFile

from check_android_package import MACHINE_BY_ABI, PAGE_SIZE, check_package

RUNTIME = "libandroid_app_native.so"


def shared_object(abi: str, alignment: int = PAGE_SIZE) -> bytes:
    header = bytearray(64)
    header[:6] = b"\x7fELF\x02\x01"
    struct.pack_into("<HH", header, 16, 3, MACHINE_BY_ABI[abi])
    struct.pack_into("<Q", header, 32, len(header))
    struct.pack_into("<HH", header, 54, 56, 1)
    return header + struct.pack("<IIQQQQQQ", 1, 5, 0, 0, 0, 120, 120, alignment)


class AndroidPackageTest(TestCase):
    def setUp(self) -> None:
        work = TemporaryDirectory()
        self.addCleanup(work.cleanup)
        self.root = Path(work.name)

    def test_universal_apk_and_bundle(self) -> None:
        for suffix, prefix in (("apk", ""), ("aab", "base/")):
            path = self.root / f"app.{suffix}"
            with ZipFile(path, "w", ZIP_DEFLATED) as archive:
                for abi in MACHINE_BY_ABI:
                    archive.writestr(f"{prefix}lib/{abi}/{RUNTIME}", shared_object(abi))
            with patch("check_android_package.check_bundle_config") as config:
                tool = self.root / "bundletool"
                check_package(path, tool, universal_runtime=RUNTIME)
                if suffix == "aab":
                    config.assert_called_once_with(path, tool)
                else:
                    config.assert_not_called()

    def test_single_abi_remains_valid_for_local_builds(self) -> None:
        path = self.root / "app.apk"
        with ZipFile(path, "w", ZIP_DEFLATED) as archive:
            archive.writestr(f"lib/arm64-v8a/{RUNTIME}", shared_object("arm64-v8a"))
        check_package(path, None)
        with self.assertRaisesRegex(ValueError, "missing ABI x86_64"):
            check_package(path, None, universal_runtime=RUNTIME)

    def test_split_or_unrelated_library_cannot_satisfy_the_runtime(self) -> None:
        path = self.root / "app.aab"
        with ZipFile(path, "w", ZIP_DEFLATED) as archive:
            archive.writestr(
                f"base/lib/arm64-v8a/{RUNTIME}", shared_object("arm64-v8a")
            )
            archive.writestr(f"other/lib/x86_64/{RUNTIME}", shared_object("x86_64"))
            archive.writestr("base/lib/x86_64/libother.so", shared_object("x86_64"))
        with self.assertRaisesRegex(ValueError, "missing ABI x86_64"):
            check_package(path, None, universal_runtime=RUNTIME)
        with self.assertRaisesRegex(ValueError, "missing base runtime"):
            check_package(path, None, universal_runtime="libmissing.so")

    def test_checks_the_actual_binary_in_each_abi_directory(self) -> None:
        path = self.root / "app.apk"
        for invalid, reason in (
            (shared_object("arm64-v8a"), "architecture"),
            (shared_object("x86_64", 4096), "not 16 KB aligned"),
        ):
            with ZipFile(path, "w", ZIP_DEFLATED) as archive:
                archive.writestr(f"lib/arm64-v8a/{RUNTIME}", shared_object("arm64-v8a"))
                archive.writestr(f"lib/x86_64/{RUNTIME}", invalid)
            with self.assertRaisesRegex(ValueError, reason):
                check_package(path, None, universal_runtime=RUNTIME)


if __name__ == "__main__":
    main()
