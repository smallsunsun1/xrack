"""Verify native library alignment and optional ABI coverage in an APK or AAB."""

from __future__ import annotations

import argparse
import json
import struct
import subprocess
import sys
from pathlib import Path, PurePosixPath
from zipfile import ZIP_STORED, BadZipFile, ZipFile, ZipInfo

PAGE_SIZE: int = 16 * 1024
ELF64_PROGRAM_HEADER: struct.Struct = struct.Struct("<IIQQQQQQ")
APK_LOCAL_HEADER: struct.Struct = struct.Struct("<4s22xHH")
MACHINE_BY_ABI: dict[str, int] = {"arm64-v8a": 183, "x86_64": 62}


def check_load_segments(data: bytes, expected_machine: int) -> None:
    if len(data) < 64 or data[:6] != b"\x7fELF\x02\x01":
        raise ValueError("expected a little-endian ELF64 shared library")
    file_type, machine = struct.unpack_from("<HH", data, 16)
    if file_type != 3 or machine != expected_machine:
        raise ValueError("ELF type or architecture does not match the packaged ABI")
    offset = struct.unpack_from("<Q", data, 32)[0]
    size, count = struct.unpack_from("<HH", data, 54)
    if size < ELF64_PROGRAM_HEADER.size or offset + size * count > len(data):
        raise ValueError("invalid ELF program-header table")
    load_count = 0
    for index in range(count):
        kind, _, start, address, _, _, _, alignment = ELF64_PROGRAM_HEADER.unpack_from(
            data, offset + size * index
        )
        if kind != 1:
            continue
        load_count += 1
        if alignment < PAGE_SIZE or (address - start) % PAGE_SIZE:
            raise ValueError(
                f"ELF LOAD segment {index} is not 16 KB aligned (p_align={alignment})"
            )
    if not load_count:
        raise ValueError("ELF contains no LOAD segments")


def check_zip_alignment(archive: ZipFile, member: ZipInfo) -> None:
    if member.compress_type != ZIP_STORED:
        return
    stream = archive.fp
    if stream is None:
        raise ValueError("APK is closed")
    stream.seek(member.header_offset)
    signature, name_size, extra_size = APK_LOCAL_HEADER.unpack(
        stream.read(APK_LOCAL_HEADER.size)
    )
    start = member.header_offset + APK_LOCAL_HEADER.size + name_size + extra_size
    if signature != b"PK\x03\x04" or start % PAGE_SIZE:
        raise ValueError(
            f"uncompressed APK entry is not 16 KB aligned (offset={start})"
        )


def check_bundle_config(bundle: Path, bundletool: Path) -> None:
    config = json.loads(
        subprocess.check_output(
            [str(bundletool.absolute()), "dump", "config", f"--bundle={bundle}"],
            text=True,
            timeout=45,
        )
    )
    native = config.get("optimizations", {}).get("uncompressNativeLibraries", {})
    if not native.get("enabled") or native.get("alignment") != "PAGE_ALIGNMENT_16K":
        raise ValueError(
            "bundle must request uncompressed, 16 KB-aligned native libraries"
        )


def check_package(
    path: Path, bundletool: Path | None, *, universal_runtime: str | None = None
) -> None:
    is_bundle = path.suffix == ".aab"
    if not is_bundle and path.suffix != ".apk":
        raise ValueError("expected an .apk or .aab")
    with ZipFile(path) as archive:
        libraries: dict[tuple[str, str], set[str]] = {}
        for member in archive.infolist():
            parts = PurePosixPath(member.filename).parts
            if len(parts) != (4 if is_bundle else 3):
                continue
            directory, abi, name = parts[-3:]
            if (
                directory != "lib"
                or abi not in MACHINE_BY_ABI
                or not name.endswith(".so")
            ):
                continue
            module = parts[0] if is_bundle else "base"
            abis = libraries.setdefault((module, name), set())
            if abi in abis:
                raise ValueError(f"duplicate native library: {member.filename}")
            try:
                check_load_segments(archive.read(member), MACHINE_BY_ABI[abi])
                if not is_bundle:
                    check_zip_alignment(archive, member)
            except (ValueError, struct.error) as error:
                raise ValueError(f"{member.filename}: {error}") from error
            abis.add(abi)
            print(f"{path.name}/{member.filename}: 16 KB aligned")
        if not libraries:
            raise ValueError("no 64-bit native libraries found")
        if universal_runtime is not None:
            if ("base", universal_runtime) not in libraries:
                raise ValueError(f"missing base runtime {universal_runtime}")
            for (module, name), abis in libraries.items():
                missing = sorted(MACHINE_BY_ABI.keys() - abis)
                if missing:
                    raise ValueError(
                        f"{module}/{name} missing ABI {', '.join(missing)}"
                    )
    if is_bundle:
        if bundletool is None:
            raise ValueError("--bundletool is required to inspect the bundle config")
        check_bundle_config(path, bundletool)
        print(f"{path.name}: PAGE_ALIGNMENT_16K")


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--bundletool", type=Path)
    parser.add_argument(
        "--universal-runtime",
        metavar="LIBRARY",
        help="require this app library in base and both 64-bit ABIs for every native library",
    )
    parser.add_argument("packages", metavar="APK_OR_AAB", type=Path, nargs="+")
    args = parser.parse_args()
    for path in args.packages:
        try:
            check_package(
                path, args.bundletool, universal_runtime=args.universal_runtime
            )
        except (OSError, ValueError, BadZipFile, subprocess.SubprocessError) as error:
            print(f"{path}: {error}", file=sys.stderr)
            return 1
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
