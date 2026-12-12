"""Check both sets of launcher resources without a mobile device."""

from __future__ import annotations

import json
import plistlib
import struct
import sys
from pathlib import Path
from xml.etree import ElementTree

from python.runfiles import runfiles

ANDROID = "{http://schemas.android.com/apk/res/android}"


def png_header(path: Path) -> tuple[int, int, int, int]:
    with path.open("rb") as image:
        header = image.read(26)
    assert header[:8] == b"\x89PNG\r\n\x1a\n"
    return struct.unpack(">IIBB", header[16:])


def main() -> None:
    files = runfiles.Create()
    assert files is not None
    manifest, plist, *resources = [Path(files.Rlocation(arg)) for arg in sys.argv[1:]]
    android = ElementTree.parse(manifest).getroot()
    ios = plistlib.loads(plist.read_bytes())
    app = android.find("application")
    assert app is not None
    assert (
        app.attrib[ANDROID + "label"] == ios["CFBundleDisplayName"] == "XRack Counter"
    )
    assert android.attrib[ANDROID + "versionName"] == ios["CFBundleShortVersionString"]
    assert android.attrib[ANDROID + "versionCode"] == ios["CFBundleVersion"]
    assert app.attrib[ANDROID + "icon"] == "@mipmap/xrack_launcher"

    assets = {(p.parent.name, p.name): p for p in resources}
    adaptive = ElementTree.parse(
        assets["mipmap-anydpi-v26", "xrack_launcher.xml"]
    ).getroot()
    assert adaptive.tag == "adaptive-icon"
    layers = {layer.tag: layer.attrib[ANDROID + "drawable"] for layer in adaptive}
    assert layers == {
        "foreground": "@drawable/xrack_launcher_foreground",
        "background": "@color/xrack_launcher_background",
    }
    colors = ElementTree.parse(assets["values", "xrack_launcher.xml"])
    assert colors.findtext("./color[@name='xrack_launcher_background']") == "#1C1C40"
    foreground = assets["drawable-xxxhdpi", "xrack_launcher_foreground.png"]
    assert png_header(foreground) == (432, 432, 8, 6)

    catalog = assets["AppIcon.appiconset", "Contents.json"]
    (icon,) = json.loads(catalog.read_text(encoding="utf-8"))["images"]
    assert (icon["idiom"], icon["platform"], icon["size"]) == (
        "universal",
        "ios",
        "1024x1024",
    )
    assert png_header(assets["AppIcon.appiconset", icon["filename"]]) == (
        1024,
        1024,
        8,
        2,
    )


if __name__ == "__main__":
    main()
