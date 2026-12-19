"""Rebuild the three reviewed meshes from the pinned CC0 character pack.

Run from examples/ironwood after prepare_assets. Pass the upstream
Rogue_Hooded.glb as the only argument. Nothing is fetched during builds.
"""

from __future__ import annotations

import hashlib
import math
from pathlib import Path
import struct
import sys
from pack_characters import Doc, encode, pack, read

V = tuple[float, float, float]


def ranger(source: bytes) -> bytes:
    obj = b"blob " + str(len(source)).encode() + b"\0" + source
    if hashlib.sha1(obj).hexdigest() != "5d2b1403240d5f9ffff12e02c007572038eca2a8":
        raise ValueError("Expected the pinned KayKit Rogue_Hooded.glb")
    doc, chunks = read(source)
    animations = {"2H_Ranged_Shooting", "Idle", "Interact", "Running_A"}
    doc["animations"] = [a for a in doc["animations"] if a["name"] in animations]
    if len(doc["animations"]) != 4:
        raise ValueError("Missing ranger motion")
    for node in doc["nodes"]:
        if node["name"] in {"1H_Crossbow", "Knife", "Knife_Offhand", "Throwable"}:
            node.pop("mesh")
    # Retarget the same proportions as the rest of Ironwood's army, including
    # every animated pose. Never edit a sampler shared by other joints.
    for anim in doc["animations"]:
        if anim["name"] == "2H_Ranged_Shooting":
            anim["name"] = "1H_Melee_Attack_Chop"  # stable Strike clip ID
        for channel in anim["channels"]:
            joint = doc["nodes"][channel["target"]["node"]]["name"]
            path = channel["target"]["path"]
            scale = {
                "head": (0.43, 0.455, 0.43),
                "hand.l": (0.85,) * 3,
                "hand.r": (0.85,) * 3,
                "upperleg.l": (1.0, 1.56, 1.0),
                "upperleg.r": (1.0, 1.56, 1.0),
            }
            offset = {"hips": 0.259, "head": 0.023}
            if not (
                (path == "scale" and joint in scale)
                or (path == "translation" and joint in offset)
            ):
                continue
            sampler = anim["samplers"][channel["sampler"]]
            acc = doc["accessors"][sampler["output"]].copy()
            view = doc["bufferViews"][acc["bufferView"]].copy()
            if (
                acc["type"] != "VEC3"
                or acc["componentType"] != 5126
                or view.get("byteStride", 12) != 12
            ):
                raise ValueError("Unexpected motion layout")
            out = bytearray(chunks[acc["bufferView"]])
            for i in range(acc["count"]):
                at = acc.get("byteOffset", 0) + 12 * i
                x, y, z = struct.unpack_from("<3f", out, at)
                if path == "scale":
                    x, y, z = scale[joint]
                else:
                    y += offset[joint]
                struct.pack_into("<3f", out, at, x, y, z)
            acc.pop("min", None)
            acc.pop("max", None)
            acc["bufferView"] = len(chunks)
            chunks.append(bytes(out))
            doc["bufferViews"].append(view)
            sampler["output"] = len(doc["accessors"])
            doc["accessors"].append(acc)
    return pack(encode(doc, chunks))


