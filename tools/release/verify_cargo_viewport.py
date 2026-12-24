#!/usr/bin/env python3
"""Compare the generated Orbit viewport across native and staged GPU transports."""

import argparse
import json
import os
from pathlib import Path
import struct
import subprocess
import tempfile
import zlib


def crop(file: Path) -> bytes:
    """Read the central 640x420 region of Studio's own RGBA8 capture."""
    data = file.read_bytes()
    if data[:8] != b"\x89PNG\r\n\x1a\n" or struct.unpack(">IIBBBBB", data[16:29]) != (
        1456,
        860,
        8,
        6,
        0,
        0,
        0,
    ):
        raise ValueError("Expected a 1456x860 RGBA8 Studio capture")
    compressed = bytearray()
    at = 8
    while at + 12 <= len(data):
        size = int.from_bytes(data[at : at + 4], "big")
        if data[at + 4 : at + 8] == b"IDAT":
            compressed.extend(data[at + 8 : at + 8 + size])
        at += 12 + size
    stride = 1456 * 4
    raw = zlib.decompress(compressed)
    if len(raw) != 860 * (stride + 1):
        raise ValueError("Incomplete viewport")
    previous = bytearray(stride)
    result = bytearray()
    for y in range(620):
        at = y * (stride + 1)
        mode = raw[at]
        row = bytearray(raw[at + 1 : at + stride + 1])
        if mode > 4:
            raise ValueError("Invalid PNG row")
        for i in range(0 if mode else stride, stride):
            left = row[i - 4] if i >= 4 else 0
            up = previous[i]
            corner = previous[i - 4] if i >= 4 else 0
            if mode == 4:
                a, b, c = (
                    abs(up - corner),
                    abs(left - corner),
                    abs(left + up - 2 * corner),
                )
                value = left if a <= b and a <= c else up if b <= c else corner
            else:
                value = (0, left, up, (left + up) // 2)[mode]
            row[i] = (row[i] + value) & 255
        if y >= 200:
            result.extend(row[400 * 4 : 1040 * 4])
        previous = row
    return bytes(result)


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--studio", type=Path, required=True)
    parser.add_argument("--player", type=Path, required=True)
    parser.add_argument("--world", type=Path, required=True)
    parser.add_argument("--native", choices=["metal", "vulkan"], required=True)
    args = parser.parse_args()
    env = dict(os.environ)
    env.pop("XRACK_STUDIO_CAPTURE_TOOL", None)
    env["XRACK_STUDIO_CAPTURE_SCALE"] = "1"
    if args.native == "vulkan":
        env["WGPU_BACKEND"] = "vulkan"
    with tempfile.TemporaryDirectory() as directory:
        last = None
        for tick in (3, 15):
            reference = None
            for mode in ("staged", args.native):
                target = Path(directory) / f"{mode}-{tick}.png"
                env["XRACK_STUDIO_CAPTURE"] = str(target)
                log = subprocess.check_output(
                    [
                        str(args.studio.resolve()),
                        "--project",
                        str(args.world.resolve()),
                        "--game-host",
                        str(args.player.resolve()),
                        "--transport",
                        mode,
                        "--check",
                        str(tick),
                    ],
                    env=env,
                    text=True,
                )
                expected = "Shared" if mode == "staged" else mode.capitalize()
                if expected + " · RGBA8" not in log or f"tick {tick} " not in log:
                    raise RuntimeError(f"Unexpected transport or tick: {log}")
                pixels = crop(target)
                if reference is None:
                    reference = pixels
                elif reference != pixels:
                    raise RuntimeError(
                        f"Native and staged viewport pixels differ at {tick}"
                    )
            if last == reference:
                raise RuntimeError("Orbit did not move between frames")
            last = reference
        print(
            json.dumps(
                {
                    "transport": args.native,
                    "ticks": [3, 15],
                    "matching_pixels_per_tick": 640 * 420,
                }
            )
        )


if __name__ == "__main__":
    main()
