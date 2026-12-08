"""Seed one synthetic image in the simulator created by the XCTest runner."""

import os
import struct
import subprocess
import zlib
from pathlib import Path
from tempfile import TemporaryDirectory


def chunk(kind: bytes, content: bytes) -> bytes:
    return (
        struct.pack(">I", len(content))
        + kind
        + content
        + struct.pack(">I", zlib.crc32(kind + content))
    )


def main() -> None:
    device: str = os.environ["SIMULATOR_UDID"]
    width: int = 37
    height: int = 23
    data: bytes = (
        b"\x89PNG\r\n\x1a\n"
        + chunk(b"IHDR", struct.pack(">IIBBBBB", width, height, 8, 2, 0, 0, 0))
        + chunk(b"IDAT", zlib.compress((b"\0" + b"\x16\x9d\xaa" * width) * height))
        + chunk(b"IEND", b"")
    )
    with TemporaryDirectory() as directory:
        file: Path = Path(directory) / "gallery-source.png"
        file.write_bytes(data)
        subprocess.run(["xcrun", "simctl", "addmedia", device, str(file)], check=True)


if __name__ == "__main__":
    main()
