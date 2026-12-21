# Game project readiness

A game can open in Studio and still fail when it runs from a fresh installation. Check the saved files, the native host and the target independently. Start with [Studio](../crates/xrack-game-editor/README.md), [a gameplay example](game-development.md) or [an independent game project](../examples/ironwood/WORKFLOW.md).

For an independent game written as an XRack Window with a `.xrtest` scenario, use [standalone mobile game export](mobile.md#export-a-game-to-a-standalone-mobile-project). That path runs the scenario against an isolated resource tree and prepares Android and iOS Bazel targets. Studio content and a game host executable have different requirements.

## Release checks

Build the distribution that contains your trusted modules. The standalone distribution starts with an empty scene. The example editor also registers Arena, Patrol and the Rotor module.

```sh
bazel build --config=fast-ui //:studio //examples/game-editor:editor
bin="$(bazel info bazel-bin)"
studio="$bin/crates/xrack-game-editor/xrack-studio"
editor="$bin/examples/game-editor/editor"
work="$(mktemp -d)"
"$editor" --new "$work/Quest.xrgame" --template arena
"$editor" preflight --project "$work/Quest.xrgame" --ticks 120
"$editor" preflight --project "$work/Quest.xrgame" --target desktop --export "$work/Quest-dev"
"$work/Quest-dev/xrack-player" --check 120
```

| Command | Scope | Success means |
| --- | --- | --- |
| `--inspect-project DIR` | Read project metadata | The catalog can be inspected. Read the compatibility fields before opening. |
| `--project DIR --check 120` | Run saved Studio scenes in the host | The native profile can run the requested steps. |
| `preflight --project DIR --target content` | Cook and reinstall in a temporary location | The content can be installed and opened with the selected host. No player is bundled. |
| `preflight --project DIR --target desktop` | Stage a local development player and content | Its installed content passes the checks described below. |
| `preflight --project DIR --target mobile-project` | Export a new Bazel package with an embedded full bundle | Each level can suspend and restart. Build and test the player on the intended platform. |
| `preflight --project DIR --target mobile-bundle` | Check a full or incremental content update | The reconstructed installation passes the portable player checks. |
| `preflight … --export NEW_DIR` | Also publish the verified directory | Publication succeeded after all checks. Choose a new location outside the source project. |

The default target is `desktop`. An explicit OS name such as `macos`, `windows` or `linux` must match the running desktop. Other targets fail before a host is started. The interpreted `//:studio-dev` distribution can verify `--target content`. Use the AOT `//:studio` distribution for desktop players. Building XRack's [mobile embedding SDK](mobile-sdk.md) is a separate operation. Desktop checks do not test a mobile build, store signing, remote delivery, GPU frame rate, or power consumption.

Use 1 to 7,200 steps per level. The default is 60. Omit `--export` for a disposable rehearsal. The command outputs a JSON report on stdout. Check both the exit code and `ready`. A failed stage includes an error and, when available, the level name. A failure loading shared input can prevent per-level checks. `published` distinguishes a verified build from a dry run. A recovery draft is reported separately. Save pending changes before testing a release.

For Studio scenes the check resolves required module versions, checks scene files, cooks assets and linked scripts, and opens the installation. Each scene runs in a fresh world. The verifier restores one session from the in-memory checkpoint and a second from the encoded and decoded bytes. It checks the clock and registered resources, then compares serialized scene state at restoration and after each of up to eight additional steps. The JSON `replay` array records the level, checkpoint size, restored tick and compared step count. This checks a same-build save round trip. An uninterrupted physics solver can retain contact caches that a restored world rebuilds.

For a graphics check on a machine with an adapter, pass `--render`. Studio opens the installed levels in player mode, reads back an offscreen PNG per level and rejects a missing, malformed or fully transparent image before publishing. A passing `studio_frame` check does not measure presentation, visual quality or mobile performance.

```sh
"$editor" preflight --project "$work/Quest.xrgame" --target desktop --ticks 120 --render
```

For an independent game, provide a trusted executable explicitly. A project cannot choose the command to run. The host is responsible for its own private save format. It must accept export of each level and return a valid simulation tick, frame lease and PNG header/extent for installed content. In desktop mode this frame check runs the staged copy of the trusted host. In content mode it runs the executable supplied on the command line. This path needs the host's graphics backend. It does not validate image fidelity.

```sh
bazel build --config=fast-ui //examples/ironwood:game_host
host="$(bazel info bazel-bin)/examples/ironwood/game_host"
"$studio" preflight --project "$PWD/examples/ironwood/samples/linked-project" --game-host "$host" --ticks 3
```

Add `--verify-trial` for a host that supports workspace checkout and isolated trial controls. After the normal installed frame check, Studio starts a separate trial, advances the complete requested duration in batches of at most 120 ticks, seeks to the initial checkpoint, and repeats every batch. The check requires matching world identity, host and simulation clocks, visible count, selection, reported actor sample, breakpoint state and fingerprints of decoded RGBA bytes. Only the current image needs to be decoded at a time. It runs before publication. Hosts without trial support can still use the normal frame check. This compares same-build behavior and leaves private disk-save migration to the game.

```sh
"$studio" preflight --project "$PWD/examples/ironwood/samples/linked-project" --game-host "$host" --ticks 12 --verify-trial
```

To replay actual host inputs, add `--trial-input orders.json` alongside `--verify-trial`. This example matches `--ticks 12`. Each batch delivers its events before advancing that number of ticks.

```json
[
  {"steps":4,"events":[{"type":"order","x":585,"y":320,"queued":false}]},
  {"steps":4,"events":[{"type":"order","x":740,"y":410,"queued":true}]},
  {"steps":4,"events":[]}
]
```

The input file holds at most 1 MiB and 14,400 batches totaling exactly `--ticks` (1 to 7,200). Each batch accepts 0 to 120 steps and up to 96 [IPC input events](../crates/xrack-game-editor/src/ipc/mod.rs). A zero-step batch requires input. This preserves commands made while paused. All installed levels use the same input file. Studio compares the observed state and image at each batch boundary, reports the first mismatching boundary and withholds the export on failure.

To record the first isolated trial, run the following command, give orders, then stop the trial or close the window normally. The terminal reports the recorded tick count. Use that value as `--ticks` in the preflight command. Capture includes only acknowledged steps. Seeking, reconfiguring or disconnecting invalidates the current recording. Existing files are never overwritten. The file contains input events, including keys and pointer positions, so review it before sharing it.

```sh
"$studio" --project "$PWD/examples/ironwood/samples/linked-project" --game-host "$host" --record-trial "$work/inputs.json"
```

### Prepare shared GPU assets

Choose a trusted shared directory on a mounted filesystem. The build machine prepares the geometry pages and mip chains. A second checkout promotes verified objects into a separate writable cache. The recipe key includes the target, versioned operation and ordered inputs. Hash and size checks detect damaged bytes. Access permissions on the shared directory control whose recipes clients accept.

```sh
"$studio" prepare-assets --project "$project" --cache "$team"
"$studio" prepare-assets --project "$project" --cache "$local" --shared "$team"
XRACK_STUDIO_CACHE="$local" XRACK_STUDIO_SHARED_CACHE="$team" "$studio" --project "$project"
```

The geometry workbench and viewport workers use the same recipes. Each command prints local and shared recipe hits, build count, downloaded bytes and skipped models. Check the skipped list for animated assets and unsupported surface layouts. Project parsing and mesh source validation still run. A local hit remains usable after the shared directory is disconnected. For a Rust integration, `Cache::with_shared` accepts `ReadOnly` or `Publish`. Publication failures leave local builds usable and increment `publish_errors`.

### Rehearse an update

Use the original Cook directory as `--previous` and the unmodified installation as `--base`. The new installation is separate, so a failed update leaves the previous release usable. For a desktop bundle the content lives in `content.xrgame`. Studio projects use the `portable-1` Cook profile and external games use `desktop`.

```sh
"$editor" --project "$work/Quest.xrgame" --cook "$work/first-cook"
"$editor" --install "$work/first-cook" --export "$work/first-install"
# Save a project change before rehearsing the update.
"$editor" preflight --project "$work/Quest.xrgame" --target content \
    --previous "$work/first-cook" --base "$work/first-install" --export "$work/next-install"
```

## Studio mobile player

Generate a new package under the XRack checkout. Keep the source project elsewhere. The commands below use the Arena sample distribution. Use a different distribution for other native modules.

```sh
bazel build --config=fast-ui //examples/game-editor:editor
editor="$(bazel info bazel-bin)/examples/game-editor/editor"
work="$(mktemp -d)"
"$editor" --new "$work/Arena.xrgame" --template arena
"$editor" preflight --project "$work/Arena.xrgame" --target mobile-project --export "$PWD/arena_mobile"
bazel test --config=fast-ui //arena_mobile:player_test
bazel test --config=fast-ui //arena_mobile:player_gpu_test
bazel build --config=fast-ui --config=android //arena_mobile:android_app //arena_mobile:android_app_bundle
bazel build --config=fast-ui --config=ios-sim //arena_mobile:ios_app
bazel test --config=fast-ui --config=ios-sim --test_timeout=300 \
    --@rules_apple//apple/build_settings:ios_simulator_device="iPhone 16" \
    --@rules_apple//apple/build_settings:ios_simulator_version=18.2 \
    //arena_mobile:ios_player_test //arena_mobile:ios_lifecycle_test
```

Replace the generated development identifier with a stable app ID before shipping. The default is derived from the source directory. The generated test exercises the embedded catalog, resources, host and local save path on the build host. Device builds also link the actor compiler. That dependency does not enable experimental render graph optimization or live reload.

The [player host](../crates/xrack-game-editor/player/host.rs) builds an orthographic view of the map. It shares terrain texture generation and vegetation instance transforms with Studio. Objects use world transforms from ECS, material graphs, animation samples, scene lights, shadow maps and particle emitters. The camera fits the map in either orientation. A tap intersects the same height field. The controls expose movement, the spawn actor's skill, pause, save and level switching. The built-in view is intended for a bounded map. Large free-camera worlds, game-specific HUDs and editor overlays need their own presentation.

`player_test` checks the embedded files and a restart in temporary storage. `player_gpu_test` uses the host GPU for portrait and landscape rendering. `ios_player_test` taps the controls, rotates the device while paused and checks the saved level after a restart. The separate `ios_lifecycle_test` uses simctl to check the first submitted frame, three background and foreground cycles with the same process, then a restart with a later saved tick. It runs without XCTest injection on a disposable simulator. Set the simulator version to an installed runtime. For the lifecycle test, pass device and runtime identifiers with `--test_env=XRACK_SIM_DEVICE` and `--test_env=XRACK_SIM_RUNTIME`. To retain the native UI test recording, pass `--test_arg=--xctestrun_screen_capture_format=screenRecording --test_arg=--xctestrun_attachment_lifetime=keepAlways` and inspect the test's XCResult bundle.

 Keep a custom host for connected `game.json` projects. A trusted Studio distribution registers a reusable Rust module with `profile.allow_mobile::<rotor::RotorModule>("//examples/game-editor:rotor", "rotor::RotorModule")?`. The exporter only emits the labels and types registered by that distribution and selected by the catalog. Make the library visible to the generated Bazel package.

The application keeps persistent `saves/` and `releases/` under its private data directory. Saves remain separate from content updates. An inactive transition pauses the fixed clock and saves the last scene. Resume resets the frame timestamp, with at most eight fixed steps per subsequent foreground frame. A forced termination before a save can lose unsaved changes. Invalid saves report an error and remain on disk.

### Scene loading and frame pacing

The mobile host uses `PlayerStore::streaming()`. The first installation still verifies and stores all embedded payloads. A session decodes referenced meshes and textures for its own level, including prefab dependencies and material inputs. `PlayerProject::preload` schedules one speculative level on the shared Tokio blocking pool. The 64 MiB cap covers source files, including distinct companion files. Decoded asset memory and GPU allocations are separate. Switching waits for a pending load while the UI stays active. When prefetch is skipped or fails, opening the requested scene retries from disk. A failed transition leaves the current session intact. Saving, ECS activation and GPU upload remain foreground work.

Generated iOS players use `DesktopWindow::set_display_link_rendering(true)` to submit pending animation work during the display-link event. Set `XRACK_IOS_DISPLAY_LINK=0` for comparison with the UIKit redraw path. Ordinary windows keep their previous scheduling. For a simulator launch, prefix the variables with `SIMCTL_CHILD_`. For example, enable `SIMCTL_CHILD_XRACK_PLAYER_PACING=1` when invoking `xcrun simctl launch`.

`DesktopWindow::observe_submissions` reports the window's submission rate and P50, P95 and P99 intervals. Each sample covers at least 30 intervals and two seconds, capped at 256 intervals. Rotation, backgrounding and explicit refresh policy changes reset the sample. The sustained tier is the highest of 24, 30, 45, 60, 90 or 120 Hz whose frame budget covers P95 with 5% jitter tolerance. A logged zero means no tier matched. This metric includes CPU scheduling, intentional idle time and presentation backpressure. It does not measure GPU completion, hardware display refresh or a game's guaranteed frame rate. No quality settings change automatically.

### Launch, spatial streaming and memory limits

`Desktop::open_game` applies `GameGpuBudget` when it creates a surface. Ordinary application windows continue using `open`. The generated iOS player keeps its native storyboard in view for the first UIKit composition and until the first Metal submission. This removes an empty interval during shader preparation. Time to the first submitted game frame remains a separate metric. The renderer can prepare up to four additional opaque pipeline variants on shared Tokio workers using the device cache. `XRACK_ASYNC_PROGRAMS=0` selects on-demand compilation for comparison. `XRACK_PIPELINE_TRACE=1` logs slow graphics pipeline requests. Worker and UI measurements may overlap.

Mobile preflight separates independent, explicitly positioned static visuals into a seekable `.xrscene.xrcells` companion when a level extends past the starting neighborhood. It uses the native XRack cell archive, with 128-meter signed coordinates. The gameplay scene keeps collision, generated actors, hierarchy, prefabs, reflected references, animated objects and script targets. Saves preserve the simulation and reserved object IDs. After restoration the player rebuilds the visual working set around the observer.

The initial neighborhood covers the nearest 3 × 3 cells. Subsequent frames request up to two more cells at a time inside a 5 × 5 neighborhood using `TerrainStream`. Camera movement expires previous scene tokens. `PlayerSession::update_cells` accepts a world position for custom cameras. `cell_usage` reports the working set, worker reservations and evictions. The 32 MiB streaming budget charges page bytes and row storage. Imported mesh buffers and textures have separate GPU accounting. The static page set uses a separate retained model. Terrain and live ECS state still reside in the core level, so huge height fields and simulation streaming require separate policies.

| Mobile starting budget | Default | Behavior |
| --- | ---: | --- |
| GPU world reservations | 256 MiB | Refuse admissions beyond the shared device cap |
| Virtual texture atlases | 96 MiB | Limit physical page pools across GPU worlds |
| Page uploads | 4 MiB per frame | Defer excess upload requests |
| Reusable transient attachments | 24 MiB | Keep active submissions alive while trimming unused entries |
| Retained view cache | 64 MiB | Reclaim idle, unreferenced views every 120 submissions |
| UI layers | 32 MiB | Budget retained UI textures |

`Renderer::game_gpu_usage` samples mesh buffers, scene textures, shadow atlas, transient attachments and virtual world usage. Texture and buffer counts describe engine resources. They are not a physical device memory measurement. The frame target throttles speculative compilation without changing the render scale, shadows or material quality. The render graph MLIR experiment is optional.

### Profile a player on a phone

Use an app identifier matching the signing team and the development provisioning profile. Keep the profile private. Select a connected, trusted development iPhone explicitly. The capture tool installs the specified package and relaunches that application. Keep it visible for the full run. Choose a fresh report directory.

```sh
bazel build --config=fast-ui --config=ios-device \
    --//arena_mobile:provisioning_profile=//arena_mobile:Development.mobileprovision \
    //arena_mobile:ios_app
bazel run //tests/mobile:profile_studio_player -- \
    /absolute/path/to/ios_app.ipa --device "$UDID" --seconds 120 --output "$work/phone"
```

For a booted simulator use the simulator IPA and `--simulator "$UDID"`. Each run uses a fresh private capture ID. The script copies only its own frame stream and phase CSVs, rejects truncated or noncontiguous samples and checks the surface size, render size, sample count and scale switches. It waits for the periodic profiler flush after the requested interval. The report distinguishes first-frame time, steady-state rate and the 95th percentile interval. The 60 Hz check requires at least 59.5 submissions per second and P95 at or below 16.667 ms. It cannot certify physical display timing.

### Deliver a change

```sh
"$editor" --install "$PWD/arena_mobile/bundle" --export "$work/base"
# Save a scene edit before running the following command.
"$editor" preflight --project "$work/Arena.xrgame" --target mobile-bundle \
    --previous "$PWD/arena_mobile/bundle" --base "$work/base" --export "$work/patch"
```

Keep `bundle.json` and the relative paths under `payload/`. The host authenticates the manifest and payloads and supplies a reader to [PlayerStore::install](../crates/xrack-game-editor/src/simulation/player/releases.rs) during a loading screen. Set a byte budget for the entire new installation. Only changed files require the callback. Local fingerprints detect corruption and cannot authenticate a publisher. The store verifies the reconstructed content and tests every scene against installed saves before switching the active pointer. The default `install` requires a matching scene revision. Use `install_upgrading` to opt into migration after pausing gameplay and flushing saves. It stages a private save directory for the candidate release and switches content and progress in the same slots file. `rollback()` checks the preceding release with its own save branch. A running session retains its version until the host switches sessions. Bootstrap preserves an installed update on restart. Delivery transport, signing, update scheduling and retirement of unreferenced version directories remain host responsibilities.

For an upgrade, pass the same base save directory to `start` and `last_level` as before. Matching level names and placement IDs preserve progress. New placements get their authored defaults. Changed component inputs use the same rules as Studio hot reload. Changing level dimensions, removing or repurposing a saved placement, or trying to migrate a modified runtime roster requires a game-specific migration. A failure leaves the old release and save files untouched. Once an upgrade succeeds, progress written in the new version stays on its branch across rollback and reactivation. Retain both branches until the old version can be retired.

### Check GPU limits

```sh
"$editor" gpu-check --width 3840 --height 2160 --clearcoat --shader-textures 1 --gpu-lights
```

This command queries the selected local device without creating a game window. It returns JSON and fails on incompatible dimensions, vertex or varying locations, material texture budgets or requested GPU light binning. Use `XRACK_GPU_CAPABILITIES=1` at device creation to log the actual enabled limits, including timestamp support. Hosts can call `RenderDevice::scene_capabilities()` or `Renderer::scene_capabilities()` directly. Compatibility does not predict FPS. The checks leave resolution, lighting policy and shader selection unchanged.

## Versioned module state

Explicitly mark global state that must survive a save, a playtest fork or a scene reconfiguration. Use [GameModule](../crates/xrack-game/src/app.rs) and [ModuleResources](../crates/xrack-game/src/save/resources.rs). The plugin must insert its initial values in every new world.

```rust
use xrack_ecs::{EditError, Reflect, Registry, Resource, Schedule, World};
use xrack_game::{GameModule, Plugin, save::ModuleResources};

#[derive(Default, Reflect, Resource)]
struct Wallet {
    coins: u64,
}

#[derive(Default)]
struct Economy;

impl Plugin for Economy {
    fn build(self, world: &mut World, _: &mut Schedule) {
        world.insert_resource(Wallet { coins: 25 });
    }
}
impl GameModule for Economy {
    const ID: &'static str = "sample.economy";
    fn register(_: &mut Registry) -> Result<(), EditError> {
        Ok(())
    }
    fn save_resources(schema: &mut ModuleResources<'_>) -> std::io::Result<()> {
        schema.register::<Wallet>("wallet", 1)
    }
}
```

A stable module ID and resource name form the key. Resource versions are separate from the module version used to open a project. When a key is absent from an older checkpoint, the plugin default remains. If a registered resource is absent from the world, saving fails. Unknown module keys, duplicate resource identities and newer schemas fail restoration. Use `register_migrating` for earlier versions. The converter receives the stored version and fields, and returns the complete current fields or an error. Every record is decoded before the first write. See the [wallet migration and fork tests](../crates/xrack-game-editor/src/play/resource_tests.rs).

Keep cache handles, active network connections and entity allocator handles out of saved records. Reacquire them through their owner. These migrations cover native resource records. A different map revision, changed entity schema or incompatible fixed timestep still needs an explicit compatibility policy.

## Controls across gameplay modes

[PlayerControls](../crates/xrack-game/src/activity/input.rs) consumes the runtime's existing `GameInputSource` frames. Create one router per live player and submit its assigned devices. Call `consume` once per fixed step, after pruning the [ControlDeck](../crates/xrack-game/src/activity/mod.rs). When the active lease changes, dispatch the optional cancellation to its old owner before processing the current frame.

```rust
use xrack_game::activity::{ActionMap, InputContext, PlayerControls};

let mut controls = PlayerControls::new(player);
controls.bind(InputContext::Walk, ActionMap::new(true, true, [(1, 4)])?);
controls.bind(InputContext::Drive, ActionMap::new(true, false, [(1, 8)])?);
```

Each pair maps one source bit to one action bit. An unmapped context such as a cinematic suppresses all axes and buttons. Several controls may hold the same action. Rebinding and changing targets suppress already-held buttons until released. Use `release_all` on focus loss and `disconnect` when a device is removed. Store only the result of `save_profile`. A failed `load_profile` leaves the current map intact. Device assignment and physical key names still belong to the input host or existing [XRack input mappers](../crates/xrack/ui/game_controls.xr).

## Streamed navigation

[NavMesh](../crates/xrack-game/src/navigation/mesh.rs) caches the walkable adjacency independently of agent radius. Call `prepare()` after a batch of tile edits to move the first query cost outside an update. Replacing or unloading a tile, changing a blockage or editing a directed link invalidates the topology. A failed replacement preserves the previous tile. Tile replacement also retires links touching the tile. Recreate any links that still apply.

`route` retains center and midpoint waypoints. `route_smoothed` uses the same corridor solver as XRack navigation, preserves portal elevations and stops smoothing across explicit traversal links. Radius narrows openings. A path still requires collision checks and locomotion or steering when followed.

## Repeatable desktop rehearsal

Run [game_acceptance.py](../tools/profiling/game_acceptance.py) from a checkout with a working desktop GPU and system fonts. The script builds the Bazel targets and writes reports in a new directory. Keep the reports and CSV files with the build under test.

```sh
work="$(mktemp -d)"
python3 tools/profiling/game_acceptance.py --output "$work/acceptance" --frames 600 --agents 1024 --compare-stairs
```

The script creates an Arena project, checks both installed scenes with GPU readback, launches the exported player for 120 ticks, and checks mobile content suspension and restart on the host. It checks Ironwood in a separate game process with `--verify-trial`. A separate TCP loopback run checks 16 clients with 6 ms artificial latency and 3 ms jitter. The script also starts a dedicated server process, verifies late joins and replacement, and checks the shared cache from two project directories. Read `arena.json`, `mobile.json`, `ironwood.json`, and `room.log` for the individual outcomes. These checks require no changes to an existing project.

[The mixed city benchmark](gpu-world.md) reports native 4K offscreen completion intervals and individual frame latency separately. Each run discards 36 warmup frames. The comparison order is renderer only, automatic stairs, flat, support required, support required, flat, automatic stairs. The default street simulation has capsule collisions and no rigid terrain. Add `--terrain` for a rigid road, gravity and twenty raised crossings. The report counts supported frames across all actors and ascents from the road. Add `--parallel-characters` to opt into simultaneous character simulation on the ECS Tokio pool. For independent AI workloads, add `--overlap-simulation --immediate-input` to start one simulation step after submission and sample the camera as soon as that result is ready. Omit `--immediate-input` to compare the additional pacing wait. The renderer-only baseline keeps late input sampling in both cases. The engine tests exercise actual step climbing and jumping on rigid bodies. The renderer-only run keeps the city's existing animations.

`timings.json` includes P50, P95, P99, maximum, sample count and intervals over 1/60 second. Missing GPU timestamps are excluded. Use `--max-slow-frames N` to fail the rehearsal if either flat run exceeds a local budget. With `--terrain`, the budget applies to the runs that require support. Each measured interval spans consecutive offscreen completions. Input is simulated at 120 Hz and output stops at GPU completion. For display latency, use a separate presented-frame measurement on the target device.

### Add a native window to the rehearsal

Choose `--window-quality standard`, `enhanced` or `cached` for the [GPU surface model](gpu-world.md#optional-gpu-surface-response). Enhanced uses per-pixel area shadow taps. Cached uses GPU probe masks in the nearest coverage region and single-ray visibility outside. The selected mode is recorded in `window/settings.json`.

Append `--window-span 3` for a short drive or `--window-span 41` for the full route. This opens a native game window, drives through streamed terrain with physics and traffic, then closes the window automatically. The harness checks raster dimensions, resident terrain, completed crossings and dropped simulation time. The [native window profile](engine-production.md#native-4k-terrain-and-camera-latency) is saved under `window/`. Use `--require-display` with an unlocked, visible Metal window to require complete presentation feedback. A locked display can still yield submission and GPU completion measurements.

## Production acceptance

| Workflow | What a release rehearsal can catch | Additional evidence to collect |
| --- | --- | --- |
| Authoring | Missing scene, asset dependency, linked actor source or incompatible module | Designer edits survive a cold reopen and a teammate can build from a fresh checkout |
| Progress | Reflected resource data, checkpoint decode and resumption | Upgrade real saves from older releases, interrupted writes, user switching and failed cloud synchronization |
| Controls and traversal | Engine regressions for context changes and tiled navigation | Focus changes, hotplug, controller prompts, terrain clearance, crowd stress and target-device input latency |
| Multiplayer | A connected game host loads the project and produces a frame | Actual peer joins, disconnects, latency, host migration, backpressure and deployment in separate networks |
| Rendering and audio | Validation on installed scene data | [GPU timeline](testing.md#frame-profiling), quality presets, audio routes and frame-time budgets on each supported device |
| Delivery | Local content or host desktop payload, including a staged patch | Platform signing, native entitlements, distribution service, downloadable content and rollback on target devices |

### Strict native performance check

Run `tools/profiling/game_acceptance.py` with `--window-span 41 --window-quality enhanced --require-4k60` on a visible Metal desktop. The enhanced route uses the full per-pixel disk taps. The check requires 3840 × 2160 scene rasterization and both GPU completion and presentation timestamps across the entire trimmed route. The window surface can have a different size. The raw log keeps coverage beyond the 4,096-row diagnostic ring.

The check fails for missing or repeated timestamps, average rates below 60 Hz or any interval above 16,667 microseconds. The ceiling accounts for integer microsecond stamps. The original `over_60hz` count remains available for historical comparisons. The report records the worst frame, missed deadlines and scripted camera latency for each clock. A closing frame is excluded only after all batches have acknowledged the final simulation draw.