def adorn(data: bytes, role: str) -> bytes:
    doc, chunks = read(data)
    nodes = {n["name"]: n for n in doc["nodes"]}
    gold = (1.0, 0.56, 0.12)
    steel = (0.29, 0.49, 0.79)
    ice = (0.17, 0.83, 1.0)
    ivory = (0.92, 1.0, 1.0)
    jade = (0.09, 0.53, 0.18)
    gems = {"sun": gold, "frost": ice, "grove": jade}
    gem = gems[role]

    # Tapered, hard-normal facets follow the animated head and chest joints.
    def attach(parent: str, shapes: list[tuple[V, V, float, V]]) -> None:
        points: list[V] = []
        normals: list[V] = []
        colors: list[V] = []

        def face(a: V, b: V, c: V, tint: V) -> None:
            x, y, z = (m - n for m, n in zip(b, a))
            u, v, w = (m - n for m, n in zip(c, a))
            nx, ny, nz = y * w - z * v, z * u - x * w, x * v - y * u
            length = math.hypot(nx, ny, nz)
            points.extend([a, b, c])
            normals.extend([(nx / length, ny / length, nz / length)] * 3)
            colors.extend([tint] * 3)

        for a, b, r, color in shapes:
            x, y, z = a
            ring = [
                (
                    x + math.cos(i * math.pi / 3) * r,
                    y,
                    z + math.sin(i * math.pi / 3) * r,
                )
                for i in range(6)
            ]
            for i, p in enumerate(ring):
                q = ring[i - 1]
                face(p, q, b, color)
                face(q, p, (x, y - r, z), color)

        def stream(values: list[V]) -> int:
            buf = b"".join(struct.pack("<3f", *v) for v in values)
            accessor: Doc = {
                "bufferView": len(chunks),
                "count": len(values),
                "componentType": 5126,
                "type": "VEC3",
                "min": [min(axis) for axis in zip(*values)],
                "max": [max(axis) for axis in zip(*values)],
            }
            doc["bufferViews"].append({"buffer": 0, "byteLength": len(buf)})
            chunks.append(buf)
            doc["accessors"].append(accessor)
            return len(doc["accessors"]) - 1

        attr = {
            "POSITION": stream(points),
            "NORMAL": stream(normals),
            "COLOR_0": stream(colors),
        }
        indices = struct.pack(f"<{len(points)}H", *range(len(points)))
        doc["accessors"].append(
            {
                "bufferView": len(chunks),
                "componentType": 5123,
                "type": "SCALAR",
                "count": len(points),
            }
        )
        doc["bufferViews"].append({"buffer": 0, "byteLength": len(indices)})
        chunks.append(indices)
        primitive = {
            "attributes": attr,
            "indices": len(doc["accessors"]) - 1,
            "material": len(doc["materials"]) - 1,
        }
        nodes[parent].setdefault("children", []).append(len(doc["nodes"]))
        doc["nodes"].append({"mesh": len(doc["meshes"]), "name": role + "_" + parent})
        doc["meshes"].append({"primitives": [primitive]})

    doc["materials"].append(
        {
            "name": "Enamel",
            "doubleSided": True,
            "pbrMetallicRoughness": {"metallicFactor": 0.27, "roughnessFactor": 0.39},
            "emissiveFactor": [c * 0.09 for c in gem],
        }
    )
    if role == "frost":
        nodes["Mage_Hat"].pop("mesh", None)
        attach("1H_Wand", [((0.0, 0.82, 0.0), (0.0, 1.31, 0.0), 0.17, ice)])
    crown: list[tuple[V, V, float, V]] = []
    shoulders: list[tuple[V, V, float, V]] = []
    for side in (-1, 1):
        shoulders.extend(
            [
                (
                    (0.33 * side, 0.21, 0.0),
                    (0.44 * side, 0.37, -0.04),
                    0.19,
                    steel if role == "sun" else gem,
                ),
                (
                    (0.34 * side, 0.22, 0.015),
                    (0.5 * side, 0.27, -0.18),
                    0.16,
                    gold if role != "frost" else ivory,
                ),
            ]
        )
        if role == "grove":
            crown.extend(
                [
                    ((0.42 * side, 0.51, 0.0), (0.85 * side, 1.42, -0.34), 0.115, gold),
                    (
                        (0.64 * side, 0.98, -0.19),
                        (0.49 * side, 1.46, -0.27),
                        0.09,
                        gold,
                    ),
                    (
                        (0.61 * side, 0.86, -0.14),
                        (1.01 * side, 1.08, -0.31),
                        0.08,
                        gold,
                    ),
                ]
            )
        else:
            for k in range(4):
                crown.append(
                    (
                        (side * (0.15 + k * 0.105), 0.68, 0.40 - k * 0.18),
                        (
                            side * (0.19 + k * 0.26),
                            1.31 - k * 0.12 + (0.32 if role == "frost" else 0),
                            0.44 - k * 0.36,
                        ),
                        0.19,
                        gem if k % 2 == 0 else ivory,
                    )
                )
    attach("head", crown)
    attach("chest", shoulders)
    return regalia(encode(doc, chunks), role)


