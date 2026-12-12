"""Validate native XRack Python distributions."""

from __future__ import annotations

import argparse
import io
import shutil
import tomllib
import zipfile
from email import policy
from email.parser import BytesParser
from pathlib import Path

PLATFORMS = (
    "macosx_13_0_arm64",
    "manylinux_2_39_aarch64",
    "manylinux_2_39_x86_64",
    "win_amd64",
    "win_arm64",
)
ABI = "cp311-abi3"


def version(manifest: Path) -> str:
    with manifest.open("rb") as source:
        return str(tomllib.load(source)["workspace"]["package"]["version"])


def verify_wheel(wheel: Path, release_version: str, platform: str) -> None:
    dist_info = f"xrack-{release_version}.dist-info"
    filename_prefix = f"xrack-{release_version}-{ABI}-"
    if not wheel.name.startswith(filename_prefix):
        raise ValueError(f"{wheel.name} does not target {ABI} for XRack {release_version}")
    filename_platforms = wheel.stem.removeprefix(filename_prefix).split(".")
    if platform not in filename_platforms:
        raise ValueError(f"{wheel.name} does not include the {platform} platform tag")
    parser = BytesParser(policy=policy.default)
    with zipfile.ZipFile(wheel) as archive:
        if bad_file := archive.testzip():
            raise ValueError(f"Corrupt wheel entry {bad_file!r}")
        metadata = parser.parsebytes(archive.read(f"{dist_info}/METADATA"))
        if metadata["Name"] != "xrack" or metadata["Version"] != release_version:
            raise ValueError(f"Unexpected metadata in {wheel.name}")
        wheel_info = parser.parsebytes(archive.read(f"{dist_info}/WHEEL"))
        if wheel_info[
            "Root-Is-Purelib"
        ] != "false" or f"{ABI}-{platform}" not in wheel_info.get_all("Tag", []):
            raise ValueError(f"Missing native platform tag in {wheel.name}")
        ext = "pyd" if platform.startswith("win_") else "so"
        for name in [
            "__init__.py",
            "values.py",
            "stubgen.py",
            "py.typed",
            "ui/animation3d.xr",
            "ui/animation_blend3d.xr",
            "ui/animation_graph.xr",
            "ui/two_bone_ik.xr",
            "ui/foot_plant.xr",
            "ui/biped_gait.xr",
            "ui/audio_zones.xr",
            "ui/camera_sequence.xr",
            "ui/spawn_pool.xr",
            "ui/spawn_bodies.xr",
            "ui/spawn_save.xr",
            "ui/game_maze.xr",
            "ui/physics_grab.xr",
            "ui/race_course.xr",
            "ui/race_driver.xr",
            "ui/race_ghost.xr",
            "ui/race_ghost_archive.xr",
            "ui/vehicle3d.xr",
            "ui/game_circuit.xr",
            "ui/chunk_mesh.xr",
            "ui/chunk_save.xr",
            "ui/chunk_stream.xr",
            "ui/chunk_walker.xr",
            "ui/scene_navigation.xr",
            "ui/navigation_mesh.xr",
            "ui/navigation_jump.xr",
            "ui/navigation_character.xr",
            "ui/platform_navigation.xr",
            "ui/capsule_vault.xr",
            "ui/capsule_stance.xr",
            "ui/ladder_motion.xr",
            "ui/animation_timeline.xr",
            "ui/attack.xr",
            "ui/attack_chain.xr",
            "ui/health.xr",
            "ui/hit_reaction.xr",
            "ui/guard.xr",
            "ui/camera3d.xr",
            "ui/campaign.xr",
            "ui/canvas.xr",
            "ui/drag3d.xr",
            "ui/game2d.xr",
            "ui/game_controls.xr",
            "ui/checkpoints.xr",
            "ui/crowd_motion.xr",
            "ui/dialogue.xr",
            "ui/game3d.xr",
            "ui/grapple.xr",
            "ui/force_fields.xr",
            "ui/trigger_zone.xr",
            "ui/breakable.xr",
            "ui/radial_pulse.xr",
            "ui/game_time.xr",
            "ui/game_scheduler.xr",
            "ui/physics_motion.xr",
            "ui/route_motion.xr",
            "ui/game_transit.xr",
            "ui/group_camera.xr",
            "ui/game_selection.xr",
            "ui/formation.xr",
            "ui/unit_orders.xr",
            "ui/grid_traffic.xr",
            "ui/cooperative_grid.xr",
            "ui/cooperative_motion.xr",
            "ui/game_history.xr",
            "ui/game_turns.xr",
            "ui/grid_route.xr",
            "ui/grid_targeting.xr",
            "ui/grid_board3d.xr",
            "ui/grid_terrain.xr",
            "ui/grid_turn_planner.xr",
            "ui/grid_turn_stage.xr",
            "ui/grid_turn_game.xr",
            "ui/tile_exploration.xr",
            "ui/physics_portal.xr",
            "ui/hearing.xr",
            "ui/buoyancy.xr",
            "ui/input_commands.xr",
            "ui/game_save.xr",
            "ui/game_run.xr",
            "ui/inventory.xr",
            "ui/charts.xr",
            "ui/charts3d.xr",
            "ui/measure3d.xr",
            "ui/minimap3d.xr",
            "ui/objectives.xr",
            "ui/pdf.xr",
            "ui/player_profile.xr",
            "ui/replay.xr",
            "ui/command_replay.xr",
            "ui/checkpoint_replay.xr",
            "ui/replay_archive.xr",
            "ui/replay_audit.xr",
            "ui/scene_transition.xr",
            "ui/room_travel.xr",
            "ui/tile_level.xr",
            "ui/encounter.xr",
            "ui/stage_encounter.xr",
            "ui/stage_objects.xr",
            "ui/stage_navigation.xr",
            "ui/stage_player.xr",
            "ui/tile_stage.xr",
            "ui/tile_world3d.xr",
            "ui/transform_gizmo3d.xr",
            "_native.pyi",
            f"_native.{ext}",
        ]:
            archive.getinfo(f"xrack/{name}")
        for license_name in [
            "LICENSE-APACHE",
            "LICENSE-MIT",
            "LICENSE-X11-RGB",
            "LICENSE-PDF-ASSETS",
        ]:
            archive.getinfo(f"{dist_info}/licenses/{license_name}")
        stub = archive.read("xrack/_native.pyi").decode("utf-8")
        declarations = (
            "class Component",
            "class Program",
            "class Brush",
            "class Record",
            "def call_on_ui(",
        )
        if not all(item in stub for item in declarations):
            raise ValueError(f"Missing generated declarations in {wheel.name}")


