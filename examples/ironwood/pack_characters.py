"""Pack consecutive opaque draw ranges of Ironwood's pinned KayKit skins.

Only leaf attachments that share the same parent, skeleton and material
are eligible. Preserve the original joint tree and animation targets.
"""

from __future__ import annotations
from collections import Counter
from itertools import groupby
import json
from pathlib import Path
import struct
import sys
from typing import Any

Doc = dict[str, Any]
ATTRS = {
    "POSITION": (5126, "VEC3", 12),
    "NORMAL": (5126, "VEC3", 12),
    "TEXCOORD_0": (5126, "VEC2", 8),
    "JOINTS_0": (5121, "VEC4", 4),
    "WEIGHTS_0": (5126, "VEC4", 16),
}


def read(data: bytes) -> tuple[Doc, list[bytes]]:
    magic, version, length, n, typ = struct.unpack_from("<5I", data)
    if (magic, version, length, typ) != (
        0x46546C67,
        2,
        len(data),
        0x4E4F534A,
    ) or struct.unpack_from("<II", data, n + 20) != (length - n - 28, 0x004E4942):
        raise ValueError("expected a two-chunk GLB 2.0 file")
    doc = json.loads(data[20 : 20 + n])
    if (
        doc.get("extensionsUsed")
        or len(doc["buffers"]) != 1
        or "uri" in doc["buffers"][0]
    ):
        raise ValueError("expected an embedded KayKit model")
    blob = memoryview(data)[28 + n :]
    chunks: list[bytes] = []
    for v in doc["bufferViews"]:
        start = v.get("byteOffset", 0)
        if v["buffer"] or start < 0 or start + v["byteLength"] > len(blob):
            raise ValueError("invalid buffer view")
        chunks.append(bytes(blob[start : start + v["byteLength"]]))
    return doc, chunks


def encode(doc: Doc, chunks: list[bytes]) -> bytes:
    # Animation and joint indices refer to nodes, so only compact mesh,
    # accessor and buffer-view tables. Retain unrelated mesh definitions.
    accessors = doc["accessors"]
    views = doc["bufferViews"]
    accessor_ids: dict[int, int] = {}
    view_ids: dict[int, int] = {}

    def remap(index: int) -> int:
        return accessor_ids.setdefault(index, len(accessor_ids))

    for mesh in doc["meshes"]:
        for p in mesh["primitives"]:
            p["indices"] = remap(p["indices"])
            p["attributes"] = {name: remap(i) for name, i in p["attributes"].items()}
    for skin in doc["skins"]:
        skin["inverseBindMatrices"] = remap(skin["inverseBindMatrices"])
    for anim in doc["animations"]:
        for s in anim["samplers"]:
            s["input"] = remap(s["input"])
            s["output"] = remap(s["output"])
    doc["accessors"] = [accessors[k] for k in accessor_ids]
    for obj in doc["accessors"] + doc["images"]:
        if "bufferView" in obj:
            obj["bufferView"] = view_ids.setdefault(obj["bufferView"], len(view_ids))
    out = bytearray()
    doc["bufferViews"] = [views[k] for k in view_ids]
    for k in view_ids:
        v = views[k]
        v["byteOffset"] = len(out)
        v["byteLength"] = len(chunks[k])
        out.extend(chunks[k])
        out.extend(b"\0" * (-len(out) % 4))
    doc["buffers"][0]["byteLength"] = len(out)
    packed = json.dumps(doc, separators=(",", ":"), allow_nan=False).encode()
    packed += b" " * (-len(packed) % 4)
    return (
        struct.pack(
            "<5I", 0x46546C67, 2, 28 + len(packed) + len(out), len(packed), 0x4E4F534A
        )
        + packed
        + struct.pack("<II", len(out), 0x004E4942)
        + out
    )


def pack(data: bytes) -> bytes:
    doc, chunks = read(data)
    nodes, meshes, acc = doc["nodes"], doc["meshes"], doc["accessors"]
    animated = {c["target"]["node"] for a in doc["animations"] for c in a["channels"]}
    users = Counter(n["mesh"] for n in nodes if "mesh" in n)
    refs = Counter(a["bufferView"] for a in acc)
    if any(
        "targets" in p or "indices" not in p for m in meshes for p in m["primitives"]
    ):
        raise ValueError("unexpected topology or morph target")

    def signature(i: int) -> tuple[int, int] | None:
        node = nodes[i]
        if (
            "skin" not in node
            or i in animated
            or set(node) - {"name", "skin", "mesh"}
            or users[node["mesh"]] != 1
        ):
            return None
        parts = meshes[node["mesh"]]["primitives"]
        if len(parts) != 1:
            return None
        p = parts[0]
        if p.get("mode", 4) != 4 or set(p["attributes"]) != set(ATTRS):
            return None
        if doc["materials"][p["material"]].get("alphaMode", "OPAQUE") != "OPAQUE":
            return None
        return node["skin"], p["material"]

    def content(i: int, fmt: tuple[int, str, int]) -> bytes:
        a = acc[i]
        v = a["bufferView"]
        if (
            (a["componentType"], a["type"]) != fmt[:2]
            or any(k in a for k in ("sparse", "normalized"))
            or a.get("byteOffset", 0)
            or refs[v] != 1
            or "byteStride" in doc["bufferViews"][v]
            or len(chunks[v]) != a["count"] * fmt[2]
        ):
            raise ValueError("expected tightly packed, unique attributes")
        return chunks[v]

    removed: set[int] = set()
    for parent in nodes:
        for key, run in groupby(parent.get("children", []), signature):
            ids = list(run)
            if key is None or len(ids) < 2:
                continue
            parts = [meshes[nodes[i]["mesh"]]["primitives"][0] for i in ids]
            faces = bytearray()
            offset = 0
            for part in parts:
                count = acc[part["attributes"]["POSITION"]]["count"]
                if (
                    any(acc[i]["count"] != count for i in part["attributes"].values())
                    or offset + count > 65536
                ):
                    raise ValueError("inconsistent vertex count")
                raw = content(part["indices"], (5123, "SCALAR", 2))
                if len(raw) % 6:
                    raise ValueError("incomplete triangles")
                for (j,) in struct.iter_unpack("<H", raw):
                    if j >= count:
                        raise ValueError("invalid vertex index")
                    faces.extend(struct.pack("<H", offset + j))
                offset += count
            first = acc[parts[0]["indices"]]
            if "min" in first or "max" in first:
                raise ValueError("unexpected index bounds")
            first["count"] = len(faces) // 2
            chunks[first["bufferView"]] = bytes(faces)
            for name, fmt in ATTRS.items():
                indices = [p["attributes"][name] for p in parts]
                head = acc[indices[0]]
                chunks[head["bufferView"]] = b"".join(content(i, fmt) for i in indices)
                head["count"] = offset
                for bound, reduce in [("min", min), ("max", max)]:
                    if bound in head:
                        head[bound] = [
                            reduce(v)
                            for v in zip(*(acc[i][bound] for i in indices), strict=True)
                        ]
            for i in ids[1:]:
                removed.add(nodes[i].pop("mesh"))
                del nodes[i]["skin"]
    if not removed:
        raise ValueError("no compatible sibling draws")
    keep = [i for i in range(len(meshes)) if i not in removed]
    doc["meshes"] = [meshes[i] for i in keep]
    for node in nodes:
        if "mesh" in node:
            node["mesh"] = keep.index(node["mesh"])
    return encode(doc, chunks)


if __name__ == "__main__":
    Path(sys.argv[2]).write_bytes(pack(Path(sys.argv[1]).read_bytes()))
