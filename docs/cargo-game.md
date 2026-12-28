# Cargo games and Studio

The game owns its executable, assets, Rust modules and scene files. Studio builds the selected binary with Cargo and connects to a child process. Both the standalone player and the connected player use the game's own XRack screen. A package can contribute ECS logic, a Studio panel, or both.

## Try an external game

This workflow requires XRack 0.16 or later. To try it from a source checkout, build Studio and the compiler once. The `--source` option below points Cargo at the local crates.

```sh
bazel build --config=fast-ui //:studio //crates/xrack-compiler:xrackc
bin="$(bazel info bazel-bin)"
studio="$bin/crates/xrack-game-editor/xrack-studio"
export XRACKC="$bin/crates/xrack-compiler/xrackc"
game="$(mktemp -d)/orbit"
"$studio" cargo new "$game" --name orbit --source "$PWD"
"$studio" cargo inspect "$game"
"$studio" cargo manage "$game" --locale en-US
```

Review the package and local paths first. Building a game runs native build scripts, procedural macros and the player with your permissions. Opening a project in the review window only reads its manifest. Trust applies to that window and the work it starts. To use the CLI with your own project, pass `--trust` explicitly.

```sh
cargo run --manifest-path "$game/Cargo.toml" -- --headless
"$studio" cargo plugins "$game" --trust
"$studio" cargo check "$game" --trust --reload --ticks 16
"$studio" cargo open "$game" --trust --watch
```

The standalone player runs with `cargo run`. The starter advances one orbit by five degrees per step. Use the inspector to change `speed` in the scene draft or inspect `angle` in the live world. At nine steps a fresh scene shows 45 degrees. Run `--headless` for 60 steps without creating a window. Use `--project PATH` to open the review window from an existing launcher, or `--project PATH --trust-cargo` to open the connected viewport directly.

Once matching packages are available, omit `--source` to generate a registry-only manifest. The development override adds absolute local patches to the new game. Remove those patches when moving to published crates. Use the same runtime and compiler release. Studio looks for `xrackc` next to its executable when `XRACKC` is unset. The Cargo build helper otherwise uses its normal compiler selection. Keep `Cargo.lock` under version control. After fetching dependencies, use `--locked --offline` for reproducible checks.

## Project browser

Choose **Cargo projects** from the Studio start page, or use the independent browser.

```sh
"$studio" cargo hub "$game" --locale en-US --source "$PWD"
```

For a development checkout, `--source` applies to newly created workspaces. When launching from the Studio start page you can set `XRACK_CARGO_SOURCE` to the checkout directory. Recent paths are saved with the desktop preferences. Selecting another folder always returns to the manifest review. Trust is local to the open project and is never saved with recent paths.

- Choose **Scenes** to filter levels, inspect placed object names, duplicate the selected level or open its connected editor.
- Choose **Assets** to inspect a logical key, its input files and the scenes that reference it. Drop regular files onto the import area or choose **Import**. A duplicate destination rejects the drop. The browser copies files under `world/assets` and keeps the originals. **Scan assets** registers files already in that folder.
- The browser shows the references present in authored documents. Use the host validation in `cargo check` for code-generated components and typed asset fields.

### Inspect asset dependencies

Choose an asset or scene, then **Reference graph**. Scene nodes lead to their asset dependencies. Asset nodes show scenes that consume the key and the input files. Select a scene or asset to change focus. Source files and authored object labels are leaves. Previous and next page through groups of six. The graph can be empty for Rust-generated references. Run the host validation before deleting inputs.

```sh
outdir="$(mktemp -d)"
"$studio" cargo hub "$game" --trust --assets --graph --snapshot "$outdir/graph.png"
```

The graph opens on the first selected asset. Supply `--locale zh-CN` for Chinese labels.

## Use your own workspace

Select a game with `--package` and a binary with `--bin` when there is more than one choice. Studio reads the executable path from Cargo's JSON artifact messages, including for custom target directories. It requires a `studio` feature on the chosen package. The generated [manifest](../templates/cargo-game/Cargo.toml.in) has these sections.

```toml
[features]
studio = ["xrack/studio"]

[package.metadata.xrack]
content = "world"
```