def verify_linux_cpp_runtime(wheel: Path) -> None:
    from elftools.elf.elffile import ELFFile

    with zipfile.ZipFile(wheel) as archive:
        elf = ELFFile(io.BytesIO(archive.read("xrack/_native.so")))
    needed = [
        entry.needed
        for segment in elf.iter_segments(type="PT_DYNAMIC")
        for entry in segment.iter_tags("DT_NEEDED")
    ]
    shared_runtimes = [
        name
        for name in needed
        if name.startswith(("libc++.so", "libc++abi.so", "libstdc++.so", "libunwind.so"))
    ]
    if shared_runtimes:
        raise ValueError(f"{wheel.name} links shared C++ runtimes: {', '.join(shared_runtimes)}")


def verify_artifact(
    wheel: Path,
    output: Path,
    platform: str,
    manifest: Path,
    raw_wheel: Path | None,
) -> None:
    if raw_wheel is not None:
        verify_linux_cpp_runtime(raw_wheel)
    verify_wheel(wheel, version(manifest), platform)
    shutil.copyfile(wheel, output)


def verify_release(directory: Path, tag: str, manifest: Path) -> None:
    release_version = version(manifest)
    if tag != f"v{release_version}":
        raise ValueError(f"Tag {tag!r} does not match XRack {release_version}")
    remaining = set(directory.glob("*.whl"))
    for expected in PLATFORMS:
        matching = [
            wheel for wheel in remaining if expected in wheel.stem.rsplit("-", 1)[-1].split(".")
        ]
        if len(matching) != 1:
            raise ValueError(f"Expected exactly one wheel for {expected}")
        wheel = matching[0]
        verify_wheel(wheel, release_version, expected)
        remaining.remove(wheel)
    if remaining:
        raise ValueError(f"Unexpected wheel files: {sorted(remaining)}")


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    commands = parser.add_subparsers(dest="command", required=True)
    package = commands.add_parser("verify")
    package.add_argument("--wheel", type=Path, required=True)
    package.add_argument("--output", type=Path, required=True)
    package.add_argument("--platform", choices=PLATFORMS, required=True)
    package.add_argument("--manifest", type=Path, required=True)
    package.add_argument("--raw-wheel", type=Path)
    release = commands.add_parser("verify-release")
    release.add_argument("--artifacts", type=Path, required=True)
    release.add_argument("--tag", required=True)
    release.add_argument("--manifest", type=Path, required=True)
    args = parser.parse_args()
    if args.command == "verify":
        verify_artifact(args.wheel, args.output, args.platform, args.manifest, args.raw_wheel)
    else:
        verify_release(args.artifacts, args.tag, args.manifest)


if __name__ == "__main__":
    main()
