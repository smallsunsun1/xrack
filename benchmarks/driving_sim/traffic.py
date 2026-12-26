"""Generate ten indexed vehicle meshes for the material visibility benchmark."""

import argparse
import shutil
import struct
import zlib
from math import cos, sin, tau
from pathlib import Path

from helicopter import Point, write_mesh

# Length, cab width, cabin height, cabin offset, paint.
VEHICLES: dict[str, tuple[float, float, float, float, Point]] = {
    "coupe": (3.8, 1.9, 0.48, 0.0, (0.92, 0.19, 0.06)),
    "wagon": (4.4, 3.1, 0.65, -0.3, (0.15, 0.39, 0.73)),
    "taxi": (4.1, 2.4, 0.6, -0.1, (1.0, 0.65, 0.01)),
    "pickup": (4.7, 2.1, 0.8, 0.8, (0.22, 0.55, 0.29)),
    "bus": (5.5, 5.2, 1.16, 0.0, (0.14, 0.7, 0.7)),
    "minivan": (4.0, 3.2, 0.84, -0.12, (0.86, 0.8, 0.72)),
    "tanker": (5.4, 1.52, 1.05, 1.85, (0.9, 0.36, 0.03)),
    "freight": (5.1, 1.5, 1.1, 1.72, (0.92, 0.12, 0.06)),
    "ambulance": (4.6, 1.6, 0.94, 1.32, (0.93, 0.95, 1.0)),
    "compact": (3.35, 2.23, 0.71, -0.15, (0.5, 0.21, 0.64)),
}


def stripe(slot: int) -> bytes:
    """Distinct opaque sRGB paint patterns. No external image assets."""

    def chunk(tag: bytes, payload: bytes) -> bytes:
        return (
            struct.pack(">I", len(payload))
            + tag
            + payload
            + struct.pack(">I", zlib.crc32(tag + payload))
        )

    side: int = 16
    pixels = bytearray()
    for y in range(side):
        pixels.append(0)
        for x in range(side):
            bright: bool = (x + (slot % 3) * y + slot) % 8 < 4
            pixels.extend(
                (255, 255, 255, 255)
                if bright
                else (90 + slot * 15, 120, 170 - slot * 10, 255)
            )
    return (
        b"\x89PNG\r\n\x1a\n"
        + chunk(b"IHDR", struct.pack(">IIBBBBB", side, side, 8, 6, 0, 0, 0))
        + chunk(b"IDAT", zlib.compress(pixels))
        + chunk(b"IEND", b"")
    )


def vehicle(folder: Path, name: str) -> int:
    length, cab, height, offset, paint = VEHICLES[name]
    palette = [
        paint,
        (0.02, 0.07, 0.13),
        (0.025, 0.029, 0.04),
        (0.52, 0.58, 0.64),
        (0.99, 0.9, 0.45),
        (0.79, 0.018, 0.01),
    ]
    parts: list[list[tuple[Point, Point]]] = [[] for _ in palette]

    def box(material: int, center: Point, dims: Point) -> None:
        for axis in range(3):
            for sign in (1, -1):
                for a, b in [(-1, -1), (1, -1), (1, 1), (-1, -1), (1, 1), (-1, 1)]:
                    pos = list(center)
                    pos[axis] += sign * dims[axis] / 2
                    pos[(axis + 1) % 3] += sign * a * dims[(axis + 1) % 3] / 2
                    pos[(axis + 2) % 3] += b * dims[(axis + 2) % 3] / 2
                    normal = [0.0, 0.0, 0.0]
                    normal[axis] = sign
                    parts[material].append((tuple(pos), tuple(normal)))

    def cylinder(
        material: int, center: Point, radius: float, width: float, axis: int = 2
    ) -> None:
        # Cap and side normals stay independent at the rim.
        def point(
            k: int, side: int, cap: bool, hub: bool = False
        ) -> tuple[Point, Point]:
            angle = k * tau / 32
            pos = list(center)
            normal = [0.0, 0.0, 0.0]
            pos[axis] += side * width / 2
            for i, t in enumerate([cos(angle), sin(angle)]):
                j = (axis + i + 1) % 3
                if not hub:
                    pos[j] += t * radius
                if not cap:
                    normal[j] = t
            if cap:
                normal[axis] = side
            return tuple(pos), tuple(normal)

        for k in range(32):
            for side in [-1, 1]:
                parts[material].extend(
                    [
                        point(k, side, True, True),
                        point(k, side, True),
                        point(k + side, side, True),
                    ]
                )
                parts[material].extend(
                    [
                        point(k, side, False),
                        point(k + side, -side, False),
                        point(k + side, side, False),
                    ]
                )

    box(0, (0, 0.72, 0), (length, 0.74, 1.75))
    box(1, (offset, 1.09 + height / 2, 0), (cab, height, 1.56))
    box(0, (offset, 1.11 + height, 0), (cab + 0.04, 0.1, 1.62))
    for i in range(1, int(cab) + 1):
        box(
            0,
            (offset - cab / 2 + i * cab / (int(cab) + 1), 1.09 + height / 2, 0),
            (0.075, height, 1.59),
        )
    if name in ("freight", "ambulance"):
        box(3, (-0.82, 1.57, 0), (length - 1.85, 1.55, 1.82))
        box(5, (-0.82, 1.47, 0), (length - 1.84, 0.12, 1.84))
    if name == "tanker":
        cylinder(3, (-0.8, 1.63, 0), 0.78, 3.48, 0)
    if name in ("taxi", "ambulance"):
        box(4 if name == "taxi" else 5, (offset, 1.28 + height, 0), (0.48, 0.21, 1.02))
    if name == "pickup":
        for side in [-1, 1]:
            box(0, (-1.28, 1.22, side * 0.81), (1.95, 0.27, 0.12))
    for side in [-1, 1]:
        box(4, (length / 2, 0.77, side * 0.57), (0.075, 0.19, 0.4))
        box(5, (-length / 2, 0.8, side * 0.6), (0.08, 0.28, 0.28))
        for x in (-length * 0.32, length * 0.32):
            cylinder(2, (x, 0.39, side * 0.84), 0.39, 0.28)
            cylinder(3, (x, 0.39, side * 0.99), 0.23, 0.05)
    write_mesh(
        folder / f"{name}-paint.glb",
        name,
        parts,
        palette,
        [stripe(i) for i in range(len(parts))],
    )
    if name == "coupe":
        # Split four existing parts on triangle boundaries. Geometry and
        # primitive order remain identical, but every slot is independently sampled.
        wide: list[list[tuple[Point, Point]]] = []
        colors: list[Point] = []
        for index, (triangles, color) in enumerate(zip(parts, palette)):
            if index < 4:
                split = len(triangles) // 6 * 3
                wide.extend([triangles[:split], triangles[split:]])
                colors.extend([color, color])
            else:
                wide.append(triangles)
                colors.append(color)
        write_mesh(
            folder / "coupe-wide.glb",
            name,
            wide,
            colors,
            [stripe(i) for i in range(10)],
            mixed_filters=True,
        )
    return write_mesh(folder / f"{name}.glb", name, parts, palette)


if __name__ == "__main__":
    cli = argparse.ArgumentParser(description=__doc__)
    cli.add_argument("folder", type=Path)
    cli.add_argument("--scene", type=Path)
    args = cli.parse_args()
    output: Path = args.folder
    output.mkdir(parents=True, exist_ok=True)
    if args.scene:
        shutil.copyfile(args.scene, output / "traffic.xr")
    print(sum(vehicle(output, name) for name in VEHICLES) * 1000, "vehicle triangles")
