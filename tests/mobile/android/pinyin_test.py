"""Check Chinese conversion on a dedicated emulator with Fcitx5 already selected."""

import argparse
import re
import subprocess
import time
from pathlib import Path
from xml.etree import ElementTree as ET

from examples.android.uiautomator import Device

FCITX = "org.fcitx.fcitx5.android"
EMBEDDED = "dev.xrack.sdk.consumer"
STANDALONE = "dev.xrack.keyboard_scroll"
RICH = "Rich paste destination"
PLAIN = "Paste destination"
NOTE = "Reading note"


def windows(device: Device, package: str) -> tuple[ET.Element, ET.Element]:
    """Read the app and the IME together so a candidate cannot pass as an edit."""
    deadline = time.monotonic() + 24
    while time.monotonic() < deadline:
        status = device.call("shell", "uiautomator", "dump", "--windows", device.dump)
        if "dumped to" not in status:
            time.sleep(0.2)
            continue
        xml = subprocess.check_output(
            [str(device.adb), "-s", device.serial, "exec-out", "cat", device.dump],
            timeout=10,
        )
        root = ET.fromstring(xml)
        app = root.find(".//window[@type='TYPE_APPLICATION'][@focused='true']")
        panel = root.find(".//window[@type='TYPE_INPUT_METHOD']")
        if app is None or panel is None:
            continue
        if app.find(f".//node[@package='{package}']") is None:
            raise AssertionError("Another application took focus")
        if panel.find(f".//node[@package='{FCITX}']") is None:
            raise AssertionError("The active keyboard is not Fcitx5")
        return app, panel
    raise AssertionError("Expected an active editor and a visible Fcitx5 keyboard")


def item(root: ET.Element, attribute: str, label: str) -> ET.Element:
    nodes = [node for node in root.iter("node") if node.get(attribute) == label]
    if len(nodes) != 1:
        raise AssertionError(f"Expected one {label!r}, found {len(nodes)}")
    return nodes[0]


def tap(device: Device, node: ET.Element) -> None:
    x, y, right, bottom = map(int, re.findall(r"-?\d+", node.attrib["bounds"]))
    if x < 0 or y < 0 or right <= x or bottom <= y or node.get("enabled") != "true":
        raise AssertionError("Expected a visible, enabled key or field")
    device.call("shell", "input", "tap", str((x + right) // 2), str((y + bottom) // 2))


def type_pinyin(device: Device, panel: ET.Element, spelling: str) -> None:
    # The candidate strip changes during typing. Resolve each QWERTY key
    # by its displayed name on the current keyboard before touching it.
    keys = [item(panel, "text", letter) for letter in spelling]
    for key in keys:
        tap(device, key)


def check(
    device: Device,
    focused: str,
    value: str,
    *,
    pending: str | None = None,
    gone: str | None = None,
) -> tuple[ET.Element, ET.Element]:
    app, panel = windows(device, STANDALONE if focused == NOTE else EMBEDDED)
    actual = item(app, "content-desc", focused)
    if actual.get("focused") != "true" or actual.get("text") != value:
        raise AssertionError(f"Expected {focused} to have focus and contain {value!r}")
    if focused == NOTE:
        item(app, "text", f"Draft: [{value}]")
    else:
        item(app, "text", "Source: [alpha beta]")
        item(app, "text", f"Pasted: [{value if focused == PLAIN else ''}]")
        other, expected = (RICH, "你好") if focused == PLAIN else (PLAIN, "")
        if item(app, "content-desc", other).get("text") != expected:
            raise AssertionError("Composition crossed editor boundaries")
    if pending:
        item(panel, "text", pending)
    if gone and any(node.get("text") == gone for node in panel.iter("node")):
        raise AssertionError(f"Stale preedit {gone!r} after a focus change or commit")
    print(f"PASS {focused} contains {value!r}, pending {pending!r}", flush=True)
    return app, panel


def embedded(device: Device) -> None:
    device.call(
        "shell",
        "am",
        "start",
        "-W",
        "-S",
        "-n",
        f"{EMBEDDED}/.EmbeddedActivity",
        "--ez",
        "xrack-edit-menu",
        "true",
    )
    device.tap(RICH)
    _, panel = check(device, RICH, "")
    type_pinyin(device, panel, "nihao")
    _, panel = check(device, RICH, "", pending="ni hao")
    tap(device, item(panel, "text", "你好"))
    _, panel = check(device, RICH, "你好", gone="ni hao")
    type_pinyin(device, panel, "zhongguo")
    app, panel = check(device, RICH, "你好", pending="zhong guo")
    item(panel, "text", "中国")
    tap(device, item(app, "content-desc", PLAIN))
    _, panel = check(device, PLAIN, "", gone="zhong guo")
    type_pinyin(device, panel, "beijing")
    _, panel = check(device, PLAIN, "", pending="bei jing")
    tap(device, item(panel, "text", "北京"))
    _, panel = check(device, PLAIN, "北京", gone="bei jing")
    type_pinyin(device, panel, "nihao")
    _, panel = check(device, PLAIN, "北京", pending="ni hao")
    tap(device, item(panel, "text", "👋"))
    _, panel = check(device, PLAIN, "北京👋", gone="ni hao")
    tap(device, item(panel, "resource-id", f"{FCITX}:id/button_backspace"))
    check(device, PLAIN, "北京")


def standalone(device: Device) -> None:
    device.call(
        "shell",
        "am",
        "start",
        "-W",
        "-S",
        "-n",
        f"{STANDALONE}/dev.xrack.platform.XRackActivity",
    )
    device.tap(NOTE)
    _, panel = check(device, NOTE, "draft")
    type_pinyin(device, panel, "zhongguo")
    _, panel = check(device, NOTE, "draft", pending="zhong guo")
    tap(device, item(panel, "text", "中国"))
    check(device, NOTE, "draft中国", gone="zhong guo")


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--adb", type=Path, required=True)
    parser.add_argument("--serial", required=True)
    parser.add_argument("--embedded-apk", type=Path, required=True)
    parser.add_argument("--standalone-apk", type=Path, required=True)
    args = parser.parse_args()
    if not re.fullmatch(r"emulator-\d+", args.serial):
        parser.error("Use a dedicated Android emulator")
    device = Device(args.adb, args.serial)
    if device.call("shell", "getprop", "ro.kernel.qemu") != "1":
        parser.error("Expected a virtual device")
    ime = device.call("shell", "settings", "get", "secure", "default_input_method")
    if ime.partition("/")[0] != FCITX:
        parser.error("Select Fcitx5 with Pinyin and a visible QWERTY keyboard first")
    for package, apk, run in (
        (EMBEDDED, args.embedded_apk, embedded),
        (STANDALONE, args.standalone_apk, standalone),
    ):
        device.call("install", "-r", str(apk.resolve(strict=True)), timeout=120)
        try:
            run(device)
        finally:
            device.call("shell", "am", "force-stop", package)
            device.call("shell", "rm", "-f", device.dump)


if __name__ == "__main__":
    main()
