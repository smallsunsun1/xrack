# Ironwood

[Project workflow and publishing](WORKFLOW.md) · [Melee tuning and references](BALANCE.md)

## Independent player

Build `//examples/ironwood:game_host` and connect it to the unmodified generic
`//examples/game-editor:editor` executable. Try the
[linked project](samples/linked-project/game.json). The
[process protocol](../../crates/xrack-game-editor/IPC.md) describes the command
line, feature negotiation and read-only behavior. A scene session starts
paused. Pick an object in **Scene**, choose **Center**, then drag a selected
point or paint terrain. The west bank determines the mirrored east bank.
The game checks fixed anchors, required actors, footprints and navigation
before accepting a draft. Switch to **Live** for entity debugging.
Pause the simulation,
select a unit and press **Inspect pick**. Try `Status.stun` at 50 ticks,
then step once to see 49. Inspect `Actor` on the keep to observe the
`recruited` signal when training finishes. The scene and `IronwoodRules` edits
affect exported copies. Live changes are temporary. For in-process development
with dual views and game-specific tools, use the static target below.

**Workbench** opens the full Studio authoring surface for a
single draft. It uses the mirrored placement layout and the game palette.
Studio's Play and debugger preview standard XRack components. The standalone
battle still uses Ironwood's Rust simulation and embedded art. Apply validates
the game layout and preserves the keep rules. **Save a copy** then includes a
portable asset project in `Studio/`. Choose **Local duel** to test the map
with two separate game processes running Ironwood's lockstep socket protocol.
The original player stays paused during the session.

### Run the current Studio draft

Open **Workbench**, select the hero, click **Blueprint**
and attach a script. Choose **Run in game** to test before saving. A
breakpoint reports the real actor ID, source location, arguments and
locals. Use **Edit trial** to patch an existing script while
paused. **Stop** restores the previous battle and returns to Studio.

The [shared simulation runtime](../../crates/xrack-game-editor/README.md)
advances at 50 Hz alongside Ironwood's 20 Hz battle. It maps authored
movement, collision radius, scale, orientation, mesh, material and
animation to units by their original placement IDs. The simulator reads
western unit health. The mirrored unit receives the same authored output.
Terrain landmarks without a corresponding unit have no unit binding.
Native orders, combat and the dedicated multiplayer seats remain under
Ironwood's own simulation. To launch a connected draft directly, add
`--surface trial` to the editor command.

### Live changes and paired simulation

