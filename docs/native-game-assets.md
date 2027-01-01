# Native game assets and iteration builds

Use `external_assets = True` for a native AOT game. The executable contains
Rust behavior and the expected resource interface. By default it also
contains logical keys. Modular games can put those in an external value
table as described below. Geometry,
animation, texture bytes, imported material parameters, images, fonts, locale
catalogs and authored shader files live in runtime archives. The normal
embedded AOT and live interpreter modes remain available.

Native archives use `.xra` format 2. Mesh material records include an
optional optical profile with skin and strand parameters. Rebuild all
archive shards with the player when changing the format. Loading a shard
with a different version reports an unsupported native asset version.
The adjacent `.xrassets` file describes the inventory separately.

## Define the build

```python
load("@rules_rust//rust:defs.bzl", "rust_binary")
load("@xrack//bazel:xrack.bzl", "xr_ui_library")
load("@xrack//bazel:game_bundle.bzl", "xr_game_bundle", "xr_player_assets")

xr_ui_library(
    name = "view",
    src = "ui/main.xr",
    component = "Main",
    sources = ["ui/menu.xr"],
    assets = ["ui/title.png", "ui/material.wgsl"],
    external_assets = True,
    mesh_assets = ["ui/hero.glb", "ui/level.glb"],
    mesh_shards = True,
    texture_assets = ["ui/wall.png"],
    aot_units = {"menu": ("ui/menu.xr", [])},
    aot_runtime_values = True,
)

xr_player_assets(
    name = "play_assets",
    player = "play",
    packs = [":view_assets"],
)

rust_binary(
    name = "play",
    srcs = ["main.rs"],
    edition = "2024",
    data = [":play_assets"],
    deps = [":view"],
)
```

Declare self-contained GLBs in `mesh_assets` with `mesh_shards` enabled.
Declare standalone authored 3D PNG textures in `texture_assets`. The UI
action receives their names. Independent actions resolve the complete
paths against their own declared inputs. Give the standalone inputs unique
basenames within each group. A second URL for one file can identify a
different import request.

Bazel also separates **import requests**. The compiler emits one small
build-only JSON plan for each declared standalone GLB and 3D PNG. Each
cook action reads its own plan and input. An added texture reference changes
that plan and the scene inventory, while requests for other models remain
byte-identical. Removing the last reference emits an empty plan and an empty
archive, so an old copy cannot survive under the same name. The compiler
still emits the complete `.rs.meshes.json` plan for diagnostics. Keep the
plans outside the installation. Grouped mesh imports retain their common
plan and the entire declared dependency set.

Leave `mesh_shards` off to cook the complete mesh closure together, for
example glTF files with separate buffers and images. Put their dependencies
in `mesh_assets`. Keep ordinary 2D images, files used in both 2D and 3D,
cubemap faces, material programs, effects and localization in `assets`
for compile-time checks. A change there can rerun the view generator.
If the resulting Rust source is unchanged, Bazel can reuse compiled code.

For a single-crate game, omit `component`, `aot_units` and
`aot_runtime_values`. For a custom root that implements an external Rust
trait such as `GameScreen`, keep the implementation and generated root type
in the same crate. Include only the generated root `.rs` in `compile_data`
and link the generated shared and child crates. Keep all `.xra` files in
runtime data. A separate native library can own window startup, callbacks
and save adapters.

### Script values and global objects

With modular AOT, globals live in the shared crate. Each root owns a lazy
registry. A global keeps a weak reference to it internally. Child components
share the registry and independently created roots have independent state.
Assign imported files with concrete child views to compilation units.
Files containing only records or globals need no unit.

Enable `aot_runtime_values` to store scalar and text literal tables, resource
keys and the contents of `@text-file` in `view.values.xra`. Each occurrence
gets its own slot even when multiple expressions use the same name.
The loader checks the number of words and strings in
every bank. Keep the table and executable from the same release. A numeric
tuning change can then leave every Rust file and the executable unchanged.
Adding a property, expression or control can change the generated code
and table layout. The linked operators, read order, callbacks and signal
routing continue to come from the compiler. When using optional panel
factories, install their mounts before constructing a component.

