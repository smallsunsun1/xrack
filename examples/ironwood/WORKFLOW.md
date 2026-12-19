# Building and playing an Ironwood project

The game root owns `game.json` and the complete Tiled maps. Its `Studio/`
directory supplies a shared asset catalog, a public scene projection and
`scripts/Hero.xr`. A new project starts with Duskridge, Forest and Training.
All levels use the [authored melee rules](BALANCE.md). The companion scene alone lacks
the game's private keep data.

## Open and run

Run the following from the repository root. Select a new directory when
creating a project, or set `project` to your existing game root.

```sh
bazel build --config=fast-ui //examples/game-editor:editor //examples/ironwood:studio //examples/ironwood:game_host //examples/ironwood:play //examples/ironwood:simulate
bin="$(bazel info --config=fast-ui bazel-bin)"
iw="$bin/examples/ironwood"
editor="$bin/examples/game-editor/editor"
host="$iw/game_host"
project="$HOME/Ironwood.xrgame"
"$iw/studio" --project "$project" --check
"$iw/studio" --project "$project" --level Forest
"$editor" --project "$project" --game-host "$host" --surface trial
"$iw/play" --project "$project" --level Training --4k
"$iw/simulate" --project "$project" --ticks 120
"$iw/studio" --project "$project" --local-duel --check
```

In Training, the Frostcaller and Ranger start by the central bridge.
Press F2 twice to select and center the Frostcaller. Press K, Q and Escape
to learn Frost Ring and return to the command card. Press Q and click the
opposing Frostcaller across the river. F3 twice selects and centers the
Ranger for Entangle. Right-click to move. Press F1 for the Warden and
N to cycle unclaimed outposts. The dashboard shows mining income and supply.
Both spellcasters are optional placements in the Studio palette. Each side
can have at most one of each. Existing projects keep their own level lists.

Edit `Studio/scripts/Hero.xr` to change the low-health tilt threshold.
Reopen the level or reload the linked source in Studio. The visual logic
editor and the runtime read the same XRack component. To compare changes
between builds, use the same level, tick count and orders. A 120-step run
of the starter project should report 300 authored steps. The dual-seat
check also prints the battle digest of each player.

## Editor playback

Static Studio keeps the battle at 20 Hz. At normal speed, the display
clock samples actor transforms between committed steps. Pausing, stepping,
ending a match or selecting a faster simulation speed uses the exact state.
The independent editor prefers Metal on Apple silicon. Its game host uses
the same interpolation model with negotiated presentation requests.
Portable PNG and multiplayer lockstep retain fixed-step updates.

## Record, replay and resume

To save a live project session, select a fresh file name. Recording ends
when the window closes. Replay follows the recorded input. Resume rebuilds
the final state and returns control to the player.

```sh
"$iw/play" --project "$project" --level Training --4k --record "$HOME/Training.iw"
"$iw/play" --replay "$HOME/Training.iw" --4k
"$iw/play" --resume "$HOME/Training.iw" --4k
```

The command-line simulator also records scripted openings.

```sh
"$iw/simulate" --project "$project" --level Training --opening garrison --ticks 120 --record "$HOME/Opening.iw"
"$iw/simulate" --replay "$HOME/Opening.iw"
```

An IW14 project recording contains the resolved level, linked script source,
the asset manifest and its declared inputs. It excludes debugger settings.
The asset budget is 256 MiB and 4,096 files. Use the same Ironwood build
for playback. Replays can contain private project content.

## Check the rendered battlefield

The built-in maps and authored height fields share a [ground material](effects/ground.wgsl).
The [river material](effects/river.wgsl) uses the channel direction and bank
distance carried by the water mesh. Painting water or a bridge rebuilds the
footprint on the next terrain revision. The simulation clock supplies the
wave phase through instance data. Pausing holds both waves and spell particles.

Each visible cast schedules a pair of seeded bursts. The renderer computes
motion and fading on the GPU. The 2,048-candidate budget limits the viewport,
and up to 16 concurrent spells receive bursts. The independent spell meshes
and target overlays remain visible when the particle limit is reached.

```sh
bazel test --config=fast-ui //examples/ironwood:gpu_test //examples/ironwood:interaction_test //examples/ironwood:pack_characters_test
```

## Publish

Supply a trusted local host explicitly. A full export validates every
level, including levels other than the entry point. Output directories
must be new. The bundled executable runs on its build platform.

```sh
"$editor" --project "$project" --game-host "$host" --export "$HOME/Ironwood-build" --bundle
"$HOME/Ironwood-build/xrack-player" --level Forest --check 40
"$HOME/Ironwood-build/xrack-player" --4k
```

To distribute content separately, Cook once and install that version.
After changing the project, build a patch from the previous Cook index.
The patch reads unchanged files from the previous installation.

```sh
"$editor" --project "$project" --game-host "$host" --cook "$HOME/IW-v1"
"$editor" --game-host "$host" --install "$HOME/IW-v1" --export "$HOME/IW-install-v1"
"$editor" --project "$project" --game-host "$host" --previous "$HOME/IW-v1" --cook "$HOME/IW-v2"
"$editor" --game-host "$host" --install "$HOME/IW-v2" --base "$HOME/IW-install-v1" --export "$HOME/IW-install-v2"
"$iw/simulate" --project "$HOME/IW-install-v2" --ticks 120
```

Save a copy in a connected session produces a single-level draft.
Full game export uses the saved levels and linked files on disk. Save or
publish workbench edits before running it. Keep the [asset credits](CREDITS.md)
and license files with redistributed builds. The sample does not perform
platform notarization, signing for distribution or remote patch delivery.