IPC 2 supports an `actor` class for independent scene objects. **Update trial**
accepts compatible live layout, model, material, animation and physics edits.
Required units, objectives and battle rules remain constrained by the game.
The two local network players also run the same authored simulation and
compare their ticks and pose digests. Recording and selective writeback
are covered in [the IPC 2 protocol](../../crates/xrack-game-editor/IPC.md#live-simulation).

To compare script reload requests on one build, run the following commands
from the repository root.

```sh
bazel build --config=fast-ui //examples/ironwood:game_host
python3 examples/ironwood/bench_reload.py "$(bazel info bazel-bin)/examples/ironwood/game_host"
```

The benchmark edits a bound actor while holding the simulation tick fixed.
It uses the three hero GLBs as declared inputs and verifies the resulting
scale on every request. It measures the IPC request and acknowledged
response, including uploads when required. Process startup, preparing the
editor draft, compiling the Rust host and painting a new frame are outside
the measured interval. Each session discards two warm-ups and reports
median and nearest-rank P95 for full uploads and asset reuse under IPC 2.

## Author a melee match in XRack Studio

Open a project or a single map. A new project folder receives a data-only
`game.json` and two validated maps. A missing `--map-file` creates one map.

```sh
bazel run --config=fast-ui //examples/ironwood:studio -- --project "$HOME/Duskridge.xrgame"
bazel run --config=fast-ui //examples/ironwood:studio -- --project "$HOME/Duskridge.xrgame" --level Forest
bazel run --config=fast-ui //examples/ironwood:studio -- --map-file "$HOME/Duskridge.tmj"
bazel run --config=fast-ui //examples/ironwood:studio_live -- --map-file "$HOME/Duskridge.tmj"
```

The editor selects the keep and opens **IronwoodRules**. The central viewport
uses the same Ironwood component, terrain, meshes and battle renderer as the
standalone player. Editing reveals both banks. Click a unit to select it, drag
to move it, right-drag to pan, and scroll to zoom. The game palette places
resources or moves unique starting actors. **Map** opens the schematic view.
**Terrain**, **Skills** and **Missions** edit the active Studio draft. Changes go
through the document's undo history. Save with Ctrl / Cmd S.

| Control | What happens |
| --- | --- |
| HUD | Show or hide the in-game overlay. The live target watches compatible edits to the game .xr file. |
| Play / F5 | Start a fresh embedded match from the current draft, including unsaved edits. Click a game control to focus the player. |
| Simulate / Inspect | Run the world under editor controls. Click a unit to inspect it. Use Play to take control of the same session. |
| Pause / F6, Step / F10 | Pause or advance one 50 ms tick. Speed changes the number of steps per editor clock event. |
| Runtime inspector | Adjust live health or resources. When paused, apply an authored unit's position or the viewed side's stockpile to the draft. Each apply is undoable. |
| Stop / Shift F5 | Release both players, discard remaining transient changes and restore the editing camera. |
| Standalone | Open the draft in a separate process with an anonymous snapshot handle. |
| Split view | Show both seats in one world, with independent vision and selection. Switch the active seat by clicking the other view. |
| Local duel | Start two real TCP clients on a loopback-only port with the authored map. Close both windows to finish. |
| Profiler | Inspect ECS system time and scene draw calls. GPU time requires a complete hardware sample. Update and peak measure the CPU simulation and UI update batch, excluding presentation. |

Playtests use seed 1 and a normal AI unless a second local player joins the
duel. Editing writes only the western bank. The runtime rotates it for the
east. Save and play validate the fixed keep, mirrored footprints and routes.

```sh
bazel run --config=fast-ui //examples/ironwood:studio -- --project "$HOME/Duskridge.xrgame" --check
bazel run --config=fast-ui //examples/ironwood:studio -- --project "$HOME/Duskridge.xrgame" --local-duel --check
```

The first check mounts the embedded player, steps it, stops and verifies a
standalone launch. The second runs 120 lockstep frames on two processes and
reports their final digests.

| Inspector setting | New map | Effect |
| --- | ---: | --- |
| Starting gold / lumber | 500 / 150 | Both teams receive the same stockpile. |
| Starting XP | 0 | Applies to starting and newly recruited heroes. |
| Experience % | 100 | Scales experience after sharing and creep penalties. |
| Mana cost % / Cooldown % | 100 / 100 | Scales the per-spell settings authored in Studio. Melee costs are capped at the 300-point hero mana pool. |
| First attack (s) | 105 | Earliest normal AI march. Difficulty scales this delay. Scouting and defense remain active. |
| Hero damage taken % | 80 | Scales direct weapon damage to heroes after armor. Spells and soldiers are unaffected. |

A map without this component keeps the legacy economy, progression and combat.
Use the same build for recording and playback. [Project recordings](WORKFLOW.md#record-replay-and-resume)
include the scene, resolved XRack actor sources and declared asset inputs.
The application chooses the native host. Use the Ironwood Studio target
or select the Ironwood host with the standalone editor for these maps.

The [classic hero guide](https://classic.battle.net/war3/basics/heroes.shtml)
informed the ten experience thresholds, skill gates, creep falloff, hero kill
rewards and solo higher-tier bonus. The Ironwood roster, economy, unit tiers,
seven-unit sharing radius, damage modifiers and pacing are game-specific.
An allied hero within range shares the award with other living heroes nearby.
If none is nearby, the award is shared across living heroes on that side.
Creeps stop awarding XP at level five. The ultimate becomes available at six.
This is an original ruleset, without a claim of parity with a live patch.

For a headless check, append `--check` to the Studio command. Use
`bazel test --config=fast-ui //examples/ironwood:studio_test //examples/ironwood:simulation_test`
to verify editor fields, draft isolation, undo/redo, invalid maps, symmetry and replays.
The original [art and provenance](CREDITS.md) cover the portrait and ability
atlas, hero models and combat effects.

## Standard skirmish

In this 1-on-1 skirmish, you start at the western keep and the AI starts at the eastern keep. Destroy the opposing keep to win. Choose a battlefield and opponent in the lobby and press Enter. During play, open **Match** at the top right. Escape returns to the current match. Only starting a new match resets the battlefield.

- **Three Bridges** has an open central route. **Mistpine Trail** keeps the rivers and high ground but adds forests that block sight and movement. Cut trees to open a path.
- **Passive** defenders retaliate without developing the base. **Easy**, **Normal** and **Hard** change decision frequency, gathering targets and attack conditions. Both sides start with 185 gold, 145 wood, 6/9 population, a keep, a watchtower, two workers, two Iron Guards, an Astromancer and a Warden. Both keeps have 600 health and use the same barracks, training, research, revival and population rules.
- Skip the lobby with `--map ford|forest` and `--bot passive|easy|normal|hard`. Spectating, an explicit seed or a replay also bypasses the lobby. The default is Three Bridges with Normal AI.

```sh
bazel run --config=fast-ui //examples/ironwood:play_live
bazel run --config=fast-ui //examples/ironwood:play
bazel run //examples/ironwood:play -- --4k
```

The first build will download a model and texture package of approximately 17.5 MiB from [Ironwood v1](https://github.com/smallsunsun1/xrack-assets/releases/tag/ironwood-v1). Bazel performs SHA-256 verification and caches the files. AOT and automated testing use a fixed version. `play_live` will move missing resources to the local `assets/`. When using the editor preview or interpreter separately, `bazel run //examples/ironwood:prepare_assets` is executed first. If there are conflicts between local binary contents, the process will be stopped and a prompt will appear to allow for modifications. For more details, see [Resource updates and offline builds](../../tools/example_assets/README.md).

- **Adjust the interface**. Leave the game running after the first command and save [ironwood.xr](ironwood.xr). Changes to layout, colors, text or referenced SVGs trigger a reload. Compatible edits preserve the Rust match, loaded assets and action connections. Invalid input or incompatible interfaces leave the previous UI running.
- **Verify AOT**. The second command uses the compiled interface. Models and shared textures are compiled separately into `ironwood_ui_meshes`. When only the title or layout is changed, Bazel can reuse the entire model library. After modifying the Rust logic or the external interfaces of components, run the corresponding commands again.
- **Measure the frame rate and release it**: The third command uses the default optimization level. `--config=fast-ui` only reduces the compilation optimization level of the generated UI and model libraries.

The ordinary window uses a 1280 × 720 logical pixels. `--4k` will request full screen and use a 3840 × 2160 battlefield rendering texture. The actual display depends on the screen resolution and zoom level. The full game session is run by the Rust host. A single preview of.xr will only show the interface.

### Window frame rates and input

Local matches use 20 Hz for analog advancement, with the frame displayed as an interpolation between the previous and current analog pose. Movements and animations therefore lag by at most one analog step. Commands, selection states, cooldowns, and damage are still based on the current game state. New entities, teleportation, steps, and model switching directly use the current pose. `--fixed-poses` can disable interpolation. Networking, watching matches, and video playback follow their respective clocks.

- `--queue-depth 2` is the default value. The GPU can process up to two pending submissions in parallel. When the queue is full, the native event loop continues to accept inputs. `--queue-depth 1` can be used to measure the effect of reducing the queue size.
- `--fps 0` uses the frame rate allowed by the monitor, while `--fps 60` sets an upper limit on the animation's frame rate. Input requests can still trigger a refresh. On supported macOS Metal layers, 60 Hz and its integer multiples also follow the shortest display time constraint, reducing the likelihood of missing refresh opportunities after short frames. The timing for GPU completion is separate from the timing for actual rendering.
- In `--window-bench 14`, the fixed-seed match is started through the native window. Movements are commanded from the minimap. Step 134 involves switching the hero camera. After 14 seconds of simulation time, the process ends. By default, a 4K battlefield is requested within the window. With `--4k`, an full-screen request is made. The parameter range for `--window-bench` is 8 to 120 seconds. Do not pause the match during testing.

The following command collects real Metal rendering times on macOS. Build first, then collect the results to avoid interference from concurrent builds. Use a new directory if there are duplicates.

```sh
bazel build //examples/ironwood:play
recording=$(mktemp -d)
XRACK_FRAME_PROFILE_DIR="$recording" "$(bazel info bazel-bin)/examples/ironwood/play" --window-bench 14 --4k
python3 tools/profiling/window_presentations.py --warmup 3 --seconds 9 "$recording"
```

Use `raster` to confirm the actual pixel size and MSAA sampling rate of the report. Use `surface` to confirm the final rendered surface. Warm-up for three seconds after the first submission, and then take nine consecutive seconds. During the test input, press the direction keys during these nine seconds. The event timer starts from the moment the window receives events such as keyboard input, until the corresponding Metal drawable is rendered. It cannot overlap with the physical device's latency. The tool will report a missing feedback if there is no actual rendering.

### Native window measurements on 2026-12-17

Apple M1 Max, with a 24-core GPU, has a built-in screen with a maximum refresh rate of 120 Hz. This historical measurement used a build without the XRG compiler. The battlefield rendering texture is 3840 × 2160, with 4× MSAA, ambient occlusion, and PCF16 features retained. The window's display resolution is 2560 × 1440, and the full screen resolution is 3456 × 2168. No external 4K monitors were tested. The opaque panels at the top and bottom of the window cover part of the battlefield, and the renderer reduces the color rendering and AO calculations for the hidden areas through clipping. The full depth is still available for neighborhood sampling.

| Scene | Number of wheels | The actual FPS value displayed | Interval: P95 | Interval: P99 |
| --- | ---: | ---: | ---: | ---: |
| Window, default | 3 | 78.81 | 20.83 ms | 25.00 ms |
| Full screen, default | 3 | 79.37 | 20.83 ms | 25.00 ms |
| Window, with a limit of 60 FPS | 2 | 59.85 | 16.67 ms | 16.67 ms |
| Full screen, with a limit of 60 FPSs | 2 | 60.00 | 16.67 ms | 16.67 ms |

Report the median of run-average FPS values and pool the frame intervals within each group for percentile calculations. The longest capped full-screen interval was 20.83 ms. Uncapped full-screen runs ranged from 75.55 to 79.41 FPS. A separate process sent left and right arrow press and release events to the test application only. In the default full-screen group, 143 input samples yielded event-to-presentation P50, P95 and P99 values of 32.89, 40.51 and 47.27 ms. The corresponding values for 142 capped samples were 41.20, 45.84 and 59.20 ms. During input the median frame rate was 59.68 FPS with a P99 interval of 25.00 ms. Each round used three seconds of warm-up and nine consecutive seconds of sampling. Rounds that overlapped builds or tests were repeated. One full-screen run lost presentation callbacks early, matching only 277 of 629 frames. It was excluded and repeated.


## Getting started

### Renderer groups on 2026-12-17

The same Apple M1 Max was used, with the 14-second fixed-seed window replay. The internal texture resolution is 3840 × 2160, with 4× MSAA, ambient occlusion, 2048 directional light shadows, PCF16, and a two-frame queue. This time, the system lock screen did not provide a complete display of the timestamp. Even when the full screen was requested, the window surface in the running record still had a resolution of 2560 × 1440. The statistics below represent the rate at which the window was submitted, and cannot be directly compared with the actual FPS when the screen was unlocked before.

| Range of Comparison | Baseline submission frequency in Hz | Candidate submission rate in Hz | Baseline P99 ms | Candidate P99 ms |
| --- | ---: | ---: | ---: | ---: |
| 237a5c22 The renderer and changes such as joining clusters in the streaming environment | 84.41 | 84.54 | 24.83 | 23.94 |
| Current checkout with a simplified HDR output path | 84.29 | 85.09 | 24.18 | 23.85 |
| The same-time workspace and versions with increased shared depth, receiver points, and skinning support | 84.31 | 85.14 | 24.47 | 23.89 |
| 237a5c22 Renderer and this round's final version | 84.34 | 85.01 | 24.83 | 23.34 |

The first three groups each have two rounds, and the last group has four rounds. The rounds are arranged in an alternating order. The last round is detected by the backend compiler, and it is retained separately for additional testing. Each round starts with a warm-up of three seconds, followed by a sampling period of nine seconds. The frequency is calculated as the arithmetic average of each round. The P99 is calculated by combining the frame intervals of frames from the same version within the same group. The baseline is updated using the Bazel package path to only replace the renderer's source code. The input, battlefield, and quality of the game remain consistent. The final version shows a frequency increase of approximately 0.79%. The sample size is not sufficient to prove the stable gain across different devices or maps.

The runtime view plan reports `world` as `false`. The example uses ordinary `SceneView3D` with no virtual geometry batches. The change affects same-size opaque HDR output without tone mapping. It keeps the linear HDR intermediate texture and MSAA while bypassing general color grading and resampling during final sRGB output. Transparency, dynamic grading and postprocessing still use their general paths. All five builds produced byte-identical offscreen 4K RGBA values for 14 frames around the two hero camera cuts.

In the final version, two of the four frames had submission intervals of 66.89 and 68.47 ms, respectively, occurring at approximately 7.34 seconds. The time taken for the 636th frame in the second round was 54.67 ms, with the previous frame taking 3.05 ms. The surface acquisition times were 0.062 ms and 0.045 ms, respectively. There was also a similar pause during the independent GPU marking process. Resource upload occurred at step 147 in the replay, but the causal relationship between these two events is still unclear.

To distinguish between command submission and GPU completion, use `--gpu-timing` in macOS. It is only used for `--window-bench`, with the Metal tag and diagnostic logs enabled by default. The completion time interval represents the GPU completion rate and cannot be considered as the time taken by a single frame shader. The offscreen replay is collected separately for stage timing.

```sh
export CARGO_BAZEL_ISOLATED=false
bazel build //examples/ironwood:play //examples/ironwood:frame_bench
bin="$(bazel info bazel-bin)/examples/ironwood"
recording="$(mktemp -d)"
XRACK_FRAME_PROFILE_DIR="$recording" "$bin/play" --window-bench 14 --gpu-timing 2>"$recording/metal.log"
XRACK_XRG_DUMP=1 "$bin/frame_bench" --uhd --profile --skip 102 --warmup 18 --frames 68 >"$recording/probe.csv" 2>"$recording/probe.log"
```

### Unified geometry and preloading for combat

In the battlefield, use `preload-meshes` to warm-up the characters, buildings, and map points at the beginning of the game. The first ten meshes cover regular combat areas, while the following seven cover sources of water, sentries, beacons, caravans, blacksmiths' shops, residential buildings, and barracks. Steps 145 and 147 originally involved 10 mesh uploads, 604,152 bytes of vertex data, 2 scene image uploads, and 20 layers of material textures. After the warm-up, all these counts were zero. The 14 frames of offscreen playback before and after the switch between cameras in steps 134 and 183 retained the same 4K RGBA output.

The native material is used for ordinary meshes. For larger qualified models, [Shared GPU triangle filtering](../../docs/engine-production.md#sharing-the-main-color-pipeline-between-ordinary-models-and-streamed-geometry) is automatically applied. `frame_bench --triangles auto`, `--triangles hardware`, and `--triangles hybrid` can be used to check automatic selection, original hardware path, and forced candidates. The existing 4× MSAA setting is retained. When using `--profile`, the columns in the standard error for `triangles` row include the simulation step, number of new filterings, number of reuse times, number of batches passed through the shared path, and the number of pre-loaded meshes.

The optional geometric calibration involves two filtering thresholds: direct rendering and 1,024 groups and 128 groups. Manual specification of `hardware`, `hybrid`, or the `tune` mode with XRG will be rejected. The median GPU and the last selected value for each group of calibrations can be viewed using the following commands.

```sh
bazel build //examples/ironwood:frame_bench
XRACK_TRIANGLE_TRACE=1 "$(bazel info bazel-bin)/examples/ironwood/frame_bench" --uhd --skip 101 --warmup 24 --frames 200 --calibrate-triangles
```

`threshold=4294967295` indicates that this group is directly rendered. If a candidate does not have a corresponding model, it will be skipped. The middle column is marked as 0. `saved_source_bytes` represents the cumulative number of buffer bytes for redundant geometric sources that were omitted. The viewport GPU time does not include host simulation and window rendering.

```sh
bazel build //examples/ironwood:frame_bench
bench="$(bazel info bazel-bin)/examples/ironwood/frame_bench"
out="$(mktemp -d)"
for strategy in auto hardware hybrid
do
  "$bench" --uhd --triangles "$strategy" --skip 102 --warmup 18 --frames 68 --profile >"$out/$strategy.csv" 2>"$out/$strategy.log"
  "$bench" --uhd --triangles "$strategy" --skip 101 --warmup 24 --frames 100 --queue-depth 2
done
```

In the 86-frame diagnosis, the automatic policy was used for 86 batches via shared paths. Out of these, 83 cases directly reused existing indexes, requiring only three re-screenings. When forced to use, there were 3,844 valid batches, of which 2,666 required recalculation. The average throughput for automatic, hardware-based, and forced candidates was 77.37, 77.24, and 67.79 frames per second, respectively. The additional work for small meshes offsets the benefits of visibility filtering. The optional [MLIR calibration](../../mlir/docs/FrameProfile.md#check-gpu-feedback-in-ironwood) will run separately.

#### Native window comparison on one machine

This group uses the Ironwood build saved before this round of modifications as the baseline. Each version has 4 rounds, with alternating runs in two opposite sequences. Each round lasts for 14 seconds, with a warm-up of 3 seconds followed by analysis for 9 seconds. For Apple M1 Max, Metal, 3840 × 2160 battlefield, and 2560 × 1440 window surfaces, 4× MSAA, ambient occlusion, and PCF16 are retained. There is no full screen presentation during the lock screen period. Only the submission intervals are counted in the table.

| version | Average submission rate in Hz | P95 ms | P99 ms | The maximum length of all samples in milliseconds | Peak value within 7.20–7.50 seconds, in milliseconds |
| --- | ---: | ---: | ---: | ---: | ---: |
| Baseline for the same interval | 85.24 | 18.16 | 23.61 | 31.72 | 30.18 |
| Automatic policy management and index reuse | 85.56 | 17.55 | 22.75 | 30.04 | 29.94 |

The average submission frequency changes by approximately 0.37%. When the independent collection completion marker is reached, the GPU completion frequency is 85.45 Hz. In the early baseline A1, a peak of 70.73 ms occurred at frame 636, with the previous frame being 11.82 ms. The final version of the four-round combat sample did not reproduce this peak, and the baseline also did not reproduce it. Preloading indeed eliminated the mesh and image uploads related to the simulation steps. It is still not possible to assert that long frames have been completely resolved. After excluding the initial rendering, the median rendering time per round in the first 59 frames increased from 4.59 ms to 9.11 ms.

In the final version of C6, at frame 567, there is a transition between hero shots, with an interval of 30.04 milliseconds. Of this time, 13.51 milliseconds is spent on preparation, 0.07 milliseconds for acquiring the surface, and 10.67 milliseconds for rendering. At frame 566, the respective times are 12.28, 3.06, 0.07, and 3.50 milliseconds. Subsequently, the UI layout during camera transitions and the preparation time for the first visible objects should be tracked separately.

#### Results after reusing native buffers

On the same M1 Max, another version of the pre-loaded and reusable index program was used for comparison. The same window settings were applied, and rounds that overlapped with the compilation tasks were excluded. Two rounds were reserved for each version. The average submission rates for the previous version and the version that directly read vertex and index data were 85.51 and 85.34 Hz, respectively. The P99 values were 22.60 and 23.00 ms. The new version had a completion rate of 85.14 Hz when measured with the Metal marker. Without any valid display feedback, it cannot be concluded that a stable frame rate has been achieved.

In the 86-frame diagnosis, the default policy eliminates 2,887,680 bytes of duplicate source data, and still only re-screening is performed 3 times. The double-buffering offscreen throughput is 76.99 for the previous version, 77.17 for the new version, 76.50 for online calibration, 77.11 for direct rendering, and 68.20 frames per second for forced filtering. The new version defaults to four rounds, with the remaining rounds also being re-screened. No reliable improvement in frame rate was observed in the current samples, and the fixed threshold is retained by default. Optional MLIR calibration can be performed separately, and the same Joint scheme is used in the next process. The six configurations show consistency in the RGBA summary of 14 frames within a two-switch interval.

In the 563rd to 564th frames of the new version of the replay, the interval increased from 11.51 ms to 30.14 ms. The preparation time increased from 2.85 ms to 13.41 ms, and the rendering time increased from 3.26 ms to 10.40 ms. The acquisition time was approximately 0.05 ms. The preparation time for the 565th frame dropped to 2.55 ms. When positioning longer frames, it is necessary to check the scene preparation and rendering during the camera switch.

#### Incremental tile and instance updates

The ordinary player window uses tile coordinates, LOD, and grid sequence as stable keys for scene decoration. These keys are reset when loading another terrain. The real-time editing interface retains snapshots of the same values. When the number of instances changes, the renderer can continue to use buffers that have sufficient capacity and have not been referenced by other rendering operations in this frame. There is no need to overwrite the trailing part when shortening the read-only prefix. It will be explicitly written when it grows back.

In the `stage` row of `frame_bench --profile`, the following items are listed in order of importance: input and rendering time (in nanoseconds), number of mesh uploads, vertex bytes, instance bytes, number of material mip layers, number of scene image uploads, number of color compression uploads, number of viewport cache allocations, and temporary pool cache and bytes in transit. When switching between cameras during the re-test, steps 133, 134, 136, 183, and 185 are all checked. For native windows, `--window-bench 8` is used to retain the camera switching position within the short-term binding and layout records. The longer `--window-bench 14` is used for statistics on steady-state submission intervals.

Compare the incremental updates and the warm-up of additional resources on the same machine. The previous version already included the warm-up for the first ten meshes. M1 Max, Metal, 4K raster, 4× MSAA, with a window size of 2560 × 1440. Each round of operation involves the window running in the order of previous version, this version, this version, previous version. The statistics for each round cover the 3rd to 12th seconds, with a screenless queue depth of 2. After 24 frames of warm-up in each round, continuous timing is performed for 100 frames.

| version | Window submission rate in Hz | P99 ms | Mean value of peak values of the cut-off mirror: ms | Complete outside the screen, in Hz |
| --- | ---: | ---: | ---: | ---: |
| Previous version | 85.32 | 23.38 | 30.51 | 77.34 |
| Incremental updates and additional warm-up | 85.46 | 22.50 | 29.87 | 76.74 |
| Optional MLIR automatic dispatch | Not measured | Not measured | Not measured | 76.99 |

The longest submission interval from 6.32 to 6.68 seconds per frame was taken, and then the average was calculated. The frequency of completion for the new GPU with independent Metal markers is 85.34 Hz. No available presentation timestamps were returned by the system. The 4K RGBA summaries of 14 frames each near the two cuts for the four configurations (including fixed combined dispatch) were consistent. In the independent diagnosis, the total mesh upload from step 136 to step 185 decreased from 504,840 bytes to zero, indicating that pre-prepared settings still result in initial setup overhead. The change in throughput was minimal, so it is not possible to determine which path is generally faster.

The 8-second replay shows that the intervals between frames 563, 564, and 565 are 11.46, 29.12, and 6.21 milliseconds respectively. The number of times the binding evaluation was performed is 517, 4,390, and 517 respectively. There are two layout changes in frame 564, with the preparation and rendering times being 12.97 and 10.22 milliseconds respectively. The additional warm-up for the common shape comparison did not reduce the peak value of the cut-off effect. This approach was not used. It is still necessary to check the input publishing, binding re-evaluation, and layout reuse within the same simulation step.

#### Incremental update results

In subsequent versions, additional fields will be added for unit type dependency in regular record duplicates. For HUD duplicates with transformations, local layouts will be reused. Character interpolation will directly use the remaining proportion of the fixed step, and animation callbacks will still be distributed in order. The game will only replace snapshots with the same ownership when the content in the list changes. When switching between selected objects, heroes, focused unit types, or formation pages, the interaction list will be reissued. The general implementation and boundaries are specified in [Fixed the simulation step and UI incremental updates](../../docs/engine-production.md#fixed-simulation-steps-and-incremental-ui-updates).

On Apple M1 Max and Metal, we use the final version of the geometry warm-up that was included in the previous section as the baseline. Both windows and offscreen elements have the same set of command settings. The following official timing excludes any rounds where compilation or other tests are being performed simultaneously.

| Indicators | Previous version | Incremental update version |
| --- | ---: | ---: |
| 720p Off-Screen Double Buffering Completion Rate | 113.80 FPS | 135.35 FPS |
| 4K Off-screen Double Buffering Completion Rate | 77.24 FPS | 78.81 FPS |
| Average submission frequency of native windows | 85.52 Hz | 85.74 Hz |
| Average preparation time per frame | 3.47 ms | 2.37 ms |
| Average rendering time per frame | 3.55 ms | 3.55 ms |
| Submission interval: P95 | 17.36 ms | 14.31 ms |
| Submission interval: P99 | 22.13 ms | 19.40 ms |
| The average maximum interval between commits near the cut-off point | 29.72 ms | 27.30 ms |

The window uses a 3840 × 2160 resolution, with 4× MSAA and a 2560 × 1440 surface. Each frame lasts for 14 seconds, and the analysis is conducted from the 3rd to the 12th second of each frame. The maximum submission interval within the 6.3 to 6.7 seconds of each frame is taken, and then the average of the three frames is calculated. There is still significant CPU preparation and rendering overhead near the peak values. When the Metal completion marker is activated, the new version measures a frame rate of 85.58 Hz. The system does not provide an available display refresh rate, so the above results cannot be considered as a stable frame rate.

A short replay of 8 seconds for each version, with verification from 5.50 to 7.55 seconds. Classified by the sum of execution and reuse, the median number of bindings for frames prepared multiple times decreased from 3,365 to 251. The layout changed from two executions to one execution and one reuse. The median number of bindings for frames prepared once decreased from 517 to 158. In the new version, the intervals between frames 564, 565, and 566 were 11.86, 27.15, and 5.75 milliseconds respectively, with the number of bindings being 158, 3,469, and 159 times respectively. Do not use the median of ordinary simulation frames to represent the frames of the split mirror.

Use a queue depth of 2 outside the screen, warm-up for 24 frames, and then select 100 frames. Each version is processed in four rounds for each resolution, with alternating sequences in opposite orders. Each frame advances by a fixed simulation step. The 14 4K RGBA summaries near the cut-off point are consistent with the rendering load.

```sh
bazel build //examples/ironwood:play //examples/ironwood:frame_bench
bin="$(bazel info bazel-bin)/examples/ironwood"
out="$(mktemp -d)"
XRACK_FRAME_PROFILE_DIR="$out" "$bin/play" --window-bench 14
XRACK_FRAME_PROFILE_DIR="$out" "$bin/play" --window-bench 8
"$bin/frame_bench" --skip 101 --warmup 24 --frames 100 --queue-depth 2
"$bin/frame_bench" --uhd --skip 101 --warmup 24 --frames 100 --queue-depth 2
```

### 4K presentation and incremental rendering

On the Apple M1 Max, 32 GB, and Metal platform, the previous version of the UI incremental binary was used as the baseline. Both versions were run on the same machine. Both versions retained a resolution of 3840 × 2160, 4× MSAA, PCF16 shadows, dynamic unit interpolation, and two frames in the pipeline. The rendering was done using the default Rust renderer. For details on the changes and backports, see [Frame by frame reuse model and screen space results](../../docs/engine-production.md#reusing-models-and-screen-space-results-across-frames).

| Indicators | Previous version | This round |
| --- | ---: | ---: |
| Full screen display, average for three wheels | 79.93 FPS | 99.87 FPS |
| Median interval for full-screen display | 12.50 ms | 8.33 ms |
| Full-screen display interval: P95 | 16.67 ms | 16.67 ms |
| Full-screen display interval: P99 | 20.83 ms | 25.00 ms |
| The proportion of intervals where the full screen exceeds the 90 FPS frame budget | 52.7% | 18.1% |
| Normal window display, average for two rounds | 75.08 FPS | 108.09 FPS |
| The normal window shows an interval of P99 | 25.00 ms | 16.67 ms |
| 4K Off-screen Double Buffering Completion Rate, Average of Four Rounds | 73.45 FPS | 91.17 FPS |

The native Metal interface has dimensions of 3456 × 2168, while the regular window size is 2560 × 1440. Each run takes 14 seconds, with samples taken from the 3rd to 12th seconds. The two versions of the native interface each received 2,158 and 2,695 complete presentation records, with no duplicate timestamps. The median frame rate per run was calculated by averaging the intervals between adjacent presentations within each run. No tests were conducted on a native 3840 × 2160 external monitor.

The new version of the three-wheeled mode achieved 102.32, 87.05, and 110.26 FPS for full-screen display. The first two rounds had approximately 60 FPS in the 10th to 12th seconds, while the third round had approximately 86 FPS for the same segment. The average preparation time for the three-wheeled mode was between 2.03 and 2.05 milliseconds, with the average time spent on acquiring the display surface being 1.71, 4.78, and 0.91 milliseconds respectively. Another instance where `--gpu-timing` was used for full-screen display showed that Metal completed 109.41 Hz of markers, with an actual rendering rate of 109.49 FPS. This round was timed independently, so it is not possible to determine the reasons for the slowdown in the previous two rounds. The average performance exceeded 90 FPS, but there were still slow frames, especially regarding the P99 full-screen display.

Following the 4K queue commands from the previous section, the commands are executed in a forward and reverse order: the previous version, the current version's default settings, and the current version's `XRACK_INCREMENTAL_AO=0` settings. When incremental rendering is disabled, full AO is still rendered, with an average FPS of 85.89. When enabled, the throughput increases by 6.1%. In the independent `--profile` serial diagnostic, the median time spent by the 3D viewport GPU decreased from 10.33 ms to 6.84 ms. The median time for full AO was 1.18 ms, and the new depth comparison and block updates were 0.08 and 0.15 ms respectively. The different stages may overlap, and the benefits of other changes are not separately listed.

Comparing frames 41–47, 131–137, 180–186, 217–223, and 261–267, it can be seen that the offscreen RGBA and rendering counts for all 35 frames in both versions are consistent. In the 8-second window diagnosis, the binding evaluations for frames 702, 703, and 704 in the new version were 158, 3,469, and 159 times respectively. The preparation and rendering time for frame 703 was 10.78 ms and 10.35 ms respectively, with a submission interval of 27.00 ms and an actual rendering interval of 16.67 ms. When switching between scenes, it is still necessary to check the work triggered by repeated lines and changes in view visibility.

```sh
bazel build //examples/ironwood:play //examples/ironwood:frame_bench
bin="$(bazel info bazel-bin)/examples/ironwood"
fullscreen="$(mktemp -d)"
XRACK_FRAME_PROFILE_DIR="$fullscreen" "$bin/play" --window-bench 14 --4k
python3 -B tools/profiling/window_presentations.py "$fullscreen" --warmup 3 --seconds 9
XRACK_INCREMENTAL_AO=0 "$bin/frame_bench" --uhd --skip 101 --warmup 24 --frames 100 --queue-depth 2
"$bin/frame_bench" --uhd --skip 101 --warmup 24 --frames 100 --profile
```

### Frame acquisition, camera cuts, visibility and HUD caches

This round uses the final version of the previous section as the baseline. The same Ironwood matches are replayed on the Apple M1 Max. The window lasts for 14 seconds, with statistics collected from seconds 3 to 12. Only those rounds where neither of the two versions detected any concurrent compilation or testing issues, as well as those where Metal rendering was complete, are considered for comparison. Both versions use a 3840 × 2160 resolution, 4× MSAA, and PCF16 shadows. The full screen and the actual rendering surfaces of the window are 3456 × 2168 and 2560 × 1440 respectively. During the testing period, there were also changes to the generator, and the performance of the entire round was measured across the two versions.

| Default configuration | Previous version | This round |
| --- | ---: | ---: |
| The entire screen is used for display. There are 2 pairs of elements | 110.31 FPS | 110.51 FPS |
| Full-screen display interval: P95 | 16.67 ms | 16.67 ms |
| Full-screen display interval: P99 | 16.67 ms | 16.67 ms |
| The proportion of sessions that take more than 11.11 ms to complete on full screen | 9.1% | 8.8% |
| The ordinary window is actually displayed, with 2 pairs of elements arranged in pairs | 107.98 FPS | 111.21 FPS |
| The normal window shows intervals at P95 | 16.67 ms | 16.67 ms |
| The normal window shows an interval of P99 | 16.67 ms | 16.67 ms |
| The proportion of common windows that require more than 11.11 ms between each action | 11.0% | 7.8% |
| 4K Off-Screen Double Buffering, 100 frames per round | 93.60 FPS | 92.93 FPS |

When switching between mirrors, the hidden gold mine markers, selection circles, and health bars are skipped during the screen coordinate calculation through conditional expressions. The initial distribution of surface decorations is pre-indexed according to the terrain units. After switching maps, the filtration of water areas and height calculation continue to be performed based on the new terrain, while maintaining the order of objects within the unit. During the short replay, the maximum number of evaluations near the mirror has decreased from 3,469 to 3,070. In the new version, evaluations at frames 681, 682, and 683 are 146, 3,070, and 138 respectively. The CPU preparation and rendering times for the intermediate frame are 10.07 and 10.70 ms respectively.

The three separate experiments can be controlled through environment variables. None of them require the activation of MLIR. For detailed constraints, please refer to [Parallel frame capture and mixed culling in the game window](../../docs/engine-production.md#parallel-frame-acquisition-and-hybrid-culling-in-game-windows).

| switch | Purpose | Verification results |
| --- | --- | --- |
| `XRACK_METAL_PREFETCH=1` | In the dual-frame queue, let Metal obtain the next dravable surface and prepare it to overlap with the current UI | The average frame rates for the early prefetch version and the previous version in terms of full-screen pairing were 101.27 and 107.90 FPS, respectively. The P99 values were 25.00 and 16.67 ms, respectively. The final version uses synchronous frame extraction by default. |
| `XRACK_XRG_CULL=hybrid` | Forcedly enabling small scenes to also try GPU hybrid culling | The forced mixed group achieved an average of 93.69 FPSs across frames. A total of 118 dispatches were performed for the 100 frames, with 8,134 lines of code being checked. The default threshold was retained. |
| `XRACK_IRONWOOD_RETAIN_HUD=1` | The cache resources and the following panels, such as the dynamic mini-map, selected status, and floating layer, are still drawn separately | Offscreen rendering averaged 91.42 FPS. The reuse counter increased by 188. Across 14 sampled frames, the largest channel difference was 2/255. Direct drawing remains the default. |

When `--gpu-timing` is enabled using the same final version of the program, the synchronization and parallel rendering times are 96.76 and 109.32 FPS respectively. In earlier experiments with the same switch, the corresponding values were 88.61 and 85.75 FPS. The additional marking rounds and official timing are counted separately. The effect of parallel frame extraction varies with the running conditions, and is not set as the default setting for now.

In the default version, as shown in the previous section, there are 35 frames in 5 segments of the 4K offscreen screenshot. The RGBA values and the number of rendering passes are exactly the same. For the forced blending group, another check was performed on 14 frames near the cut scene. The RGBA values were identical bit by bit. There is a fluctuation in the frame rate between different rounds. Even when the average frame rate exceeds 90 FPS, it is still possible to have longer single-frame intervals.

```sh
bazel build //examples/ironwood:play //examples/ironwood:frame_bench
bin="$(bazel info bazel-bin)/examples/ironwood"
out="$(mktemp -d)"
XRACK_METAL_PREFETCH=1 XRACK_FRAME_PROFILE_DIR="$out" "$bin/play" --window-bench 14 --4k
python3 -B tools/profiling/window_presentations.py "$out" --warmup 3 --seconds 9
XRACK_XRG_CULL=hybrid "$bin/frame_bench" --uhd --skip 101 --warmup 24 --frames 100 --queue-depth 2
XRACK_IRONWOOD_RETAIN_HUD=1 "$bin/frame_bench" --uhd --skip 101 --warmup 24 --frames 100 --profile
```

In `--profile`, the `hud` row records the frame number, cumulative rasterization, reuse, and direct rendering counts in order, including other layers in the framework. The first three counts in the `cull` row represent the dispatch count for this frame, the number of candidates that actually participated in the culling process, and the indirect rendering calls. The offscreen timing is handled by `--queue-depth 2`, with the diagnostic round and screenshot round running separately.

### Indirect drawing and GPU timestamp selection

The common SceneView3D in Ironwood has different bottlenecks compared to the separate GPU-world load. For details on the implementations and independent stress tests, see [Hierarchical depth reduction and GPU scheduling](../../docs/engine-production.md#hierarchical-depth-reduction-and-gpu-scheduling). In this round, the final program from the previous section was used as a baseline. All tests were conducted using Apple M1 Max, Metal technology, 3840 × 2160 resolution, 4× MSAA, and PCF16. The backend load varies between rounds, and the cross-platform timing only represents the results for the entire version.

| Dual buffering away from the screen | Effective Rounds | Average completion rate in FPS | The range of each round |
| --- | ---: | ---: | ---: |
| Previous version | 4 | 96.63 | 95.40 – 97.93 |
| This round is defaulted | 4 | 97.27 | 94.73 – 99.49 |
| Automatic AO | 4 | 97.62 | 95.30 – 99.59 |
| Full AO | 4 | 92.07 | 90.00 – 94.16 |

Each round involves culling 101 steps, warm-up for 24 frames, and counting 100 frames. When the automatic AO is enabled, two paths will be actually tested. The warm-up does not guarantee covering all test frames. In independent GPU diagnostics, the median times for incremental and full AO are 0.263 ms and 1.483 ms, respectively. By default, incremental AO is still used. Enabling automatic selection allows for comparing the full AO solution when there are significant changes. The default version is consistent with the baseline's five segments of 35 frames in 4K RGBA format. The readback results from two locations near the cut-off point show that the automatic AO, full AO, and forced blending culling methods are identical to the baseline's byte-by-byte results.

After the confirmation message is displayed again, use `--window-bench 14 --4k` to retrieve the 2 sets of valid full-screen pairs from the 3rd to the 12th seconds. The average actual frame rates for both versions are 98.27 and 106.12 FPS, respectively. The P99 intervals between the frames are 25.00 and 16.67 ms. Only complete confirmation messages are counted, excluding concurrent tests or compilation rounds. The internal raster is 4K, and the system's full-screen resolution is 3456 × 2168. The lock screen marker group lacks actual presentation time, so it is not included in the full-screen results.

The proportion of full-screen intervals exceeding 11.11 ms has decreased from 20.4% to 13.1%. The average frame fetch time has reduced from 2.64 ms to 1.38 ms. In the last two seconds of the new version, the FPS values were approximately 61 and 86, respectively. The throughput improvement outside the screen was only about 0.7%. The main scenes with shadows, AO, and deformation models did not hit the extended Bundle path in this update. The difference of approximately 8% in full-screen performance cannot be fully attributed to rendering optimization. There was a fluctuation in the FPS value of 110.51, which was measured at different times before this update.

```sh
bazel build //examples/ironwood:frame_bench
bin="$(bazel info bazel-bin)/examples/ironwood/frame_bench"
XRACK_DRAW_TRACE=1 XRACK_INCREMENTAL_AO=auto "$bin" --uhd --skip 101 --warmup 24 --frames 100 --queue-depth 2
XRACK_INCREMENTAL_AO=auto "$bin" --uhd --skip 101 --warmup 24 --frames 100 --profile
```

For `draw_stats`, `bundles` represents the number of opaque command replays. `indirect` represents the number of indirect rendering operations. And `tables` represents the number of reused description tables and parameter tables. When counting specific rendering commands, the Bundle fast path will be disabled. To check hit counts, use the first queue command that contains `XRACK_DRAW_TRACE`.

### Command reuse with animation, shadows and ambient occlusion

In this round, the fixed seeds enter the same battle session, performing skill selection, troop deployment, map commands, and hero positioning. The Apple M1 Max, Metal technology, 3840 × 2160 internal raster, 4× MSAA, and PCF16 shadows are used. The actual full-screen resolution is 3456 × 2168. The baseline is the result of running the final program on the same machine in the previous section. Each round lasts for 14 seconds, with analysis conducted from the 3rd to the 12th second. All processes are carried out with the same number, complete Metal specifications, and without concurrent compilation or testing pairs. The frame rate for each round is taken as the arithmetic average, and the interval between frames is summarized based on the adjacent frames within the round.

| Configuration | Rounds | Actual FPS | P95 ms | P99 ms | Exceeds 11.11 ms | CPU rendering time: ms |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| Previous version | 3 | 110.52 | 16.67 | 16.67 | 8.8% | 3.95 |
| This round is defaulted | 3 | 110.62 | 16.67 | 16.67 | 8.8% | 3.85 |
| This round of operations involves the disabling of complex scenarios for playback purposes | 2 | 110.65 | 16.67 | 16.67 | 9.1% | 3.98 |

The default version recorded 2,986 candidate draws where shadows and AO were applied simultaneously. Of these, 2,578 hits led to the rendering of the game's Render Bundle, accounting for 86.3%. In total, 300,189 draws were replayed. A single hit could replace multiple CPU recording operations, and the GPU still executed these draws. The character's pose, shadows, and AO continued to be updated. Camera movements and continuous positioning of the same hero were updated separately, while existing unit snapshots were retained. There were fluctuations in the running conditions, and at certain times, frames with 90 FPS were missed.

| 4K Off-screen Solution | Rounds | Complete the FPS task | Rolling range |
| --- | ---: | ---: | ---: |
| Previous version | 4 | 94.11 | 90.31 – 97.08 |
| This round is defaulted | 4 | 94.97 | 93.34 – 97.18 |
| Disable complex scenario playback | 4 | 95.98 | 94.11 – 97.23 |
| Forced pre-rendering and Hi-Z | 4 | 83.63 | 81.83 – 85.30 |
| Forced culling of GPUs in small batches | 4 | 94.22 | 93.26 – 96.35 |

The first round of warm-up for 24 frames was measured, and 100 frames were recorded. The queue was emptied. In the forced GPU culling records, 13,523 camera depth draws and 11,826 complete projection ranges were shared during the warm-up phase. This path is only applicable to compatible batch reuse, and objects that can still be projected outside the screen are not culled. The batch operation is only effective for materials with completely consistent states. There are no overlapping areas in this replay. Forced Hi-Z will additionally perform full-resolution depth warm-up, and it is only reused when there is already a compatible warm-up.

In the last two seconds of the three-wheeled default version, the frame rate ranged from approximately 86 to 88 FPS. The average frame rate exceeded 90 FPS, but the presentation interval was about 8.8%, which lasted for more than 11.11 milliseconds. When the program was closed and reopened, the average frame rate remained almost the same. The average CPU rendering time decreased from 3.85 milliseconds when the program was enabled to 3.98 milliseconds. There were only two rounds of samples without interference between the two versions, so it cannot be concluded that the replay improved the overall frame throughput. In the independent fixed-step diagnosis, the average time taken for the cut scene commands in steps 134 and 183 decreased from 10.84 milliseconds in the previous version to 10.67 milliseconds.

The default build matched baseline RGBA and draw counts in 35 frames at 4K. Four additional configurations were sampled over 14 frames each, with complex scene replay disabled, forced Hi-Z, forced mixed culling and optional MLIR respectively. All matched the baseline byte for byte around both camera cuts. See [Replay commands for animation, shadows, and AO](../../docs/engine-production.md#command-replay-with-animation-shadows-and-ambient-occlusion) for limitations.

```sh
bazel build //examples/ironwood:play //examples/ironwood:frame_bench
bin="$(bazel info bazel-bin)/examples/ironwood"
out="$(mktemp -d)"
XRACK_FRAME_PROFILE_DIR="$out" "$bin/play" --window-bench 14 --4k
python3 -B tools/profiling/window_presentations.py "$out" --warmup 3 --seconds 9
XRACK_DRAW_TRACE=1 "$bin/frame_bench" --uhd --skip 101 --warmup 24 --frames 100 --queue-depth 2
XRACK_DRAW_TRACE=1 XRACK_SHADED_BUNDLES=0 "$bin/frame_bench" --uhd --skip 101 --warmup 24 --frames 100 --queue-depth 2
```

The window analyzer outputs the counts of `shaded_candidates`, `animated_hits`, and `bundled_draws` frame by frame in `*.render.csv`. `XRACK_DRAW_TRACE=1` outputs the cumulative values at the end of the benchmark program, including the warm-up frames. The command observation mode suppresses Bundle playback, so do not add `--profile` when checking the hit rate.

### Late combat compositing and SVG prefetch

In `--window-bench`, from 10 to 13 seconds, there are dense sparks, floating text, and skill flares. Each spark here is a rounded rectangle with transparency. When the screen is fullscreen, the interface is scaled and centered accordingly. The old atlas requires that the drawing transformation and window DPI be the same. The spark and floating text with translation will switch between offscreen targets and then back to the main canvas composition. The Render Bundle reuses the drawing commands for 3D opaque objects here, and these transitions occur after the 3D submission. Shadows, AO, shading, and final composition still need to be executed frame by frame.

- wgpu allows simple fill and text elements that are scaled and translated to fit the entire pixel to use a transparent atlas. Each element is drawn in a separate area, and is synthesized according to the original order, device pixel coordinates, and ancestor clipping. If there are rotations, non-scaled comparisons, fractional pixel translations, shadows, or insufficient atlas capacity, the original path is still followed.
- Ironwood registers the size sequence for each ability ring. Once the renderer knows the scale, it prepares up to four upcoming sizes in the existing Tokio pool. Each sequence uses one background task and a raster cache budget of 16 MiB. The UI thread accepts only the same image at the requested pixel dimensions. If no result is ready, drawing stays synchronous. Disposed scenes ignore late results.
- `XRACK_SCALED_OPACITY=0` and `XRACK_IRONWOOD_PREFETCH=0` can disable the above optimizations respectively. On `XRACK_VIEWPORT_TRACE=1`, additional records are kept for the GPU's start and end time span, the scene's early submission time, the canvas submission time, and the total number of groups in the transparent atlas. The diagnostic tool retains the Bundle, and the GPU span may overlap with other frames. Only on `early=1` can `record_us - scene_us` be used to estimate the CPU work after the early submission.

```sh
bazel build //examples/ironwood:play //examples/ironwood:frame_bench
bin="$(bazel info bazel-bin)/examples/ironwood"
out="$(mktemp -d)"
mkdir "$out/before" "$out/after"
XRACK_SCALED_OPACITY=0 XRACK_IRONWOOD_PREFETCH=0 XRACK_FRAME_PROFILE_DIR="$out/before" "$bin/play" --window-bench 14 --4k
XRACK_FRAME_PROFILE_DIR="$out/after" "$bin/play" --window-bench 14 --4k
python3 -B tools/profiling/window_presentations.py "$out/before" "$out/after" --warmup 10 --seconds 3 --target-fps 90
"$bin/frame_bench" --uhd --window-replay --surface 3456x2168@2 --skip 193 --warmup 5 --frames 25 --profile
```

For the command in the `--window-replay` multiplexing window that is not on the screen, the smooth posture and the cut-off at step 134 still proceed with a 50 ms simulation step per frame. The output size specified by `--surface` and the integer DPI multiplier can be used to reproduce window scaling. The original default replay continues at the cut-off points of step 134 and 183. Use `--capture` to save the readback results, and use `--isolate-opacity` and `XRACK_IRONWOOD_PREFETCH=0` to compare and work with the independent transparent layers. The offscreen duration cannot replace the actual rendering interval.

On the Apple M1 Max, use a formal Metal game window with a fixed seed of 33471. Each round takes 14 seconds. Test twice each in the order of baseline, optimized, optimized again, and baseline. The baseline mode only disables the two optimization options mentioned above. The window's resolution is 3456 × 2168, and the 3D raster is 3840 × 2160. Keep 4× MSAA, animation, shadows, AO, and all effects. Segment the results by the first frame submission time, and all samples are matched to the presentation report. The following table shows the arithmetic average of the metrics for each round.

| Indicators | Baseline | Optimized |
| --- | ---: | ---: |
| FPS displayed in seconds 3–12 | 110.70 | 118.61 |
| FPS displayed in seconds 10–13 | 86.91 | 117.00 |
| Average value of subsequent CPU rendering stages | 5.50 ms | 3.65 ms |
| Obtain the mean value of the texture in the posterior section | 2.63 ms | 0.15 ms |
| The median value of the submitted data at the latter stage | 18.69 ms | 23.87 ms |
| The subsequent segment exceeds the 90 FPS budget | 38.85% | 2.57% |
| The subsequent segment has a spacing of P99 | 16.67 ms | 16.67 ms |

The hit rates of the two sets of Bundle at 10–12 seconds were both 100%. When the complex scenario Bundle was turned off, there was still 117.00 FPS at 10–13 seconds. When SVG prefetching was disabled, there were 10 frames with CPU rendering time exceeding 8 ms in the same segment. For the default version, both rounds had zero hits. In the 24 SVG size requests for independent replay timing, 23 were already prepared. The average CPU rendering time for scenes submitted in advance to the main canvas decreased from 4.13 ms to 2.35 ms. There were still 18 frames with a rendering interval exceeding 11.11 ms, mainly in the 10–11 seconds, so it cannot be guaranteed that 90 FPS will be achieved every frame.

On the 3456 × 2168 and 3840 × 2160 outputs, readback was performed on 25 and 13 frames respectively. In the control group, pre-fetch was disabled, and independent transparent layers were drawn one by one. Compared to the two groups, there was a maximum of 6 pixel changes per frame, and the maximum difference between individual 8-bit channels was 1.

Another test with `--queue-depth 1` showed that the median time for rendering after submission was shortened to 12.07 ms, and the frame rate dropped to 59.24 FPS. Therefore, the default queue depth of 2 was retained. The time after submission only accounts for the time after the submission is completed, and cannot be used directly to estimate click response latency.

Output both the UI and 3D elements to a 3840 × 2160 texture. Use `--uhd --window-replay --surface 3840x2160@2 --skip 174 --warmup 24 --frames 60 --queue-depth 2` to alternate between these two processes. The baseline and optimized offscreen throughput are 75.43 and 107.55 FPS respectively. This process includes simulating, layouting, and emptying the GPU queue, without any window rendering.

### Checking movement, pathfinding and combat in the same frame

Build `//examples/ironwood:frame_bench` and run two passes with the same
four-seat command stream. The first pass measures serial offscreen frame
latency. The second adds fixed-step diagnostics and GPU pass queries.

```sh
bazel build --config=fast-ui //examples/ironwood:frame_bench
bench="$(bazel info bazel-bin)/examples/ironwood/frame_bench"
"$bench" --window-replay --uhd --battle-size 96 --surface 1280x720@1 \
  --skip 4 --warmup 32 --frames 43 > frames.csv
"$bench" --window-replay --uhd --battle-size 96 --surface 1280x720@1 \
  --skip 4 --warmup 32 --frames 43 --profile --battle-csv battle.csv \
  > diagnostic.csv 2> passes.log
```

The scenario aims for 96 fighters per side. Workers and other mobile
actors count toward `mobile`. The visible figure count can differ because
of visibility and camera position. Join the two CSV files by `tick` and
exclude `warm=1`. The first driver frame arms the clock, so `sim_tick`
can differ from the driver frame index. Require `moved > 0`, `searches > 0`
and either `strikes > 0` or `damage_events > 0` to select mixed frames.

* `routes` counts movement attempts in the main actor loop. `moved` counts
  positions that changed. `searches` counts actual grid planner calls,
  including reroutes that found no path. `reused_grids` is the subset
  that borrowed a static obstacle layer prepared earlier in that same
  tick. The cache holds up to eight distinct radius/footprint combinations.
  Moving blockers are added to a private copy, so a detour cannot obstruct
  the next unit. Each request still performs its own path search.
* `strikes` counts newly issued attacks. `damage_events` counts positive
  damage results, including projectiles fired on earlier ticks.
* `simulation_ns` includes input commands, the actor loop and the ordered
  match digest. `actor_ns` includes `routing_ns`, which includes
  `search_ns`. Do not add these nested intervals. `publish_ns` times
  publishing the landscape and figures. Both simulation and publication
  are part of `update_ns`.
* `digest` is the room's deterministic state sample. Compare it per step
  and use a separate `--capture` replay to compare pixels. File output
  occurs after timing. `--battle-csv` requires serial mode.
* `total_ns` covers the frame update, rendering commands, submission and
  the wait for GPU completion. The wait includes synchronization and
  excludes work that overlapped the CPU. This test does not present a
  native window. Use native presentation timestamps for display cadence.

For a separate throughput run use the same inputs with a bounded queue.

```sh
"$bench" --window-replay --uhd --battle-size 96 --surface 1280x720@1 \
  --skip 4 --warmup 32 --frames 43 --queue-depth 2 --retire-trace \
  > queue.csv 2> retire.log
```

The two slots let the CPU update a later frame before the older GPU fence
is retired. The rate includes the final drain. The wait in a `producer`
record is the time the producer spent acquiring a free slot. It is neither
the GPU execution time nor a measurement of the monitor's refresh rate.
Compare serial completion latency separately.

The fixed step publishes the interpolated pose before its companion
`FrameAnimation`. This pair opts into one scene preparation. A frame that
has no fixed step still samples animation, and earlier catch-up steps still
have their own publication boundaries. Typed Rust hosts retain list slots
for noninteractive trails, spells, sparks and floating numbers. Unit
selection and commands continue to use entity identities. The live ABI
keeps its existing value-list fallback.

### Interpolated draws and combat effects

The simulation frequency remains at 20 Hz. `frame_bench --window-replay --samples-per-tick 6 --queue-depth 2` divides 50 ms into equal parts between each step, and six interpolated poses are drawn. The skipped, warm-up, and statistical intervals are still calculated in simulation steps. The number of frames in the CSV file is based on the actual number of drawings. The skipped intervals only advance the simulation. The clock advances based on the difference between adjacent boundaries, and the sum of the six periods within one simulation step is exactly 50 ms. This setting describes the input load, and during runtime, it is not locked to 120 FPS.

| Option | Function/Effect |
| --- | --- |
| `XRACK_PARTICLE_BATCH=0` | Disables the instance synthesis of transparent image sets. The default path only combines adjacent instances that use the same image set and have compatible states. Quadrangles are generated by the GPU, retaining the texture position, transparency, and device pixel clipping for each item. The trajectory and damage are still calculated by simulation. |
| `XRACK_LOCAL_CLUSTERS=0` | Let 33–64 lights use a mask of four 32-bit words per partition. By default, it is changed to two words per partition, allowing 480 partitions in one uniform. Lights 17–32 still have 960 partitions, while lights 65–128 still have 240 partitions. The layout for fog, particles, and surfaces is the same. |
| `XRACK_FX_IMAGES=0` | Optimize the synthesis of SVG with single-color shaders. The RGBA8 format for transparent layers is approximated using independent patch shader simulations. Images with child nodes, gradients, a nine-grid layout, or shadows retain their original paths. |
| `XRACK_ADAPTIVE_PACING=1` | The next animation request is adjusted based on the actual rendering time, only when using macOS Metal, with a queue depth of 2, and no explicit frame rate limit. After six consecutive stable intervals, if the rendering time exceeds 2.25 refresh cycles, the interval can be increased by up to 0.5 milliseconds at a time. Active waiting will stop when the frame drop, heartbeat interruption, or delay falls within 1.5 cycles. This feature is disabled by default. |

```sh
bazel build //examples/ironwood:play //examples/ironwood:frame_bench
bin="$(bazel info bazel-bin)/examples/ironwood"
"$bin/frame_bench" --uhd --surface 3840x2160@2 --window-replay --samples-per-tick 6 --skip 188 --warmup 12 --frames 60 --queue-depth 2
"$bin/frame_bench" --uhd --surface 3840x2160@2 --window-replay --samples-per-tick 6 --skip 189 --warmup 10 --frames 16 --queue-depth 2
out="$(mktemp -d)"
XRACK_FRAME_PROFILE_DIR="$out" XRACK_ADAPTIVE_PACING=1 "$bin/play" --4k --window-bench 14
python3 -B tools/profiling/window_presentations.py "$out" --warmup 10 --seconds 3 --target-fps 90
```

For the offscreen comparison set the first three switches together before the same command. To inspect one simulation step with `--profile`, omit `--samples-per-tick` and `--queue-depth`. Trace the lighting mask width with `XRACK_VIEWPORT_TRACE=1`. The `instances` and `instance_draws` counters include warm-up and count only the final atlas composite.

The Metal results for the Apple M1 Max are as follows. Each group represents the average of four valid comparisons. The output resolution is 3840 × 2160, with 4× MSAA, animation, PCF16 shadows, and AO. The shadows include simulation, layout, rendering, and queue emptying. A comparison with a Bazel project showed an average of 54.31 FPS, which has been excluded and rechecked.

| Replay | Compare with FPS | After optimization, FPS | Changed |
| --- | ---: | ---: | ---: |
| Original fixed step reference, 60 frames for each of the old and new programs | 107.91 | 110.08 | +2.01% |
| Post-battle phase, steps 201–260, total 360 frames | 112.15 | 112.95 | +0.71% |
| Skill is released in a concentrated manner. Steps 200–215, totaling 96 frames | 101.66 | 104.83 | +3.12% |

The last two lines use the same program to disable three types of optimizations. After the latter part is included in the 72-frame warm-up, 10,069 transparent elements are combined into 493 instance draws. When only instance drawing is disabled, the average FPS for both skill segments is 104.62. This indicates that significantly reducing the number of drawing commands does not result in a proportional increase in frame performance. Steps 210–214 involve 33 lights, and the double-word mask is effective in these five steps. The three output sizes together readback 58 pairs of images, with the maximum difference between each 8-bit channel being 2. In 4K single frames, the maximum difference between pixels exceeding 1 is 22.

Additionally, perform the Metal completion marker diagnosis once in the main window. The window resolution is 2560 × 1440, and the 3D raster resolution is 3840 × 2160. The P99 interval for completion, from 10–13 seconds, decreased from 10.88 ms to 10.28 ms. No actual presentation receipt was received during the screen lock period, and the scheduler remained at its original rate. This set of data cannot be used to determine the screen frame rate or input latency.

### Shadow projection, HDR clipping and the first spell

A 14-second full-screen replay of the same battle with the ID 33471 was performed on the Apple M1 Max. The 3D internal raster size is 3840 × 2160, and the window surface size is 3456 × 2168. Features such as 4× MSAA, 2048 shadow maps, PCF16, AO, and all effects were retained. The previous version and the default new version were run in the order of old, new, new, old. Subsequently, two rounds of adaptive dispatch were performed separately. All frames were matched to the Metal rendering output. The median FPS and submission to rendering were averaged over the two rounds, with the maximum values from each round listed in the longest interval.

| Actual window | FPS from seconds 3–12 | The maximum interval for this segment | This section is submitted for presentation | FPS from seconds 10–13 | The subsequent segment exceeds 11.11 milliseconds |
| --- | ---: | ---: | ---: | ---: | ---: |
| Previous version | 115.91 | 154.17 ms | 24.99 ms | 118.00 | 12 / 708 |
| The new version defaults to | 119.28 | 16.67 ms | 24.27 ms | 118.17 | 11 / 709 |
| New version of adaptive system | 119.11 | 16.67 ms | 12.82 ms | 118.33 | 10 / 709 |

The most obvious improvements are evident in the 7th to 8th seconds. In the old version, the CPU rendering times for frames 855, 856, and 857 were 3.45, 151.78, and 15.01 milliseconds respectively. In the new version, the frame rate during this period reaches approximately 119 FPS. The lowest frame rate over the entire measurement period is 114 FPS. The P99 interval for the post-battle rendering remains at 16.67 milliseconds. The time taken to submit a frame to the display is not equal to the delay between pressing a button and the image being displayed. The adaptive dispatch still needs to be explicitly enabled.

- For large viewports with registered SVG size sequences, the existing Tokio resource pool prepares atlas and ring pipelines after main canvas submission. The target format, primitive and stencil state determine the pipeline. Only the render thread publishes results. On-demand creation stays available. Cold-start diagnostics recorded about 75 ms for the atlas and 139 ms for the ring pipeline. A driver cache hit can reduce that to under 1 ms.
- For single-direction lighting in Naga-specific scenarios, the actual shadow map is confirmed only after there is a complete layer. The zero-layer is directly indexed. The sampling position, order, and quantity are preserved. For multi-layer, cascading, paginated, or packaged shadows, compatible paths are still used. The partition lighting adds a conservative intersection test for spheres and partition boxes, and boundary error margins are retained.
- For viewport that are opaque, directly cleared, of the same size, and do not have any additional display effects, the HDR conversion follows the clipping area of the forward rendering. The conversion area of Ironwood has been reduced from 3840 × 2160 to 3840 × 1497. For areas outside the designated area, the original background clearing method is used. This ratio only describes the coverage area at this stage.
- For large monochrome SVG apertures, check the actual transparent pixels when uploading masks. Only cut off the transparent corners when the scaling and sampling conditions match, and retain the filter and anti-aliasing margins. For all three sizes, there are 58 pairs of images for readback, with the maximum difference in channels compared to the previous version being 2/255. For 4K single frames, the maximum difference of 7 pixels exceeds 1/255.

The following switches can be used independently. `XRACK_OVERLAY_PREWARM=0` turns off the background warm-up. `XRACK_SINGLE_PROJECTOR=0` restores the dynamic projection index. `XRACK_TIGHT_LIGHTS=0` distributes partitions based on the light source bounding box. `XRACK_HDR_SCISSOR=0` restores the full-screen transition. `XRACK_ALPHA_CROP=0` retains the complete aperture rectangle. Use `XRACK_PIPELINE_TRACE=1` to create the position and time consumption for the diagnostic pipeline. Regular Rust rendering does not require the activation of MLIR.

```sh
bazel build //examples/ironwood:play //examples/ironwood:frame_bench
bin="$(bazel info bazel-bin)/examples/ironwood"
out="$(mktemp -d)"
XRACK_FRAME_PROFILE_DIR="$out" "$bin/play" --window-bench 14 --4k
python3 -B tools/profiling/window_presentations.py "$out" --warmup 3 --seconds 9 --target-fps 90
"$bin/frame_bench" --uhd --surface 3840x2160@2 --window-replay --samples-per-tick 6 --skip 188 --warmup 12 --frames 60 --queue-depth 2 --retire-trace 2>"$out/retire.log"
```

`--retire-trace` is only used for bounded offscreen queues. After emptying, `retire,frame,simulation_step,subframe,interval_ns` is output. The first frame has no previous frame, and 360 frames result in 359 intervals. The statistics account for the readable intervals observed by the CPU between adjacent GPU outputs, including thread scheduling and simulation effects. The dual-buffer full-pixel 4K interpolation replay has four rounds per version. The average completion rate after battles increased from 106.32 to 115.12 FPS. The skill segment measured 96 frames, with the average increasing from 86.47 to 102.78 FPS. There is a significant fluctuation between rounds, including the cost of using the pipeline for the first time.

### Device pipeline cache and compilation budget

[Cache, Warm-up API and GPU Budget](../../docs/engine-production.md#native-renderer-pipeline-caching-and-background-compilation) covers the native canvas, 2D effects, 3D graphics, and computing pipelines. The game and `//examples/ironwood:frame_bench` use the same renderer. Supported desktop Bazel builds enable MLIR by default. Use `--config=render-aot` to ship precompiled plans without the live compiler.

Follow the steps in the previous section to construct and set up `bin` and `out`. The fixed window size is 3840×2160 for internal rendering. Remove `--4k` and only change the window mode. Save each round of records in a new directory. The actual display FPS requires that the selected area is presented frame by frame.

```sh
XRACK_FRAME_PROFILE_DIR="$out/fixed" "$bin/play" --window-bench 14
python3 -B tools/profiling/window_presentations.py "$out/fixed" --warmup 10 --seconds 3 --target-fps 90
XRACK_DRAW_TRACE=1 XRACK_PIPELINE_TRACE=1 "$bin/frame_bench" --window-replay --uhd \
  --surface 3840x2160@2 --samples-per-tick 6 --queue-depth 2 --retire-trace \
  --skip 188 --warmup 12 --frames 60 2>"$out/programs.log"
```

Replace the number of steps in the last line with `--skip 189 --warmup 10 --frames 16` to measure 96 frames for the skill segment separately. Before the process starts, set `XRACK_PROGRAM_CACHE=0` to bypass the new cache and warm-up. Set `XRACK_ASYNC_PROGRAMS=0` to only disable the new warm-up queue. Set `XRACK_GPU_BUDGET_US=11111` for continuous sampling. In the log, `programs` counts the creation and reuse of devices, and `jobs` counts the background tasks. The total creation time is accumulated across threads, including the warm-up.

On December 18, 2026, the program and default configuration remain unchanged compared to the previous version on Apple M1 Max, Metal, and 4× MSAA. Each iteration uses a separate process. The system driver cache has not been cleared. The FPS values in the table represent the average of each iteration. The offscreen P99 value is the average of the P99 values across all iterations.

| Measurement interval | Previous version of FPS | This version of FPS | This version of P99 | This version exceeds 11.11 milliseconds in duration |
| --- | ---: | ---: | ---: | ---: |
| The fixed window lasts for 3–12 seconds. This version represents one round of the process | 116.72 | 116.11 | 16.67 ms | 34 / 1,044 |
| The same fixed window, 10–13 seconds each time | 116.66 | 109.27 | 16.67 ms | 32 / 326 |
| Complete 4K offscreen post-processing, with four wheels × 360 frames each | 115.21 | 112.87 | 11.05 ms | 24 / 1,436 |
| Complete 4K offscreen skill segment, four rounds × 96 frames each | 106.62 | 105.07 | 13.42 ms | 23 / 380 |

The fixed window surface is 2560×1440. In another test, the full screen version has a surface size of 3456×2168. Within 3–12 seconds, 1,011 frames had complete rendering, with an average of 112.43 FPS. The P99 value was 16.67 ms. In the 10–12 seconds, 232 frames in the colored channel Bundle were fully rendered, but 7 frames still exceeded the budget. Window switching occurred starting from the 12.7th second, and this was not used for comparison with the 10–13 seconds. All internal scenes within the windows are 3840×2160. The data does not prove that the native 4K monitor can maintain a stable 90 FPS.

In the 360-frame replay, the pipeline time for the canvas `flush=120` has been reduced from 1,084–1,127 microseconds in the previous version to 4–5 microseconds. This reduction translates to approximately 0.003 milliseconds per frame. In the default version, each round adds 2 background tasks, all of which are successful. In the two rounds with continuous budgets, the average FPS after the offscreen section is 115.17. With fewer rounds, no stable frame-level performance was observed. There are 58 pairs of RGBA8 output sizes for all three output resolutions, with 25 pairs being full 4K resolutions. Additionally, the optional MLIR beta version was used to test `XRACK_XRG_MATERIAL=mlir`, `XRACK_XRG_VIEW=auto`, and a budget of 11,111 microseconds. All 12 pairs of 4K images were checked, and all matched the baseline byte-level specifications.

### Display intervals, GPU passes and replay warm-up

Use `XRACK_GAME_PIPELINE=auto` to test [Feedback dispatch and frame fetch preemption](../../docs/engine-production.md#game-window-scheduling-from-presentation-feedback) in game windows that support Metal rendering. The following window commands also record GPU diagnostic data. For comparative purposes, remove `XRACK_GPU_PASS_INTERVAL`. Keep the same window configuration, battle script, queue depth, and display settings.

```sh
bazel build //examples/ironwood:play //examples/ironwood:frame_bench
bin="$(bazel info bazel-bin)/examples/ironwood"
out="$(mktemp -d)"
XRACK_FRAME_PROFILE_DIR="$out/game" XRACK_GAME_PIPELINE=auto XRACK_GPU_PASS_INTERVAL=1 \
  "$bin/play" --window-bench 14
python3 -B tools/profiling/window_presentations.py "$out/game" --warmup 10 --seconds 3 --target-fps 90
XRACK_DRAW_TRACE=1 XRACK_PIPELINE_CACHE_DIR="$out/programs" \
  "$bin/frame_bench" --window-replay --surface 3840x2160@2 --uhd --samples-per-tick 6 \
  --queue-depth 2 --skip 188 --warmup 12 --frames 60 --retire-trace \
  --pass-csv "$out/gpu.csv" --pass-interval 1 2>"$out/retire.log"
```

`--pass-csv` is only used for queueing replay. It records the frame numbers within the timing interval. The first frame is 1, and the frame numbers are aligned with those of `retire` in the same round. `renderer_frame` also includes warm-up, and it cannot be directly associated with `retire`. The timestamp is readback asynchronously. Only the results that have been completed are polled at the end. When the interval is greater than 1, pay attention to whether the sampling coincides with the simulation step or the queue cycle. Repeat the last command using the same warm-up directory, and verify `restored` and `ready` in the log. The number of process restarts on this machine is 0, 2, and 2 respectively, and AO and display conversion are both completed. All modes now use the same renderer target. For an offline build select `--config=render-aot`.

On December 18, 2026, Apple M1 Max, Metal, and 4× MSAA will be utilized. The official interface will use a resolution of 2560×1440 for the main interface and 3840×2160 for other scenarios. Each cycle will last 14 seconds, with the same program being used in the order of normal, automatic, automatic, and normal again. The following averages are based on two complete cycles of real-world data, excluding any interference from compilation processes and GPU query-related issues.

| Formal window | Normal | Auto |
| --- | ---: | ---: |
| FPS from seconds 3–12 | 116.33 | 115.11 |
| FPS from seconds 10–13 | 113.98 | 114.14 |
| The interval between subsequent displays is P99 | 16.67 ms | 16.67 ms |
| The subsequent segment exceeds 11.11 milliseconds | 36 / 682 | 35 / 682 |
| The average delay time for the latter phase, as indicated by P50 | 28.28 ms | 28.21 ms |

The difference between the two groups in the latter stage is only one budget overrun interval. The adjacent replays of the second group have all dropped to approximately 110 FPS, with fluctuations between rounds exceeding the policy's tolerance. Keep the default setting for regular dispatch. In the diagnostic cycle that uses GPU frame-by-frame sampling, the 3D GPU P50 for the 353 valid samples in the latter stage is 7.55 ms, the P95 is 8.74 ms, and the maximum is 9.41 ms. The 3D GPU span at frame 1215 is 9.41 ms, which exceeds the 120 Hz refresh cycle of 8.33 ms, with a display interval of 16.67 ms. The GPU viewport span does not include UI synthesis and system rendering, so the frame delay cannot be explained separately.

At 3840×2160 offscreen, four runs per version averaged 115.45 and 115.48 FPS for the final 360 frames. Both versions averaged 107.90 FPS for the 96-frame spell sequence. All 58 frame pairs at three output sizes on the default path were byte-identical. These measurements do not establish sustained 4K presentation at 90 FPS.

### UI and 3D timelines, tiled rendering and temporal reconstruction

Set the following environment variables before the same replay command. Only one set should be selected each time it starts. Save the data for each round in a separate directory. [Engine description](../../docs/engine-production.md#viewport-outputs-temporal-reconstruction-and-tiled-rendering) lists the viewport conditions and failure strategies.

| Mode | Configuration | Scene grid size |
| --- | --- | --- |
| Native | Default | 3840×2160 |
| Direct sRGB | `XRACK_TILE_RESOLVE=1` | 3840×2160, omitting independent HDR parsing in eligible viewports |
| Fixed 75% | `XRACK_RENDER_SCALE=75` | 2880×1620, time-domain reconstruction to 3840×2160 |
| Dynamic | `XRACK_RENDER_SCALE=auto` | 65% to 100% per axis, adjusted based on GPU availability |

```sh
out="$(mktemp -d)"
XRACK_FRAME_PROFILE_DIR="$out/game" XRACK_GPU_PASS_INTERVAL=1 "$bin/play" --window-bench 14
python3 -B tools/profiling/window_presentations.py "$out/game" --warmup 10 --seconds 3 --target-fps 90
XRACK_DRAW_TRACE=1 XRACK_RENDER_SCALE=75 "$bin/frame_bench" --window-replay --uhd \
  --surface 3840x2160@2 --samples-per-tick 6 --skip 188 --warmup 12 --frames 60 \
  --queue-depth 2 --retire-trace --pass-csv "$out/scene.csv" 2>"$out/log"
```

The native window generates both `window-*.passes.csv` and `window-*.gpu.csv`. The former is summarized by viewport and pass, while the latter retains the relative timestamps and rendering categories frame by frame. The above offscreen commands correspond to `scene.csv` and `scene.csv.gpu.csv`. GPU queries are added to the boundaries of the rendering or calculation pass, and the results are obtained through asynchronous readback in the same queue, avoiding the need to wait frame by frame for measurement. The time taken for replication and system rendering cannot be inferred from these intervals. You can check the actual path taken by referring to fields such as `raster`, `samples`, `tile`, `reconstructed`, `history`, `bindings`, etc. The cumulative count includes the warm-up time.

In the Apple M1 Max and Metal fixed-window diagnostic replay, there were 355 GPU samples over the 10–13 seconds period. The median time for 3D and UI operations was 7.12 and 5.89 ms, respectively. The median overlap time was 4.88 ms, and the median time span from the earliest to the latest operation was 8.15 ms. The GPU rendering duration at frame 1224 was 9.52 ms, with an actual display interval of 16.67 ms. The adjacent frame at frame 1223 had durations of 9.72 and 8.33 ms. The display rhythm also depends on the timing of queuing and refreshing. Long-frame analysis should align frames with the same frame number, while preserving the adjacent frames.

On December 18, 2026, the native window benchmark used a 2560×1440 resolution with 4× MSAA. The tests were conducted with one round of concurrent compilation markers and complete confirmation of the display. The display resolution was below 4K, so it is not possible to verify the display performance of the native 4K panel based on this information.

| Mode | 3–12 seconds actual FPS | Actual FPS in the latter 10–13 seconds | The subsequent period exceeds 11.11 milliseconds |
| --- | ---: | ---: | ---: |
| Native 4K scenario | 119.11 | 118.66 | 4 / 355 |
| Direct sRGB | 115.89 | 106.93 | 39 / 319 |
| 75% of the time domain is reconstructed | 119.78 | 120.00 | 0 / 359 |
| Dynamic reconstruction | 119.33 | 119.33 | 2 / 357 |

At a fixed 75% scale, 2 intervals between seconds 3–12 still exceeded budget. All 58 default frame pairs at three sizes matched the preceding version exactly. Another 25 forced hybrid-culling pairs at 4K matched as well. For 25 pairs per 4K configuration, direct sRGB had a mean absolute difference of 0.0074 per channel and a maximum of 87. Reconstruction at 75% averaged 0.202 with a maximum of 183. Values use a 0–255 scale and include unchanged UI regions. Inspect moving edges and small objects separately.

When Ironwood performs forced mixing culling, there are 443 dispatchings for post-processing with warm-up, and 296 bindings are reused. The number of drawing commands increased from 46,748 to 68,107. The default retention scale threshold is maintained. In tests with 8,192 independent instances, the completion time for frames in both workgroups when the camera is moved is approximately 0.76 ms. The large group reduces serial processing within the group, and the existing tests do not show a stable acceleration in full-frame rendering.

Another measurement: 3840×2160 full-size offscreen output, fixed 20 Hz simulation, 6 frames per step interpolation, dual-frame queue. Exclude rounds where compilation interference is detected. The FPS here includes both UI and simulation. The timing is recorded until the GPU queue is empty. P99 represents the arithmetic average of the intervals between each round, including host scheduling fluctuations.

| Mode | Later stages of FPS | Later stage: P99 | Skill-based FPS | Skill level: P99 |
| --- | ---: | ---: | ---: | ---: |
| Previous version | 106.19 | 12.38 ms | 101.10 | 19.99 ms |
| This version is defaulted | 105.74 | 15.87 ms | 97.31 | 17.27 ms |
| Direct sRGB | 106.99 | 12.18 ms | 97.09 | 12.53 ms |
| 75% of the structure was rebuilt | 129.23 | 10.76 ms | 119.49 | 12.57 ms |
| Dynamic reconstruction | 137.41 | 13.99 ms | 125.47 | 14.13 ms |

The latter section has 360 frames. The upper version has two rounds, and the default and direct sRGB versions each have four rounds, with additional rounds for reconstruction. The skill section has 96 frames, with four rounds in the default setting, and additional rounds for other sections. In the additional four alternating skill replays, the upper version has an average of 98.22 FPS, while the current version has an average of 101.18 FPS. The direction is different from the overall average. The current data is not sufficient to determine whether the default path provides stable benefits. In the complete output, the fixed 75% of the latter section has 7/718 cases that exceed 11.11 ms, and in the dynamic mode, there are 27/718 cases. The reconstruction improves throughput, but it is still necessary to consider the image quality and the number of frames when making a choice.

### Quality settings and moving edges

The game and `frame_bench` share the renderer’s [Image quality settings](../../docs/engine-production.md#viewport-outputs-temporal-reconstruction-and-tiled-rendering). Native resolution is the default. Accepted values include `native`, `quality`, `balanced`, `performance`, `auto` and integers from 50 to 100. CLI arguments override environment variables. `--4k` sets a 3840×2160 output target in the game. The window benchmark always renders 3D at 4K and records the actual surface dimensions separately.

```sh
bazel run //examples/ironwood:play -- --4k --quality auto
bazel run //examples/ironwood:play -- --4k --quality balanced
bazel run //examples/ironwood:frame_bench -- --quality 75 --window-replay --uhd \
  --surface 3840x2160@2 --samples-per-tick 6 --skip 188 --warmup 12 --frames 60 \
  --queue-depth 2 --retire-trace
```

By comparing `--quality 75` and `--quality balanced`, it can be seen that the same 2880×1620 scene input and 4K output are maintained, with only the historical sampling method being different. The former uses camera reprojection. The latter additionally draws objects' motion vectors and checks surface IDs and historical depths. 85% of the corresponding options are similar to `--quality 85` and `--quality quality`. `XRACK_DRAW_TRACE=1` is used to check the number of motion drawings and the number of frames with motion history. Dynamic resolution uses camera reprojection to avoid additional motion channels from affecting the GPU's time budget.

`XRACK_RENDER_SCALE=auto` is still valid. Currently, the budget covers the time taken for scene rendering and UI drawing, with a default value of 10 ms. Older versions used the 3D viewport time and a budget of 8 ms. The previous records remain under the original measurement conditions. Each adjustment can be reviewed in `.render.csv`, `scale_feedback_ns`, `scale_presentations`, and `scale_switches`.

On the same Apple M1 Max, the image quality was compared by using the same 4× MSAA, shadows, and AO. The output was set to 3840×2160 offscreen. The latter half consisted of 360 frames, while the skill segment consisted of 96 frames. The throughput was recorded in the GPU queue. All values were the average of two rounds, with the performance segment of the skill segment being the result of one round. The scene input for the automatic mode changed, and the latter half of the offscreen output ended with a resolution of 2496×1404.

| Parameter | The latter stage of completing FPS | Skill level completion in FPS | Post-completion interval: P99 |
| --- | ---: | ---: | ---: |
| `native` | 112.81 | 105.05 | 11.46 ms |
| `quality` | 103.02 | 97.64 | 11.74 ms |
| `balanced` | 116.86 | 111.05 | 10.51 ms |
| `performance` | 157.08 | 147.29 | 8.19 ms |
| `auto` | 151.92 | 133.20 | 8.94 ms |
| `75` | 138.18 | 129.64 | 9.64 ms |

Under an occlusion of 75%, there is additional overhead in the motion vector calculation. Taking frames 206–213 as examples, there are 1,270,361 pixels where the change in any RGB channel between adjacent frames is at least 16 levels. The average absolute error of the camera mode for the RGB values of these pixels is 0.802, and the balance factor is 0.689. The average absolute error of the RGB change between adjacent frames is 0.977 and 0.857, respectively. The units are 8-bit channel values. Although the error in the motion area has decreased, it is still necessary to perform visual verification for any flickering at the edges and occlusions.

The official window uses a different 2560×1440 resolution, calculated based on the Metal rendering time. The auto mode has been reduced from 3840×2160 to 3648×2052, 3456×1944, and 3264×1836, a total of three times. The average FPS during the 10–13 seconds of actual display is 119.33, and out of 357 intervals, 2 exceed 11.11 ms. This result is a single-round short-term observation and cannot be used to ensure the consistent performance of native 4K panels.

### Investigating slow frames at native resolution

The native mode maintains the scene resolution. The following replay uses an output of 3840×2160 and 4× MSAA. The adaptive resolution and direct sRGB are disabled during the comparison. The native quality is explicitly selected. The warm-up starts after the 189th simulation step. There are ten warm-up steps, followed by sixteen test steps, with six frames per step.

```sh
bazel build //examples/ironwood:frame_bench
bin="$(bazel info bazel-bin)/examples/ironwood"
out="$(mktemp -d)"
XRACK_DRAW_TRACE=1 XRACK_TILE_RESOLVE=0 "$bin/frame_bench" --quality native \
  --window-replay --surface 3840x2160@2 --uhd --samples-per-tick 6 --queue-depth 2 \
  --skip 189 --warmup 10 --frames 16 --retire-trace --pass-csv "$out/pass.csv" \
  >"$out/result.csv" 2>"$out/frames.log"
python3 -B tools/profiling/frame_hotspots.py "$out/frames.log" --depth 2 \
  --target-fps 90 --timeline "$out/pass.csv.gpu.csv"
```

`--pass-csv` is used for independent diagnostic replay. When measuring throughput, remove this option and the corresponding file name. Also, remove `--timeline` from the analysis commands. Changing the step count to `--skip 188 --warmup 12 --frames 60` allows for the measurement of the last 360 interpolated frames. The first completed frame has no predecessor.

- In the log, the number `producer` corresponds to the frame that initiates the update and encoding. `retire` corresponds to the earliest completed frame in the queue. In a dual-frame queue, the completion interval of 17 may include the encoding of the 18th frame and the update of the 19th frame. The 18th frame is located in sub-frame 5 of step 202. Do not directly attribute the latency seen in the 17th frame to the 17th frame's rendering.
- For the control group, set `XRACK_PAINT_PREWARM=0`. Only disable the warm-up for the newly added regular brush. Use `XRACK_PIPELINE_TRACE=1` to check the status of the template for the first request. The creation time is already included in the request and encoding time. When counting the actual number of rendering threads created, exclude background work.
- Set `XRACK_LIGHT_GRID=packed` or `XRACK_LIGHT_GRID=gpu` to check the CPU compact partition and GPU generated mask respectively. Steps 210–214 have 33 lights, which can be verified using `XRACK_VIEWPORT_TRACE=1` for the 900-grid layout. The regular benchmark does not use SSAA, so it is not possible to verify the display conversion fusion through this method.

The following commands measure and restore full-frame strategies with the live XRG build. Keep device, format, lighting and UI settings fixed. The precompiled submission table preserves ordering for every selected strategy. The GPU controller accepts only complete measurements whose frame signatures agree.

```sh
bazel build //examples/ironwood:frame_bench
bin="$(bazel info bazel-bin)/examples/ironwood"
out="$(mktemp -d)"
for mode in tune auto; do
  XRACK_XRG_VIEW="$mode" XRACK_XRG_TRACE=1 \
    XRACK_XRG_PROFILE_CACHE="$out/profile" "$bin/frame_bench" --quality native \
    --window-replay --surface 3840x2160@2 --uhd --samples-per-tick 6 --queue-depth 2 \
    --skip 188 --warmup 12 --frames 60 --retire-trace \
    >"$out/$mode.csv" 2>"$out/$mode.log"
done
```

[Implementation at the engine level, switches, and applicable boundaries](../../docs/engine-production.md#lighting-compositing-and-submission-at-native-resolution).

#### Native 4K results

Apple M1 Max, Metal, 3840 × 2160 resolution without screen display, 4× MSAA, with PCF16, AO, animation, and UI features retained. For the old version and this new version, four independent processes are used for replaying each session. Consecutive sessions where concurrent compilation, testing, or other game windows were active during the sampling period are excluded. Individual GPU performance metrics are not included in the following table. The average values for FPS and P99 are taken from each session. There is only a 95% interval between completed tasks in each session, and the latest P99 value is equal to the maximum value of that session. Sessions that exceed the budget are counted as such if the interval is greater than 1000 / 90 ms.

| Replay | Old version → This version of FPS | Previous version → This version of P99 (ms) | Previous version → Current version: Overbudget interval |
| --- | ---: | ---: | ---: |
| Skill segment, 96 frames per round | 109.54 → 109.31 | 12.65 → 14.30 | 8/380 → 7/380 |
| Later stage, 360 frames per round | 117.31 → 117.28 | 10.05 → 10.13 | 7/1436 → 7/1436 |

The warm-up for the brush, which is a new feature in the switch settings, is applied to all four wheels. The rendering thread synchronization at the 18th frame has reduced from 5 occurrences per wheel to 0 occurrences. The average encoding time has decreased from 9.19 ms to 4.40 ms. Correspondingly, the completion interval at the 17th frame has reduced from 11.53 ms to 8.60 ms. The cumulative number of program caches with warm-up has increased from 84 to 86. There is no significant improvement in the average time for the entire frame. Among the 7 instances of exceeding the budget in the default path, step 201 occurred 3 times, with associated updates taking 7.82–7.93 ms. Step 209 occurred 4 times, with queue waits ranging from 8.05–9.76 ms. The waiting time itself cannot determine the specific GPU bottleneck.

The partition for the compact CPU and GPU were measured twice, with average values of 117.66 and 117.22 FPS respectively for P99, which were 9.85 and 17.18 ms respectively. The original partition was retained as the default value. This time, 261 pairs of RGBA8 images with different resolutions were compared using the same simulation step. All bytes were identical, with 213 pairs being 4K. These pairs included all candidates that were compared in the same steps. Since there was no real window display during the lock screen, these data cannot prove that the stability can reach 90 FPS on the screen.

### Late combat updates and canvas compositing

During the replay of step 201, the scout will receive an order to occupy a target cell. [Eight-direction path finding](../../crates/xrack-runtime/src/world/grid.rs) sets a lower limit of 9 × 9 cells around the target. Only candidates that have been removed from the priority queue can be terminated before reaching this limit. If there are closer unattainable spaces nearby, the search will continue. The rules of retaining the closest reachable target, equal division, diagonal corners, and one-way edges are still applicable.

- Fix the order and appearance of the complete entity for fixed analog steps. In intermediate frames, use [SceneRows::update_changed](../../crates/xrack-game/src/presentation.rs) to update rows where the position, orientation, or animation phase has changed. If the row order changes, the model is replaced, or a complete snapshot is used when using the real-time interpreter, the additional models of the flying unit still use the same interpolation phase.
- [field of view projection](vision.rs) compares the brightness of each row and the explored state. The small map only recalculates the rows that have changed. The war fog is located by projecting according to the elevation, and then the horizontal filter is applied before expanding two rows above and below. Switching the terrain will reconstruct the projection. The game's sighting algorithm, map size, and filtering kernel remain unchanged. Both complete images will still be submitted during release.
- [Canvas synthesis](../../docs/engine-production.md#canvas-drawing-and-layer-dependencies) combines screen rendering according to the actual texture reading and writing order. This option is disabled when using the same executable file with `XRACK_LAYER_SCHEDULE=0`. The new features such as early termination and incremental projection are not affected by this switch.

The replay uses the same native replay and double-frame queue as before. When checking step 208–209 separately, first select the completed frame, and then associate the encoding and update of the next two frames. The delay caused by the CPU's update being completed earlier also increases the waiting time. Therefore, it is necessary to compare the completion interval with the actual rendering interval. The GPU rendering and performance timing are carried out in turns.

#### Regression measurements

Apple M1 Max, Metal, fixed seeds 33471, 4× MSAA, retaining all lighting, shadows, AO, and UI. The regular version and the new version each run in two separate windows, in the order of old, new, new, old. The actual rendering of Metal is taken from the 10–13 seconds. The system's surface size is 3456 × 2168, while the internal raster size is 3840 × 2160. This can be used to verify native 4K scene rendering, but it cannot be used to infer the screen performance on physical 4K monitors.

| Formal window | FPS average | Mean value of each P99 round | Presentation interval exceeding 11.11 milliseconds |
| --- | ---: | ---: | ---: |
| Previous version | 118.00 | 16.67 ms | 12 / 709 |
| This version is defaulted | 118.66 | 16.67 ms | 8 / 710 |
| This edition features a compact partition for the CPU | 119.00 | 8.35 ms | 6 / 712 |

The two rounds of separate measurements for the compact partition still have a presentation interval of 16.67 milliseconds. The remaining part after the screen is measured in four rounds. The average FPS for the compact partition is 109.27, and the performance varies with the load. It is left as an optional setting. The average of 119 FPS cannot be used as a guarantee that each interval will meet the 90 FPS budget.

The actual 3840 × 2160 screenless targets use the same battle input. There are four valid replays for both the old and new versions. The GPU query is measured separately. In the table, P99 refers to the average of the last rank P99 per round, with the time unit being milliseconds.

| Replay | Old version → New version FPS | Old version → New version of P99 | Intervals over budget |
| --- | ---: | ---: | ---: |
| Skill level | 106.39 → 105.90 | 15.83 → 11.23 | 14/380 → 11/380 |
| Post-fight period | 113.41 → 112.47 | 12.22 → 13.80 | 17/1436 → 12/1436 |

- The average CPU update time for frame 5 in step 201 has decreased from 8.09 ms to 3.87 ms. The waiting time for P99 in steps 208–209 has decreased from 10.45 ms to 3.97 ms. When the layer dispatch is disabled, this waiting time becomes 8.85 ms, based on two rounds of samples.
- In the new version, there is a completion interval of 50.32 ms at the last stage. The associated encoding time is 43.31 ms. The concurrent compilation during sampling was not confirmed, so this round is retained. The reason for this interval remains to be determined. The overall frame throughput has not improved.
- In the comparison of independent skill segments and GPU timestamps, there are 96 frames per round. The number of frame draws on the canvas has decreased from 362 to 271, while the number of draws for offscreen layers has remained constant at 170. The GPU timestamps may overlap, and the change in the number of draws does not correspond to changes in bandwidth or frame rate.
- A total of 230 pairs of images were examined for four different sizes. Among them, 138 pairs were 3840 × 2160 pixels. All RGBA8 byte consistency checks included the default setting, single-item diagnosis, compact partition, and optional MLIR. The tests were conducted at the same time points in multiple modes.

```sh
bazel build //examples/ironwood:play
bin="$(bazel info bazel-bin)/examples/ironwood"
out="$(mktemp -d)"
XRACK_FRAME_PROFILE_DIR="$out" "$bin/play" --window-bench 14 --4k --quality native
python3 -B tools/profiling/window_presentations.py "$out" --warmup 10 --seconds 3 --target-fps 90
```

### The 33rd light and slow frames during recording

The replay of the native quality continues to use 960 partitions at 33 lights. A directional light that covers all spatial partitions will reserve its own marker position, and after decoding, it will return to its original order and scope. If there are no suitable directional lights, double-word partitions will still be used. The single-projection material generated by Naga only requires one high bit at 33 lights. The optional XRG and the common Rust backend are implemented together.

| Compare options | Optimization only for those that are turned off |
| --- | --- |
| `XRACK_LIGHT_GRID=legacy` | Directional light borrowing, back to the double word mask |
| `XRACK_LIGHT_TAIL=0` | Traversal of individual high-position light sources |
| `XRACK_VIEW_IMAGE=0` | Large-scale pre-multiplication texture-specific pixel shader |
| `XRACK_UI_BIND_CACHE=0` | UI texture bind group can be reused across frames |
| `XRACK_WINDOW_RESOLVE=0` | Write directly to color attachments in Metal offscreen queues of equal size |

Both window-based and offscreen recordings can distinguish between the clock time of the recording and the CPU time of the current thread. When there is a significant difference between the two, it is necessary to check the thread dispatch, locks, and driver calls. This portion of time should not be attributed to the GPU. The previous single-frame sample, which lasted 43.31 ms, did not include segmented timing, so it is impossible to determine where the pause occurred in the future.

```sh
bazel build //examples/ironwood:frame_bench //examples/ironwood:play
bin="$(bazel info bazel-bin)/examples/ironwood"
out="$(mktemp -d)"
"$bin/frame_bench" --quality native --window-replay --uhd --surface 3840x2160@2 \
  --samples-per-tick 6 --queue-depth 2 --skip 188 --warmup 12 --frames 60 \
  --retire-trace > "$out/fps.csv" 2> "$out/frames.log"
python3 -B tools/profiling/frame_hotspots.py "$out/frames.log" --depth 2 --target-fps 90
XRACK_FRAME_PROFILE_DIR="$out" "$bin/play" --window-bench 14 --4k --quality native
python3 -B tools/profiling/window_presentations.py "$out" --warmup 10 --seconds 3 --target-fps 90
```

Replace the corresponding parameters in the offscreen command with `--surface 3456x2168@2 --skip 196 --warmup 10 --frames 12`. This allows for the playback of the skill segments in the zoomable window. `forward_lights` records the actual number of lights in the last forward viewport. The offscreen recordings are aligned with the production frame, and the window uses the same column names as `.render.csv`. For more details, see [Engine options](../../docs/engine-production.md#lighting-compositing-and-submission-at-native-resolution).

#### Offscreen comparison

The following results were generated using the Apple M1 Max and Metal. The seed number is 33471. The parameters include 4× MSAA, PCF16, AO, animation, and UI. Each version was run four times, with the process restarted after each round. The sequence is old, new, new, old, repeating twice. Both the screen resolution and the target resolution are 3840×2160. The table shows the average values for each round. The time spent beyond the budget was calculated based on the total number of iterations, with a budget of 11.11 ms per iteration. GPU queries ran in separate processes.

| Replay | Old version → New version FPS | Old version → New version of P99 | Over budget, previous → current |
| --- | ---: | ---: | ---: |
| Skill segment, 96 frames per round | 106.89 → 115.31 | 10.83 → 10.17 ms | 0/380 → 1/380 |
| Later stage, 360 frames per round | 111.57 → 113.44 | 11.18 → 12.16 ms | 12/1436 → 16/1436 |

In the new version of the backend, there was a series of consecutive long frames around step 249, which were retained in the statistics. The slowest rendering of the four rounds was recorded at 15.22 ms, which is not as fast as the previous record of 43.31 ms. The renderer reused 47,772 bind groups across the four rounds of rendering, and 448 new bind groups were created. In the additional two rounds, after disabling reuse, 24,110 new bind groups were created. The cross-frame cache reduced the workload of binding operations, and it is not possible to infer an improvement in rendering speed from the number of repetitions.

The size of the zoom window is measured twice independently for each switch. There are 72 frames in each round, with 30 frames featuring 33 lights. The completion intervals observed by the host are calculated only for these frames, with an average of 8.58 ms. The recovery time for the old partition is 9.09 ms, while the time for disabling single-high optimization is 9.48 ms. The time for disabling the special texture processing program for large images is 8.85 ms. The benefits of these changes overlap. Direct writing of color attachments is only effective in the same-sized Metal offscreen queues. The zoom window still uses separate scene textures.

The default version involves checking 159 pairs of RGBA8 images. Optionally, MLIR can be used to check an additional 36 pairs. All pairs must be identical bit by bit. This includes repeated comparisons for the same simulation steps across different paths and sizes. Those runs predate the unified renderer. Current game windows and offscreen benchmarks both use MLIR on supported desktop builds.

#### Pipeline warm-up fixes and window verification

In the above comparison, around the 7.5th second of the window, there are 8 pipelines and 2 pipelines that are created synchronously. The first frame takes only about 7 ms to create. The vertex entry used for rendering to the window is different from that used for rendering to individual images. The auxiliary layer uses RGBA8, while the window may use BGRA8. The background tasks are now warm-up according to the target format and actual rendering direction. In the revised two rounds of windows, there is no synchronization in the creation of these frames. Around the 6.5th and 6.7th seconds, there is still a creation that lasts less than 1 ms.

On the Apple M1 Max, the same Chinese interface, materials, and seeds are used. The extracted game windows include both older versions, final versions, and other versions of the game. There is also a separate window for verifying intermediate versions. The time is presented using the system’s Metal rendering technology, and all statistical intervals match the actual rendering results. The window resolution is 3456 × 2168, and the 3D rendering resolution is 3840 × 2160, with 4× MSAA effects retained.

| Interval | FPS, previous → final | Latest version vs. previous version: maximum interval (in milliseconds) | Interval exceeding 11.11 ms |
| --- | ---: | ---: | ---: |
| Seconds 10–13 | 118.50 → 120.00 | 16.67 → 8.344 | 9/711 → 0/718 |
| Seconds 2–13 | 119.50 → 120.00 | 16.67 → 8.344 | 11/2626 → 0/2636 |

The two intervals overlap. In the final version, there were 60 frames recorded during two rounds, with 33 lights displayed, and the corresponding display intervals did not exceed 8.335 ms. The longest recording times for seconds 2–13 were 10.51 and 10.26 ms respectively. In another early diagnosis with concurrent compilation, the recording took 73.64 ms, while the actual runtime of the current thread was 4.53 ms. This sample only shows that there may be a significant difference between the wall clock time and the thread time, and it cannot be used to determine the cause of the pause in the older version.

The final version measured two additional full-size frames with dimensions of 3840 × 2160, resulting in an average frame rate of 116.89 FPS per skill segment. There were 0/190 frames that exceeded the budget, with an average frame rate of 119.50 FPS per skill segment. Additionally, there were 5/718 frames that exceeded the budget. The independent testing for the final version was separate from the previous four rounds. For both normal and MLIR paths, 216 pairs of phase-matched frames were reviewed, covering the period from the initial rendering to the appearance of the 33rd light. Together with the 195 pairs before the warm-up correction, this brings the total number of byte-level consistent pairs to 411. Multiple paths may overlap at the same time.

The results for the short period of time do not represent the long-term stability of physical 4K screens. They also do not include data from initial cold starts. The examples used in the comparison period underwent other localization adjustments. The measurements were taken from the same Ironwood source code at the beginning of this round.

### Interactive simulation and replay

Native play uses a simulation worker for smooth local games, ordinary duels
and rooms. Compare the same starting position with simulation on the window
thread by adding `--inline-simulation`. The switch leaves interpolation enabled.
Use `--fixed-poses` to inspect fixed steps without display interpolation.

```sh
bazel run --config=fast-ui //examples/ironwood:play -- --seed 33471
bazel run --config=fast-ui //examples/ironwood:play -- --seed 33471 --inline-simulation
```

[The player](player_thread.rs) transfers ownership of the battle for one
step at a time. Display samples poll for completion and can keep drawing
the last published scene. An order, pause or catch-up tick waits for the
previous step before touching the world. UI callbacks, the HUD and audio
stay on the window thread. A Studio inspector that shares the battle
keeps stepping locally. Network sessions process packets on actual ticks
and never speculate about future orders.

A deterministic four-seat replay already knows the command stream. It can
compute one tick ahead and publish the result at the next fixed boundary.
The benchmark reports worker time separately from publication time. Do
not add them to estimate input latency. Compare `frame_bench` runs with
and without `--inline-simulation` to isolate scheduling from rendering.
The headless simulator also has a separate throughput test.

```sh
bazel run --config=fast-ui //examples/ironwood:simulate -- --threaded-battle 96 --ticks 80
```

The worker creates the same four-seat battle as the frame benchmark. The
host permits two outstanding ticks and verifies the returned tick numbers.
The final digest describes simulation state. The reported duration excludes
rendering. The interactive game still owns its live UI projection. A
headless worker can run without hosting a window.

### Retained HUD and local visibility updates

Repeated HUD rows such as health bars can replay an ordered stack of rectangle fills. The renderer checks the immutable row identity, paint order, geometry and visibility and applies the current clips. An unsupported material or effect takes the normal paint path. The `fill_stacks` line from `frame_bench` reports recorded and replayed stacks including warm-up. These are CPU paint commands. A replay still incurs raster and GPU submission work.

[Visibility](vision.rs) keeps each stationary observer's contribution. When an observer departs, only the old footprint's row spans need repair. Newly visible observers can compute line of sight in parallel. A terrain or canopy edit discards stale footprints. The tactical map uses horizontal spans and the separable fog filter expands damage by two pixels on each axis. Map images are still published as complete snapshots.

The typed host shares fixed-step translation segments with the instance renderer. The renderer can sample position words on the GPU while retaining exact scene values for the rest of the frame. The live host keeps the value-snapshot path. Animated shaded passes can reuse pages of 32 commands when a neighboring model or joint binding changes. Teleports, roster changes and clip switches continue to follow the original pose rules.

The MLIR scene plan can annotate a passive rectangle repeat with
`xr.repeat_instances = "fill"`. AOT and the interpreter preserve its row
order and visibility. Runtime validation selects the instanced path only for
eligible fills. `planned_fills` counts accepted declarations across rows,
while `gpu_markers` counts actual GPU instances. These counts can differ.

The replay log reports actual activity. Check `motion dispatches`, `words` and `track_reuses` for the compute path, `opaque_pages` for partial bundle replay and `gpu_markers` for instanced opaque markers. The marker path is restricted to small, unclipped square-corner fills on supported transforms. Rounded bars, gradients, text and unsupported clips retain the painter path.

For a fixed replay at 20 simulation steps and 60 requested samples per simulated second, run

```sh
bazel run --config=fast-ui //examples/ironwood:frame_bench -- \
  --window-replay --uhd --surface 1280x720@1 --battle-size 96 \
  --skip 4 --warmup 32 --frames 43 --queue-depth 2 --samples-per-tick 3 --retire-trace
```

This records 129 measured samples. The two-deep queue overlaps CPU and GPU work. Use the native presentation trace below to assess display deadlines. For a serial diagnostic, omit the last three options and add `--battle-csv /tmp/ironwood-battle.csv` to separate simulation, routing and publication.

### Skeletal animation and retained character poses

Use the same fixed four-seat battle for a native and an interpreted replay.
Run these commands from the repository root. The second target links the
live interpreter directly. Add `--cpu-palettes` to either invocation for
the reference joint matrices. All three paths keep vertex skinning enabled.

```sh
args=(--window-replay --uhd --surface 1280x720@1 --battle-size 96 --skip 4 --warmup 32 --frames 43 --queue-depth 2 --samples-per-tick 3)
bazel run --config=fast-ui //examples/ironwood:frame_bench -- "${args[@]}"
XRACK_LIVE_FILE="$PWD/examples/ironwood/ironwood.xr" bazel run --config=fast-ui //examples/ironwood:frame_bench_live -- "${args[@]}"
```

The `skeleton` line includes warm-up. `dispatches` counts batches of GPU
jobs, `palettes` counts newly composed poses and `hits` counts resident
poses. `bytes` covers the job list, joint samples and inverse bind uploads.
`legacy_uploads` counts reference palette uploads. Check these counters
before attributing a timing difference to GPU animation.

For native presentation feedback, start a separate window for each host.
Keep the display unlocked and avoid running a build during measurement.

```sh
for host in play play_live; do
    dir="$PWD/.tools/ironwood-window/$host"
    mkdir -p "$dir"
    XRACK_FRAME_STREAM=1 XRACK_FRAME_PROFILE_DIR="$dir" bazel run --config=fast-ui "//examples/ironwood:$host" -- --window-bench 14 --battle-size 96 --queue-depth 2 --quality native
    python3 tools/profiling/ironwood_session.py "$dir" --target-fps 60 --warmup 4
done
```

The window includes real loopback network scheduling. Compare its
presentation intervals and missed deadlines across runs. Use the fixed
replay for pixel comparisons because live matches can advance at different
times.

### Four-player combat and sustained performance

The `--battle-size` field specifies the number of combat units for each faction, with values ranging from 8 to 96. The official game window displays from the Western Commander's perspective. The command, battle, verification, and rollback logic for a single server and four independent TCP clients are reused in a normal room. Four seats are controlled by commands sent by the script, while the three background clients do not have separate rendering windows. The port is assigned by the system using the IPv4 loop address, and no test rules are enabled in normal rooms.

The combat unit quota does not include workers, resources, buildings, and wild monsters. Two armies combat in the middle lane, with a check on the death supplies every ten simulated steps. The reinforcement force checks the collision range of the terrain and existing units, which is constrained by available positions, resulting in changes in actual troop numbers. The test uses existing skills, attacks, navigation, animations, and war fog. Automatic troop replenishment is only used to continuously generate rendering load and cannot be used to measure the economic balance of normal matches.

```sh
bazel build //examples/ironwood:play
bin="$(bazel info bazel-bin)/examples/ironwood"
out="$(mktemp -d)"
XRACK_FRAME_STREAM=1 XRACK_FRAME_PROFILE_DIR="$out" \
  "$bin/play" --window-bench 120 --battle-size 32 --4k --quality native \
  --queue-depth 2 >"$out/play.log" 2>&1
python3 -B tools/profiling/ironwood_session.py "$out" --target-fps 90 >"$out/summary.json"
```

During multi-person measurements, `--window-bench` uses the wall clock seconds calculated from the first game callback. The game window must remain visible on the foreground. The file is read after the measurement ends. The tool checks for log trailers, lost events, unmatched presentation receipts, and duplicate times. `full` provides the full measurement results. `selected` starts counting from the 3rd second by default. `minutes` and `seconds` provide information on the distribution of time spent on different tasks. The surface size may vary during window initialization and transitioning to full screen. The display clock is counted separately from the host submission clock. They cannot be directly subtracted. When there is no valid Metal rendering time, the FPS value is empty.

One `match` record per second, including the number of milliseconds elapsed, the simulation steps of the main client, the online mask, the simulation steps of the other three clients, the total number of corrections, the number of battles on both sides, the number of scene projection rows, the number of objects in transit, the number of damage text entries, the total number of reinforcements, the number of applied commands for each of the four seats, and the current room summary. The projection rows may contain static objects. The network delivery progress of different clients may differ slightly. This mode allows for the verification of cross-socket battles and display load, as well as the measurement of cross-machine delays, packet loss, heterogeneous devices, and multiple GPU clients.

#### Two-minute comparison and fixed-step replay

The daily regression process lasts for 120 seconds per round, with the entire process being recorded. For tests involving system samplers across two rounds, `--warmup 20 --seconds 98` is used to compare the stability of the results. The stages of initialization, sampling period, and exit stage are still included in `full`.

```sh
bazel build //examples/ironwood:frame_bench
bin="$(bazel info bazel-bin)/examples/ironwood"
"$bin/frame_bench" --window-replay --uhd --battle-size 32 --quality native \
  --surface 3840x2160@2 --skip 90 --warmup 8 --frames 24 --samples-per-tick 6 \
  --queue-depth 2 --retire-trace
```

Fixed-step replay shares resources with the room, including troops, reinforcements, command generation, and battle simulation. The replay delivers commands in a fixed simulation step, eliminating network jitter, making it easier to compare frames by frame. It cannot be used to measure real-world network latency or window frame rate. Use `--capture` for per-pixel checks, and remove `--retire-trace`. The seeds, warm-up, and interpolation sample numbers for the two replays should be consistent.

In [Role packaging tool](pack_characters.py), five nodes with adjacent, opaque, the same material, and the same skinning for specified characters are merged at build time, while the original model is retained. Weapons, equipment without shared skinning, and independent animation targets are not merged. The merged drawing components no longer have their original mesh numbers, and other assets that rely on component-based picking cannot be directly applied. The hash values of the original and derived files are provided in [SOURCES.json](assets/SOURCES.json). `bazel run //examples/ironwood:prepare_assets` can prepare corresponding resources for the editor.

#### Two-minute window results

On the Apple M1 Max, tested a four-seater battle with 32 combat units on Metal and a formal window. The scene was rendered at 3840 × 2160 resolution, with 4× MSAA, PCF16 shadows, AO, and animation interpolation. The inner screen had a resolution of 3456 × 2168. Dynamic resolution was turned off, and the optional MLIR rendering path was not enabled. Each round took about 14 seconds to start, and the system `sample` captured the call stack for 4 seconds. Except for the overall FPS, all statistics in the table are from seconds 20–118.

| version | Throughout the entire process, FPS | Interval-based FPS | Presentation interval: P99 | Exceeding 11.11 ms | Prepare and submit the median values for recording purposes | 3D rendering median value |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| Baseline | 77.48 | 81.98 | 20.83 ms | 55.43% | 11.181 ms | 574 |
| Reuse the same pose and merge character meshes | 85.90 | 88.45 | 16.67 ms | 39.20% | 9.919 ms | 319 |
| Further optimizing the reading of common Model3D attributes. Retesting | 87.50 | 90.21 | 16.67 ms | 34.25% | 9.166 ms | 309 |

The last version lost the foreground during the first run. A total of 120 seconds resulted in 83.16 FPS, and there were 423 display records missing in the main section. The complete results from the same program run again in the table. There were 38 and 39 submissions that did not match the displayed time during the baseline and re-measurement processes. There were no missing records in the main section, and all four seats completed the re-measurement process at step 2,337 without any need for simultaneous correction.

The median value of the light sources in both the base and the re-measurement main intervals is 42. The number of pipeline creations that are synchronized is zero. The total time spent on preparation and recording submission has decreased from 52.27% to 7.28% for frames with a duration of more than 11.11 ms. The number of frames waiting in the trigger queue has increased from 7.51% to 55.52%. The P95 latency has increased from 1.41 ms to 2.64 ms, including the time it takes for the GPU to complete its tasks and the time required for the host to reschedule tasks. More than one-third of the presentation intervals still exceed the budget, and the stable 90 FPS has not yet been achieved.

The fixed-step out-of-screen test performed measurements in descending order for three versions. The replay command was used, and the surface was set to `3456x2168@2`. Under the condition of enabling precise pose reuse, the average throughputs for the original model, mesh merging, and the additional ordinary model fast path were 74.85, 84.85, and 85.65 FPS respectively. The comparison between the original model and the final version in ordinary replay and 32x32 battles showed that the 64x64 RGBA8 images were consistent bit-by-bit. This comparison did not isolate the impact of pose reuse on the pixels.

#### Five-minute four-player sample

Apple M1 Max, Metal. Current screen resolution: 3456 × 2168. 3D rendering uses 3840 × 2160 and 4× MSAA. Dynamic resolution or reconstruction is not enabled. There are 32 targets per side, with an average of 31.45 and 31.47 targets respectively. The operation lasted for 300.034 seconds, with a total of 5,802 simulated steps verified by the room. The number of steps for all four clients was consistent, and no synchronization correction was triggered. 902 seat commands were applied, and 1,085 fallen units were added.

| Interval | Presented in FPS format | P99 interval | Exceeding 11.11 ms | Submitted / Confirmation email received |
| --- | ---: | ---: | ---: | ---: |
| The entire process | 77.24 | 25.00 ms | 65.21% | 23,246 / 23,170 |
| 120–300 seconds | 79.54 | 20.83 ms | 64.42% | 14,317 / 14,317 |

The log queue does not contain any missing events. There are records of parallel builds and unmatched notifications, which have been retained. No parallel builds were observed during the last 180 seconds. The median time for interface preparation and command recording is 11.55 ms, exceeding the 90 FPS budget. The above results only apply to single-GPU scenarios and TCP battles on the same machine. The performance of physical 4K panels remains to be verified.

### Inspect ECS system timing

In local single-player matches, open the system analysis by pressing **F7**, and close it again by pressing F7 or Esc. This option is not available in online, recording, and replay modes.

The panel displays the stage of rendering, dispatch order, directly preceding systems, number of matching rows, number of delayed commands, and processing time. The horizontal bar is based on the slowest system in this sample. The timing only covers the systems that are registered to ECS. Other calculations, such as rendering, AI, network, and those outside the scheduler, are calculated separately. The last result is retained during pauses.

### Opening moves

1. The Warden has been selected at the beginning. Press **K** to enter the skill page, then press **Q** to learn "Fall of Stars". After returning to the main command card, press **Q** to cast the skill on the target location. Each hero starts with one skill point.
2. Select the craftsman using **2**, right-click the gold mine on the west side of the keep. After delivering a task, select the barracks using **B → B**, and left-click the open area southeast of the keep. The construction takes 5 seconds. Other craftsmen can right-click the construction site to assist in the construction.
3. Right-click to select the completed barracks. Press **Y → L** to study literature. After 6 seconds, press **Esc** to return to the main barracks screen. Press **L** to recruit Frostcallers. You can right-click to specify the collection point during training.
4. Click **F2** to select the Frost Spacer, click **K → W** to learn the Star Screen, and then click **W** to protect nearby units. Click **1** to choose the entire army, **Tab** to switch groups, or click the unit type avatar below. After selecting the hero group, you can cast spells individually, and still act as a team when moving.
5. Click **C** to find the lower-level camp. After clicking on **A**, click the campfire. The East Fort dispatches trained troops, and the expedition is determined based on actual troop strength, economic conditions, and reconnaissance results. Note: Keep troops to guard the homes.

## Patrols, combined air and ground forces and field supplies

- Select a hero and press **T** to spend 45 mana on a Sky sentinel. It lasts 12 seconds plus 2 seconds per level, with a 45-second cooldown. It joins the current selection. Use Tab to select its subgroup, then Q. Check the portraits for group order. Summons use no population and award no kill bounty. The active abilities page still supports K → E to learn the passive.
- In the fortress phase, Camp **T** requires 85 gold and 40 wood. It takes 7 seconds to train a permanent patrol guard, and it uses one unit. The patrol guard can cross trees and rivers, has its own aerial collision range, and cannot capture strongholds or prevent ground occupation. Archers, sorcerers, physicians, Frostcasters, Forest Patrolers, watchtowers, altars, and patrol guards can attack from the air. Ground-based melee units cannot follow and target aerial targets.
- The Q ability of Green Vine Wing grants a 40-health shield to allies within 3.6 tiles, lasting for 6 seconds. The Q ability of Gale Wing increases attack speed by 35%, also lasting for 6 seconds. The Q ability of Red Flame Wing accelerates the attack, lasting for 4.5 seconds. This ability also inflicts an additional 12 basic damage on buildings. The cooldowns for all three abilities are 20 seconds each.
- Every 3 levels, the Warden gains 1 armor, the Frostcaller regenerates 1 additional mana per second and the Ranger gains 1 tile of base vision. A Linebreaker hit can consume the Frostcaller’s slow for 18 extra damage and a half-second stun. Equipping the mist pendant and spring bell together increases shielding to 95 and group healing to 50.
- After capturing a caravan, heroes can be traded and hired within 3.5 tiles. Ironwood Alliance, Windward Court, and Flame Oath can hire physicians, archers, and knights respectively, each for 95 gold. There is a 30-second replenishment time for all factions. The keep can be used to spend 90 gold to immediately return the first hero waiting to be revived to your side's Moonlight Spring. There should be no enemies or monsters within 3.6 tiles from the spring.
- The melee attack enters the hit or ballistic phase after a turn or roll. During the roll phase, it can be interrupted by movement commands, and the character can move immediately after hitting. Knights and patrolmen have a 3-step roll phase, while Iron Guard, Warden, Archer, and Ranger have a 4-step roll phase. Siege Breakers have a 7-step roll phase, and the remaining characters have a 5-step roll phase. Each step lasts 50 milliseconds. Long-distance marching prioritizes putting the melee units in front, while the bridge formation shortens its step length when congested.

## Factions and strongholds

In the lobby, switch between your own and the opponent's camp buttons in a cycle. Both sides use the same construction, recruitment, vision, and payment rules. The camp bonuses apply to both sides.

| Faction | CLI name | Traits |
| --- | --- | --- |
| Ironwood Alliance | `grove` | Iron Shield reduces damage by 2. Buildings equipped with this item receive an additional reduction in damage of 2. Craftsmen gain 3 units of wood each time they collect more wood. |
| Chasing the Wind Court | `gale` | The speed of remote movement units has increased by 12%. The interval between heroes naturally returning to the blue area has been shortened by one simulation step. |
| Fire Oath | `ember` | Iron Guard, Siege Breaker, and Fire Knight attacks +4. The training time for the Siege Breaker has been reduced from 7 seconds to 5 seconds. |

Press Home to select the keep. Use U to upgrade from the stronghold to the fortress, and then to the royal city. The fortress requires 95 gold, 55 wood, and 16 seconds to upgrade. The royal city requires 155 gold, 90 wood, and 24 seconds to upgrade. Each upgrade increases the population by 3 and adds 2 points of architectural protection. You can still train craftsmen during the upgrade process, and press U to cancel and get a refund. There are a maximum of five positions for the training queue.

### Altars and heroes

1. Send workers to mine gold and collect wood. Building the altar, upgrading the keep and hiring the third hero cost 305 gold and 155 wood in total. You start with 145 wood, so bring back at least one load.
2. Select the craftsman by pressing **B → L**. Build a Starfire Altar in the empty area. Once the altar is completed, it will automatically attack nearby enemies. The attack power of the altar is 17, with a range of 4.5 tiles. Enemies can right-click to target the altar, and craftsmen can repair it. As long as one of the altars remains alive, the countdown for Hero Resurrection will proceed at double speed.
3. After the fortress is completed, the altar can be recruited using **R** to select the Ranger. Press **F3** to select it, and hold down the button to confirm the selection. Q: The Tentacle Bind immobilizes enemies within its range for 2 seconds. W: The Wind Boost increases the speed of nearby allies by 30%. R: The Resurrection Forest cleans up the area and heals 110 health points.

When a hero is hit by normal attacks, the damage reduction effect increases by 35% after the initial armor protection. Within 0.4 seconds after being hit, another normal attack will still reduce damage by 35%. The two reductions add up. When the health drops to one-fourth, the "Protect Life" ability is activated. A shield will be granted, providing protection equivalent to about one-fourth of the maximum health, with an effect of 35% speed increase, lasting for 3 seconds and having a cooldown of 45 seconds. If the damage exceeds the protection offered by the shield, the health will still be deducted. If the hero leaves the battlefield within 5 seconds after being hit, 5 points of health will be restored per second.

Collisions are calculated based on the area occupied by circular shapes on the horizontal plane. Movement checks involve considering the contact points along the entire path, with melee distances taking into account the radii of both sides. If the training area is insufficient to accommodate a unit, the queue will be reserved until a space becomes available, at which point a unit can be deployed. In single-player mode, the "I" key is used to display the occupied area. After selection, the radius can be adjusted using the [ and ] keys. A value of 0 will restore the original state. In online mode, debugging-related modifications are disabled.

### Equipment and unit types

- Select a hero in trade range and press V to buy the mist pendant for 90 gold or the spring bell for 105 gold. The pendant grants 75 shield for 7 seconds on a 30-second cooldown. The bell restores 38 health to allies within 3.5 tiles and removes crowd control on a 24-second cooldown. Click the item or use Alt and the slot number. Items persist after use. Copies on the same hero share a cooldown.
- In the Fortress stage, recruit Wind Harpists at the barracks using the D key. Their range is 4.4 squares. The mass attack triggered by Q reduces the attack interval by 6 seconds. In the Castle stage, recruit Fire Knights using the R key. The speed increased by 40% for the attack triggered by Q within 5 seconds.

### Campaign objectives

In "Studio → Missions", you can add up to six stages that are executed in sequence. After selecting a stage, you can change the target, adjust the quantity, gold rewards, or delete it. The number of battles and clearing missions starts anew from the beginning of each stage. The gathering count is based on the number of troops currently alive. The keep's level determines its upgrade. Staying in a position requires having at least one stronghold continuously. Both sides advance independently, and the winner is determined by whoever completes all stages first or destroys the opponent's keep first. The rewards for each stage are awarded once. Clearing the list will restore the normal battle mode.

### Two-player matches

For dual-user use, a direct TCP connection is established with synchronized input, separate from the read-only viewing mode. The following commands are suitable for testing on two terminals on the same machine. After the host on one side is connected, windows will open on both ends, with each end controlling the West Fort and East Fort respectively.

```sh
bazel run //examples/ironwood:play -- --duel-host 127.0.0.1:43171 --house gale --map forest
bazel run //examples/ironwood:play -- --join 127.0.0.1:43171 --house ember
```

In the trusted local area network, replace 127.0.0.1 with the local IP address of the host at both ends. The host can use `--map-file` to provide a custom map, which is automatically received by the client. Each party uses `--house` to select their faction. For single-player games, `--opponent` is used to directly specify the computer's faction.

The online requirements must be of the same version. Computers can be disabled, paused, re-opened, or recorded during the session. Each step can have a maximum of 48 entries. The process will stop if the connection times out or if inconsistencies are detected in the status summary. This mode does not involve account authentication, encryption, mid-session joining, or reconnection. It is only used in a trusted network environment. Both parties simulate a full-world experience, making it suitable for friend-to-friend matches. However, it does not prevent the possibility of modifying the hidden states visible to the client.


### LAN co-command and spectators

In the alliance room, each side has a commander and a deputy commander. Units, production, resources, and battlefield visibility are shared among the same side. The camera, selection area, formation, and command page are independent. A minimum of one seat on each side is required for the battle to start. Run the first line of the script, and then activate the subsequent clients as needed. For testing on this machine, you can use the loopback address. For LAN battles, use the actual LAN address of the host.

```sh
bazel run //examples/ironwood:play -- --room-host 127.0.0.1:43172 --map forest --house grove --opponent ember
bazel run //examples/ironwood:play -- --room-join 127.0.0.1:43172 --seat east
bazel run //examples/ironwood:play -- --room-join 127.0.0.1:43172 --seat west-support
bazel run //examples/ironwood:play -- --room-join 127.0.0.1:43172 --seat east-support
bazel run //examples/ironwood:play -- --room-join 127.0.0.1:43172 --seat watch
```

The alliance room uses the `IR02` protocol. The host assigns an effective frame for each batch of inputs, and repeated transmissions still return the original confirmation frame. The client uses a temporary preview to view the local command. The preview is removed after the host frame takes effect. During the preview period, the resources, queues, and summaries of the official session are not modified. The new host is compatible with the `IR01` client. When a new client connects to an old host, the input preview is disabled.

Every 32 simulation steps, the client saves an independent memory checkpoint. When the summaries are inconsistent, the client reexecutes the confirmed commands from the checkpoint and checks them step by step. The number of corrections required for successful recovery is displayed. If the reexecution still fails to match the original state, the process will stop to prevent further operation in an incorrect state. This mechanism only fixes deviations that can be recovered through local reexecution.

Viewers can enter at any time. Press F6 to switch between the four seats. No commands can be issued. After a brief connection failure, the client of the ongoing process will automatically reconnect. The missing commands will be filled in order, and the status summary will be verified. The retry window is approximately 24 seconds, with seat reservation time of 30 seconds. The room ends when the main computer shuts down. The room uses two built-in maps. Custom maps, recording, or host migration are not supported at this time. A maximum of 12 clients can connect simultaneously. The maximum number of historical commands is 64 MiB. This service is only available in a trusted network. No account authentication, encryption, or anti-cheating features are provided. The original two-person mode still uses its own independent protocol.

## Unit control and base production

- Double-click on a friendly unit on the battlefield, or hold down Ctrl/Command to select units of the same type on the same screen. Holding Shift will add similar units to the current selection. After multiple selections, the bar for each individual unit will be displayed in the bottom bar. There are 12 people per page, and when the number of people exceeds one page, click the page number to cycle through. Click an individual soldier's avatar to select that person only. Hold Shift to remove the selected person, and hold Ctrl/Command to keep the similar units in the current selection. Hold Alt to only locate the target. When you need to retreat a unit with low health, click their avatar and right-click the empty space behind them. Other units will continue to follow the original command.
- Click enemy troops, monsters, trees, or mines within the view to check their health, basic attacks, or remaining resources. The view ends when you lose sight of them. When attacked, the small map will highlight with a red circle. Click the alert or press F5 to jump to the location of the incident. Alerts last for 8 seconds. Alerts will be displayed first if the health of the hero or keep falls below one-third. The location does not change the selected troops or existing commands.
- After selecting the keep, right-click the mine or trees, then press W. The new craftsman will start mining as soon as they exit the exit. After cutting down a tree, it will automatically find the next tree within 5 squares that has been explored. Commands with manual queuing are prioritized. When the mine runs out, there is no automatic crossing between mines. You can right-click the keep, barracks, and altar to have new recruits follow you. Right-clicking on open land will restore the fixed assembly point.
- In the five-grid layout of the production building, the units that are currently training are marked with a gold frame. Hover over the time and cost to view them. Click any cell to get a refund and release the population. Units that are waiting can retain their current training progress. You can still undo the move to the end of the queue by pressing X. The X on the research page is used to retract the research.

## Frontier rules and controls

In "Studio → Skills", modify the Q, W, and R attributes of three heroes. Each adjustment involves 5 mana points or 1 second of cooldown. The mana range is 0–100, and the cooldown range is 1–120 seconds. Skills marked with stars represent the map coverage values. Click "Reset" to revert to the default settings. Players and the computer use the same skill configuration.

- **formation**: Use Ctrl or Command keys plus numbers 0–9 to save the selection. Use Shift plus numbers to add the current selection to the team. Press the corresponding number to recall the previous selection. Press the button repeatedly to move the cursor quickly. When teams 1 and 2 are not set, select "All Troops" and "Craftsmen" respectively. The two buttons in the lower left corner always select "All Troops" and "Craftsmen". During debugging, 0 is used to restore the collision radius.
- **economy**: Press F8 or click the idle craftsman at the upper left corner to locate them one by one. After selecting a craftsman, right-click the damaged own building. A fee of 1 wood is required every 0.5 seconds, with a maximum recovery of 8 points of life. The process stops when the wood runs out. The gold income is calculated based on the number of surviving units present. Training queues and those waiting for recovery are not subject to maintenance fees. For 11 or fewer people, the full amount is applicable. For 12–17 people, 80% is retained. And for 18 people or more, 60% is retained. This only affects the craftsmen who pay for gold.
- **Orders** F4 displays the current team's tasks. Deliver four gold mines, which reward 30 gold. Defeating the last guard in two camps rewards 35 wood. Continuously holding at least one stronghold for 10 seconds rewards 45 gold. Both counts are independent, and each reward is only settled once.
- **Inventory**: Add 1–6 items. The store now has a Wind-Catching Drum (45 gold) and a Returning to City Seal (70 gold). The Wind-Catching Drum increases the speed of allies within 4 squares by 30% for 7 seconds. The Returning to City Seal requires 2 seconds of guidance at the original location, and can take up to 5 allies within a range of 2.8 squares. Movement or stun effects will interrupt this process. The seal consumes after successful completion.

### Unit abilities

After selecting the mixed unit type, press Tab or click the unit type icon to switch the current group. The Q key only works for the movable units in this group.

| Unit | command | Rules |
|---|---|---|
| Iron Guard | Shield wall | In 5 seconds, regular attacks suffer a 40% reduction in damage, while the movement speed is reduced by 28%. The cooldown period is 15 seconds |
| Astromancer | Purification | Removes the slowdown and stun effects on allies within a 3.2 grid radius. Cooldown time: 14 seconds |
| Linebreaker | Earthquake | The attack on buildings within 6 seconds increases the base damage by 18 points. The cooldown period is 18 seconds |
| Grove healer | Start/Stop treatment | Default automatic healing. Every 3 seconds, the least vitalized allies within a range of 3.6 grids receive a maximum recovery of 18 points. This function requires clear visibility |

When a building is hit by normal attacks from non-battlers, 20% of the damage is reduced first, followed by the calculation of defense measures. Both battlers retain their advantages over the building. The computer prioritizes defense, reconnaissance, and wave-based attacks. At the beginning, costs must be paid, construction and training must be completed before new soldiers can be dispatched.


## Heroes and command cards

The command for selecting an object, which includes four columns and three rows in the lower right corner. The icon, keycap, hover description, and keyboard share the same command list. When selecting a hero, only the commands related to the unit and the hero are displayed. The construction catalog of artisans, as well as the production and research sections for barracks, have separate pages. The gray commands can be used to view conditions that are not met.

| Actions | Warden · F1 | Frostcaller · F2 |
| --- | --- | --- |
| Q, point the ground | Starfall: Causes area damage and temporary dizziness. Consumes 30 mana | Frost Circle: Area damage and 4-second slowness. 35 mana |
| W, effective immediately | Spring Tide: Revive the lives of nearby allies, 40 mana | Star Screen: Provides 6 seconds of shield protection for nearby allies, costs 35 mana |
| E, passive | Iron Fist: +4 to every attack level | Iron Fist: +4 to every attack level |
| R, level 3 – Learable | War cry. Enemy troops within 10 seconds: +12 to regular attacks | During polar nights, enemy units can be seen. They suffer 85 damage and are frozen for 3 seconds |

Each surviving hero within 7 squares from the defeat location earns experience. A level up occurs every 90 experience points, with a maximum of 10 levels in a new game. Each level up grants 1 skill point. Skills can be learned by pressing K and the corresponding key again. The second level of regular skills and ultimate skills require the hero to reach level 3, while the third level of regular skills requires the hero to reach level 5. The ultimate skills of Warden and Frostcaller require 60 mana, with a cooldown of 45 seconds. The ultimate skill of Ranger requires 70 mana, with a cooldown of 40 seconds. The mana, cooldown, backpack, level, skills, and 20-second revival timer of each hero are preserved. Population is retained during the death of a hero. Select the corresponding hero by pressing F1 or F2, and then select "Position" again.

## Explore Dusk Ridge

The Warden has been selected at the beginning. Press **N** or click the upper right corner of the map to explore the progress. Locate an unoccupied stronghold. Right-click on **?** in the northwest of the mini-map to send him out. You can first view the terrain in the mini-map, and moving the camera will not disperse the fog. Once a stronghold is found, stay within 2.2 squares from the center for 2 seconds to gain control over it. The progress will reset if there are enemies within 3.6 squares around it. There are eight strongholds on both sides of the river, which can be occupied by both the computer and the player. The rewards for each stronghold are distributed only once.

| fortresses | Benefit |
| --- | --- |
| Beilings Fort in the northwest | It will permanently illuminate the area around the North Bridge. The troops can then leave |
| Southwest Moonlight Spring | 3.5 Allies within the grid regenerate 12 health per second, while Warden adds an extra 8 mana regeneration |
| Frontier mines in the Northeast | Assign craftsmen to collect gold mines nearby. The delivery location will be chosen from the outposts and the keep, based on the nearest one |
| The lost caravan of the southeast | Obtained 120 gold and 80 wood in one transaction |

The river channel can only pass through three bridges. You can automatically find a bridge by right-clicking on the opposite side. You can also hold down the Shift key and specify the bridgeheads and the end point in sequence. The explored terrain, resources, and strongholds will be retained on the map. They will hide once the enemy leaves the view.

## High ground and clearing camps

Press **C** or click the camp count in the upper right corner. The camera will display the number of camps that need to be cleared based on the difficulty level. In the small map, the green, orange, and red colors represent levels 1 to 3. Select the Warden at the beginning, find Songyan Slope using **C**, and click the campfire with the left button using **A**. After the battle, press **G**, and the Warden will walk to the nearest discovered treasure chest to pick up items. First, go to Nanfeng Gang or Yuehui Quan to refuel, and then decide when to challenge the Rock King.

All eight high grounds can be reached along the slopes. Climbing up the slopes will slow down progress, and steep terrains are not suitable for construction. The high grounds provide a better view, as tree crowns and mountain ridges can block the line of sight. The Warden or other reconnaissance units need to approach the top of the slopes to see the enemies at higher levels. Sentry towers and controlled watchtowers can pass over some tree crowns. After cutting down trees, the line of sight through the forest changes accordingly. For Starfall and Frost Ring spells, it is necessary for the caster to personally see the target area.

Wild monsters will attack both units that enter the warning range. If you can keep the wild monsters away from the camp's pursuit range, they will return to their original habitat and regain their health. After defeating the last wild monster, the camp is only settled once. The drop results at the beginning of each game are determined by the host seed, and the viewing endpoint uses the same seed.

| camp | guard | Random Equipment Pool |
| --- | --- | --- |
| Level 1 · Songyan Slope, Bai Shan Slope | Two broken rock spirits | Crescent Pendants, Rock Pattern Armor, Hawkstones, Wind-Attacking Boots |
| Level 2: Nanfenggang, Beifenggang, Canshengding, Yueyantai | Rock Guardian and two broken rock spirits | Green vine heart, rock-like armor, crescent-shaped pendants, ashes-like marks |
| Level 3 · Crow's Nest Ridge, Red Rock Peak | Rock King, Rock Guardian, and two Rock Fragments Spirits | ashes and flames, a heart of green vines |

The camps are paired around the center. The drop content for the same pair of camps remains the same, and the order does not change the result. Wild monsters that are not in combat at night have a reduced warning range. Level 2 Rock Guardians can heal nearby camp guards who are injured. Level 3 Rock Kings will give a 1.2-second ground warning before leaving the red circle, allowing for avoidance. The ability to cancel the charge can be done by defeating the leader or breaking the interruption.

Every camp will drop one piece of equipment. Items with a chance of dropping additional items have a 35% chance at level 1 and 2. Items at level 3 will definitely be dropped. Treasure chests can be clicked directly, or you can right-click the Warden to select them. The Warden must be near the item to pick it up. Items will remain in their original positions when the backpack is full. After leaving, the golden boxes on the small map will indicate the treasure chests that have been found. You can press G again to retrieve them.

### Hero inventory

The six slots in the bottom bar correspond to the current hero’s items. These slots will remain available during the revival period. Hover over the items to view descriptions. Use the left button to place items into the backpack. The effects of these items become active after they are placed in the backpack, and similar effects can be stacked.

Use the left mouse button to drag an item to another cell to swap positions. Dragging to the upper left corner of another hero’s avatar allows for the transfer of items. Both players must be present and able to move freely. The distance between them should not exceed 2.8 cells. The recipient must have an empty space available. Maneuvering, city-recovery guidance, or sale mode will prevent the transfer of items. Active equipment that is still cooling down can be moved around, but it cannot be placed or transferred temporarily.

| Item | Effect |
| --- | --- |
| Moon charm / Stone armor | Normal Attack +6: Reduces 3 points of damage per normal attack. Saves at least 1 point of life |
| Hawkstone / Wind boots | Vision +2 tiles / Movement Speed +15% |
| Vine heart / Ember seal | recovers 6 health per second / +10 to regular attacks, and +20 to Q skill damage |
| Red dew / Blue dew | After use, recovers 100 health / 60 mana. If the corresponding values are full, potions will be retained |

## Expeditions and supplies

- **First, seize the field of vision**. Heroes can approach high-ground targets that are visible to their teammates. However, they still need clear visibility when taking actual action. If they lose their team's view, they will only move towards the last position where they were seen.
- **Cut off the supply**. Dongbao, like the players, is managed by craftsmen who actually transport gold and wood. They build military camps, expand the population, and arrange training schedules. Harassing mining areas and destroying military camps can disrupt production. In addition, income can also come from wild monsters and battle rewards.
- **Routinize between day and night**. Each cycle lasts 180 seconds. Dusk starts at 60 seconds, night at 80, dawn at 130 and daylight returns at 150. At night, mobile units lose 27% of their base sight range. The keep, watchtowers and North Ridge beacon still provide light. Neutral enemies also have a shorter detection radius.
- **Supplies trading**. Select the hero and press V. The keep can be traded within 5 squares or 3.5 squares from the minefield that is under your control. The Crescent Earring and Hawkstone can be combined with 30 gold to synthesize the Bursting Mark. Click "Sold Item" and right-click the backpack slot to sell it. Press Esc to cancel.
- **Line-up march**. When selecting a team, the connection points on the battlefield indicate the leader's current direction of movement, with numbers indicating the order of the targets to be reached. The connections between the queue commands only show intentions. The troops will re-plan based on the actual terrain during execution. In construction and starfall modes, the red box will indicate the reasons why the current landing point is unavailable.

## Orders and resources

Workers, Iron Guards, Astromancers and Frostcallers train in 4 seconds. Archers need 5 seconds, healers 6, Linebreakers and knights 7, and Rangers 9. Units reserve population when queued. Select the production building and press X to cancel the last item for a refund. Costs below list gold first, then wood.

| Selection | Press the button | Command | Gold | Wood |
| --- | --- | --- | ---: | ---: |
| Keep | W | Worker | 25 | 0 |
| Worker | B → B | Barracks | 35 | 60 |
| Worker | B → F | Residential buildings: Increases the maximum population limit by 5. Maximum value: 30 | 10 | 35 |
| Worker | B → T | Watchtower | 25 | 45 |
| Worker | B → L | Star altar | 70 | 45 |
| Altar | R | The forest patrol needs to be filled | 140 | 55 |
| Barracks | D | The bowman who follows the wind needs to be filled | 50 | 15 |
| Barracks | R | Flaming Knight, needed by the Castle of Kings | 85 | 35 |
| Barracks | Q | Iron Guard | 40 | 10 |
| Barracks | W | Astromancer | 60 | 20 |
| Barracks | E | Dr. Lin Ge, requires Fu Wenxue | 65 | 25 |
| Barracks | J | Those who break the formation must reconstruct it | 75 | 30 |
| Barracks | L | The speaker of frost requires a magical script. Only one person in the entire army is qualified to perform this task | 120 | 40 |

Select the barracks and press **Y** to open the research page. Only one item can be researched at a time. The research will be paused when all barracks are destroyed, and will continue after reconstruction. Press **X** to cancel and get a refund for the research page.

| Research key | Research | Prerequisites | Effect | Gold / Wood |
| --- | --- | --- | --- | --- |
| U | forging | Barracks | Standard attack of the unit +4, up to 3 levels | 65 / 35 |
| A | Formation | Forged level 1 | Iron Guard, Defensive Warriors, and Watchtowers reduce damage by 2 | 55 / 35 |
| J | Reconstruction | Formation | Unlock the Breaker | 90 / 50 |
| L | Phoenix Literature | Barracks | Unlock the Frostcaller | 50 / 25 |
| W | Spiritual Spring | Phoenix Literature | Speed up the natural rejoin of the three heroes | 80 / 45 |

Infantry counters casters, casters counter heavy units, and heavy units counter infantry. Basic attacks deal 125% damage with advantage and 80% against a counter. Heavy units deal 150% against buildings. Round damage before applying defense. Heroes and neutral enemies are exempt from the three-way relationship. The eastern keep can train Ash Colossi after researching Rebuild.

| Actions | Effect |
| --- | --- |
| Click the left mouse button to select or box-select the items | Select a friendly building or unit. Hold Shift to adjust the quantity |
| Right-click | Move, follow unselected allies, target, collect, assist in construction, or set up collection points |
| Shift + Right-click | Each unit can have up to 16 commands, with the last command being a backspace command |
| M / S / H / A / P | Move / Stop and clear the queue / Stay within range / Attack / Patrol back and forth |
| 1 / 2 / Home | The whole army/artisan/keep was positioned and selected |
| Ctrl or Command + 0 to 9 | Save the formation. Press the number to recall it. Double-click to reposition the team |
| Shift + Number | Append to the specified formation, ignoring duplicate members |
| Double-click / Ctrl, or Command + left button | Choose allies who share the same goals as you |
| F5 / F8 | Locate the affected area / Rotate idle craftsmen |
| C / N | Rolling camp / Uncontrolled positions |
| G | Hero picks up the nearest discovered chests. Craftsmen designate collection points or construction sites for collection |
| F | Set the collection point after selecting the keep or barracks |
| Left-click or drag the map / Right-click | Move the camera/Issue commands to the target location |
| The wheel or trackpad scrolls vertically / Z | Scale/switch between three levels of view around the pointer |
| Middle button drag, direction keys, pointer close to the edge of the battlefield | Panning shot |
| I | Display the collision range. Use [ and ] to adjust the selected radius. 0 indicates reset |
| Esc / Space / O | Cancel the operation or return to the main card / Pause or continue / Sound effect switch |
| “Match” in the upper right corner | Pause and select an opponent or map |

## Editing and playing maps

Use [XRack Studio](#author-a-melee-match-in-xrack-studio) for authoring. The
player loads a validated Tiled map directly. Use the same file in the
headless simulator for reproducible tests.

```sh
bazel run --config=fast-ui //examples/ironwood:studio -- --map-file "$HOME/forest.tmj"
bazel run --config=fast-ui //examples/ironwood:play -- --map-file "$HOME/forest.tmj"
bazel run --config=fast-ui //examples/ironwood:simulate -- --map-file "$HOME/forest.tmj" --ticks 0
```

## Recording, replay and resuming a match

```sh
bazel run //examples/ironwood:play -- --seed 614 --record "$HOME/ironwood-614.iw"
bazel run //examples/ironwood:play -- --replay "$HOME/ironwood-614.iw"
bazel run //examples/ironwood:play -- --resume "$HOME/ironwood-614.iw"
```

When recording, only new files are created. If the specified file already exists, an error will occur. During replaying, the seeds and commands are played at 20 Hz. There are no simulated steps during pauses, and the remaining time will be skipped. Replay continues from the start order to the end, and the loading time for long matches will increase. Replay does not continue to write to the original file. New recordings use the IW13 rule header, followed by IW07, IW08, or IW09 to distinguish between built-in maps, point layouts, and extended scenarios. Recordings from IW07 to IW12 retain the rules for assembly, collection, pathfinding, and combat according to their respective versions. Both custom modes write the verified map before the start commands. Replay, replaying, and watching matches do not rely on the original map file. Old versions of IW06 have different key semantics and match rules, and old files will be rejected during loading.

## Local spectating

Run the following commands on two different terminals on the same computer. The host will wait for a viewer’s terminal to connect before starting the game.

```sh
bazel run //examples/ironwood:play -- --host 43170
bazel run //examples/ironwood:play -- --watch 43170
```

This machine's TCP supports IW07, IW08, and IW09. The `--map-file "$HOME/forest.tmj"` can be appended to the host command, and the observation interface will automatically receive the customized layout. The observation interface is read-only, and both ends must use the same version. The host will continue to run after disconnecting from the observation interface. Currently, joining mid-game, reconnection, and online battles are not supported.

## Headless simulation

Run combat, pathfinding, AI and item drops without opening a window.
The two hosts share the same battle simulation, command ordering and fixed step.

- `simulate_core` runs built-in battles, standalone Tiled maps, native game
  directories, portable `world.xra` files and published bundles. It can replay
  ordinary command recordings. It has no Studio, UI compiler or GPU dependency.
- `simulate` also resolves linked Studio workspaces, scripted actors and
  recordings with project snapshots. The smaller host rejects those inputs
  before stepping, so it never silently skips authored behavior.

```sh
bazel test //examples/ironwood:simulation_test
bazel run //examples/ironwood:simulate_core -- --soak --seed 17 --ticks 400
bazel run //examples/ironwood:simulate_core -- --threaded-battle 64 --ticks 80
bazel run //examples/ironwood:simulate -- --seed 514 --ticks 1200
bazel run //examples/ironwood:simulate -- --map ford --export-map "$HOME/valley.tmj"
bazel run //examples/ironwood:simulate_core -- --map-file "$HOME/valley.tmj" --opening march --ticks 240
bazel run //examples/ironwood:simulate -- --map-file "$HOME/valley.tmj" --ticks 0
bazel run //examples/ironwood:simulate -- --map-file "$HOME/valley.tmj" --bot hard --ticks 2400
bazel run //examples/ironwood:simulate -- --replay /absolute/path/match.iw
```

Choose `--project /path/to/project` or `--project /path/to/world.xra` for a
native Ironwood game. Use `--level <id>` to override the manifest entry.
For a cooked release pass `--bundle /path/to/release`. For a delta also pass
`--base /path/to/installed-project`. Only the selected map is read. See
[headless project loading](../../docs/native-game-assets.md#headless-project-loading).

On the full `simulate` host, `--replay` defaults to stopping at the end of the recording. Adding `--ticks 100` can advance the time by another 5 seconds. Pauses, setting up matches, and when the match ends, the simulation stops advancing the time.

[Self-developed ECS](../../docs/ecs.md) stores units separately for their units, positions, states, paths, and animations. All units have a position, but only movable units have paths and animations. Actions are executed in the order they were generated, and units with later actions can see the new positions of units with earlier actions. The scene only projects visible units. Enemies hidden behind fog continue to participate in the simulation.

`--export-map`: Only creates new files. `--ticks 0`: Verifies the files and completes the initial layout. If the map verification fails, an error will be reported and a non-zero status will be returned.

### Check pacing with an opening script

```sh
bazel run //examples/ironwood:simulate -- --seed 42 --map ford --bot easy --opening march --ticks 620 --record "$HOME/company.iw"
bazel run //examples/ironwood:play -- --resume "$HOME/company.iw"
```

`idle` does not issue player commands. `garrison` and `march` allocate craftsmen, construction, and harvesting at steps 0, 175, and 350 respectively, and start training from step 360. At step 1080, choose to defend or attack. These scripts are for the built-in map, and all commands are distributed normally when inputted. The first expedition, arrival at home, and damage in the output are represented by analog steps at 20 Hz, with 0 indicating that nothing has occurred yet. Used only for comparison under fixed conditions.

The dual-end automatic verification process involves two processes operating on different camps: training, upgrading, mining, marching, and comparing the summaries of each step. Both ends use the same number of steps.

```sh
bazel run //examples/ironwood:simulate -- --duel-host 127.0.0.1:43171 --house gale --ticks 520
bazel run //examples/ironwood:simulate -- --join 127.0.0.1:43171 --house ember --ticks 520
```

## Implementation and tests

- [maps.rs](maps.rs) converts Tiled points to mirrored gameplay objects. [viewport/authoring.rs](viewport/authoring.rs) translates Studio input into map edits. [atlas.rs](atlas.rs) builds the terrain and unit meshes.

- [ironwood.xr](ironwood.xr) contains the camera, illustrated selection portraits, tactical map, HUD and input surface. [lib.rs](lib.rs) projects the simulation into those views and streams scenery cells.
- [battle.rs](battle.rs) resolves the economy, projectiles, spells, raids and victory conditions at 20 Hz. [orders.rs](orders.rs) handles targeting, formation spacing and control groups.
- [frontier.rs](frontier.rs) defines the 60 × 36 terrain, playable limits, three river crossings and eight capturable sites. The camera uses a 15:8 elevation ratio and a default zoom of 0.86. The tactical map covers the full terrain and its frame excludes the top and bottom HUD.
- [terrain.rs](terrain.rs) defines the eight hills. Keep the terrain meshes and the inverse camera projection aligned when changing hill profiles. [wilds.rs](wilds.rs) controls camp pursuit, loot rolls and the persistent hero inventory.
- [director.rs](director.rs) manages red-side income and scout reports. [quartermaster.rs](quartermaster.rs) resolves hero trades. [heroes.rs](heroes.rs) stores per-hero progression. [commands.rs](commands.rs) derives the command card and handles its shortcuts. [doctrine.rs](doctrine.rs) defines the technology tree and unit matchups.
- [Grid](../../crates/xrack-runtime/src/world/grid.rs) shares A* with tile maps and tests elevation along a sight line. Ironwood chooses the cell size, bridge clearance, observer height and canopy policy. [routing.rs](routing.rs) reserves slots on the destination bank and feeds squared travel distances into the runtime's formation assignment.
- [vision.rs](vision.rs) keeps current sight and explored cells separate. [routing.rs](routing.rs) combines grid A* around fixed footprints with short-range steering around mobile units. Crowded passages can still require intermediate orders.
- [link.rs](link.rs) transports local spectator events. The skirmish includes two layouts with mirrored forces and a configurable opponent.

```sh
bazel test --config=fast-ui //examples/ironwood:interaction_test
bazel test --config=fast-ui //examples/ironwood:live_test //examples/ironwood:gpu_test
```

The interaction test compares generated Rust and the interpreter using the same .xr file. GPU checks cover local lighting, a 4K frame and an actual attack order from the tactical map followed by an area spell.

## Art and licensing

[Source and licensing of materials](CREDITS.md) · [File inventory and SHA-256 digests](assets/SOURCES.json) · [CC0 legal code](assets/licenses/CC0-1.0.txt)

Run `bazel test //examples/ironwood:asset_licenses_test` after reviewing any
new asset, updating its source record and preserving the original terms.

Kay Lousberg released the following packs under CC0 1.0. The original license
files are in [assets/licenses](assets/licenses). The [versioned pack](https://github.com/smallsunsun1/xrack-assets/releases/tag/ironwood-v1)
contains a subset of the linked revisions. Bazel fetches the archive automatically.
Run `bazel run //examples/ironwood:prepare_assets` before opening the standalone
UI in an editor. See the [pack guide](../../tools/example_assets/README.md).

| Source | Files used and changes |
| --- | --- |
| [KayKit Adventurers](https://github.com/KayKit-Game-Assets/KayKit-Character-Pack-Adventures-1.0/tree/672074b73ba276876a19e8816ecdc5241817ab47) | Knight, Barbarian and Mage from Characters/gltf. Unused accessory nodes were disabled. |
| [KayKit Skeletons](https://github.com/KayKit-Game-Assets/KayKit-Character-Pack-Skeletons-1.0/tree/15b62b9bad122f72926c10fb14d622c73819fa54) | Skeleton_Warrior and Skeleton_Mage from Characters/gltf. |
| [KayKit Medieval Hexagon](https://github.com/KayKit-Game-Assets/KayKit-Medieval-Hexagon-Pack-1.0/tree/84fa4e91af6a88989be7c99e0891cede11f2ca38) | Two castles, two towers, barracks, home, blacksmith, two trees, mountain and rock from Assets/gltf. Mesh buffers were packed into GLB files with the shared hexagons_medieval.png atlas. |

Character files retain the skinning, embedded textures and four clips
named Idle, Running_A, Interact and 1H_Melee_Attack_Chop. Unused animation
buffers were stripped. The head, hands, hips and legs were retargeted for
the darker art direction. The castle walls, towers, flags and braziers extend
the buildings with procedural geometry. The two original tree models and
orders.svg remain available for import and caching tests.

The battlefield uses procedural fir and pine meshes, ground cover and relief.
The illustrated command sheet, portrait sheet, engraved iron and road texture
were made for this example with ImageGen. See [art sources and
prompts](ART.md). The new vector trim and the spell effect are original
artwork. Refer to [CREDITS.md](CREDITS.md) for scope and attribution.