The following edits have different build costs. Keep the source declarations
and build configuration fixed when comparing them.

| Edit | Expected invalidation |
| --- | --- |
| Change material parameters in an existing standalone GLB | Cook that GLB. Reuse the generated code and player. |
| Switch a texture binding between two keys that both remain in use | Update the values archive. The compiler can reuse the same slots and interface. |
| Remove the last use of a declared texture in a registered view | Update the import plan, archive, inventory and value table. Refresh the mount crate and relink the player when its expected interface changes. |
| Add a binding or change an operator | Rebuild the affected Rust unit. A change to a public contract may also rebuild consumers. |

With a warm compiler session, switching between runtime and linked values
invalidates cached component fragments. This keeps the two ways of looking
up resource keys separate. Restart the player after changing a table.
An open pack keeps its previously decoded data for the process lifetime.

If a private change in a UI unit also recompiles the root and host, try
the compiler's [panel factories](development.md#isolate-native-panel-implementations).
For the example above, add `aot_panels = ["menu"]`, give the final
executable a direct dependency on `:view_mounts` and call
`view_mounts::install().map_err(std::io::Error::other)?;` before constructing
any view. A custom root keeps its dependency on `:view_shared` and each
direct unit that does not use a factory. The same registration is required
for replay, profiling, test and headless entry points. Use a process-wide
`std::sync::Once` when multiple tests share a runner.

When both panel factories and runtime values are enabled, call
`<name>_mounts::install()` before opening the archive, checking assets or
creating a view. The launcher registers the expected interface identifier
and literal bank sizes together. The loader still verifies both against
the actual data. An early open reports the missing registration. Calling
`install()` and then retrying the open is supported. Installing twice in
one process returns an error. The generated mount target has a direct
dependency on the shared crate. The unit manifest lists that dependency for
other build systems.

A private panel change can then rebuild the unit, registration table and
launcher while reusing the compiled root. Public interface edits still
affect dependents. Moving a component between units can change the literal
table. Ship the matching table and measure build time, binary size and
interaction latency with your own panel sizes.

## Build a desktop game with Cargo

The [Cargo game starter](cargo-game.md) uses the same native reader. For an
existing desktop game with a matching compiler and runtime, select external
assets explicitly in `build.rs`.

```rust
fn main() -> std::io::Result<()> {
    let _archive = xrack_build::compile_external_assets("ui/main.xr")?;
    Ok(())
}
```

Keep `xrack::include_modules!()` in the application. Call `xrack_assets()?`
before opening a window. Cargo writes `xrack_ui.rs`, `xrack_ui.xra` and a
build-only input list to the package's private output directory. The
input list identifies imports and may contain absolute development paths.
Ship only `xrack_ui.xra` with the player. The original world and optional
media have their own distribution rules.

