#!/usr/bin/env python3
"""Validate a generated game outside the XRack checkout with a graphics adapter."""

import argparse
import json
import os
from pathlib import Path
import shutil
import subprocess
import tempfile

ROOT = Path(__file__).resolve().parents[2]


def run(folder: Path, *args: str, **extra: str) -> str:
    env = {**os.environ, **extra}
    result = subprocess.run(
        args, cwd=folder, env=env, text=True, stdout=subprocess.PIPE, check=True
    )
    return result.stdout.strip()


def exercise(folder: Path, studio: str, lock: Path | None) -> None:
    game = folder / "orbit"
    world = game / "world"
    run(folder, studio, "cargo", "new", "orbit", "--source", str(ROOT))
    if lock is not None:
        shutil.copyfile(lock, game / "Cargo.lock")
    common = ["--trust"]
    if lock is not None:
        common.append("--locked")

    def command(verb: str, *args: str) -> str:
        return run(folder, studio, "cargo", verb, "orbit", *common, *args)

    command("scene", "--name", "copy", "--from", "main")
    original = world / "assets" / "test.txt"
    original.write_bytes(b"asset data")
    command("assets", "--scan")
    original.rename(original.with_name("relocated.txt"))
    catalog = json.loads(
        command(
            "assets",
            "--relink-from",
            "assets/test.txt",
            "--relink-to",
            "assets/relocated.txt",
        )
    )
    assert catalog["assets"][0]["key"] == "test.txt"
    assert catalog["assets"][0]["revision"] == 2
    run(game, "cargo", "test", "--lib", "--features", "studio")
    baseline = {file: file.read_bytes() for file in world.glob("*.tmj")}
    report = json.loads(command("check", "--ticks", "12", "--reload"))
    assert {item["scene"] for item in report["levels"]} == {"main", "reverse", "copy"}
    for item in report["levels"]:
        assert item["handoff"] and item["registry"]["components"]["Orbit"] == 1
    capture = folder / "viewport.png"
    view = run(
        folder,
        studio,
        "--project",
        "orbit",
        "--trust-cargo",
        "--check",
        "9",
        XRACK_STUDIO_CAPTURE=str(capture),
        XRACK_STUDIO_CAPTURE_SCALE="1",
    )
    assert capture.read_bytes().startswith(b"\x89PNG\r\n\x1a\n")
    print(view)
    assert all(file.read_bytes() == data for file, data in baseline.items())
    command("bundle", "--output", "dist")
    package = folder / "dist"
    content = package / "content.xrgame"
    assert (content / "assets" / "relocated.txt").read_bytes() == b"asset data"
    assert not (content / "assets" / "test.txt").exists()
    # A hardcoded development path must not pass a relocated player test.
    game.rename(folder / "source-moved")
    player = package / ("xrack-player.exe" if os.name == "nt" else "xrack-player")
    for level in ["main", "reverse", "copy"]:
        assert "60 ticks" in run(folder, str(player), "--level", level, "--headless")
    print(
        "Verified three levels, checkpoint handoff, viewport, stable asset keys and relocated playback."
    )


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument(
        "--bin", type=Path, help="Bazel output directory containing Studio and xrackc"
    )
    parser.add_argument(
        "--lock", type=Path, help="Lockfile from a matching generated orbit project"
    )
    options = parser.parse_args()
    output = options.bin or Path(
        run(ROOT, "bazel", "info", "--config=fast-ui", "bazel-bin")
    )
    suffix = ".exe" if os.name == "nt" else ""
    os.environ["XRACKC"] = str(
        output.absolute() / "crates/xrack-compiler" / ("xrackc" + suffix)
    )
    os.environ.setdefault(
        "CARGO_TARGET_DIR", str(ROOT / ".tools/cargo-build/game-consumer")
    )
    studio = output.absolute() / "crates/xrack-game-editor" / ("xrack-studio" + suffix)
    with tempfile.TemporaryDirectory(prefix="xrack-game-") as folder:
        exercise(Path(folder), str(studio), options.lock)


if __name__ == "__main__":
    main()
