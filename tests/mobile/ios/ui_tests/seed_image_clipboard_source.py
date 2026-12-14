"""Install the image clipboard consumer under a second simulator identity."""

import argparse
from pathlib import Path
import plistlib
import shutil
import subprocess
from tempfile import TemporaryDirectory


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--simulator", required=True)
    parser.add_argument("--app", type=Path, required=True)
    args = parser.parse_args()
    with TemporaryDirectory(prefix="xrack-clipboard-source-") as root:
        app = Path(root) / "XRack Clipboard Source.app"
        shutil.copytree(args.app, app, symlinks=True)
        plist = app / "Info.plist"
        info = plistlib.loads(plist.read_bytes())
        info.update(
            CFBundleIdentifier="dev.xrack.swift-consumer.image-clipboard-source",
            CFBundleDisplayName="XRack Clipboard Source",
        )
        plist.write_bytes(plistlib.dumps(info))
        subprocess.run(["codesign", "--force", "--sign", "-", str(app)], check=True)
        subprocess.run(
            ["xcrun", "simctl", "install", args.simulator, str(app)], check=True
        )


if __name__ == "__main__":
    main()
