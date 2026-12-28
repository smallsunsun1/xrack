# XRack

[Project website](https://smallsunsun1.github.io/xrack/) · [Control and language reference](https://smallsunsun1.github.io/xrack/reference.html)

Build native applications in Rust or write a declarative `.xr` interface for Rust, Python, C++, Kotlin or Swift. Both UI paths use the same reactive runtime, layout and wgpu renderer. The `.xr` compiler lowers to MLIR for live interpretation and ahead-of-time Rust generation.

[Release notes](docs/release.md) · [Upgrade from 0.15](docs/migration/0.15-to-0.16.md) · [Release checklist](docs/release.md#check-a-candidate-before-tagging) · [Architecture](docs/architecture.md)

## Try XRack 0.16.0

Use Bazel to run examples directly from this checkout. The pinned Cargo and SDK examples require the matching packages in their registries.

| Try it from the repository root | What to look for |
| --- | --- |
| `bazel run //examples/table:records` | Edit inventory records and try [frozen columns](docs/models.md#tables). |
| `bazel run //examples/code-editor:code-editor` | Try text selection and IME composition in a [native Rust control](docs/custom-items.md). |
| `bazel run --config=fast-ui //examples/emberwatch:play` | [Emberwatch](examples/emberwatch/README.md) combines 3D combat, save files and replay. |
| `bazel run //:studio` | Create a scene, inspect live entities and test a project in [XRack Studio](crates/xrack-game-editor/README.md). |

For larger interfaces, see [modular AOT and incremental builds](docs/development.md#modular-aot-for-a-single-root). For 3D work, see [GPU world streaming](docs/gpu-world.md), the [render graph and shader dialects](mlir/README.md) and [experimental ray tracing](docs/ray-tracing.md).

## Choose a starting point

Use the [shared project templates](templates/) from the CLI, VS Code or Studio. Run `bazel run //:xrack -- templates` to list the available starters.

| Goal | Start here |
| --- | --- |
| Build a window entirely in Rust | [Pure Rust starter](https://smallsunsun1.github.io/xrack/starters/xrack-native-starter.zip) and [reactive bindings](docs/cargo.md#bind-a-property) |
| Preview a declarative UI in VS Code | [Editor setup](docs/editor.md) and [Cargo build](#add-xrack-to-a-cargo-project) |
| Check a project, inspect Live UI or run approved tests from an AI client | [XRack DevTools CLI and MCP server](docs/devtools.md) |
| Run Rust and compiled .xr views in a browser | [WebAssembly playground](examples/web/README.md) with WebGPU and WebGL 2 (experimental) |
| Add UI to an existing host | [Python](bindings/python/README.md), [C++20](bindings/cpp/README.md) or [Android and iOS](docs/mobile-sdk.md) |
| Simulate a game without opening a window | [Rust ECS](docs/ecs.md) and [Ironwood simulation](examples/ironwood/headless.rs) |
| Edit levels and inspect the running game | [Game editor](examples/game-editor/README.md) and [map authoring](docs/game-development.md) |

## What you can build

- **Desktop applications.** Compose forms, charts, Canvas, and virtualized tables in a native window. Use the desktop host for multiple windows, native dialogs, and background work that updates the UI on its owning thread. [Desktop guide](docs/desktop.md) · [Models and virtualization](docs/models.md)
- **Interactive 3D tools.** Put `SceneView3D` next to ordinary controls and bind cameras, lights, models, and materials in `.xr`. Load glTF scenes, pick objects, edit transforms, or build custom WGSL materials and render captures. [3D guide](docs/scene3d.md)
- **2D and 3D games.** Use fixed-step updates, game actions, tile-based movement, and a 2D camera. Beacon Relay displays one game state in both a tile map and a 3D scene. [Beacon Relay source](examples/beacon-relay/relay.xr) · [Ironwood, a real-time strategy demo](examples/ironwood/README.md) · [Rust ECS guide](docs/ecs.md) · [Editable maps and game development](docs/game-development.md)
- **Mobile applications.** Build an Android or iOS app from the same Rust and `.xr` sources, or embed an XRack view in an existing Android or iOS project with the mobile SDK. [Mobile app guide](docs/mobile.md) · [Mobile SDK guide](docs/mobile-sdk.md)

## Get started

[Download a Rust or Python starter](https://smallsunsun1.github.io/xrack/#start) to open a native window from a standalone project. The Rust + .xr and Python starters use the same `.xr` interface and connect its button callback to the host language.

In VS Code, install the [XRack extension](https://marketplace.visualstudio.com/items?itemName=SunJiahe.xrack), open an `.xr` file, and run **XRack: Open Live Preview**. The preview follows the current editor buffer.

Run **XRack: Create 2D/3D Game Project…** to start with Switchyard, a playable puzzle with editable `.xrstage` levels, a native Cargo build and a scripted playthrough. [Game starter workflow](docs/editor.md#start-a-2d3d-game-project)

### Write the entire app in Rust

[Build a Rust view](docs/cargo.md#write-a-native-view-entirely-in-rust) with typed widgets, local state and event handlers. Try the [Phase Lock game](examples/rust-native/src/lib.rs) with `bazel run //examples/rust-native:play`. Its Cargo project depends directly on the local runtime and needs no `.xr` files.

With just `xrack` as a dependency you can put the following code in `src/main.rs`.

```rust
use xrack::ui::{Button, State, Window, app, px};

fn main() -> Result<(), String> {
    let count = State::new(0);
    app(move || Window::new().width(px(240)).height(px(80)).child(
        Button::new()
            .text(count.map(|n| format!("Count {n}")))
            .on_clicked(count.action(|n| *n += 1))
    )).run()
}
```

Use `.text(&title)` for one-way input and `.link_text(&title)` on an editor to write changes back. The [flight dashboard](examples/rust-widgets/src/lib.rs) combines these native controls with selected SDK widgets.

### Add XRack to a Cargo project

Add matching versions of the runtime and build helper to `Cargo.toml`.

```toml
[dependencies]
xrack = "=0.16.0"

[build-dependencies]
xrack-build = "=0.16.0"
```

Put your interface in `ui/counter.xr` and compile it from `build.rs`.

```rust
fn main() -> std::io::Result<()> {
    xrack_build::compile("ui/counter.xr")
}
```

Use `xrack::include_modules!()` in your Rust module to bring the generated types into scope. With an exported `Counter` component, start the app with `xrack::run(Counter::new())`. Cargo obtains the prebuilt compiler for supported hosts. Enable the `interpreter` feature to load compiled MLIR at runtime. [Starter project](https://smallsunsun1.github.io/xrack/#start) · [Cargo integration guide](docs/cargo.md)

### Build from source

To build XRack and its in-repository examples, install Bazel 9.2.0 or Bazelisk and JDK 17 or later. Bazel builds the pinned LLVM/MLIR toolchain.

```sh
git clone https://github.com/smallsunsun1/xrack.git
cd xrack
bazel run //examples/counter:counter
```

`bazel run //examples/counter:counter_headless` exercises the counter without a window. Run `bazel test --build_tests_only //...` for the standard repository tests and their dependencies. Use `bazel build --config=ui-sources //examples/...` for [UI generation without linking the examples](docs/development.md#controlling-example-build-outputs). [Build and test guide](docs/development.md)

## Host language bindings

| Host | Integration |
| --- | --- |
| Rust | Generate typed components with `xrack-build` or load compiled MLIR at runtime. [Cargo quickstart](#add-xrack-to-a-cargo-project) |
| JavaScript and TypeScript | [Generate typed JS bindings](bindings/web/README.md) and run on a [Chrome canvas or dedicated worker](examples/web/README.md). |
| Python | Load `.xr` with `xrack.load_file()`, handle callbacks with `asyncio`, or generate typed wrappers with `xrack.stubgen`. [Python bindings](bindings/python/README.md) |
| C++20 | Use the CMake SDK to compile `.xr` and generate typed C++ headers. [C++ SDK](bindings/cpp/README.md) |
| Android and iOS | Use the Android AAR from Gradle or the iOS XCFramework from Swift Package Manager. [Mobile SDK](docs/mobile-sdk.md) |

## Examples

| Example | What it demonstrates |
| --- | --- |
| [3D primitives](examples/puzzle3d/primitive_meshes.xr) | A 3D viewport and ordinary controls, with materials, lighting, and particles. |
| [Transform gizmo](examples/puzzle3d/gizmo3d.xr) | Interactive translation, rotation, and scaling in a 3D viewport. |
| [Render capture](examples/puzzle3d/capture_data_outputs.xr) | Named texture outputs that later passes can sample. |
| [Beacon Relay](examples/beacon-relay/relay.xr) | Camera following, tile collisions, and pathfinding with 2D and 3D views. |
| [Inspection Workbench](examples/inspection-workbench/README.md) | A virtualized 10,000-row table, record editing, and background project saves. |
| [Desktop Notes](examples/desktop-notes/README.md) | A note editor with native file dialogs, Cargo tests, and macOS app packaging. |
| [Native code editor](examples/code-editor/README.md) | Build a separate Rust widget package with typed records, IME composition, accessible text, named slots and a line-indexed document. |
| [Draft](examples/document-editor/README.md) | Edit rich text across paragraphs, find and replace, and import a [typed Rust control](docs/custom-items.md) from a separate Cargo package. |

## Documentation

[Browse all guides by task](docs/README.md).

| Topic | Contents |
| --- | --- |
| [Language reference](docs/language.md) | Syntax, properties, callbacks, built-in functions, and localization |
| [Controls and layout](docs/controls.md) | Layout, forms, images, and interaction |
| [3D scenes](docs/scene3d.md) | Viewports, materials, asset loading, physics, particles, and examples |
| [Models and virtual views](docs/models.md) | Scrolling, lists, trees, and tables |
| [Desktop and async](docs/desktop.md) | UI threads, multiple windows, and system integration |
| [VS Code and preview](docs/editor.md) | Language tooling, MLIR debugging, project configuration, and live preview |
| [Compiler and runtime architecture](docs/architecture.md) | Crate boundaries, MLIR lowering, and optimization |
| [Contributing](CONTRIBUTING.md) | First patch, framework generators and focused tests |
| [Build and verification](docs/development.md) | Toolchains, Bazel targets, caches, and tests |
| [Mobile development](docs/mobile.md) | Build Android and iOS apps, [run from VS Code](docs/mobile.md#run-on-a-device-and-update-on-save) and [reload UI in a running app](docs/mobile.md#live-ui-on-android-and-ios-simulator) |
| [Mobile SDK](docs/mobile-sdk.md) | Embed XRack in an Android Gradle or iOS Swift Package project |
| [Android emulator example](examples/android/README.md) | Build and install the touch-friendly to-do app as an ARM64 APK |
| [iOS simulator example](examples/ios/README.md) | Build and run the touch-friendly to-do app on an iOS simulator |
| [App UI testing](docs/testing/README.md) | Headless Cargo tests, interpreter and AOT [regression suites](tests/README.md) |
| [Performance measurements](docs/benchmarks/README.md) | [Frame profiling](docs/testing/profiling.md), GPU checks and [peer comparisons](benchmarks/README.md) |
| [Release and CI](docs/release.md) | Cargo packages, compiler archives, and the platform matrix |
| [Repository development conventions](AGENTS.md) | Backend parity and language-server updates |

XRack is licensed under either [MIT](LICENSE-MIT) or [Apache-2.0](LICENSE-APACHE).
