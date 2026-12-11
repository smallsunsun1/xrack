"""Smoke-test the packaged native VS Code tools."""

import argparse
import json
import os
from pathlib import Path
import tempfile
import xml.etree.ElementTree as ET
import zipfile

from python.runfiles import runfiles

from package_vscode import smoke_test, verify_vsix


def runfile(files: runfiles.Runfiles, name: str) -> Path:
    path = files.Rlocation(name)
    if not path:
        raise ValueError(f"Missing Bazel input {name}")
    return Path(path).absolute()


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("package")
    parser.add_argument("sample")
    args = parser.parse_args()
    files = runfiles.Create()
    if files is None:
        raise ValueError("Missing Bazel runfiles")
    package = runfile(files, args.package)
    with zipfile.ZipFile(package) as archive:
        extension = json.loads(archive.read("extension/package.json"))
        for path in (
            "node_modules/balanced-match/LICENSE.md",
            "node_modules/vscode-languageclient/node.js",
            "game-file.js",
            "preview-sdk/crates/xrack-pdf/LICENSE-PDF-ASSETS",
            "preview-sdk/crates/xrack-renderer-wgpu/src/items/LICENSE-X11-RGB",
            "server/licenses/rust-library.html",
            "server/licenses/media/FFmpeg-LGPL-2.1.txt",
            "share/xrack/ui/canvas.xr",
            "share/xrack/ui/remote_image.xr",
            "share/xrack/ui/campaign.xr",
            "share/xrack/ui/animation_timeline.xr",
            "share/xrack/ui/abilities.xr",
            "share/xrack/ui/animation_graph.xr",
            "share/xrack/ui/attack.xr",
            "share/xrack/ui/audio_mix.xr",
            "share/xrack/ui/audio_zones.xr",
            "share/xrack/ui/camera_sequence.xr",
            "share/xrack/ui/spawn_pool.xr",
            "share/xrack/ui/platform_stage_player.xr",
            "share/xrack/ui/platform_stage_objects.xr",
            "share/xrack/ui/split_screen.xr",
            "share/xrack/ui/game_maze.xr",
            "share/xrack/ui/physics_grab.xr",
            "share/xrack/ui/game_circuit.xr",
            "share/xrack/ui/chunk_mesh.xr",
            "share/xrack/ui/chunk_save.xr",
            "share/xrack/ui/chunk_stream.xr",
            "share/xrack/ui/chunk_walker.xr",
            "share/xrack/ui/scene_navigation.xr",
            "share/xrack/ui/platform_navigation.xr",
            "share/xrack/ui/capsule_vault.xr",
            "share/xrack/ui/capsule_stance.xr",
            "share/xrack/ui/ladder_motion.xr",
            "share/xrack/ui/behavior_tree.xr",
            "share/xrack/ui/navigation_mesh.xr",
            "share/xrack/ui/navigation_jump.xr",
            "share/xrack/ui/navigation_character.xr",
            "share/xrack/ui/navigation_navigator.xr",
            "share/xrack/ui/navigation_terrain.xr",
            "share/xrack/ui/build_grid.xr",
            "share/xrack/ui/buoyancy.xr",
            "share/xrack/ui/game2d.xr",
            "share/xrack/ui/game_controls.xr",
            "share/xrack/ui/checkpoints.xr",
            "share/xrack/ui/command_replay.xr",
            "share/xrack/ui/replay_archive.xr",
            "share/xrack/ui/replay_audit.xr",
            "share/xrack/ui/crafting.xr",
            "share/xrack/ui/crowd_motion.xr",
            "share/xrack/ui/dialogue.xr",
            "share/xrack/ui/encounter.xr",
            "share/xrack/ui/equipment.xr",
            "share/xrack/ui/game3d.xr",
            "share/xrack/ui/game_loot.xr",
            "share/xrack/ui/game_random.xr",
            "share/xrack/ui/game_save.xr",
            "share/xrack/ui/grapple.xr",
            "share/xrack/ui/force_fields.xr",
            "share/xrack/ui/physics_portal.xr",
            "share/xrack/ui/game_run.xr",
            "share/xrack/ui/scene_transition.xr",
            "share/xrack/ui/player_profile.xr",
            "share/xrack/ui/health.xr",
            "share/xrack/ui/hearing.xr",
            "share/xrack/ui/impact_events.xr",
            "share/xrack/ui/input_commands.xr",
            "share/xrack/ui/interaction.xr",
            "share/xrack/ui/inventory.xr",
            "share/xrack/ui/objectives.xr",
            "share/xrack/ui/projectiles.xr",
            "share/xrack/ui/replay.xr",
            "share/xrack/ui/stage_encounter.xr",
            "share/xrack/ui/stage_objects.xr",
            "share/xrack/ui/stage_navigation.xr",
            "share/xrack/ui/stage_campaign.xr",
            "share/xrack/ui/stage_player.xr",
            "tiled-stage.js",
            "tiled-import.js",
            "stage-grid.js",
            "media/stage-grid.js",
            "media/stage-grid.css",
            "share/xrack/ui/status_effects.xr",
            "share/xrack/ui/tile_level.xr",
            "share/xrack/ui/tile_stage.xr",
            "share/xrack/ui/tile_world3d.xr",
            "syntaxes/xrack-stage.tmLanguage.json",
            "share/xrack/ui/trigger_events.xr",
            "share/xrack/ui/trigger_zone.xr",
            "share/xrack/ui/breakable.xr",
            "share/xrack/ui/radial_pulse.xr",
            "share/xrack/ui/game_time.xr",
            "share/xrack/ui/route_motion.xr",
            "share/xrack/ui/game_transit.xr",
            "share/xrack/ui/group_camera.xr",
            "share/xrack/ui/game_selection.xr",
            "share/xrack/ui/formation.xr",
            "share/xrack/ui/unit_orders.xr",
            "share/xrack/ui/grid_traffic.xr",
            "share/xrack/ui/game_history.xr",
            "share/xrack/ui/game_turns.xr",
            "share/xrack/ui/grid_route.xr",
            "share/xrack/ui/grid_targeting.xr",
            "share/xrack/ui/grid_board3d.xr",
            "share/xrack/ui/grid_terrain.xr",
            "share/xrack/ui/grid_turn_planner.xr",
            "share/xrack/ui/grid_turn_stage.xr",
            "share/xrack/ui/grid_turn_game.xr",
            "share/xrack/ui/tile_exploration.xr",
            "share/xrack/ui/turret.xr",
        ):
            if archive.getinfo("extension/" + path).file_size == 0:
                raise ValueError(f"empty VSIX entry: {path}")
        identity = ET.fromstring(archive.read("extension.vsixmanifest")).find(
            "{*}Metadata/{*}Identity"
        )
        if identity is None:
            raise ValueError("VSIX identity missing")
        platform = identity.attrib["TargetPlatform"]
    verify_vsix(package, extension, platform)
    with tempfile.TemporaryDirectory(dir=os.environ.get("TEST_TMPDIR")) as temporary:
        suffix = ".exe" if platform.startswith("win32-") else ""
        smoke_test(package, Path(temporary), suffix, runfile(files, args.sample))


if __name__ == "__main__":
    main()
