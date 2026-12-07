"""Check that the AAR paths match the ELF ABI of each runtime."""

from __future__ import annotations

from io import BytesIO
from pathlib import Path
from tempfile import TemporaryDirectory
from unittest import TestCase, main
from zipfile import ZipFile

from package_sdk import NATIVE_LIBRARY, assemble_aar, check_aar


def elf_header(machine: int) -> bytes:
    return (
        b"\x7fELF\x02\x01"
        + bytes(10)
        + b"\x03\x00"
        + machine.to_bytes(2, "little")
        + bytes(44)
    )


def host_aar(path: Path) -> None:
    jar = BytesIO()
    with ZipFile(jar, "w") as classes:
        for name in ("XRackActivity", "XRackSdk", "XRackSurfaceView"):
            classes.writestr(f"dev/xrack/platform/{name}.class", b"class")
    with ZipFile(path, "w") as aar:
        aar.writestr("AndroidManifest.xml", "<manifest><application/></manifest>")
        aar.writestr("classes.jar", jar.getvalue())


class AndroidPackageTests(TestCase):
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

    def test_archive_abi_directory_must_match_elf(self) -> None:
        with TemporaryDirectory() as directory:
            output = Path(directory) / "wrong.aar"
            with ZipFile(output, "w") as aar:
                aar.writestr(f"jni/arm64-v8a/{NATIVE_LIBRARY}", elf_header(62))
            with self.assertRaisesRegex(ValueError, "invalid.*arm64-v8a"):
                check_aar(output)


if __name__ == "__main__":
    main()
