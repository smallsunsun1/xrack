"""Verify the distribution files and both native registrations together."""

import json
from pathlib import Path
import plistlib
import sys
from xml.etree import ElementTree

from python.runfiles import runfiles

ANDROID = "{http://schemas.android.com/apk/res/android}"


def main() -> None:
    files = runfiles.Create()
    assert files is not None
    manifest, info, entitlements, *documents = [
        Path(files.Rlocation(arg)) for arg in sys.argv[1:]
    ]
    domains = {"inbox.example.org": "/", "shop.example.org": "/orders/*"}
    metadata = plistlib.loads(info.read_bytes())
    assert "CFBundleURLTypes" not in metadata
    assert metadata["NSUserActivityTypes"] == ["dev.xrack.session-state"]
    assert plistlib.loads(entitlements.read_bytes()) == {
        "com.apple.developer.associated-domains": [
            "applinks:" + host for host in domains
        ]
    }
    root = ElementTree.parse(manifest).getroot()
    assert not root.findall("uses-permission")
    filters = [
        f
        for f in root.findall("application/activity/intent-filter")
        if f.get(ANDROID + "autoVerify") == "true"
    ]
    assert len(filters) == len(domains)
    actual: dict[str, str] = {}
    for intent in filters:
        entries = {d.attrib[ANDROID + "scheme"]: d for d in intent.findall("data")}
        assert set(entries) == {"http", "https"}
        entry = entries["https"]
        host = entry.attrib[ANDROID + "host"]
        actual[host] = (
            entry.attrib[ANDROID + "pathPrefix"] + "*"
            if ANDROID + "pathPrefix" in entry.attrib
            else entry.attrib[ANDROID + "path"]
        )
    assert actual == domains
    assert len(documents) == 4
    for path in documents:
        assert path.parent.name == ".well-known"
        domain = path.parent.parent.name
        parsed = json.loads(path.read_text())
        if path.name == "assetlinks.json":
            assert parsed == [
                {
                    "relation": ["delegate_permission/common.handle_all_urls"],
                    "target": {
                        "namespace": "android_app",
                        "package_name": root.attrib["package"],
                        "sha256_cert_fingerprints": [":".join(["AB"] * 32)],
                    },
                }
            ]
        else:
            assert path.name == "apple-app-site-association"
            assert parsed["applinks"]["details"] == [
                {
                    "appIDs": ["XRACKSIM00.dev.xrack.web-orders"],
                    "components": [{"/": domains[domain]}],
                }
            ]


if __name__ == "__main__":
    main()