Enable the `game` feature of `xrack` for normal builds. The content directory contains `game.json` and Tiled JSON levels. The manifest selects data only. It cannot select an executable. Use a version 1 WorldMap for the generic host. Game-specific workbenches and paired play require a custom host.

Implement [GameScreen](../crates/xrack-game/src/modules.rs) on the window. Its `present` method projects the current ECS state. Install a standalone game clock through `on_step`. The connected host advances the same world on Studio commands and renders the same component on the GPU. The host reports its fixed step from `Game::with_step` in nanoseconds. The default is 50 ms. On Apple silicon Studio uses shared Metal textures when both peers support them. Linux and Windows can negotiate three staged RGBA slots. Staging avoids PNG encoding and sending image bytes through the control stream, but still reads GPU output into host memory and uploads it on the editor GPU. Select `--transport staged` to exercise that path explicitly or `--transport png` for the portable fallback. Connected inputs arrive as ECS events. Wire game-specific controls explicitly. See the [entry point](../templates/cargo-game/lib.rs.in) and [view](../templates/cargo-game/orbit.xr).

## Edit scenes and Rust defaults

The starter has an authored `main` scene and a Rust-generated `reverse` scene. Use the top scene picker while paused. Each open scene retains its own selection, undo history and saved revision. Switching opens a fresh game process for the target and discards the previous simulation after a successful connection. Live edits never change the authored map.

1. Select **Scene** and pause. Choose **Place** and the `orbiter` archetype to create an object with its default components. Use **Add** or **Remove** under the viewport to edit a reflected component on the whole selection. Dependencies are checked before replacing the world.
2. Enter a unique name in the inspector and click **New prefab**. Use **Place** and select the named prefab to create a linked instance. Apply shared changes, reset overrides or detach from the inspector.
3. **Save** writes the active scene. **Save all** checks the disk revisions of every dirty scene before writing any. Each file uses atomic replacement. A later filesystem failure can leave earlier scenes saved. **Save a copy** keeps a separate snapshot and leaves the project dirty.
4. If a source was changed externally, review it first or save a separate copy. After two seconds of idle editing a recovery file is written beside the level. Run `xrack-studio cargo open PATH --trust --level main --recover` to reopen an unsaved draft with an unchanged baseline. Recovery does not overwrite the map.

A `GameModule::generate` declaration supplies stable keys and defaults. `Game::reconcile_scene` merges them with authored overrides on load. An incompatible same-field change reports the conflict before publishing a new world. Saving writes the reconciled data and generation baseline to the map. The Rust source stays under the developer's control. Use `Game::archetype("orbiter", &["Orbit"])` after registration for a reusable palette entry.

### External changes and prefab overrides

Pause in **Scene** mode and choose **Merge** when another tool has modified the current level. Studio computes a proposal against the revision from when you opened or saved the level. Non-overlapping edits merge automatically. Choose the local or disk value on each conflicting field. **Previous** lets you revisit a decision. **Open merged draft** starts a fresh player with the proposal and checks the source revision again. The original file stays unchanged until **Save**. The previous draft remains in undo history. Changes to incompatible map dimensions or overlapping scene-wide metadata may require manual resolution.

Select a linked instance and click **Prefab overrides**. Compare a member's local value with its inherited value. **Apply override** promotes only the displayed change, while **Restore inherited value** discards only that change. The game validates the complete proposal before replacing the current world. The regular apply, reset and detach commands still operate on the instance.

### Component families

Use `Game::standard_components()` to add `Animator`, `AnimationLayers`, `BlendSpace`, `Area2D`, `RayCast2D` and `InputActions`. Choose the relevant systems separately. The starter uses `Systems::Planar`. Pick **Animation**, **Physics** or **Input** below the viewport to filter the component palette. Selecting an attached type opens its properties. The list controls append or remove the last element on compatible selections. You can group your own reflected types with `Game::component_domain`. Registration and validation are independent of the editor binary.

### Edit a clip or collision detector

In a paused Cargo scene, select one authored object. Choose **Animation** or **Physics** below the viewport. When the host registered the standard components the inspector offers a dedicated editor.