For development, `cargo run` and `cargo test` can find the archive through
the build script's environment. Studio pairs the executable with the
matching package's archive. It takes an independent snapshot for a
watched player and keeps the previous snapshot until a handoff succeeds.
[Cargo JSON build messages](https://doc.rust-lang.org/cargo/reference/external-tools.html#build-script)
provide the package ID and output directory when writing a custom exporter.
Copy the matching file into the installed layout before running elsewhere.

Cargo tracks the complete input list and can recompile a game crate after
an asset edit. For independent per-model and per-texture actions and
separate script compilation units, use the Bazel rules above.

### Reuse a player after a view edit

Studio can group validation and export around one newly cooked UI. The
generated game opts in through its package manifest.

```toml
[package.metadata.xrack]
content = "world"
external-ui = "ui/orbit.xr"
```

Use the exact package-relative entry passed to
`xrack_build::compile_external_assets` in `build.rs`. Select a matching
`xrackc` with `XRACKC` or install it next to Studio. This mode suits games
whose exported UI can be compiled directly from the package directory. If
a custom build script generates imports or uses target-specific UI inputs,
keep the standard Cargo workflow unless the same inputs are available to
Studio. A compiler available only inside the build script uses that workflow.

Studio prepares the view in a private directory for opening, checking,
watching, bundling and platform exports. It passes Cargo a cache key for
the generated Rust. A compatible build helper keeps watching source files
and lets Studio refresh selected view assets such as textures, shaders,
fonts and models. For each compiled player, Studio compares every byte of
the candidate Rust source with the one in that package's Cargo output.
A missing or different source stops the operation. Only the private copy
of the newly cooked archive goes into the export or next watched player.
An updated key alone never establishes compatibility.

Replacing a texture can reuse both the validation executable and the
player. Studio still cooks the view, validates the project and stages its
files. The first build, a code change or a switch between Studio and plain
Cargo can run the build script and compiler again. Plain `cargo build`
watches all of the compiler's inputs. Keep the direct Cargo build for
projects that need their own asset discovery and build script behavior.

For separate editor and release binaries, declare a second Cargo
`[[bin]]` target gated by the `studio` feature. Use the same shared
game entry point in each launcher. Choose the player's package name for
`default-run` to keep `cargo run` working. In this example the normal
binary is `orbit` in `src/main.rs`.

```toml
[package]
# Keep the rest of the package fields, including name and version.
default-run = "orbit"

[[bin]]
name = "orbit-studio"
path = "src/studio.rs"
required-features = ["studio"]

[package.metadata.xrack]
content = "world"
external-ui = "ui/orbit.xr"
studio-bin = "orbit-studio"
```

The starter gives both launchers the same small `main` function.

```rust
fn main() -> std::io::Result<()> {
    project_game::desktop()
}
```

Studio selects the dedicated binary for local checks and editor sessions.
Packaging always selects the regular binary for distribution. This keeps
switching Cargo features from overwriting a single executable in the same
Windows build directory. Projects with one binary can omit `studio-bin`.

### Web and mobile storage

The starter uses the same external UI archive for Web, Android and iOS.
Studio also writes `world.xra` from the validated game manifest, named
levels, asset catalog and declared inputs. It leaves unlisted files in the
project. Each entry has its own byte range and integrity check. Both
archives stay outside the library and WebAssembly module. Keep the two
files together under `content/`. The desktop export continues to use the
`content.xrgame` directory for its world.

Mount the UI with `xrack_assets_from(source)` before creating components.
The first installation is shared by subsequent lookups. Load a new build in
a new process or by reloading the Web page. Use
[`GameFiles`](../crates/xrack/src/game_files.rs) for levels and logical
asset keys. The generated starter keeps its existing `embedded_level` and
`embedded_asset` functions for callers after startup.

- The browser fetches both archives on startup. It keeps the response
  blocks in JavaScript memory and transfers requested ranges into Rust.
  Budget for the full download and decoded content. Large movies and music
  belong in separately streamed media. The loader requires a successful
  HTTP response for both files. Configure [browser fallback fonts](cargo-game.md#fonts-for-a-browser-game)
  in the game manifest to ship them in the project archive.
- Android reads uncompressed entries directly from the application
  package using a file descriptor and offset. Compressed entries use a
  thread-local open for each read. The packaging helper checks the
  archive bytes in the APK or AAB against the export.
- iOS opens files inside `Game.app/content/`. The simulator export stages
  archives before signing the application.

Custom hosts that use embedded code generation keep their own resource
contract. Only a build script selecting external assets publishes the
asset directory in Cargo's package-specific build messages.

## Run and distribute

Call `view::xrack_assets()?` when opening the game to report missing or
incompatible archives before entering the window loop. The generated view
uses the same index for subsequent reads. `view::xrack_assets()?.verify()?`
checks every record and decoder. Use the latter for delivery tests or a
user-requested check. It can read several gigabytes.

Install all files from `:view_assets` beside the executable or in its
`content` directory. macOS application bundles may place them in
`Contents/Resources`. Bazel runfiles are supported for development. The
loader keeps open files for one immutable installation, decodes each
requested entry once, and shares it with other components. Resident memory
can grow as more assets are visited. Restart the player to load a new build.

The `xr_player_assets` rule emits `play.xrassets` beside the host for
Studio exports. Supply the binary's stem without the platform suffix. The
manifest names the complete file set. Use a single Bazel package for the
manifest, host and archives when exporting from Studio. Studio stages the
listed files with the renamed player and verifies the recorded ranges.
The game owns its other runtime dependencies, including audio and movies.

For a Windows [native release](game-media-release.md), map the same files
to fixed destinations. Declare `Game.exe`, `Game.xrassets` and a
`{"tree":"content","extensions":[".xra"]}` selector in the core group.

```python
xr_game_bundle(
    name = "release",
    recipe = "release.json",
    mapped = {
        ":play": "Game.exe",
        ":play_assets": "Game.xrassets",
        ":view_assets": "content/",
    },
    content_defined = True,
    tags = ["manual"],
)
```

The optional Windows [DLSS staging aspect](../crates/xrack-renderer-wgpu/native/ngx/README.md)
places native archives under `<target>.dlss/content` and stages each file
independently. Check the output from outside the source tree without Bazel
environment variables. Assets in the local `.xra` format are runtime data.
The `.xrc` files in a release bundle are the transfer containers. Verify
the release identity through the trusted distribution channel.

## Reproduce the checks

```sh
bazel test --compilation_mode=opt //tests:native_assets_test //crates/xrack-compiler/tests/modular:modular_test //tools:game_bundle_test
bazel build --compilation_mode=opt //game:play --profile=before.json.gz
# Change one declared standalone asset in a disposable working copy.
bazel build --compilation_mode=opt //game:play --profile=after.json.gz
```

Replace `//game:play` with the actual target. Use the same configuration,
toolchain and execution settings throughout. Inspect the executed Bazel
actions, archive checksums and executable checksum. Report elapsed time,
the critical path and the actual compiler or linker invocations separately.
Switching platforms, rebuilding the compiler or generating a complete release
can take much longer than the edit being measured. Restore the original
input and verify that the original files are reproduced.

The CLI accepts `--emit rust --rust-external-assets -o view.rs`. Link
`xrack_assets` and `xrack_runtime` and distribute `view.xra` with the
executable. For a full example see the [native fixture](../tests/scene3d/targets.bzl)
and [tests](../tests/scene3d/native_assets_test.rs).

## Headless project loading

A dedicated server can use `xrack-game` with the project reader from
`xrack-assets`. With Cargo, use `default-features = false` and
`features = ["project"]` on `xrack-assets`. The reader depends only on
Serde and serde_json. The matching Bazel libraries are
`//crates/xrack-game:xrack_game_runtime` and
`//crates/xrack-assets:project_reader`.

```rust
use std::{fs::File, io, path::Path};
use xrack_assets::project::{ProjectArchive, Source};
use xrack_game::{Game, map::WorldMap, project::Manifest};

fn read_level(game: &Game, archive: &Path, id: Option<&str>) -> io::Result<WorldMap> {
    let archive = ProjectArchive::open(Source::file(File::open(archive)?)?)?;
    let catalog = Manifest::read_from(|name, limit| archive.file(name, limit))?;
    game.load_from(&catalog, id, |name, limit| archive.file(name, limit))
}
```

Reuse the open archive and catalog for later requests. A file is checked
against the requested size limit before its first read. Decoded file bytes
remain available for the lifetime of the archive. A server can use
`BundleReader::open(release, installed_base)` and its `read(name, limit)`
method for a release directory. A missing payload can come from the
installed base only when the target index lists it and its contents match.
Use a trusted release source. The reader checks transfer integrity.

For a local project directory call `game.load(root, id)`. Use this path for
streamed scenery and foliage sidecars. In an application with the `game`
feature, `GameFiles::map` and `GameFiles::cooked_map` return a map without
opening a window. The native loader checks the game, schema, requested
level and required extensions before fetching the scene. A linked Studio
workspace needs its script and asset host.

The [Ironwood simulator](../examples/ironwood/simulate_core.rs) exercises
each source with the same input protocol and battle rules.
