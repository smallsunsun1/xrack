"""Verify the actual files written by the Pocket Tasks simulator test."""

from __future__ import annotations

import os
import subprocess
from pathlib import Path


def main() -> int:
    result = int(os.environ["TEST_EXIT_CODE"])
    device = os.environ["SIMULATOR_UDID"]
    log = Path(os.environ["TEST_LOG_FILE"]).read_text(errors="replace")
    photo_export = (
        "testPhotoPickerExportsBothOriginalsAndKeepsThePreviewOnCancel" in log
    )
    note_export = "testRestoresSelectedNotesFolderAcrossLaunches" in log and result == 0
    if device == "unused" or not (photo_export or note_export):
        return result
    if result and "2 originals saved" not in log:
        return result

    app = Path(
        subprocess.check_output(
            [
                "xcrun",
                "simctl",
                "get_app_container",
                device,
                "dev.xrack.ios-demo",
                "data",
            ],
            text=True,
            timeout=20,
        ).strip()
    )
    documents = app / "Documents"
    if note_export:
        bookmark = (
            app
            / "Library"
            / "Application Support"
            / "Pocket Tasks"
            / "notes-folder.bookmark"
        )
        if not bookmark.is_file() or not bookmark.read_bytes():
            print("The directory bookmark is missing from private application storage.")
            return 1
        original = documents / "inspection-notes.txt"
        duplicate = documents / "inspection-notes (2).txt"
        summary = documents / "inspection-summary.txt"
        outputs = set(documents.glob("inspection-*.txt"))
        if (
            outputs != {original, duplicate, summary}
            or not all(path.is_file() for path in outputs)
            or original.read_bytes().lower() != b"a"
            or duplicate.read_bytes() != original.read_bytes()
            or summary.read_bytes() != b"Pocket Tasks\nNote lines: 1\n"
        ):
            print(
                "The exported note bundle or the existing note has incorrect contents."
            )
            return 1
        print(
            "Verified the note bundle and the existing note in Pocket Tasks Documents."
        )
    if not photo_export:
        return result

    files: list[Path] = sorted(documents.glob("photo-*"))
    originals = [path for path in files if not path.stem.endswith(" (2)")]
    expected: dict[str, tuple[int, int]] = {"png": (96, 64), "heic": (64, 96)}
    if (
        len(files) != 2 * len(expected)
        or len(originals) != len(expected)
        or any(documents.glob(".xrack-export-*"))
    ):
        print(f"Expected two completed exports, found {[path.name for path in files]}.")
        return result or 1

    actual: dict[str, tuple[int, int]] = {}
    for path in originals:
        retry = path.with_stem(f"{path.stem} (2)")
        if not retry.is_file() or retry.read_bytes() != path.read_bytes():
            print(f"Expected a byte-identical sibling copy of {path.name}.")
            return result or 1
        description = subprocess.check_output(
            [
                "sips",
                "-g",
                "format",
                "-g",
                "pixelWidth",
                "-g",
                "pixelHeight",
                str(path),
            ],
            text=True,
            timeout=15,
        )
        fields = dict(
            line.strip().split(": ", 1)
            for line in description.splitlines()
            if line.startswith("  ")
        )
        actual[fields["format"]] = (
            int(fields["pixelWidth"]),
            int(fields["pixelHeight"]),
        )
    if actual != expected:
        print(
            f"Expected PNG and HEIC originals in Pocket Tasks Documents, found {actual}."
        )
        return result or 1
    print(
        f"Verified both originals and their sibling copies in Pocket Tasks Documents: {actual}"
    )
    return result


if __name__ == "__main__":
    raise SystemExit(main())
