"""Generate the same rigid, indexed helicopter GLB for Balsam and XRack."""

import json
from math import cos, sin, pi, sqrt
from pathlib import Path
import struct

Point = tuple[float, float, float]
materials = [
    (0.88, 0.23, 0.025),
    (0.02, 0.055, 0.085),
    (0.04, 0.3, 0.48),
    (0.53, 0.57, 0.59),
]


def generate(path: Path) -> int:
    parts: list[list[tuple[Point, Point]]] = [[] for _ in materials]

    def part(
        material: int, center: Point, radii: Point, n: int, m: int, angle: float = 0
    ) -> None:
        # Latitude rings with analytic normals; the two poles share one vertex each.
        a, b, c = radii

        def rotate(x: float, y: float, z: float) -> Point:
            return (x * cos(angle) - y * sin(angle), y * cos(angle) + x * sin(angle), z)

        def vertex(i: int, j: int) -> tuple[Point, Point]:
            u, v = 2 * pi * (i % n) / n, pi * (j / m - 0.5)
            x, y, z = (
                (cos(u) * cos(v), sin(v), sin(u) * cos(v))
                if 0 < j < m
                else (0.0, sin(v), 0.0)
            )
            p = rotate(a * x, b * y, c * z)
            q = rotate(x / a, y / b, z / c)
            d = sqrt(sum(t * t for t in q))
            return (
                tuple((s + t) * 0.2 for s, t in zip(p, center)),
                tuple(k / d for k in q),
            )

        for j in range(m):
            for i in range(n):
                v0, v1, v2, v3 = (
                    vertex(i, j),
                    vertex(i, j + 1),
                    vertex(i + 1, j + 1),
                    vertex(i + 1, j),
                )
                if j < m - 1:
                    parts[material].extend((v0, v1, v2))
                if j:
                    parts[material].extend((v0, v2, v3))

    part(0, (1.0, 0.0, 0.0), (2.75, 1.18, 1.1), 40, 22)
    part(2, (2.25, 0.19, 0.0), (1.65, 0.99, 1.06), 32, 18)
    part(0, (-2.15, 0.36, 0.0), (3.35, 0.33, 0.32), 28, 14, -0.12)
    part(0, (-5.05, 1.08, 0.0), (0.32, 1.13, 0.15), 22, 10, 0.29)
    part(1, (-5.09, 0.93, 0.26), (0.92, 0.094, 0.052), 16, 6, 0.78)
    part(1, (-5.09, 0.93, 0.26), (0.92, 0.094, 0.052), 16, 6, -0.78)
    part(3, (0.92, 1.5, 0.0), (0.13, 0.8, 0.13), 16, 10)
    part(1, (0.92, 2.0, 0.0), (0.43, 0.17, 0.43), 24, 12)
    part(1, (0.92, 2.0, 0.0), (4.82, 0.06, 0.19), 20, 10)
    part(1, (0.92, 2.0, 0.0), (0.19, 0.06, 4.82), 20, 10)
    for sign in (-1, 1):
        part(3, (0.4, 1.0, sign * 0.57), (1.47, 0.49, 0.45), 24, 12)
        part(1, (0.93, -1.64, sign * 0.94), (2.55, 0.09, 0.09), 20, 10)
        for x in (-0.25, 2.05):
            part(3, (x, -1.19, sign * 0.94), (0.075, 0.59, 0.075), 14, 8)
            part(2, (x + 0.11, 0.21, sign * 1.026), (0.52, 0.49, 0.1), 18, 10)
        for x in (-0.57, 0.39, 1.35, 2.31):
            part(1, (x, -0.1, sign * 1.044), (0.046, 0.68, 0.046), 12, 8)
    return write_mesh(path, "Helicopter", parts, materials)


def write_mesh(
    path: Path,
    name: str,
    parts: list[list[tuple[Point, Point]]],
    palette: list[Point],
    images: list[bytes] | None = None,
    *,
    mixed_filters: bool = False,
) -> int:
    blob = bytearray()
    views: list[dict[str, int]] = []
    accessors: list[dict] = []
    primitives: list[dict] = []

    def stream(data: list, fmt: str) -> int:
        while len(blob) % 4:
            blob.append(0)
        offset = len(blob)
        for row in data:
            blob.extend(struct.pack("<" + fmt, *row))
        spec = dict(
            bufferView=len(views),
            componentType=5123 if fmt == "H" else 5126,
            count=len(data),
            type={"H": "SCALAR", "3f": "VEC3", "2f": "VEC2"}[fmt],
        )
        if fmt == "3f":
            spec.update(min=list(map(min, zip(*data))), max=list(map(max, zip(*data))))
        views.append(dict(buffer=0, byteOffset=offset, byteLength=len(blob) - offset))
        accessors.append(spec)
        return len(accessors) - 1

    for material, triangles in enumerate(parts):
        keys = dict.fromkeys(triangles)
        ids = {row: i for i, row in enumerate(keys)}
        pos = stream([v for v, _ in keys], "3f")
        normals = stream([v for _, v in keys], "3f")
        attributes: dict[str, int] = dict(POSITION=pos, NORMAL=normals)
        if images:
            attributes["TEXCOORD_0"] = stream(
                [((x + 3) / 6, (y + z * 0.25 + 1) / 4) for (x, y, z), _ in keys], "2f"
            )
        indices = stream([(ids[t],) for t in triangles], "H")
        primitives.append(
            dict(
                attributes=attributes,
                indices=indices,
                material=material,
            )
        )
    while len(blob) % 4:
        blob.append(0)
    doc = dict(
        asset=dict(version="2.0"),
        scene=0,
        scenes=[dict(nodes=[0])],
        nodes=[dict(mesh=0)],
        meshes=[dict(name=name, primitives=primitives)],
        materials=[
            dict(
                name=f"Surface{i}",
                pbrMetallicRoughness=dict(
                    baseColorFactor=[*rgb, 1.0],
                    metallicFactor=0.18,
                    roughnessFactor=0.52,
                ),
            )
            for i, rgb in enumerate(palette)
        ],
        buffers=[dict(byteLength=len(blob))],
        bufferViews=views,
        accessors=accessors,
    )
    if images:
        if len(images) != len(parts):
            raise ValueError("Expected one base texture per part")
        doc["images"] = []
        doc["textures"] = []
        doc["samplers"] = [dict(magFilter=9728, minFilter=9728)]
        if mixed_filters:
            doc["samplers"].append(dict(magFilter=9729, minFilter=9729))
        for i, image in enumerate(images):
            doc["images"].append(dict(bufferView=len(views), mimeType="image/png"))
            views.append(dict(buffer=0, byteOffset=len(blob), byteLength=len(image)))
            blob.extend(image)
            while len(blob) % 4:
                blob.append(0)
            doc["textures"].append(dict(source=i, sampler=i % len(doc["samplers"])))
            doc["materials"][i]["pbrMetallicRoughness"]["baseColorTexture"] = dict(
                index=i
            )
        doc["buffers"][0]["byteLength"] = len(blob)
    desc = json.dumps(doc, separators=(",", ":")).encode()
    desc += b" " * (-len(desc) % 4)
    path.write_bytes(
        struct.pack(
            "<4sIII4s", b"glTF", 2, 28 + len(desc) + len(blob), len(desc), b"JSON"
        )
        + desc
        + struct.pack("<I4s", len(blob), b"BIN\0")
        + blob
    )
    return sum(map(len, parts)) // 3
