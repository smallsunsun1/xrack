# Game project readiness

For an end-to-end starter with a project-owned interface, see [Game sessions](game-sessions.md). It covers actor tracing, logical asset moves, reusable packs and per-platform desktop kits.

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
| `preflight --project DIR --target web` | Verify every installed scene and generate AOT modules for a static browser release | [Web publication](../bindings/web/studio/README.md) adds `--web-sdk` and `--export`. |
| `preflight --project DIR --target mobile-project` | Export a new Bazel package with an embedded full bundle | Each level can suspend and restart. Build and test the player on the intended platform. |
| `preflight --project DIR --target mobile-bundle` | Check a full or incremental content update | The reconstructed installation passes the portable player checks. |
| `preflight … --export NEW_DIR` | Also publish the verified directory | Publication succeeded after all checks. Choose a new location outside the source project. |

The default target is `desktop`. An explicit OS name such as `macos`, `windows` or `linux` must match the running desktop. Unknown targets fail before a host is started. The interpreted `//:studio-dev` distribution can verify `--target content`. Use the AOT `//:studio` distribution for desktop players. Building XRack's [mobile embedding SDK](mobile-sdk.md) is a separate operation. Desktop checks do not test a mobile build, store signing, remote delivery, GPU frame rate, or power consumption.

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

The input file holds at most 1 MiB and 14,400 batches totaling exactly `--ticks` (1 to 7,200). Each batch accepts 0 to 120 steps and up to 96 [IPC input events](../crates/xrack-game/src/studio/mod.rs). A zero-step batch requires input. This preserves commands made while paused. All installed levels use the same input file. Studio compares the observed state and image at each batch boundary, reports the first mismatching boundary and withholds the export on failure.

To record the first isolated trial, run the following command, give orders, then stop the trial or close the window normally. The terminal reports the recorded tick count. Use that value as `--ticks` in the preflight command. Capture includes only acknowledged steps. Seeking, reconfiguring or disconnecting invalidates the current recording. Existing files are never overwritten. The file contains input events, including keys and pointer positions, so review it before sharing it.

```sh
"$studio" --project "$PWD/examples/ironwood/samples/linked-project" --game-host "$host" --record-trial "$work/inputs.json"
```

### Record a local input trial

