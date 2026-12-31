"""Private desktop fixture for NVDA speech checks."""

from __future__ import annotations

import argparse
import os
import shutil
import subprocess
import sys
import tempfile
import time
import wave
from pathlib import Path


def validate(exe: Path) -> None:
    env = os.environ.copy()
    env.pop("PSModulePath", None)
    env["DRAFT_PORTABLE_NVDA"] = str(exe)
    subprocess.run(
        [
            shutil.which("pwsh.exe") or "powershell.exe",
            "-NoProfile",
            "-NonInteractive",
            "-Command",
            (
                "$ErrorActionPreference='Stop';if(Get-Process nvda -ErrorAction SilentlyContinue){throw 'NVDA is already running'};"
                "$s=Get-AuthenticodeSignature -LiteralPath $env:DRAFT_PORTABLE_NVDA;"
                "if($s.Status -ne 'Valid' -or $s.SignerCertificate.Subject -notmatch 'NV Access Limited'){throw 'Use the signed portable NVDA distribution'}"
            ),
        ],
        env=env,
        text=True,
        check=True,
        creationflags=subprocess.CREATE_NO_WINDOW,
    )


def prepare(profile: Path, locale: str) -> None:
    for directory, file in [
        ("globalPlugins", "draftProbe.py"),
        ("synthDrivers", "draftAudio.py"),
    ]:
        dest = profile / "scratchpad" / directory
        dest.mkdir(parents=True)
        (dest / file).write_bytes((Path(__file__).parent / "nvda" / file).read_bytes())
    if locale == "zh-CN":
        (profile / "zh").touch()
    (profile / "nvda.ini").write_text(
        """[general]
showWelcomeDialog = False
saveConfigurationOnExit = False
playStartAndExitSounds = False
[development]
enableScratchpadDir = True
[speech]
synth = silence
[update]
autoCheck = False
askAllowUsageStats = False
allowUsageStats = False
[braille]
display = noBraille
""",
        encoding="utf-8",
    )


def check(profile: Path, locale: str) -> None:
    if (profile / "error.txt").exists():
        raise RuntimeError((profile / "error.txt").read_text(encoding="utf8"))
    lines = (profile / "spoken.txt").read_text(encoding="utf8").splitlines()
    expected = (
        ("富文本便笺 edit", "沿着运河", "粗体 button")
        if locale == "zh-CN"
        else ("Rich notes edit", "First light on the canal", "Bold button")
    )
    for token in expected:
        if not any(token in line for line in lines):
            raise AssertionError(f"Missing NVDA speech for {token}")
    waves = list(profile.glob("sample*.wav"))
    if len(waves) < 3:
        raise AssertionError("Missing synthesized utterances")
    for file in waves:
        with wave.open(str(file), "rb") as stream:
            if stream.getnframes() < 128 or len(set(stream.readframes(65536))) < 10:
                raise AssertionError(f"No synthesized data in {file.name}")
    print(
        f"Passed {locale} NVDA editor, heading, Bold and {len(waves)} private WAV files."
    )


def main() -> None:
    sys.path.insert(0, str(Path(__file__).resolve().parents[2] / "tests" / "support"))
    from windows_desktop import isolated_desktop, run, stopped

    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("executable", type=Path)
    parser.add_argument(
        "--nvda", required=True, type=Path, help="Path to portable nvda.exe"
    )
    parser.add_argument("--locale", choices=["en-US", "zh-CN"], default="en-US")
    args = parser.parse_args()
    reader = args.nvda.resolve(strict=True)
    validate(reader)
    with (
        tempfile.TemporaryDirectory(prefix="draft-nvda-") as folder,
        isolated_desktop() as desktop,
    ):
        profile = Path(folder)
        prepare(profile, args.locale)
        with run(
            args.executable, desktop, profile, "--locale", args.locale, "--rich-demo"
        ) as demo:
            (profile / "app.pid").write_text(str(demo.pid))
            time.sleep(1)
            if (status := stopped(demo)) is not None:
                raise RuntimeError(f"Draft exited before inspection with {status}")
            with run(
                reader,
                desktop,
                profile,
                "--no-sr-flag",
                "--minimal",
                "--config-path=" + str(profile),
                "--log-file=" + str(profile / "reader.log"),
                "--log-level=20",
                "--lang=en",
            ) as nvda:
                limit = time.monotonic() + 45
                while time.monotonic() < limit and not (profile / "done").is_file():
                    if stopped(nvda) or stopped(demo):
                        break
                    time.sleep(0.15)
                if not (profile / "done").is_file():
                    raise RuntimeError("NVDA did not finish the Draft probe")
                check(profile, args.locale)


if __name__ == "__main__":
    main()
