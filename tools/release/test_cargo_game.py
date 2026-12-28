#!/usr/bin/env python3
"""Validate a generated game outside the XRack checkout with a graphics adapter."""

import argparse
import filecmp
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


def exercise(
    folder: Path, studio: str, lock: Path | None, platforms: list[str]
) -> None:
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
    # Keep this authored asset distinct from strings in the engine.
    asset_data = b"XRack relocated game content fixture " * 128
    original.write_bytes(asset_data)
    sprite = game / "ui" / "sample.png"
    shutil.copyfile(ROOT / "examples/media/assets/sprite-atlas.png", sprite)
    view_source = game / "ui" / "orbit.xr"
    view_source.write_text(
        view_source.read_text(encoding="utf8").replace(
            "export component OrbitView inherits Window {",
            'export component OrbitView inherits Window {\n    out property <image> sample <- @image-url("sample.png");',
        ),
        encoding="utf8",
    )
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
    assert (content / "assets" / "relocated.txt").read_bytes() == asset_data
    archive = package / "content" / "xrack_ui.xra"
    marker = json.loads((package / "xrack-player.xrassets").read_bytes())
    assert marker == {"version": 1, "files": ["xrack_ui.xra"]}
    assert not (package / "xrack_ui.rs.inputs.json").exists()
    image = sprite.read_bytes()
    assert image in archive.read_bytes()
    assert not (content / "assets" / "test.txt").exists()
    # A same-path art edit must replace the installed PNG without changing
    # the player or mutating the previous installation.
    player = package / ("xrack-player.exe" if os.name == "nt" else "xrack-player")
    changed = folder / "second"
    replacement = (ROOT / "examples/media/assets/landscape.png").read_bytes()
    assert replacement != image
    try:
        sprite.write_bytes(replacement)
        command("bundle", "--output", str(changed))
        updated = (changed / "content" / "xrack_ui.xra").read_bytes()
        assert replacement in updated and image not in updated
        assert image in archive.read_bytes() and replacement not in archive.read_bytes()
        assert filecmp.cmp(player, changed / player.name, shallow=False)
        run(folder, str(changed / player.name), "--verify-assets")
    finally:
        sprite.write_bytes(image)
    # A platform export must have a separate view and project inventory.
    # Reuse the exact PNG and world payload verified for the desktop.
    for platform in platforms:
        target = folder / platform
        command("export", "--platform", platform, "--output", str(target), "--release")
        if platform == "web":
            program = target / "game_bg.wasm"
            resource_root = target / "content"
        else:
            meta = json.loads((target / "library.json").read_bytes())
            program = target / meta["library"]
            resource_root = target / meta["content_root"]
        ui = (resource_root / "xrack_ui.xra").read_bytes()
        world_data = (resource_root / "world.xra").read_bytes()
        assert image in ui and asset_data in world_data
        assert asset_data not in ui and image not in world_data
        assert all(data in world_data for data in baseline.values())
        compiled = program.read_bytes()
        assert image not in compiled and asset_data not in compiled
        assert not any(data in compiled for data in baseline.values())
        if platform == "web":
            run(folder, "node", str(ROOT / "tests/web/cargo_game.cjs"), str(target))
    # A hardcoded development path must not pass a relocated player test.
    game.rename(folder / "source-moved")
    binary = player.read_bytes()
    assert image not in binary and asset_data not in binary
    run(folder, str(player), "--verify-assets")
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
    parser.add_argument(
        "--export-platform",
        action="append",
        choices=["web", "android", "android-x86-64", "ios", "ios-simulator"],
        default=[],
        help="Also export with an installed Cargo target and verify that media stays external. Web requires Playwright.",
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
        exercise(Path(folder), str(studio), options.lock, options.export_platform)


if __name__ == "__main__":
    main()