- **Animation timeline** edits the selected `AnimationLayers` track. Drag the bar to change the start, its right edge to change the duration or the ruler to position the playhead. Fade lengths are ticks. A duration of zero keeps the layer active. Applying writes one scene transaction. **Preview** restarts from the last applied scene and runs to the playhead without replaying user input. It discards unsaved tool settings and transient simulation state. The preview is bounded to 1,200 ticks. Use the inspector for longer tracks.
- **Collision gizmo** edits the local XZ footprint of an `Area2D` detector. Drag the body to change the offset. Drag the gold handle along its rotated width axis. The other controls set depth, shape and yaw. Dimensions are in centimetres. A circle takes its diameter from the width. Changes preserve monitoring and filtering settings.

Both tools add their missing components on apply. The game validates the resulting component set. Undo affects the whole gesture. A visual animation requires a renderer that consumes the clip settings.

## Manage levels and assets

```sh
"$studio" cargo scene "$game" --trust --from main --name tutorial
"$studio" cargo open "$game" --trust --level tutorial
cargo run --manifest-path "$game/Cargo.toml" -- --level reverse --headless
"$studio" cargo assets "$game" --trust --scan
```

`cargo scene` copies the authored scene. Add `--entry` to set the new entry level. Rust generators receive the new ID. A generator that handles only the source ID will not generate objects for the copy.

Place files under `world/assets/`. Scanning registers regular files in `world/assets.json` with their relative names as initial keys. For explicit keys and sidecars, register the files before scanning.

```sh
"$studio" cargo assets "$game" --trust --key tower --file assets/tower.gltf --input assets/tower.bin
# After moving the physical file, keep the original logical key.
"$studio" cargo assets "$game" --trust --relink-from assets/tower.gltf --relink-to assets/watchtower.gltf
"$studio" cargo assets "$game" --trust
```

The inventory reports declared inputs, revisions and document references. It recognizes tile images, GPU models, foliage and explicit `asset://key` values. `cargo check` also obtains asset fields through the game's registered Rust components. Check both before removing an asset used by code. Studio watches declared input revisions during `--watch`. Relinking updates the catalog, including shared dependencies. Format-specific paths embedded inside a file still belong to the source tool.

## Register a game module

A normal Rust library implements `Plugin` for its systems. Add `GameModule` to declare a persistent ID, component schemas, optional generators and saved resources. See [OrbitModule](../templates/cargo-game/plugin.rs.in). Install modules explicitly in Rust.

```rust
use orbit_motion::OrbitModule;
use xrack::game::{Game, Systems};

fn game() -> std::io::Result<Game> {
    Game::new("orbit")?.systems(Systems::Minimal).module::<OrbitModule>()
}
```

Choose `Systems::Planar` for activity, animation and area detection. `Systems::Gameplay` additionally installs combat, skill bindings, feedback and AI. Use `configured` for a module factory with settings and `plugin` for a runtime-only plugin. Each world runs its own factories. Persistent game state must use reflected components and resources registered with `GameModule::save_resources`. Ordinary process memory, in-flight tasks, subscriptions, inspector handles and local undo stacks do not migrate.

A plugin can describe its Studio integration in the dependency's manifest.

```toml
[package.metadata.xrack]
module = "example.orbit"
api = 1
panel = "panel.xr"
panel-assets = ["catalog.toml", "en-US.ftl", "zh-CN.ftl"]
```

Studio examines direct normal dependencies for the selected platform. The optional [panel](../templates/cargo-game/panel.xr) exports an embeddable `PluginPanel` with writable `module-id: string`, `version: string` and `active: bool` inputs. Its optional zero-argument `refresh` signal requests a new inventory. The panel is an interpreted `.xr` component in Studio. The game never loads an editor library. A declaration alone cannot install a Rust system. The manager checks the running host's module catalog.

## Change dependencies and reload

```sh
"$studio" cargo search xrack --limit 10
"$studio" cargo add "$game" --trust --dependency example-crate@1.0.0
"$studio" cargo update "$game" --trust --dependency example-crate
"$studio" cargo remove "$game" --trust --dependency example-crate
```

Replace the sample crate with the dependency you intend to use. Search uses the configured Cargo registry and can return ordinary libraries. For a path or Git dependency use normal Cargo manifest syntax. Removal uses the manifest key, including any rename. Update uses the actual package name. Remove Rust references and authored scene data before removing a module. Studio does not rewrite your Rust code. The manager asks for confirmation and `--locked` disables changes.

