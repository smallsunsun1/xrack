"""Rotate the west bank of the four pinned Ironwood meshes onto the east bank.

The ridge has two equal vertex grids separated by a winding channel. Ground
cover and stones are small disconnected triangles. The river and its bridge
decks are a single central strip and must only be emitted once.
"""

import json
from pathlib import Path
import struct
import sys
from typing import Any


def mirror(source: Path, output: Path) -> None:
    data = source.read_bytes()
    magic, version, total, size, tag = struct.unpack_from("<4s4I", data)
    if (magic, version, total, tag) != (b"glTF", 2, len(data), 0x4E4F534A):
        raise ValueError(f"unexpected GLB header in {source}")
    doc = json.loads(data[20 : 20 + size])
    blob = memoryview(data)[28 + size :]
    mesh = doc["meshes"][0]["primitives"][0]
    slots = mesh["attributes"]
    accessors = doc["accessors"]
    positions = accessors[slots["POSITION"]]
    count = positions["count"]

    def values(index: int, fmt: str) -> list[tuple[Any, ...]]:
        accessor = accessors[index]
        view = doc["bufferViews"][accessor["bufferView"]]
        start = view.get("byteOffset", 0)
        if accessor.get("byteOffset", 0) or "byteStride" in view:
            raise ValueError("expected a packed accessor")
        return list(struct.iter_unpack(fmt, blob[start : start + view["byteLength"]]))

    xyz = values(slots["POSITION"], "<3f")
    indices = mesh["indices"]
    triangles = values(
        indices, "<3H" if accessors[indices]["componentType"] == 5123 else "<3I"
    )
    vertices: dict[tuple[int, bool], int] = {}
    faces: list[int] = []
    for tri in triangles:
        if source.stem == "ridge":
            if min(tri) >= count // 2:
                continue
            if max(tri) >= count // 2:
                raise ValueError("a terrain face crosses both bank grids")
            duplicate = True
        else:
            x = sum(xyz[i][0] for i in tri) / 3
            edge = 3.0 if source.stem == "crossings" else 0.0
            if x > edge:
                continue
            duplicate = x < -edge
        for rotated in [False, True] if duplicate else [False]:
            for i in tri:
                faces.append(vertices.setdefault((i, rotated), len(vertices)))

    packed = bytearray()

    def append(index: int, content: bytes, length: int) -> None:
        packed.extend(bytes(-len(packed) % 4))
        a = accessors[index]
        a["count"] = length
        view = doc["bufferViews"][a["bufferView"]]
        view.update(byteOffset=len(packed), byteLength=len(content))
        packed.extend(content)

    for name, index in slots.items():
        dims = 2 if name == "TEXCOORD_0" else 3
        fmt = f"<{dims}f"
        original = values(index, fmt)
        rows = []
        for i, rotated in vertices:
            v = original[i]
            if rotated and name in ("POSITION", "NORMAL"):
                v = (-v[0], v[1], -v[2])
            rows.append(v)
        if name == "POSITION":
            positions["min"] = [min(axis) for axis in zip(*rows)]
            positions["max"] = [max(axis) for axis in zip(*rows)]
        append(index, b"".join(struct.pack(fmt, *v) for v in rows), len(rows))
    wide = len(vertices) > 65535
    accessors[indices]["componentType"] = 5125 if wide else 5123
    append(
        indices, struct.pack(f"<{len(faces)}{'I' if wide else 'H'}", *faces), len(faces)
    )
    doc["buffers"][0]["byteLength"] = len(packed)
    packed.extend(bytes(-len(packed) % 4))
    text = json.dumps(doc, separators=(",", ":")).encode()
    text += b" " * (-len(text) % 4)
    header = struct.pack(
        "<4s4I", magic, version, 28 + len(text) + len(packed), len(text), tag
    )
    output.write_bytes(
        header + text + struct.pack("<2I", len(packed), 0x004E4942) + packed
    )


if __name__ == "__main__":
    mirror(Path(sys.argv[1]), Path(sys.argv[2]))