def regalia(source: bytes, role: str) -> bytes:
    """Loft metal bands, pauldrons and luminous inlays on existing animated joints."""
    doc, chunks = read(source)
    if any(m.get("name") == "Chased metal" for m in doc["materials"]):
        raise ValueError("Refine the source mesh only once")
    nodes: dict[str, Doc] = {node["name"]: node for node in doc["nodes"]}
    gold: V = (0.93, 0.52, 0.12)
    silver: V = (0.60, 0.79, 0.94)
    trim: V = silver if role == "frost" else gold
    plate: V = {
        "sun": (0.11, 0.23, 0.43),
        "grove": (0.045, 0.24, 0.13),
        "frost": (0.10, 0.34, 0.64),
    }[role]
    light: V = {
        "sun": (1.0, 0.41, 0.045),
        "grove": (0.22, 0.95, 0.28),
        "frost": (0.11, 0.76, 1.0),
    }[role]
    metal: int = len(doc["materials"])
    stone: int = metal + 1
    doc["materials"].extend(
        [
            {
                "name": "Chased metal",
                "doubleSided": True,
                "pbrMetallicRoughness": {
                    "metallicFactor": 0.72,
                    "roughnessFactor": 0.28,
                },
            },
            {
                "name": "Rune glass",
                "doubleSided": True,
                "emissiveFactor": [v * 0.85 for v in light],
                "pbrMetallicRoughness": {
                    "metallicFactor": 0.08,
                    "roughnessFactor": 0.19,
                },
            },
        ]
    )

    def stream(values: list[V] | list[int], indices: bool = False) -> int:
        raw: bytes = (
            struct.pack(f"<{len(values)}H", *values)
            if indices
            else b"".join(struct.pack("<3f", *v) for v in values)
        )
        acc: Doc = {
            "bufferView": len(chunks),
            "count": len(values),
            "type": "SCALAR" if indices else "VEC3",
            "componentType": 5123 if indices else 5126,
        }
        if not indices:
            acc.update(
                min=[min(a) for a in zip(*values)], max=[max(a) for a in zip(*values)]
            )
        doc["bufferViews"].append({"buffer": 0, "byteLength": len(raw)})
        chunks.append(raw)
        doc["accessors"].append(acc)
        return len(doc["accessors"]) - 1

    # Each surface shares indexed vertices along both axes. Each segment of a
    # bevel has its own normals so sharp metal rims do not round off at seams.
    def equip(parent: str, material: int) -> None:
        points: list[V] = []
        normals: list[V] = []
        colors: list[V] = []
        faces: list[int] = []

        def band(
            center: V,
            radii: V,
            profile: list[tuple[float, float]],
            tint: V,
            count: int = 24,
            flutes: int = 0,
            lean: float = 0.0,
            front: bool = False,
        ) -> None:
            cx, cy, cz = center
            rx, ry, rz = radii
            for (y0, r0), (y1, r1) in zip(profile, profile[1:]):
                base: int = len(points)
                for j in range(count):
                    angle: float = j * math.tau / count
                    x, z = math.cos(angle), math.sin(angle)
                    relief: float = (
                        1.0 + 0.085 * math.cos(flutes * angle) if flutes else 1.0
                    )
                    nx, ny, nz = x * (y1 - y0) / rx, (r0 - r1) / ry, z * (y1 - y0) / rz
                    ny -= lean * nx * rx / ry
                    size: float = math.hypot(nx, ny, nz)
                    normal: V = (nx / size, ny / size, nz / size)
                    for y, r in [(y0, r0), (y1, r1)]:
                        a, b, c = (
                            rx * (x * r * relief + lean * y),
                            ry * y,
                            rz * z * r * relief,
                        )
                        if front:
                            points.append((cx + a, cy - c, cz + b))
                            normals.append((normal[0], -normal[2], normal[1]))
                        else:
                            points.append((cx + a, cy + b, cz + c))
                            normals.append(normal)
                        colors.append(tint)
                    u, v = base + 2 * j, base + 2 * ((j + 1) % count)
                    faces.extend([u, u + 1, v, v, u + 1, v + 1])

        rim: list[tuple[float, float]] = [
            (-1.0, 0.93),
            (-0.56, 1.0),
            (0.43, 1.0),
            (1.0, 0.91),
        ]
        jewel: list[tuple[float, float]] = [
            (-1.0, 0.02),
            (-0.15, 1.0),
            (0.27, 0.86),
            (1.0, 0.02),
        ]
        if parent == role + "_head":
            if material == metal:
                band((0.0, 0.67, 0.0), (0.62, 0.10, 0.61), rim, trim, 40)
                band((0.0, 0.68, 0.0), (0.626, 0.049, 0.618), rim, plate, 40)
                for i in range(12):
                    a = i * math.tau / 12
                    band(
                        (0.619 * math.cos(a), 0.68, 0.61 * math.sin(a)),
                        (0.044, 0.086, 0.044),
                        jewel,
                        trim,
                        6,
                    )
            else:
                band(
                    (0.0, 0.73, 0.622),
                    (0.118, 0.095, 0.164),
                    jewel,
                    light,
                    8,
                    front=True,
                )
        elif parent == role + "_chest":
            for side in [-1.0, 1.0]:
                if material == metal:
                    for layer in range(3):
                        at: V = (
                            side * (0.49 - 0.061 * layer),
                            0.067 + 0.078 * layer,
                            0.0,
                        )
                        band(
                            at,
                            (0.197, 0.088, 0.247),
                            [(-0.61, 1.0), (-0.4, 1.04), (0.66, 0.73), (1.0, 0.38)],
                            plate,
                            24,
                            6,
                            -0.28 * side,
                        )
                        band(
                            (at[0] + 0.028 * side, at[1] - 0.052, 0.0),
                            (0.206, 0.016, 0.257),
                            rim,
                            trim,
                            24,
                            6,
                        )
                    for k in range(4):
                        band(
                            (side * (0.38 + 0.055 * k), 0.25 - k * 0.036, -0.126),
                            (0.049, 0.14, 0.114),
                            jewel,
                            trim if k % 2 == 0 else plate,
                            8,
                            lean=1.4 * side,
                        )
                else:
                    band(
                        (0.43 * side, 0.253, 0.129),
                        (0.075, 0.079, 0.103),
                        jewel,
                        light,
                        10,
                        front=True,
                    )
            if material == metal:
                band(
                    (0.0, 0.164, 0.237),
                    (0.153, 0.033, 0.158),
                    rim,
                    trim,
                    32,
                    8,
                    front=True,
                )
            else:
                band(
                    (0.0, 0.164, 0.273),
                    (0.119, 0.072, 0.121),
                    jewel,
                    light,
                    10,
                    front=True,
                )
        elif role == "sun":
            if material == metal:
                for r in (0.32, 0.235):
                    band((0.0, 0.0, 0.105), (r, 0.022, r), rim, trim, 40, front=True)
                band(
                    (0.0, 0.0, 0.12),
                    (0.185, 0.07, 0.185),
                    jewel,
                    plate,
                    32,
                    8,
                    front=True,
                )
            else:
                band(
                    (0.0, 0.0, 0.18), (0.083, 0.05, 0.083), jewel, light, 12, front=True
                )
        elif role == "frost":
            if material == metal:
                for j in range(3):
                    band(
                        (0.0, 0.62 + 0.083 * j, 0.0),
                        (0.114 + j * 0.024, 0.028, 0.114 + j * 0.024),
                        rim,
                        trim,
                        24,
                        6,
                    )
            else:
                band((0.0, 1.03, 0.0), (0.153, 0.347, 0.153), jewel, light, 12, 6)
        else:
            for side in [-1.0, 1.0]:
                at = (0.42 * side, 0.03, 0.61)
                if material == metal:
                    band(at, (0.126, 0.062, 0.127), rim, trim, 20)
                else:
                    band(at, (0.072, 0.097, 0.072), jewel, light, 8)
        mesh: Doc = doc["meshes"][nodes[parent]["mesh"]]
        mesh["primitives"].append(
            {
                "attributes": {
                    "POSITION": stream(points),
                    "NORMAL": stream(normals),
                    "COLOR_0": stream(colors),
                },
                "indices": stream(faces, True),
                "material": material,
            }
        )

    weapon: str = {
        "sun": "Badge_Shield",
        "grove": "2H_Crossbow",
        "frost": "frost_1H_Wand",
    }[role]
    for name in (role + "_head", role + "_chest", weapon):
        for material in (metal, stone):
            equip(name, material)
    return encode(doc, chunks)


if __name__ == "__main__":
    folder = Path("assets")
    for key, body in [
        ("sun", (folder / "army_Knight.glb").read_bytes()),
        ("frost", (folder / "army_Mage.glb").read_bytes()),
        ("grove", ranger(Path(sys.argv[1]).read_bytes())),
    ]:
        (folder / f"hero_{key}.glb").write_bytes(adorn(body, key))