`--watch` monitors local Rust, XRack, WGSL, Fluent and Cargo sources. After a stable edit one worker builds a new player. Pause the game and finish outstanding edits to accept it. A candidate must open the current draft and accept the previous host's checkpoint. Studio checks the game ID, ordered modules, component and resource versions, world handles and simulation clock. When the schemas match it compares serialized state digests before switching. A failed compile or rejected checkpoint keeps the original player available. A source change during a build triggers another pass.

Use `Registry::register_migrating` to upgrade earlier reflected records and `ModuleResources::register_migrating` for persistent resources. Keep module IDs and versions stable for a compatible upgrade. Return an error for unsupported data. Changes to the ordered module list or fixed step require restarting the game. [Migration tests](../crates/xrack-game/src/studio/tests_host.rs) show a field rename and independent simulation worlds.

## Replay, compare and profile players

```sh
outdir="$(mktemp -d)"
"$studio" cargo lab "$game" --trust --players 2 --ticks 60 --transport staged \
  --watch-component Orbit --trace "$outdir/frames.jsonl"
```

Create `outdir` first. A trace destination must be new. Use `--input` to supply a Studio trial recording, and `--delay 2` to deliver its events two fixed ticks later. Choose enough steps for every delayed input. All peers receive the same input timeline. Studio submits each step to all hosts, checks their clocks and compares full registered state at every tick. A divergence names the first mismatching peer and tick. This is deterministic replication testing. A game that needs different commands for each seat should supply its own network routing.

Trace rows include events, observed signals, the first inspector page for up to 32 matching live instances per host and a checkpoint digest. Batch time starts before the first command and ends on receipt of the last frame. This includes IPC and rendering and excludes the subsequent watch and checkpoint calls. The reported percentiles include startup. They are not display FPS.

To inspect a remote development build, configure an SSH alias and verify its host key in advance. Use `--ssh-host lab --remote-player /opt/demo/orbit`. Only explicit CLI arguments choose the remote host and binary. The last player runs over SSH with PNG frames. With one player this inspects only the remote game. Executing a matching trusted game remotely sends scene data and trial input to that host. SSH authentication is noninteractive. The executable must already be installed with Studio support.

### Exercise UDP lockstep

```sh
"$studio" cargo lab "$game" --trust --udp --players 2 --ticks 60 \
    --seat-input east.json --seat-input west.json --delay 2 --drop-every 3 \
    --watch-component Orbit --trace "$outdir/udp.jsonl"
```

Each file uses the trial batch schema and must span the requested ticks. Each player process sends its own local events over a loopback UDP socket. The room accepts one set per source address and tick, orders inputs by seat and sends the resulting frame over UDP to all players. A separate reliable pipe coordinates stepping. The game receives both `xrack_game::studio::net::SeatInput` and normal input events. Read one of these with an ECS event reader. With only `--input`, seat zero receives the recording. `--drop-every` discards every Nth initial input datagram. Unacknowledged batches stop the run after the retry budget. Traces separate network time from rendering and list per-seat input.

This is a local multi-process test. It does not simulate an internet-facing match server. SSH comparison mode and UDP are mutually exclusive. Use `--local-player PATH` to reuse a trusted matching executable.

### Verify graphics sharing

On Windows or Linux, use `--transport vulkan` with Vulkan 1.1 or newer drivers supporting dedicated external RGBA8 image allocations. Force the Vulkan backend on both processes when testing. Native sharing is opt-in. Automatic selection continues to use staged RGBA on these platforms. Build the starter with `--features studio` and run the following from this checkout.

```sh
python3 tools/release/verify_cargo_viewport.py --studio "$studio" \
  --world "$game/world" --player "$game/target/debug/orbit" --native vulkan
```

Pass `--native metal` on Apple silicon. Adjust the player path for your Cargo target directory or Windows suffix. The test requires matching pixels across the central 640 by 420 region at two ticks and rejects static images or fallback transports.

## Export a player

