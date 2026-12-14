"""Make a synthetic folder available to the consumer from a separate app sandbox."""

import argparse
from pathlib import Path
import plistlib
import shutil
import subprocess
from tempfile import TemporaryDirectory

IDENTIFIER: str = "dev.xrack.swift-consumer.directory-source"


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--simulator", required=True)
    parser.add_argument("--app", type=Path, required=True)
    parser.add_argument("--document-editor", action="store_true")
    args = parser.parse_args()
    with TemporaryDirectory(prefix="xrack-folder-source-") as root:
        app = Path(root) / "XRack Folder Source.app"
        shutil.copytree(args.app, app, symlinks=True)
        plist = app / "Info.plist"
        config = plistlib.loads(plist.read_bytes())
        config.update(
            CFBundleIdentifier=IDENTIFIER,
            CFBundleName="XRack Fixture Files",
            CFBundleDisplayName="XRack Fixture Files",
            UIFileSharingEnabled=True,
            LSSupportsOpeningDocumentsInPlace=True,
        )
        plist.write_bytes(plistlib.dumps(config))
        subprocess.run(["codesign", "--force", "--sign", "-", str(app)], check=True)
        subprocess.run(
            ["xcrun", "simctl", "install", args.simulator, str(app)], check=True
        )
    container = Path(
        subprocess.check_output(
            [
                "xcrun",
                "simctl",
                "get_app_container",
                args.simulator,
                IDENTIFIER,
                "data",
            ],
            text=True,
        ).strip()
    )
    notes = container / "Documents" / "XRackFolderFixture" / "notes"
    notes.mkdir(parents=True, exist_ok=True)
    (notes / "field-note.txt").write_text(
        "Field report from authorized directory", encoding="utf-8"
    )
    if args.document_editor:
        for host in ("aot", "swift"):
            original = notes.parent / f"field-editor-{host}.txt"
            original.write_text(
                "Original text from the external file provider", encoding="utf-8"
            )


if __name__ == "__main__":
    main()
