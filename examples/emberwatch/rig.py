"""Rebuild the two original Emberwatch low-poly characters. Python stdlib only."""

from __future__ import annotations

import json
import math
from pathlib import Path
import struct
from typing import Any

Vec = tuple[float, float, float]
Pose = dict[str, Vec]
ZERO: Vec = (0.0, 0.0, 0.0)


def quat(angles: Vec) -> tuple[float, ...]:
    x, y, z = (math.radians(a) / 2 for a in angles)
    cx, cy, cz = map(math.cos, (x, y, z))
    sx, sy, sz = map(math.sin, (x, y, z))
    return (
        sx * cy * cz - cx * sy * sz,
        cx * sy * cz + sx * cy * sz,
        cx * cy * sz - sx * sy * cz,
        cx * cy * cz + sx * sy * sz,
    )


class Rig:
    def __init__(self) -> None:
        self.data = bytearray()
        self.doc: dict[str, Any] = {
            "asset": {"version": "2.0", "generator": "Emberwatch / rig.py"},
            "scene": 0,
            "scenes": [{"nodes": [0, 1]}],
            "nodes": [{"mesh": 0, "skin": 0, "name": "Armor"}],
            "materials": [
                {
                    "pbrMetallicRoughness": {
                        "metallicFactor": 0.12,
                        "roughnessFactor": 0.76,
                    }
                }
            ],
            "animations": [],
            "accessors": [],
            "bufferViews": [],
        }
        self.names: dict[str, int] = {}
        self.rest: dict[str, Vec] = {}
        self.position: list[Vec] = []
        self.normals: list[Vec] = []
        self.colors: list[Vec] = []
        self.joints: list[tuple[int, ...]] = []
        self.indices: list[tuple[int]] = []

    def accessor(
        self, values: list[Any], kind: str, fmt: str = "f", bounds: bool = False
    ) -> int:
        size = {"SCALAR": 1, "VEC3": 3, "VEC4": 4, "MAT4": 16}[kind]
        start = len(self.data)
        row = struct.Struct("<" + fmt * size)
        for v in values:
            self.data.extend(row.pack(*v))
        self.doc["bufferViews"].append(
            {"buffer": 0, "byteOffset": start, "byteLength": len(self.data) - start}
        )
        self.data.extend(b"\0" * (-len(self.data) % 4))
        i = len(self.doc["accessors"])
        acc = {
            "bufferView": i,
            "count": len(values),
            "type": kind,
            "componentType": {"f": 5126, "H": 5123, "B": 5121}[fmt],
        }
        if bounds:
            acc.update(
                min=list(map(min, zip(*values))), max=list(map(max, zip(*values)))
            )
        self.doc["accessors"].append(acc)
        return i

    def bone(self, name: str, parent: str, pos: Vec) -> None:
        nodes = self.doc["nodes"]
        self.names[name] = len(nodes)
        self.rest[name] = pos
        origin = self.rest.get(parent, ZERO)
        if parent:
            nodes[self.names[parent]].setdefault("children", []).append(len(nodes))
        nodes.append(
            {"name": name, "translation": [v - t for v, t in zip(pos, origin)]}
        )

    def piece(
        self,
        bone: str,
        center: Vec,
        extent: Vec,
        tint: str,
        taper: float = 1.0,
        shift: float = 0.0,
        bevel: float = 0.22,
    ) -> None:
        # Two chamfered rings. Independent normals retain the facets of the armor.
        x, y, z = center
        w, h, d = (v / 2 for v in extent)
        k = 1 - bevel
        ring = [(-k, -1), (k, -1), (1, -k), (1, k), (k, 1), (-k, 1), (-1, k), (-1, -k)]
        lo = [(x + w * a, y - h, z + d * b) for a, b in ring]
        hi = [(x + w * a * taper + shift, y + h, z + d * b * taper) for a, b in ring]
        color = tuple((c / 255) ** 2.2 for c in bytes.fromhex(tint))
        faces = [lo, hi[::-1]] + [
            [lo[i - 1], hi[i - 1], hi[i], lo[i]] for i in range(8)
        ]
        for face in faces:
            u, v = [[a - b for a, b in zip(p, face[0])] for p in face[1:3]]
            normal = [u[i - 2] * v[i - 1] - u[i - 1] * v[i - 2] for i in range(3)]
            length = math.hypot(*normal)
            start = len(self.position)
            for p in face:
                self.position.append(p)
                self.normals.append(tuple(c / length for c in normal))
                self.colors.append(color)
                self.joints.append((self.names[bone] - 1, 0, 0, 0))
            for i in range(2, len(face)):
                self.indices.extend([(start,), (start + i - 1,), (start + i,)])

    def clip(self, label: str, frames: list[tuple[int, Pose]]) -> None:
        times = self.accessor([(t / 30,) for t, _ in frames], "SCALAR", bounds=True)
        channels, samplers = [], []
        for key in sorted({k for _, pose in frames for k in pose}):
            move = key == "Lift"
            name = "Pelvis" if move else key
            track = [pose.get(key, ZERO) for _, pose in frames]
            if move:
                values = [
                    tuple(a + b for a, b in zip(self.rest[name], v)) for v in track
                ]
            else:
                values = [quat(v) for v in track]
            output = self.accessor(values, "VEC3" if move else "VEC4")
            channels.append(
                {
                    "sampler": len(samplers),
                    "target": {
                        "node": self.names[name],
                        "path": "translation" if move else "rotation",
                    },
                }
            )
            samplers.append(
                {"input": times, "output": output, "interpolation": "LINEAR"}
            )
        self.doc["animations"].append(
            {"name": label, "channels": channels, "samplers": samplers}
        )

    def save(self, name: str) -> None:
        binds = [
            (1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1, 0, -x, -y, -z, 1)
            for x, y, z in self.rest.values()
        ]
        self.doc["skins"] = [
            {
                "skeleton": 1,
                "joints": list(self.names.values()),
                "inverseBindMatrices": self.accessor(binds, "MAT4"),
            }
        ]
        attrs = {
            "POSITION": self.accessor(self.position, "VEC3", bounds=True),
            "NORMAL": self.accessor(self.normals, "VEC3"),
            "COLOR_0": self.accessor(self.colors, "VEC3"),
            "JOINTS_0": self.accessor(self.joints, "VEC4", "B"),
            "WEIGHTS_0": self.accessor(
                [(1.0, 0.0, 0.0, 0.0)] * len(self.position), "VEC4"
            ),
        }
        self.doc["meshes"] = [
            {
                "primitives": [
                    {
                        "attributes": attrs,
                        "material": 0,
                        "indices": self.accessor(self.indices, "SCALAR", "H"),
                    }
                ]
            }
        ]
        self.doc["buffers"] = [{"byteLength": len(self.data)}]
        text = json.dumps(self.doc, separators=(",", ":"), allow_nan=False).encode()
        text += b" " * (-len(text) % 4)
        header = struct.pack(
            "<4sIIII",
            b"glTF",
            2,
            len(text) + len(self.data) + 28,
            len(text),
            0x4E4F534A,
        )
        Path(__file__).with_name(name + ".glb").write_bytes(
            header + text + struct.pack("<I4s", len(self.data), b"BIN\0") + self.data
        )


