"""Inspect the packaged AOT and live permission demos after manifest merging."""

import argparse
import os
from pathlib import Path
import plistlib
import re
import subprocess
import xml.etree.ElementTree as ET
from zipfile import ZipFile

from python.runfiles import runfiles


ANDROID = "{http://schemas.android.com/apk/res/android}"
PERMISSIONS = {"android.permission.CAMERA", "android.permission.RECORD_AUDIO"}
OPTIONAL = {
    "android.hardware.camera",
    "android.hardware.camera.autofocus",
    "android.hardware.microphone",
}


def check_apk(path: Path, badging: str, live: bool) -> str:
    package = re.search(r"^package: name='([^']+)'", badging, re.MULTILINE)
    assert package, path
    assert (
        set(re.findall(r"^uses-permission: name='([^']+)'", badging, re.MULTILINE))
        == PERMISSIONS
    ), path
    optional = set(re.findall(r"uses-feature-not-required: name='([^']+)'", badging))
    assert OPTIONAL <= optional, path
    assert not OPTIONAL.intersection(
        re.findall(r"uses-feature: name='([^']+)'", badging)
    ), path
    assert ("application-debuggable" in badging) == live, path
    assert "launchable-activity: name='dev.xrack.platform.XRackActivity'" in badging, (
        path
    )
    return package[1]


def check_bundle(xml: str, app_id: str) -> None:
    root = ET.fromstring(xml)
    assert root.attrib["package"] == app_id
    assert {
        node.attrib[ANDROID + "name"] for node in root.findall("uses-permission")
    } == PERMISSIONS
    features = {
        node.attrib[ANDROID + "name"]: node.get(ANDROID + "required", "true")
        for node in root.findall("uses-feature")
    }
    for feature in OPTIONAL:
        assert features.get(feature) == "false", feature
    app = root.find("application")
    assert app is not None and app.get(ANDROID + "debuggable", "false") == "false"


def check_ipa(path: Path) -> str:
    with ZipFile(path) as archive:
        (info,) = [
            entry
            for entry in archive.namelist()
            if re.fullmatch(r"Payload/[^/]+\.app/Info\.plist", entry)
        ]
        props = plistlib.loads(archive.read(info))
        assert props["CFBundleDevelopmentRegion"] == "en"
        assert (
            "UIInterfaceOrientationPortraitUpsideDown"
            in props["UISupportedInterfaceOrientations~ipad"]
        )
        expected = {
            "NSCameraUsageDescription": "Demonstrate camera authorization without capturing video.",
            "NSMicrophoneUsageDescription": "Demonstrate microphone authorization without recording audio.",
        }
        assert {
            k: v for k, v in props.items() if k.endswith("UsageDescription")
        } == expected
        for locale, translations in (
            ("en", expected),
            (
                "zh-Hans",
                {
                    "NSCameraUsageDescription": "演示相机授权流程，示例不会拍摄视频。",
                    "NSMicrophoneUsageDescription": "演示麦克风授权流程，示例不会录音。",
                },
            ),
        ):
            table = (
                info.removesuffix("Info.plist") + f"{locale}.lproj/InfoPlist.strings"
            )
            assert plistlib.loads(archive.read(table)) == translations, (path, locale)
        return props["CFBundleIdentifier"]


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    for name in ("apk", "aab", "ipa"):
        parser.add_argument(f"--{name}", required=True, type=Path)
    parser.add_argument("--live-apk", type=Path)
    parser.add_argument("--live-ipa", type=Path)
    parser.add_argument("--aapt2", required=True)
    parser.add_argument("--bundletool", required=True)
    args = parser.parse_args()
    files = runfiles.Create()
    assert files is not None

    def invoke(name: str, *arguments: str) -> str:
        executable = files.Rlocation(name)
        assert executable
        return subprocess.check_output(
            [executable, *arguments],
            text=True,
            timeout=90,
            env={**os.environ, **files.EnvVars()},
        )

    app_id = check_apk(
        args.apk, invoke(args.aapt2, "dump", "badging", str(args.apk)), False
    )
    check_bundle(
        invoke(args.bundletool, "dump", "manifest", f"--bundle={args.aab}"), app_id
    )
    ios_id = check_ipa(args.ipa)
    if args.live_apk:
        live = invoke(args.aapt2, "dump", "badging", str(args.live_apk))
        assert check_apk(args.live_apk, live, True) == app_id + ".live"
    if args.live_ipa:
        assert check_ipa(args.live_ipa) == ios_id + ".live"


if __name__ == "__main__":
    main()
