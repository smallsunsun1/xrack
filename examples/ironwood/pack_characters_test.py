"""Check the complete vertex streams, indices and animation channels of the pinned actors."""

from pathlib import Path
import struct
import unittest
from examples.ironwood.pack_characters import read, ATTRS, Doc


def skin_stream(
    doc: Doc, blobs: list[bytes]
) -> list[tuple[int, int, tuple[bytes, ...]]]:
    out: list[tuple[int, int, tuple[bytes, ...]]] = []

    def visit(index: int) -> None:
        node = doc["nodes"][index]
        if "skin" in node:
            p = doc["meshes"][node["mesh"]]["primitives"][0]

            def payload(i: int) -> bytes:
                return blobs[doc["accessors"][i]["bufferView"]]

            attr = [
                (payload(p["attributes"][name]), fmt[2]) for name, fmt in ATTRS.items()
            ]
            for (j,) in struct.iter_unpack("<H", payload(p["indices"])):
                out.append(
                    (
                        node["skin"],
                        p["material"],
                        tuple(v[j * s : (j + 1) * s] for v, s in attr),
                    )
                )
        for child in node.get("children", []):
            visit(child)

    for i in doc["scenes"][doc["scene"]]["nodes"]:
        visit(i)
    return out


def motions(
    doc: Doc, blobs: list[bytes]
) -> list[tuple[str, list[object], list[tuple[str, bytes, bytes]]]]:
    def payload(i: int) -> bytes:
        return blobs[doc["accessors"][i]["bufferView"]]

    return [
        (
            a["name"],
            a["channels"],
            [
                (
                    s.get("interpolation", "LINEAR"),
                    payload(s["input"]),
                    payload(s["output"]),
                )
                for s in a["samplers"]
            ],
        )
        for a in doc["animations"]
    ]


class Characters(unittest.TestCase):
    def test_animated_hero_attachments(self) -> None:
        assets: Path = Path(__file__).parent / "assets"
        for role in ("sun", "frost", "grove"):
            with self.subTest(role=role):
                doc, streams = read((assets / f"hero_{role}.glb").read_bytes())
                self.assertEqual(len(motions(doc, streams)), 4)
                parents: dict[str, str] = {
                    doc["nodes"][child]["name"]: node["name"]
                    for node in doc["nodes"]
                    for child in node.get("children", [])
                }
                for joint in ("chest", "head"):
                    self.assertEqual(parents[role + "_" + joint], joint)
                added: int = 0
                for mesh in doc["meshes"]:
                    for primitive in mesh["primitives"]:
                        if doc["materials"][primitive["material"]]["name"] not in (
                            "Chased metal",
                            "Rune glass",
                        ):
                            continue
                        index: Doc = doc["accessors"][primitive["indices"]]
                        count: int = doc["accessors"][
                            primitive["attributes"]["POSITION"]
                        ]["count"]
                        self.assertEqual(index["count"] % 3, 0)
                        self.assertLess(
                            max(
                                v[0]
                                for v in struct.iter_unpack(
                                    "<H", streams[index["bufferView"]]
                                )
                            ),
                            count,
                        )
                        added += index["count"] // 3
                self.assertGreater(added, 3000)

    def test_every_character(self) -> None:
        folder = Path(__file__).parent / "bundle/assets"
        outputs = sorted(folder.glob("army_*.glb"))
        self.assertEqual(len(outputs), 5)
        for path in outputs:
            with self.subTest(mesh=path.stem):
                a, raw = read(
                    path.with_name(path.name.removeprefix("army_")).read_bytes()
                )
                b, new = read(path.read_bytes())
                self.assertLess(
                    sum("skin" in n for n in b["nodes"]),
                    sum("skin" in n for n in a["nodes"]),
                )
                self.assertEqual(a["materials"], b["materials"])
                self.assertEqual(skin_stream(a, raw), skin_stream(b, new))
                self.assertEqual(motions(a, raw), motions(b, new))
                for node, packed in zip(a["nodes"], b["nodes"], strict=True):
                    self.assertEqual(
                        {k: v for k, v in node.items() if k not in ("skin", "mesh")},
                        {k: v for k, v in packed.items() if k not in ("skin", "mesh")},
                    )
                for x, y in zip(a["skins"], b["skins"], strict=True):
                    self.assertEqual(x["joints"], y["joints"])
                    self.assertEqual(
                        raw[a["accessors"][x["inverseBindMatrices"]]["bufferView"]],
                        new[b["accessors"][y["inverseBindMatrices"]]["bufferView"]],
                    )


if __name__ == "__main__":
    unittest.main()