def model(guard: bool) -> None:
    r = Rig()
    mail, plate, scarf, trim = (
        ("402442", "aa3048", "f06441", "ffc274")
        if guard
        else ("1e334c", "248792", "d95036", "ffc265")
    )
    r.bone("Pelvis", "", (0, 0.58, 0))
    r.bone("Chest", "Pelvis", (0, 0.69, 0))
    r.bone("Head", "Chest", (0, 1.13, 0))
    r.bone("Cape", "Chest", (0, 1.1, 0.18))
    r.bone("Crown", "Head", (0, 1.57, 0))
    r.piece("Pelvis", (0, 0.59, 0), (0.58, 0.26, 0.4), plate, 0.81)
    r.piece("Pelvis", (0, 0.704, 0), (0.53, 0.095, 0.39), "542e30")
    r.piece("Pelvis", (0, 0.705, -0.198), (0.14, 0.09, 0.05), trim)
    r.piece("Chest", (0, 0.90, 0), (0.49, 0.41, 0.35), plate, 1.26)
    r.piece("Chest", (0, 1.11, 0), (0.6, 0.14, 0.51), scarf, 0.9)
    r.piece("Cape", (0, 0.77, 0.255), (0.68, 0.69, 0.085), mail, 0.72)
    r.piece("Cape", (0, 0.49, 0.26), (0.68, 0.05, 0.094), trim, 0.98)
    r.piece("Cape", (0, 0.92, 0.31), (0.17, 0.23, 0.046), trim, 0.29)
    r.piece("Cape", (0, 0.76, 0.31), (0.053, 0.128, 0.046), trim)
    r.piece("Head", (0, 1.365, -0.01), (0.53, 0.48, 0.5), mail, 0.9)
    r.piece("Head", (0, 1.32, -0.251), (0.42, 0.135, 0.074), "090d1c")
    r.piece(
        "Head", (0, 1.325, -0.29), (0.33, 0.048, 0.022), "ffb122" if guard else "77faff"
    )
    r.piece("Head", (0, 1.49, 0), (0.57, 0.14, 0.53), plate, 0.84)
    r.piece("Head", (0, 1.52, 0), (0.57, 0.045, 0.54), trim, 0.98)
    if not guard:
        r.piece("Head", (0, 1.611, 0.045), (0.11, 0.15, 0.32), scarf, 0.55)
    for tag, side in [("L", -1), ("R", 1)]:
        shoulder, elbow, hip, knee = (
            part + tag for part in ("Shoulder", "Elbow", "Hip", "Knee")
        )
        arm = 0.402 * side
        leg = 0.154 * side
        r.bone(shoulder, "Chest", (arm, 1.04, 0))
        r.bone(elbow, shoulder, (arm, 0.78, 0))
        r.bone("BladeGrip" if side > 0 else "WardFocus", elbow, (arm, 0.523, -0.035))
        r.bone(hip, "Pelvis", (leg, 0.55, 0))
        r.bone(knee, hip, (leg, 0.30, 0))
        r.piece(hip, (leg, 0.405, 0), (0.226, 0.31, 0.24), mail)
        r.piece(knee, (leg, 0.207, 0), (0.232, 0.218, 0.248), plate, 0.95)
        r.piece(knee, (leg, 0.09, -0.041), (0.245, 0.175, 0.376), "19202e", 0.93)
        r.piece(knee, (leg, 0.27, -0.02), (0.232, 0.047, 0.265), trim)
        r.piece(shoulder, (arm, 0.928, 0), (0.209, 0.31, 0.23), mail)
        r.piece(shoulder, (arm, 1.035, 0), (0.302, 0.196, 0.397), trim, 0.78)
        r.piece(shoulder, (arm, 1.08, 0), (0.293, 0.189, 0.389), plate, 0.73)
        r.piece(elbow, (arm, 0.666, -0.01), (0.191, 0.228, 0.231), plate, 1.12)
        r.piece(elbow, (arm, 0.611, -0.02), (0.205, 0.06, 0.247), trim)
        r.piece(elbow, (arm, 0.532, -0.036), (0.185, 0.16, 0.202), mail)
        if guard:
            r.piece(
                "Head",
                (0.24 * side, 1.65, 0.032),
                (0.15, 0.41, 0.19),
                trim,
                0.22,
                side * 0.11,
            )
    animate(r)
    r.save("warden" if guard else "ranger")