The starter declares `external-ui = "ui/orbit.xr"` under
`[package.metadata.xrack]`. This allows [Studio to reuse the Cargo player](native-game-assets.md#reuse-a-player-after-a-view-edit)
when only art changes. Use the same entry as `build.rs` and update both
when renaming the view. Studio checks generated Rust before handing the new
archive to a player. The starter also assigns a separate, feature-gated
`studio-bin` for validation so a desktop bundle can reuse the regular
player and validator on Windows. Ordinary Cargo commands keep their own
input tracking.

Choose a new destination for each export. Desktop packaging checks each level using a temporary connected build, then builds the normal player without enabling `studio`. Keep the executable beside `content.xrgame`. The generated desktop starter [cooks its view assets separately](native-game-assets.md#build-a-desktop-game-with-cargo). Include `xrack-player.xrassets` and `content/xrack_ui.xra` in the installation. Run the player with `--verify-assets` from outside the source tree to check every view resource. The Cargo input list and build directories stay on the developer machine. A custom game must load the adjacent content directory as the [standard launcher](../crates/xrack/src/engine/launch.rs) does.

```sh
out="$(mktemp -d)"
"$studio" cargo bundle "$game" --trust --output "$out/desktop" --release
"$studio" cargo export "$game" --trust --platform web --output "$out/web" --release
"$studio" cargo export "$game" --trust --platform ios-simulator --output "$out/sim"
```

The starter exports [separate project and view archives](native-game-assets.md#web-and-mobile-storage) on Web and mobile. Keep `content/world.xra` and `content/xrack_ui.xra` beside the Web player or in the platform package. Studio reads the selected package's build output, then collects declared levels and asset inputs. After startup, call `embedded_level(Some("reverse"))` to load another scene or `embedded_asset("tower")` to retrieve a resource. `None` follows the manifest entry. These names remain available to existing game code.

Supply a Rust library target and install the corresponding Rust target for the platform. Web export needs a matching `wasm-bindgen` CLI, `start(canvas)` and a WebGPU-capable browser on localhost or HTTPS. Run [the browser check](../tests/web/cargo_game.cjs) with Playwright available. The Apple silicon simulator export links `Game.app` using Xcode and the native platform sources. Use `xcrun simctl install booted "$out/sim/Game.app"` and `xcrun simctl launch booted org.xrack.local.orbit`. Device iOS export links an unsigned Game.app and includes the game static library. Provision and sign the app with the intended bundle identifier before installing it. Android export provides a shared library for a configured Cargo cross-linker. Native mobile libraries require the platform host and deployment configuration. These commands do not sign a store release.


### Fonts for a browser game

A browser cannot rely on the desktop's system fallback fonts. List up to
eight TTF or OTF files in fallback order. Include the applicable license
for each file. For example, add the following array under the existing
`package.metadata.xrack` section of the game's Cargo manifest.

```toml
[package.metadata.xrack]
content = "world"
web-fonts = [
    { file = "fonts/primary.ttf", license = "fonts/primary-license.txt" },
    { file = "fonts/symbols.otf", license = "fonts/symbols-license.txt" },
]
```

Keep these files inside the game package. Studio streams each font into
`content/world.xra` during Web export and places its notice in
`licenses/fonts/`. The font order is independent of the platform's locale.
The starter loads the declared faces through `GameFiles::web_fonts`
before mounting a canvas. With no configured faces it uses the starter's
Latin fallback. A custom game can pass the returned list as the `fonts`
field of `xrack::web::Options`. Verify non-Latin labels, punctuation and
symbols on a browser without the project's system fonts.

Use `python3 tools/release/test_cargo_game.py --export-platform web` with
the matching WebAssembly toolchain and Playwright to test the external
asset path, including a missing archive. Multiple `--export-platform`
arguments also check other installed platform toolchains.

### Android packaging from the checkout

Install the Rust `aarch64-linux-android` target. The packaging helper uses Bazel's pinned Android toolchain, the native Kotlin activity and the selected Cargo game. It selects the Windows host profile on Windows and reads the compiler and linker paths from the toolchain graph. Run it from the checkout.

```sh
python3 bindings/sdk/android/package_game.py "$game" --trust --studio "$studio" \
  --application-id org.example.orbit --output "$out/Orbit.apk"
```

Use a new `.aab` output to build an unsigned app bundle. The current wrapper targets arm64-v8a, sets a default app version and builds an APK with development signing. `--release` selects Cargo's release profile. Configure distribution identity, version and production signing separately.

### Verify an exported game on hardware

Run an inventory and package preflight before installing. The JSON includes the artifact fingerprint and connected hardware. An unsigned iOS device build can be inspected, but installation requires signing and a provisioning profile. The runner excludes simulators and emulators.

```sh
bazel run //bazel:verify_game_device -- --package "$out/Orbit.apk" --report "$out/android-check.json"
bazel run //bazel:verify_game_device -- --package "$out/Game.app" --report "$out/ios-check.json"
```

Use a fresh report path. Only `--install --device ID` authorizes installation or update and launch. Use the ID from the inventory and optionally choose `--observe SECONDS`. Android requires the matching XRack first-frame marker and a stable process. It supports `--screenshot NEW.png`. iOS verifies that the launched process remains alive and reports no frame measurement. A preflight-only report always has `verified: false`.

## Verify a consumer

Build Studio and the matching compiler as above. With a GPU available, run `python3 tools/release/test_cargo_game.py` from the checkout. It creates a temporary external Cargo project, tests a moved asset, replaces a view texture while checking that the player remains identical, validates all declared levels, exercises the connected GPU viewport and checkpoint transfer, then moves the project away and runs the packaged player from another directory.

## Ship a set of native game plugins

Publish plugin code as a Cargo library implementing `GameModule`. The host
chooses its dependencies at build time. A `PluginBundle` is a portable JSON
selection of exact module IDs and integer schema versions. It never loads
a library, fetches a package or runs a path supplied by a project.

```rust
use xrack::game::{Game, PluginBundle, PluginCatalog, scenes::ModuleRequirement};

let mut catalog = PluginCatalog::default();
catalog.register::<Inventory>(vec![])?;
catalog.register::<Trading>(vec![ModuleRequirement {
    id: "shop.inventory".into(), version: 1,
}])?;
let selection = catalog.resolve(&["shop.trading"])?;
selection.write(std::path::Path::new("shop.modules.json"))?;

// At the receiving host, register the same trusted modules first.
let lock = PluginBundle::read(std::path::Path::new("shop.modules.json"))?;
let game = catalog.install(Game::new("market")?, &lock)?;
```

Dependencies install before users, once even for diamonds. A missing or
duplicate module, a cycle, a version difference or an edited installation
order fails validation before factory installation. The writer creates a
new file. The reader rejects symlinks and files above 64 KiB. Use an
ordinary Cargo lockfile alongside the selection to pin source versions.
See the generated Orbit project for a single-module example.

### Review an extension upgrade

The [standalone example](../examples/game-plugin/README.md) packages two
independent libraries. Its third crate consumes both. Declare required
module IDs and exact schemas with `GameModule::REQUIRES`. The catalog
resolves them automatically, and direct hosts must install them in order.
List the same requirements in `package.metadata.xrack.requires` for
offline inspection. Use `tools/release/game_plugins.py` to pack, verify
and unpack a set of standard Cargo archives.
`GameModule::HOST_API` is an inclusive range for the native registration
contract. `GameModule::VERSION` covers the module schema. Cargo versions
select the compiled code. These numbers are independent of the Studio
authoring protocol.

Call `catalog.review_upgrade(&old_lock)` to resolve the same roots against
the trusted factories currently registered. Inspect `changes` and
`order_changed` before writing the proposed bundle to a new location.
Regular installation continues to require an exact lock. This explicit
step does not migrate saved game data or download code.

## Bind an ECS field to a screen

Implement this optional method on `GameScreen` to connect a field to an
ordinary generated input property, for example `in property <int> hp: 0;`.

```rust
fn bind_fields(fields: &mut xrack::game::FieldBindings<Self>) {
    fields.first(|health: &Health| health.current,
                 |ui, hp| ui.set_hp(hp.unwrap_or_default()));
}
```

For team scores, timers and other singletons, use
`fields.resource(|s: &Team| s.score, |ui, score| ui.set_score(score.unwrap_or_default()))`.
The projection reads the resource only when its revision changes. A change
to another field leaves the UI setter alone. Removing the resource delivers
`None` when the binding previously had a value.

Use `fields.bind(|game| game.layer.entity(42), read, write)` to follow
a stable map key. Bindings run after the screen's ordinary `present`
method, initially and after each presentation update. Avoid assigning
the same property from both places. An unchanged row skips projection.
A changed row only invokes a setter when its selected value differs.
Disappearance produces `None`. Replacing a world or reusing a slot
rechecks the entity generation. Keep simulation data on the world side
and UI setters on the owner thread.
