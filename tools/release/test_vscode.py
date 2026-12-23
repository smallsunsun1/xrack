"""Smoke-test the packaged native VS Code tools."""

import argparse
import json
import os
from pathlib import Path
import subprocess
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


def verify_game_starter(package: Path, directory: Path, suffix: str) -> None:
    with zipfile.ZipFile(package) as archive:
        archive.extractall(
            directory,
            (
                path
                for path in archive.namelist()
                if path.startswith(
                    ("extension/templates/", "extension/share/xrack/ui/")
                )
            ),
        )
    root = directory / "extension"
    templates = root / "templates"
    index = json.loads((templates / "catalog.json").read_text(encoding="utf-8"))
    for item in index["templates"]:
        folder = templates / item["id"]
        files = {
            p.relative_to(folder).as_posix() for p in folder.rglob("*") if p.is_file()
        }
        if files != set(item["files"]) or item["entry"] not in files:
            raise ValueError(f"Incomplete project template {item['id']}")
    compiler = root / "server" / f"xrackc{suffix}"
    catalog = json.loads(
        subprocess.check_output(
            (compiler, "--emit", "widget-catalog", root / "share" / "xrack" / "ui"),
            cwd=directory,
            timeout=60,
        )
    )
    for name, module in {
        "GameMaze": "tile_level.xr",
        "GameWorldCodec": "game_world.xr",
        "GameSpawnSaveCodec": "spawn_bodies.xr",
        "ChunkWorldSaveCodec": "chunk_stream.xr",
        "RaceGhostArchiveCodec": "race_ghost.xr",
        "GameSaveHistory": "checkpoints.xr",
        "GameStateHistory": "checkpoints.xr",
    }.items():
        if catalog.get(name) != module:
            raise ValueError(f"{package}: expected {name} in {module}")
    for game in (
        "switchyard",
        "lane-shift",
        "switchline",
        "passing-bay",
        "prism-link",
        "orbit-yard",
        "twin-run",
        "step-deck",
        "pose-echo",
        "animation-relay",
        "crane-loop",
        "sky-rings",
        "prism-stage",
        "pocket-port",
    ):
        scenario = root / "templates" / game / f"{game}.xrtest"
        env = os.environ.copy()
        env.pop("XRACK_IMPORT_PATH", None)
        result = subprocess.run(
            (compiler, "--emit", "ui-test", scenario),
            cwd=directory,
            env=env,
            capture_output=True,
            text=True,
            timeout=60,
        )
        if result.returncode != 0:
            raise ValueError(
                f"{package}: {game} playthrough failed: {result.stdout}\n{result.stderr}"
            )
        report = json.loads(result.stdout)
        steps = json.loads(scenario.read_text(encoding="utf-8"))["steps"]
        if report["failure"] is not None or report["completed_steps"] != len(steps):
            raise ValueError(f"{package}: incomplete {game} playthrough: {report}")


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
        commands: set[str] = {
            item["command"] for item in extension["contributes"]["commands"]
        }
        assert {
            "xrack.openJointMap",
            "xrack.openAnimationGraph",
            "xrack.openIKTimeline",
            "xrack.openCurveEditor",
            "xrack.openClipSequencer",
            "xrack.openWorldInspector",
        } <= commands
        grammar = json.loads(archive.read("extension/syntaxes/xrack.tmLanguage.json"))
        generated = {
            rule["comment"]: rule["match"]
            for rule in grammar["repository"]["references"]["patterns"]
            if rule.get("comment", "").startswith("XRack generated ")
        }
        for item in ("PageIndicator", "ItemDelegate", "GameClock", "SceneView3D"):
            assert item in generated["XRack generated items"]
        assert "renderstats3d" in generated["XRack generated types"]
        for path in (
            "node_modules/balanced-match/LICENSE.md",
            "node_modules/jsonc-parser/lib/umd/main.js",
            "checkpoint.js",
            "share/xrack/ui/test_case.xr",
            "node_modules/vscode-languageclient/node.js",
            "game-file.js",
            "game-project.js",
            "schemas/xrtest.schema.json",
            "templates/catalog.json",
            "templates/empty/scene.xrscene",
            "templates/arena/arena.xrscene",
            "templates/patrol/scene.xrscene",
            "templates/rust/src/main.rs",
            "templates/python/app.py",
            "templates/mobile/BUILD.bazel",
            "templates/basic/main.xr",
            "templates/switchyard/Cargo.toml",
            "templates/switchyard/src/main.rs",
            "templates/switchyard/switchyard.xrtest",
            "templates/switchyard/ui/dock.xrstage",
            "templates/switchyard/ui/ridge.xrstage",
            "templates/switchyard/ui/switchyard.xr",
            "preview-sdk/crates/xrack-pdf/LICENSE-PDF-ASSETS",
            "preview-sdk/crates/xrack-renderer-wgpu/src/items/LICENSE-X11-RGB",
            "server/licenses/rust-library.html",
            "server/licenses/media/FFmpeg-LGPL-2.1.txt",
            "share/xrack/ui/canvas.xr",
            "share/xrack/ui/remote_image.xr",
            "share/xrack/ui/campaign.xr",
            "share/xrack/ui/animation_timeline.xr",
            "share/xrack/ui/abilities.xr",
            "share/xrack/ui/animation_blend3d.xr",
            "share/xrack/ui/two_bone_ik.xr",
            "share/xrack/ui/foot_plant.xr",
            "share/xrack/ui/biped_gait.xr",
            "share/xrack/ui/animation_graph.xr",
            "share/xrack/ui/attack.xr",
            "share/xrack/ui/attack_chain.xr",
            "share/xrack/ui/audio_mix.xr",
            "share/xrack/ui/audio_zones.xr",
            "share/xrack/ui/camera_sequence.xr",
            "share/xrack/ui/spawn_pool.xr",
            "share/xrack/ui/spawn_bodies.xr",
            "share/xrack/ui/character_motor.xr",
            "share/xrack/ui/animation_action.xr",
            "share/xrack/ui/animation_layer3d.xr",
            "share/xrack/ui/animation_retarget3d.xr",
            "share/xrack/ui/skeleton2d.xr",
            "share/xrack/ui/foot_ik.xr",
            "share/xrack/ui/character_animation.xr",
            "share/xrack/ui/platform_stage_player.xr",
            "share/xrack/ui/platform_stage_objects.xr",
            "share/xrack/ui/split_screen.xr",
            "share/xrack/ui/adaptive_list_detail.xr",
            "share/xrack/ui/physics_grab.xr",
            "share/xrack/ui/race_course.xr",
            "share/xrack/ui/race_driver.xr",
            "share/xrack/ui/race_ghost.xr",
            "share/xrack/ui/vehicle3d.xr",
            "share/xrack/ui/game_circuit.xr",
            "share/xrack/ui/chunk_mesh.xr",
            "share/xrack/ui/chunk_stream.xr",
            "share/xrack/ui/chunk_walker.xr",
            "share/xrack/ui/scene_navigation.xr",
            "share/xrack/ui/platform_navigation.xr",
            "share/xrack/ui/capsule_vault.xr",
            "share/xrack/ui/capsule_stance.xr",
            "share/xrack/ui/ladder_motion.xr",
            "share/xrack/ui/behavior_tree.xr",
            "share/xrack/ui/state_machine.xr",
            "share/xrack/ui/navigation_mesh.xr",
            "share/xrack/ui/navigation_grid.xr",
            "templates/lane-shift/lane-shift.xr",
            "templates/lane-shift/lane-shift.xrtest",
            "templates/switchline/switchline.xr",
            "templates/switchline/switchline.xrtest",
            "templates/passing-bay/passing-bay.xr",
            "templates/passing-bay/passing-bay.xrtest",
            "templates/prism-link/prism-link.xr",
            "templates/prism-link/prism-link.xrtest",
            "templates/orbit-yard/orbit-yard.xr",
            "templates/orbit-yard/orbit-yard.xrtest",
            "templates/animation-relay/animation-relay.xr",
            "templates/animation-relay/animation-relay.xrtest",
            "templates/animation-relay/runner-atlas.png",
            "templates/animation-relay/courier.gltf",
            "templates/animation-relay/animated-panel.glb",
            "templates/animation-relay/motion-courier.gltf",
            "templates/pose-echo/pose-echo.xr",
            "templates/pose-echo/pose-echo.xrtest",
            "templates/pose-echo/amber-fox.gltf",
            "templates/pose-echo/courier.gltf",
            "templates/step-deck/step-deck.xr",
            "templates/step-deck/step-deck.xrtest",
            "templates/step-deck/runner-rig.xr",
            "templates/step-deck/courier.gltf",
            "templates/twin-run/twin-run.xr",
            "templates/twin-run/courier.gltf",
            "templates/twin-run/runner-rig.xr",
            "templates/twin-run/twin-run.xrtest",
            "templates/prism-link/prism-pieces.xr",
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
            "share/xrack/ui/checkpoint_replay.xr",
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
            "share/xrack/ui/room_travel.xr",
            "share/xrack/ui/player_profile.xr",
            "share/xrack/ui/health.xr",
            "share/xrack/ui/hit_reaction.xr",
            "share/xrack/ui/guard.xr",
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
            "visual-editor.js",
            "timeline-panel.js",
            "curve-editor.js",
            "clip-model.js",
            "scene-player.js",
            "world.js",
            "world-model.js",
            "media/world.js",
            "media/world-layout.js",
            "media/world-group.js",
            "media/world-links.js",
            "media/world-colliders.js",
            "media/world-dynamics.js",
            "media/world-joints.js",
            "world-joint-edits.js",
            "media/world-transform.js",
            "media/world.css",
            "templates/pocket-port/pocket-port.xr",
            "templates/pocket-port/pocket-port.xrtest",
            "templates/pocket-port/port-kit.xr",
            "templates/pocket-port/courier.gltf",
            "share/xrack/ui/game_world.xr",
            "clip-editor.js",
            "media/clip-editor.js",
            "media/clip-schedule.js",
            "media/clip-editor.css",
            "templates/prism-stage/prism-stage.xr",
            "templates/prism-stage/prism-stage.xrtest",
            "templates/prism-stage/dance-library.xr",
            "templates/prism-stage/courier.gltf",
            "templates/prism-stage/amber-fox.gltf",
            "share/xrack/ui/animation_clips.xr",
            "curve-model.js",
            "media/curve-editor.js",
            "media/curve-editor.css",
            "templates/sky-rings/sky-rings.xr",
            "templates/sky-rings/sky-rings.xrtest",
            "templates/sky-rings/courier.gltf",
            "share/xrack/ui/property_animation.xr",
            "ik-model.js",
            "ik-timeline.js",
            "media/ik-timeline.css",
            "media/ik-timeline.js",
            "templates/crane-loop/ik-arm.gltf",
            "templates/crane-loop/crane-loop.xr",
            "templates/crane-loop/crane-loop.xrtest",
            "share/xrack/ui/ik_track.xr",
            "literal-edits.js",
            "animation-graph.js",
            "animation-graph-model.js",
            "media/animation-graph.js",
            "media/animation-graph.css",
            "joint-map.js",
            "joint-map-model.js",
            "media/joint-map.css",
            "media/joint-map.js",
            "media/preview-client.js",
            "media/preview-simulation.js",
            "media/stage-grid.js",
            "media/stage-grid.css",
            "share/xrack/ui/status_effects.xr",
            "share/xrack/ui/tile_level.xr",
            "share/xrack/ui/tile_stage.xr",
            "share/xrack/ui/tile_world3d.xr",
            "syntaxes/xrack-stage.tmLanguage.json",
            "syntaxes/xrack.tmLanguage.json",
            "share/xrack/ui/trigger_events.xr",
            "share/xrack/ui/trigger_zone.xr",
            "share/xrack/ui/breakable.xr",
            "share/xrack/ui/radial_pulse.xr",
            "share/xrack/ui/game_time.xr",
            "share/xrack/ui/game_scheduler.xr",
            "share/xrack/ui/physics_motion.xr",
            "share/xrack/ui/route_motion.xr",
            "share/xrack/ui/game_transit.xr",
            "share/xrack/ui/group_camera.xr",
            "share/xrack/ui/game_selection.xr",
            "share/xrack/ui/formation.xr",
            "share/xrack/ui/unit_orders.xr",
            "share/xrack/ui/grid_traffic.xr",
            "share/xrack/ui/cooperative_grid.xr",
            "share/xrack/ui/cooperative_motion.xr",
            "share/xrack/ui/cooperative_navigation.xr",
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
        verify_game_starter(package, Path(temporary), suffix)


if __name__ == "__main__":
    main()