For a checked purchase against the actual installed directory, see [the Field Kit preflight command](game-kits.md#check-a-fresh-installation).

Use the same JSON batch structure for a saved Studio scene that has a
local actor with `InputActions`. Pass `--trial-scene` to select a level
by name without changing the startup level. Omit it for the entry scene.

~~~sh
cat > "$work/walk.json" <<'INPUT'
[
  {"steps": 15, "events": [{"type":"key","key":"d","down":true,"shift":false,"control":false}]},
  {"steps": 15, "events": [{"type":"key","key":"d","down":false,"shift":false,"control":false}]}
]
INPUT
"$editor" --project "$project" --trial-input "$work/walk.json" --check 30 --record-replay "$work/walk.xrreplay"
"$editor" --project "$project" --verify-replay "$work/walk.xrreplay"
~~~

On the first failed gameplay or strict check, look for a placement ID, component field, expected value and actual value. An observed combat event gives context when available. A simultaneous hit alone does not establish causality. For a custom component, register a stable integer alongside its declaration, for example `authored::<Heat>("Heat").replay_field("charge", |h| i64::from(h.charge)).build()`. Keep this callback pure. The field contributes to the gameplay fingerprint even when optional diagnostics have reached their limit. Only register values you are willing to share in a recording.

[The recorder](../crates/xrack-game/src/play/differences.rs) tracks the first 256 placement IDs in sorted order and stores up to 8,192 changes. It stops at the last complete tick that fits. `ActionTape::diagnostic_ticks()` reports coverage. If the optional values would exceed the file limit, encoding can omit them. Fingerprint checks continue for the whole trial.

For local trials, add `--replay-mode` when recording. The mode travels with the file and is preserved by **Record here**.

| Mode | What a later verification checks | When to use it |
| --- | --- | --- |
| `input` | Input channels, action names, command acceptance and duration | Replay the same controls after a balance change |
| `gameplay` (default) | Sampled state of every placement including NPC movement, health, status, active attacks, cooldowns, projectiles and observed combat events | Detect the first changed simulation step |
| `strict` | Gameplay checks and the encoded checkpoint at every step, including registered resources | Investigate a short, reproducible divergence |

The verifier stops at the first difference. A strict trial serializes the world each step. Use a separate image and audio comparison for presentation regressions. New local recordings use format 3. Re-record earlier local trials with the current editor. Network checkpoint tapes keep their own format.

Local trials accept bound keys without Control and unqueued `order`
events. Order coordinates address the full map on a 1280 × 720 reference
rectangle. Add an optional positive `actor` ID to either event to address
a specific placement. Local trials can also use the following events.

| Event | Example | Behavior |
| --- | --- | --- |
| Buy | `{"type":"buy","key":"blade"}` | Resolve a named offer in the local campaign. |
| Equip | `{"type":"equip","key":"blade","enabled":true}` | Apply a validated inventory change. |
| Assertion | `{"type":"assert_fact","key":"gold","value":25}` | Require an existing fact with this value at this point in the event sequence. |
| Named input | `{"type":"action","actor":1,"name":"interact","down":true}` | Press or release an action independently of its keyboard binding. |
| Virtual stick | `{"type":"stick","actor":2,"x":0.5,"z":-0.8}` | Use components in −1 to 1. Send two zeros to release. |
| Destination | `{"type":"move","actor":2,"x":7,"z":3}` | Give a placement a target in world units. |
| Skill | `{"type":"cast","actor":1}` | Cast the primary skill and record the resolved target. |
| Spawn a tree | `{"type":"spawn_tree","owner":1,"at":[320,160]}` | Queue a copy of the owner's hierarchy in map coordinates. |
| Recycle a tree | `{"type":"recycle_tree","owner":1,"root":null}` | Retire the oldest live copy. A numeric root must belong to this owner. |
| Targeted skill | `{"type":"cast_slot","actor":1,"slot":1,"target":3}` | Cast the second skill at placement 3. |
| Dialogue | `{"type":"choice","actor":1,"beat":0,"accept":true}` | Resolve the current choice by speaker and zero-based beat. |

Omit `actor` on a key, action or stick for broadcast input. A cast or
reference-map order without an actor uses the default player. These local
commands stay out of the connected host protocol. A stale choice, unbound
key or unavailable actor fails the trial. The last batch must include a
simulation step. The command
replays the recording in a fresh session and compares the entire final
checkpoint before creating the output. Existing outputs are preserved.
Use the separate host trial for raw mouse, scroll and modifier behavior.

### Prepare shared GPU assets

Choose a trusted shared directory on a mounted filesystem. The build machine prepares the geometry pages and mip chains. A second checkout promotes verified objects into a separate writable cache. The recipe key includes the target, versioned operation and ordered inputs. Hash and size checks detect damaged bytes. Access permissions on the shared directory control whose recipes clients accept.

```sh
"$studio" prepare-assets --project "$project" --cache "$team"
"$studio" prepare-assets --project "$project" --cache "$local" --shared "$team"
XRACK_STUDIO_CACHE="$local" XRACK_STUDIO_SHARED_CACHE="$team" "$studio" --project "$project"
```

The geometry workbench and viewport workers use the same recipes. Each command prints local and shared recipe hits, build count, downloaded bytes and skipped models. Check the skipped list for animated assets and unsupported surface layouts. Project parsing and mesh source validation still run. A local hit remains usable after the shared directory is disconnected. For a Rust integration, `Cache::with_shared` accepts `ReadOnly` or `Publish`. Publication failures leave local builds usable and increment `publish_errors`.

### Rehearse an update

To ship the player with runtime libraries and optional audio and movie groups, see [Long media and native game releases](game-media-release.md).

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

To check both Android ABIs and 16 KiB alignment, build the universal target.
For a device run, choose an empty emulator, read the app ID from the generated
package and point the test at the same saved project. The source catalog gives
the expected initial level and next level.

~~~sh
bazel build --config=android-universal --config=fast-ui //arena_mobile:android_app_universal_check
apk="$(bazel info --config=android-universal bazel-bin)/arena_mobile/android_app.apk"
app_id="$(sed -n 's/^_APP_ID = "\(.*\)"/\1/p' arena_mobile/BUILD.bazel)"
bazel run //bazel:adb -- devices
bazel test --nocache_test_results --test_output=errors --test_timeout=300 \
  //tests/mobile:android_studio_player_test --test_arg="--apk=$apk" \
  --test_arg="--app-id=$app_id" --test_arg="--project=$work/Arena.xrgame" \
  --test_arg="--serial=emulator-5554"
~~~

For an entry scene with the top-down controller and a 2D follow camera,
append `--test_arg=--check-stick` on a portrait phone emulator. The test
opens the full map, drags the stick, taps the interaction button and returns
to follow mode. Compare `overview.png` with `after-stick.png` in the test
outputs to inspect displacement with the camera fixed.

The [Android player check](../tests/mobile/android/studio_player_test.py)
uses Android UI Automator on an English or Chinese emulator. It taps the
map, rotates while paused, resumes three times with the same process,
switches levels when available, saves and verifies the selected level
after restarting. Screenshots are in the test outputs. The test rejects
a previously installed app and uninstalls its own copy on exit.

Replace the generated development identifier with a stable app ID before shipping. The default is derived from the source directory. The generated test exercises the embedded catalog, resources, host and local save path on the build host. Device builds also link the actor compiler. That dependency does not enable experimental render graph optimization or live reload.

The [player host](../crates/xrack-game-editor/player/host.rs) uses the scene’s tile artwork and 2D camera when flat play is enabled. Spatial scenes use an orthographic view or the configured follow camera. It shares terrain texture generation and vegetation instance transforms with Studio. Objects use world transforms from ECS, material graphs, animation samples, scene lights, shadow maps and particle emitters. The camera fits the map in either orientation. A tap intersects the same height field. The controls expose movement, the spawn actor's skill, pause, save and level switching. The built-in view is intended for a bounded map. Large free-camera worlds, game-specific HUDs and editor overlays need their own presentation.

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

[NavMesh](../crates/xrack-game/src/navigation/mesh/mod.rs) caches the walkable adjacency independently of agent radius. Bake `NavTile` on a loading worker, install it on the owner thread, then call `prepare()` after a batch of tile edits. Replacing or unloading a tile or editing a directed link invalidates the topology. A failed bake preserves the previous tile. Tile replacement retires links touching the tile. Recreate any links that still apply.

Use `refresh_obstacles` with all current moving cylinders and a prediction horizon in seconds. Each changed cylinder queries a spatial index and masks crossed triangles. Overlapping masks are counted separately. Removing an obstacle preserves manual blocks. The graph and its buffers stay resident while masks change. `locate` and `path_between` use the closest walkable height within a supplied vertical tolerance. Restrict this tolerance when a bridge spans a road. The mask conservatively closes a whole affected polygon, so bake smaller faces where doors and moving hazards require finer control.

`route` retains center and midpoint waypoints. `route_smoothed` uses the same corridor solver as XRack navigation, preserves portal elevations and stops smoothing across explicit traversal links. Radius narrows openings. A path still requires collision checks and locomotion or steering when followed.

## Repeatable desktop rehearsal

Run [game_acceptance.py](../tools/profiling/game_acceptance.py) from a checkout with a working desktop GPU and system fonts. The script builds the Bazel targets and writes reports in a new directory. Keep the reports and CSV files with the build under test.

```sh
work="$(mktemp -d)"
python3 tools/profiling/game_acceptance.py --output "$work/acceptance" --frames 600 --agents 1024 --compare-stairs
```

The [Field kit](game-sessions.md) check creates an editable project, previews and applies a model relocation, installs two assets under a new namespace in a second project and checks all four cooked scenes. `field-kit.json` records the packaged inputs and the lengths of matching actor traces and GPU captures. The rehearsal also exports a kit for the local host, assembles its player and runs it for 120 ticks per scene. Actor traces and GPU captures must match across the editable project, installed content and assembled application.

The script creates an Arena project, checks both installed scenes with GPU readback, launches the exported player for 120 ticks, and checks mobile content suspension and restart on the host. It checks Ironwood in a separate game process with `--verify-trial`. A separate TCP loopback run checks 16 clients with 6 ms artificial latency and 3 ms jitter. The script also starts a dedicated server process, verifies late joins and replacement, and checks the shared cache from two project directories. Read `arena.json`, `mobile.json`, `ironwood.json`, and `room.log` for the individual outcomes. These checks require no changes to an existing project.

[The mixed city benchmark](gpu-world.md) reports native 4K offscreen completion intervals and individual frame latency separately. Each run discards 36 warmup frames. The comparison order is renderer only, automatic stairs, flat, support required, support required, flat, automatic stairs. The default street simulation has capsule collisions and no rigid terrain. Add `--terrain` for a rigid road, gravity and twenty raised crossings. The report counts supported frames across all actors and ascents from the road. Add `--parallel-characters` to opt into simultaneous character simulation on the ECS Tokio pool. For independent AI workloads, add `--overlap-simulation --immediate-input` to start one simulation step after submission and sample the camera as soon as that result is ready. Omit `--immediate-input` to compare the additional pacing wait. The renderer-only baseline keeps late input sampling in both cases. The engine tests exercise actual step climbing and jumping on rigid bodies. The renderer-only run keeps the city's existing animations.

`timings.json` includes P50, P95, P99, maximum, sample count and intervals over 1/60 second. Missing GPU timestamps are excluded. Use `--max-slow-frames N` to fail the rehearsal if either flat run exceeds a local budget. With `--terrain`, the budget applies to the runs that require support. Each measured interval spans consecutive offscreen completions. Input is simulated at 120 Hz and output stops at GPU completion. For display latency, use a separate presented-frame measurement on the target device.

Use at least `--frames 3600` to examine sustained gameplay. Each report's `windows` array preserves consecutive 600-frame segments and the final partial segment. Compare `gameplay`, `gpu`, `encode`, `wait` and `pacing` with the interval distribution. A growing group of characters at a common destination can affect late physics costs even when GPU time stays flat. An absent GPU sample stays unmeasured.

### Add a native window to the rehearsal

Choose `--window-quality standard`, `enhanced` or `cached` for the [GPU surface model](gpu-world.md#optional-gpu-surface-response). Enhanced uses per-pixel area shadow taps. Cached uses GPU probe masks in the nearest coverage region and single-ray visibility outside. The selected mode is recorded in `window/settings.json`.

The macOS run writes `window/frames.html` with an offline timeline. Select a frame to inspect CPU work, terrain commits, display intervals and the most recent input sample. Missing presentation stamps stay unmeasured. Rebuild a report for an existing trace with `python3 tools/profiling/city_window.py "$work/acceptance/window" --html "$work/timing.html"`. The `--require-4k60` check uses recorded intervals, including the slowest crossing.

For a separate diagnostic run set `XRACK_GPU_PASS_INTERVAL=32 XRACK_GPU_PASS_BURST=3`. The report matches completed GPU timestamp queries by submission frame, including those older than the retained CPU samples. Scene and UI work can overlap. `gpu_work.covered` measures their union, `span` includes the gaps, and `unmeasured` includes frames outside the sampling burst. Inspect pass timings independently of the completion and presentation intervals. Use the default unsampled run to verify throughput.

Append `--window-span 3` for a short drive or `--window-span 41` for the full route. This opens a native game window, drives through streamed terrain with physics and traffic, then closes the window automatically. The harness checks raster dimensions, resident terrain, completed crossings and dropped simulation time. The [native window profile](engine-production.md#native-4k-terrain-and-camera-latency) is saved under `window/`. Use `--require-display` with an unlocked, visible Metal window to require complete presentation feedback. A locked display can still yield submission and GPU completion measurements.

The native drive normally samples as soon as one of its two slots is available. On macOS, add `--window-late-input` to schedule the sample closer to submission using GPU completion history. The selected policy is saved in `window/settings.json`. This switch is independent of `--immediate-input`, which affects only offscreen gameplay.

Use `--window-speed 96` to match the native drive example. The harness accepts
1 to 128 metres per second and defaults to 128. The speed is saved as
`speed_mps` beside the route length. Match both values when comparing runs.

## Compare frame queues

Use the same fixed camera route, scene, quality settings and simulation when comparing submission strategies. Run on a quiet machine. This command launches three rounds of three offscreen runs. The first policy rotates between rounds.

```sh
work="$(mktemp -d)"
python3 -B tools/profiling/game_acceptance.py --output "$work/trial" \
  --frames 600 --agents 1024 --compare-queues 3 --queues-only \
  --parallel-characters --overlap-simulation
```

Append `--character-workers 6` to try a bounded batch with six participants including the simulation thread. The default uses the normal ECS scheduler. The bounded scheduler hands out small chunks to the existing Tokio workers as they finish. Tune the limit on the target machine using total frame time and input age along with physics time. A faster physics step can still make a frame slower if too few cores remain available to encode graphics work.

A Rust host can set the limit per world. The change affects only simultaneous character sweeps. Dynamic interactions and callbacks still follow the sequential controller path.

```rust
bridge.set_simultaneous_characters(true);
bridge.set_character_worker_limit(std::num::NonZeroUsize::new(6));
```

General independent CPU work can use `xrack_ecs::run_batch_with_limit`. Results return in input order. The caller can reclaim unstarted jobs even on a saturated Tokio pool. A limit of one runs on the caller.

The test uses a 3840 × 2160 target, 100,000 objects, 128 moving lights, three full shadow cascades, terrain and character motion. The 36 warmup frames are excluded. The policies are one submission in flight, two overlapping submissions, and two with late input sampling. The benchmark fixes camera position by frame number and measures the age of synthetic 120 Hz input. These latency numbers end at GPU completion. They do not include display scheduling or a physical input device.

The `queues/` directory retains the command options, per-frame CSV, log, final image and JSON for every run. The summary in `comparison.json` requires the same adapter, run size and final image hash. The image check covers the last frame only. Compare the P95 and P99 for `interval`, `input_to_done` and `gpu`, along with timestamp coverage and the longest sequence of intervals over 1/60 second. The report leaves the lowest latency recommendation empty if every policy missed a deadline. For longer checks increase `--frames` to 3600 or more.

The `startup` section measures device creation, construction of the city and renderer configuration in a fresh process. Times to the first observed GPU completion and to the end of warmup are cumulative from the start of device creation. Shader, OS and asset caches may already be warm. The first completion includes asynchronous setup, the first draw and fence handling.

The simulation report splits `gameplay` into `ecs` (including tier selection and transform updates), `physics` (the whole physics host), `replication` (including pose collection and local packet delivery), `audio` and `pose_upload` (publishing GPU actor changes on the render thread). `worker_dispatch` measures the wait for the Tokio worker to start and can overlap rendering. Keep it separate from the sum of active simulation phases. Inspect each 600-frame window to see the cost of the crowd as it converges on its target.

Use the [window rehearsal](#add-a-native-window-to-the-rehearsal) separately to measure actual presentation. Verify surface size and presentation timestamp coverage before reporting a display rate. A 4K internal target may feed a smaller surface.

## Production acceptance

| Workflow | What a release rehearsal can catch | Additional evidence to collect |
| --- | --- | --- |
| Authoring | Missing scene, asset dependency, linked actor source or incompatible module | Designer edits survive a cold reopen and a teammate can build from a fresh checkout |
| Progress | Reflected resource data, checkpoint decode and resumption | Upgrade real saves from older releases, interrupted writes, user switching and failed cloud synchronization |
| Controls and traversal | Engine regressions for context changes and tiled navigation | Focus changes, hotplug, controller prompts, terrain clearance, crowd stress and target-device input latency |
| Multiplayer | A connected game host loads the project and produces a frame | Actual peer joins, disconnects, latency, host migration, backpressure and deployment in separate networks |
| Rendering and audio | Validation on installed scene data | [GPU timeline](testing/profiling.md#frame-profiling), quality presets, audio routes and frame-time budgets on each supported device |
| Delivery | Local content or host desktop payload, including a staged patch | Platform signing, native entitlements, distribution service, downloadable content and rollback on target devices |

### Compare lighting and project audio

To include a saved local Studio project in the rehearsal, pass
`--studio-project /path/to/Quest.xrgame`. The editor installs a clean
content package, captures a frame in every level and compares each
source and installed soundtrack over 120 ticks. The report includes
`installed-audio.json` and one WAV per level. A silent scene still checks
the number of frames. Exercise an audible clip to check the sound bank.

Add `--compare-lighting --shadow-bins 12` to compare eight enhanced 4K city
frames against exhaustive checks of all 128 lights. Both captures use the
same fixed phases and sample counts. The check retains both PNGs and
`lighting/comparisons.json`. A difference fails the comparison. The
timing runs are separate from image readback.

### Strict native performance check

Run `tools/profiling/game_acceptance.py` with `--window-span 41 --window-quality enhanced --require-4k60` on a visible Metal desktop. The enhanced route uses the full per-pixel disk taps. The check requires 3840 × 2160 scene rasterization and both GPU completion and presentation timestamps across the entire trimmed route. The window surface can have a different size. The raw log keeps coverage beyond the 4,096-row diagnostic ring.

The check fails for missing or repeated timestamps, average rates below 60 Hz or any interval above 16,667 microseconds. The ceiling accounts for integer microsecond stamps. The original `over_60hz` count remains available for historical comparisons. The report records the worst frame, missed deadlines and scripted camera latency for each clock. A closing frame is excluded only after all batches have acknowledged the final simulation draw.

## Reusable release settings

A Studio preflight can reuse an explicit JSON file. The following settings request a desktop player, a GPU smoke test, two seconds per level, a 64 MiB budget across declared source inputs and no pending recovery file.

~~~json
{
  "target": "desktop",
  "ticks": 100,
  "render": true,
  "max_input_bytes": 67108864,
  "require_clean": true
}
~~~

Pass the file with `preflight --project PROJECT --preset release.json`. Command-line target and step count override their preset values. Passing `--render` enables readback even if the preset omits it. The caller always supplies a trusted executable and any output path separately. An external game.json host owns its private assets and recovery policy, so omit the budget and draft checks for that type of project.

In the report, `inputs` lists each declared path with its dependent keys, encoded source size or failure reason. Shared dependencies count once by relative path. `input_bytes` excludes scene data, runtime overhead, decoded texture storage and the executable. Correct all missing or case-conflicting inputs and rerun before publishing. A rejected budget or recovery check leaves the requested output absent.

## Review and apply balance data

Use a saved Studio project. The example distribution supplies Arena. Change only the string `value` on the desired rows and keep `original` and all identity columns intact. Rows can be removed to limit the change set. Use the last two commands after editing.

~~~sh
bazel build --config=fast-ui //examples/game-editor:editor
editor="$(bazel info --config=fast-ui bazel-bin)/examples/game-editor/editor"
"$editor" --new Quest.xrgame --template arena
"$editor" balance --project Quest.xrgame --component Attributes > values.json
"$editor" balance --project Quest.xrgame --apply values.json
"$editor" balance --project Quest.xrgame --apply values.json --export Quest-tuned.xrgame
~~~

The first command to apply the sheet does a dry run. The second writes a new project with every level. The loader rejects duplicate or stale rows, missing actors, unknown fields and values outside the Inspector's ranges. Numeric and Boolean fields use the registered ECS schema, including any selected native modules. The sheet can contain up to 65,536 rows and 16 MiB.

## Capture a repeatable project frame

Use a new PNG path for each snapshot. The renderer reads the same Studio root
and packaged scene that the desktop player opens. Select a zero-based
`--scene` index to override the entry scene. The main window's logical canvas is
1200 × 740. The motion region window is 772 × 510. An integer `--scale` from 1 to 4 changes raster density.
For example, `--scale 4` exports 4800 × 2960 pixels. Both single frames
and sequences reject unsupported GPU dimensions or readback sizes before
publishing the file. Live previews keep their separate transfer budget.
The size limit on images imported as assets is unchanged.

~~~sh
"$editor" snapshot --project Quest.xrgame --view data --output table.png
"$editor" snapshot --project Quest.xrgame --view dialogue --locale zh-CN --output conversation.png
"$editor" snapshot --project Quest.xrgame --view play --ticks 120 --scale 2 --output trial.png
~~~

Capture the animation panel, its separate region browser and the scene file organizer from a [Field Kit project](game-workflows.md).

~~~sh
"$editor" snapshot --project Field.xrgame --scene 1 --actor 1 --view animation --output animation.png
"$editor" snapshot --project Field.xrgame --scene 1 --actor 1 --view motion-regions --scale 2 --output regions.png
"$editor" snapshot --project Field.xrgame --scene 2 --view scene-files --output paths.png
~~~

Other views include `flat`, `scene`, `atlas`, `sprite`, `clips`, `timing`, `layers`, `data`, `inputs`, `dialogue`, `character`, `collision`, `probe`, `filters`,
`content`, `sounds`, `play-settings`, `play` and `replay`. Use `--ticks` for Play or Replay.
The replay view requires a [local input recording](../examples/game-editor/README.md#record-a-local-play-session).
Use `--actor ID` with animation, motion-regions, character, collision, probe
and filter views to pick an object by its stable placement ID. Use `--collisions` with flat, scene or replay views to
include the collision overlay. Timing requires an applied named sprite clip.
The command checks that the simulated
tick reached the requested value and validates GPU readback before creating
the file. A snapshot cannot measure frame cadence or display presentation.

### Export a replay with synchronized audio

When a replay is supplied, both commands select its level by name. An
explicit `--scene` must match it. This example captures a 3.6 second
recording and checks the resulting stereo track against an independent run
of the player. Both outputs need a fresh path.

~~~sh
"$editor" snapshot --project "$project" --replay "$replay" \
  --frames 180 --audio --trace --output "$work/frames"
"$editor" soundtrack --project "$project" --replay "$replay" \
  --ticks 180 --output "$work/track.wav"
cmp "$work/frames/audio.wav" "$work/track.wav"
~~~

The frame directory contains `frame-000000.png` onwards and a
`manifest.json` with the first and last simulation ticks, frame count,
step rate, stride and pixel size. `--ticks` selects the first image tick.
Zero is the initial pose. Use `--stride 2` to sample at 25 Hz. All skipped
simulation steps are still executed and checked. The last tick must be
within the recording and at most 36,000. A failed capture discards the
staging directory. Use `--view replay --collisions` for the editor timeline
and shape overlays.

With `--audio`, the first image defaults to one stride into the simulation.
Each image closes its interval of audio. For instance, `--stride 2 --frames 90`
captures the same 180 audio blocks and the images at steps 2, 4, …, 180.
An explicit first tick must cover at least one stride. PCM is written as
the mixer advances, so the capture never buffers a whole recording in RAM.
The image count and `fixed_hz / stride` describe the sampling schedule.
Timing the export measures offline throughput only.

For an audio-only export, `soundtrack --start-tick N --ticks M` advances
the simulation through tick N, then writes the next M steps to a new
WAV file. The image capture limits do not apply. The end tick must fit
the 32-bit simulation clock and any supplied recording. Without `--ticks`
the command uses the rest of the recording, or 150 steps without a replay.
It switches to RF64 for output larger than RIFF can represent. Budget
192,000 bytes per second for stereo 16-bit output at 48 kHz.

Add `--trace` to keep `trace.jsonl` beside the PNGs. Each line represents
one simulated step, including the intervening steps when sampling sparsely.
With audio it starts at the first recorded audio block. Without audio it
starts at the first image. Each line includes the tick, controlled actors
in placement order, and gameplay events grouped by kind. Positions are in
world units and velocities are in world units per second. Inputs use action
names and XZ movement. Events cover area transitions, ray target changes,
contacts, jumps, landings, ladders, casts, animation markers and sound
completion. `peak` is present for mixed audio blocks. Compare the traces
to locate differences before inspecting the corresponding pictures.

For audio, `--start-tick N` advances the simulation and mixer through N
steps before collecting the next block. At 50 Hz the first captured
block corresponds to image tick N+1. Each step contributes 960 stereo
sample frames at 48 kHz, including the end of a replay. Audio `--ticks`
sets the number of steps to collect, up to 7,200. Omit it for the rest
of a short recording or for 150 steps without a replay. Longer takes
can be split at step boundaries. No playback device is opened.

### Compare the source and installed player

For a combined rehearsal, pass `--enhanced --paced-clients 128` to
[game_acceptance.py](../tools/profiling/game_acceptance.py). The script saves
table and play images, checks a separate server process, and runs a fixed-rate
room with delayed TCP client replicas. In `timings.json`, look at the slowest
frame, its neighbors and the measured viewport, shadow, voxel, GI and pose
passes. The optional `--window-quality` flag still controls the native drive.
`--require-4k60` also selects the enhanced offscreen settings. Its native
display check still requires complete presentation timestamps.

To rehearse a specific project and a version 3 action recording, include
`--studio-project "$PROJECT" --studio-replay "$REPLAY"`. The harness
installs the saved content, compares all level soundtracks and verifies
the recording in both locations. It checks all step records and stereo
blocks, plus up to eight equally spaced GPU images with an integral stride
ending on the last step. See `installed-replay.json` for the selected steps
and image digests. The final images, `replay-audio.wav` and
`replay-trace.jsonl` stay in the output directory.

### Inspect a captured sequence

Add `--profile` to a Studio `snapshot --frames` export. Use a fresh destination
and open `profile.html` beside the numbered PNGs. The viewer works locally
without a server. Scrub to a frame or select the slowest capture or largest
instance upload. Use the tick to correlate it with `trace.jsonl`.

```sh
"$editor" snapshot --project Field.xrgame --view play --frames 24 --stride 3 \
  --profile --trace --output field-profile
```

`profile.jsonl` contains one numeric row per captured image. Simulation
time includes intervening ticks. Capture time includes rendering,
readback and PNG encoding, excluding file writes. Neither metric reports
monitor presentation. ECS bytes count inline storage capacity. The row
cache byte fields are gauges, while instance uploads and residency counters
are frame deltas. The profile and images are published together only
after a successful export.

## Render scene audio

Use the same exported content that the portable player opens. The command
starts a fresh local session without an audio device, steps the selected scene
and writes the complete stereo mix. The output must be a new WAV file.
The default scene is the catalog entry. Use `--scene 0` for the first scene.

~~~sh
"$editor" soundtrack --project "$work/Quest-dev/content.xrgame" --ticks 120 --output "$work/trial.wav"
~~~

The JSON report includes the scene index, simulated tick count, sample rate,
stereo frame count and peak. At the standard 20 ms simulation step, 120 ticks
produce 115,200 stereo frames. Compare the WAV files from the source and a
relocated installation to check sample parity. A match does not exercise
hardware output, device changes or interruptions.
