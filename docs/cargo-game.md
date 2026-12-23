# Cargo games and Studio

The game owns its executable, assets, Rust modules and scene files. Studio builds the selected binary with Cargo and connects to a child process. Both the standalone player and the connected player use the game's own XRack screen. A package can contribute ECS logic, a Studio panel, or both.

## Try an external game

For a development checkout build the two tools once. The registry packages currently published under 0.15.0 predate this workflow. Use the checkout as a Cargo patch until a release includes the new features.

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

## Use your own workspace

Select a game with `--package` and a binary with `--bin` when there is more than one choice. Studio reads the executable path from Cargo's JSON artifact messages, including for custom target directories. It requires a `studio` feature on the chosen package. The generated [manifest](../templates/cargo-game/Cargo.toml.in) has these sections.

```toml
[features]
studio = ["xrack/studio"]

[package.metadata.xrack]
content = "world"
```

Enable the `game` feature of `xrack` for normal builds. The content directory contains `game.json` and Tiled JSON levels. The manifest selects data only. It cannot select an executable. Use a version 1 WorldMap for the generic host. Game-specific workbenches and paired play require a custom host.

Implement [GameScreen](../crates/xrack-game/src/modules.rs) on the window. Its `present` method projects the current ECS state. Install a standalone game clock through `on_step`. The connected host advances the same world on Studio commands and renders the same component on the GPU. The host reports its fixed step from `Game::with_step` in nanoseconds. The default is 50 ms. On Apple silicon Studio uses shared Metal textures when both peers support them, with PNG as the portable fallback. Connected inputs arrive as ECS events. Wire game-specific controls explicitly. See the [entry point](../templates/cargo-game/lib.rs.in) and [view](../templates/cargo-game/orbit.xr).

## Edit scenes and Rust defaults

The starter has an authored `main` scene and a Rust-generated `reverse` scene. Use the top scene picker while paused. Each open scene retains its own selection, undo history and saved revision. Switching opens a fresh game process for the target and discards the previous simulation after a successful connection. Live edits never change the authored map.

1. Select **Scene** and pause. Choose **Place** and the `orbiter` archetype to create an object with its default components. Use **Add** or **Remove** under the viewport to edit a reflected component on the whole selection. Dependencies are checked before replacing the world.
2. Enter a unique name in the inspector and click **New prefab**. Use **Place** and select the named prefab to create a linked instance. Apply shared changes, reset overrides or detach from the inspector.
3. **Save** writes the active scene. **Save all** checks the disk revisions of every dirty scene before writing any. Each file uses atomic replacement. A later filesystem failure can leave earlier scenes saved. **Save a copy** keeps a separate snapshot and leaves the project dirty.
4. If a source was changed externally, review it first or save a separate copy. After two seconds of idle editing a recovery file is written beside the level. Run `xrack-studio cargo open PATH --trust --level main --recover` to reopen an unsaved draft with an unchanged baseline. Recovery does not overwrite the map.

A `GameModule::generate` declaration supplies stable keys and defaults. `Game::reconcile_scene` merges them with authored overrides on load. An incompatible same-field change reports the conflict before publishing a new world. Saving writes the reconciled data and generation baseline to the map. The Rust source stays under the developer's control. Use `Game::archetype("orbiter", &["Orbit"])` after registration for a reusable palette entry.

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

## Export a player

Choose a new destination for each export. Desktop packaging checks each level using a temporary connected build, then builds the normal player without enabling `studio`. Keep the executable beside `content.xrgame`. A custom game must load the adjacent content directory as the [standard launcher](../crates/xrack/src/engine/launch.rs) does.

```sh
out="$(mktemp -d)"
"$studio" cargo bundle "$game" --trust --output "$out/desktop" --release
"$studio" cargo export "$game" --trust --platform web --output "$out/web" --release
"$studio" cargo export "$game" --trust --platform ios-simulator --output "$out/sim"
```

The starter packages every declared level and all asset inputs for Web and mobile. Call `embedded_level(Some("reverse"))` to start a particular scene or `embedded_asset("tower")` to look up a resource. `None` follows the current manifest entry. Supply a Rust library target and install the corresponding Rust target for the platform. Web export needs a matching `wasm-bindgen` CLI, `start(canvas)` and a WebGPU-capable browser on localhost or HTTPS. Run [the browser check](../tests/web/cargo_game.cjs) with Playwright available. The Apple silicon simulator export links `Game.app` using Xcode and the native platform sources. Use `xcrun simctl install booted "$out/sim/Game.app"` and `xcrun simctl launch booted org.xrack.local.orbit`. Device iOS export provides the game static library. Android export provides a shared library for a configured Cargo cross-linker. Native mobile libraries require the platform host and deployment configuration. These commands do not sign a store release.


## Verify a consumer

Build Studio and the matching compiler as above. With a GPU available, run `python3 tools/release/test_cargo_game.py` from the checkout. It creates a temporary external Cargo project, tests a moved asset, validates embedded levels, exercises the connected GPU viewport and checkpoint transfer, then moves the project away and runs the packaged player from another directory.