def animate(r: Rig) -> None:
    idle = {"ElbowR": (17, 0, 0), "ElbowL": (10, 0, 0), "BladeGrip": (35, 0, 0)}
    r.clip(
        "Watch",
        [
            (0, idle),
            (
                24,
                {
                    **idle,
                    "Lift": (0, 0.024, 0),
                    "Head": (-4, 6, 0),
                    "Chest": (-3, 0, 0),
                    "Cape": (-9, 0, 0),
                },
            ),
            (48, idle),
        ],
    )

    def stride(side: int) -> Pose:
        return {
            "HipL": (32 * side, 0, 0),
            "HipR": (-32 * side, 0, 0),
            "KneeL": (-20 if side > 0 else -6, 0, 0),
            "KneeR": (-20 if side < 0 else -6, 0, 0),
            "Chest": (-9, side * 10, 0),
            "Cape": (-27, 0, 0),
            "ShoulderR": (12 * side, 0, 0),
            "ShoulderL": (-26 * side, 0, 0),
            "ElbowR": (35, 0, 0),
            "ElbowL": (42, 0, 0),
            "BladeGrip": (14, 0, 0),
        }

    high = {
        "Lift": (0, 0.055, 0),
        "Chest": (-8, 0, 0),
        "KneeR": (-34, 0, 0),
        "HipR": (18, 0, 0),
        "ElbowL": (45, 0, 0),
        "ElbowR": (38, 0, 0),
        "Cape": (-37, 0, 0),
    }
    r.clip(
        "Stride",
        [
            (0, stride(1)),
            (5, high),
            (10, stride(-1)),
            (
                15,
                {
                    k.replace("R", "L") if k in ("KneeR", "HipR") else k: v
                    for k, v in high.items()
                },
            ),
            (20, stride(1)),
        ],
    )
    for name, sign in [("Cut", 1), ("Return", -1), ("Finish", 0)]:
        start = {
            **idle,
            "Chest": (-7, -36 * sign, 0),
            "ShoulderR": (80, -15 * sign, 45 * sign),
            "ElbowR": (36, 0, 0),
            "BladeGrip": (-55, -22 * sign, 0),
            "ShoulderL": (20, 0, -26),
        }
        impact = {
            "Lift": (0, -0.067, -0.18),
            "Chest": (-16, 21 * sign, 5 * sign),
            "HipL": (22, 0, 0),
            "KneeL": (-31, 0, 0),
            "HipR": (-16, 0, 0),
            "ShoulderL": (-31, 0, -17),
            "ShoulderR": (90, 0, 0),
            "ElbowR": (8, 0, 0),
            "BladeGrip": (-85, 8 * sign, 0),
            "Cape": (-28, 0, 0),
        }
        follow = {
            **impact,
            "Chest": (-14, 42 * sign, 0),
            "ShoulderR": (60, 0, -32 * sign),
            "BladeGrip": (-68, 46 * sign, 0),
        }
        if sign == 0:
            start.update(
                ShoulderR=(126, 0, 8), ElbowR=(39, 0, 0), BladeGrip=(-42, 0, 0)
            )
        r.clip(name, [(0, start), (2, impact), (4, follow), (7, idle)])
    brace = {
        "Lift": (0, -0.08, 0.13),
        "Chest": (23, -18, 5),
        "Head": (15, 0, 0),
        "ShoulderL": (38, 0, -45),
        "ShoulderR": (38, 0, 45),
        "HipL": (32, 0, 0),
        "KneeL": (-48, 0, 0),
        "HipR": (13, 0, 0),
        "KneeR": (-46, 0, 0),
    }
    r.clip("Flinch", [(0, brace), (1, brace), (5, idle)])
    roll = {
        "HipR": (74, 0, 0),
        "HipL": (74, 0, 0),
        "KneeR": (-104, 0, 0),
        "KneeL": (-104, 0, 0),
        "Chest": (-47, 0, 0),
        "Head": (-25, 0, 0),
        "ElbowR": (74, 0, 0),
        "ElbowL": (74, 0, 0),
    }
    r.clip(
        "Tumble",
        [(0, idle)]
        + [
            (i, {**roll, "Pelvis": (-72 * i, 0, 0), "Lift": (0, 0.19, 0)})
            for i in range(1, 5)
        ]
        + [(5, idle)],
    )
    overhead = {
        "Chest": (13, -10, 0),
        "ShoulderR": (128, 0, 12),
        "ShoulderL": (110, 0, -26),
        "ElbowR": (28, 0, 0),
        "BladeGrip": (-51, 0, 0),
    }
    r.clip("Threat", [(0, idle), (6, overhead), (11, overhead)])
    r.clip(
        "Channel",
        [
            (0, idle),
            (3, {**idle, "ShoulderL": (127, -10, -20), "Head": (10, 0, 0)}),
            (7, idle),
        ],
    )


if __name__ == "__main__":
    model(False)
    model(True)
