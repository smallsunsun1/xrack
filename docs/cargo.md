# Cargo integration

[Back to the project README](../README.md)

## Use XRack in a Cargo project

These instructions use XRack `0.13.0`. The `xrack` crate provides components, models, desktop hosting, layout, rendering, and resources. `xrack-build` compiles `.xr` at Cargo build time.

Create an application using Rust 1.99.1 or later.

```sh
cargo new --bin --edition 2024 hello-xrack
cd hello-xrack
mkdir ui
```

Add these sections to `Cargo.toml`. `xrack` is the only runtime dependency the example needs.

```toml
[dependencies]
xrack = "=0.13.0"

[build-dependencies]
xrack-build = "=0.13.0"
```

Save the interface as `ui/app.xr`.

```xr
export component App inherits Window {
    title <- "Hello XRack";
    width <- 320px;
    height <- 160px;
    in-out property <int> count: 0;

    VerticalLayout {
        padding <- 16px;
        spacing <- 12px;
        Label { text <- "Count: " + root.count; }
        increment := Button {
            text <- "Add one";
            clicked() => { root.count += 1; }
        }
    }
}
```

Compile the entry file in `build.rs`. The entry can import other `.xr` files.

```rust
fn main() -> std::io::Result<()> {
    xrack_build::compile("ui/app.xr")
}
```

Include the generated component in `src/main.rs` and open the native window.

```rust
xrack::include_modules!();

fn main() -> Result<(), String> {
    xrack::run(App::new())
}
```

Run `cargo run`. Click **Add one** to update the text bound to `count`. Rerun Cargo after editing the `.xr` file to see the changes.

The published `xrack-build` asks Cargo for the `xrackc-bin-*` package matching the build host. Bazel builds the compiler archive. Cargo downloads and verifies it, and the build script unpacks the executable into `OUT_DIR`. The compiler emits Cargo file-change directives for the entry, imports, and embedded assets. When cross-compiling, the compiler still runs on the build host.

The [Cargo example](../examples/cargo-consumer) uses the same entry point. Framework contributors can point `XRACKC` at a custom compiler of the same version, or verify the default integration from the repository root using staged host packages.

```sh
CARGO_BAZEL_ISOLATED=false python3 tools/release/package_xrackc.py
python3 tools/release/test_cargo_consumer.py .tools/dist aarch64-apple-darwin
```

Replace the last argument with the host triple from `rustc -vV`. The script builds the example in a separate temporary directory.

<a name="在-cargo-项目中使用图表和-canvas"></a>

### Use charts and Canvas in a Cargo project

Versions of `xrack-build` that bundle standard modules install version-matched `.xr` modules alongside the host compiler. Add the imports at the top of the entry file and compile it with `xrack_build::compile("ui/app.xr")`.

```xr
import { ChartPoint, ChartSeries, LineChart } from "xrack/ui/charts.xr";
import { Canvas, Canvas2D } from "xrack/ui/canvas.xr";
import { Bars3D, Scatter3D, Surface3D } from "xrack/ui/charts3d.xr";
```

The compiler resolves relative imports inside those modules and tracks every source file. With Cargo's `live-reload` feature, the running component resolves standard modules through the same compiler. If you select an external compiler with `XRACKC`, use its bundled modules or point `XRACK_IMPORT_PATH` at the matching modules. [Editor setup and module lookup](editor.md) · [Charts and Canvas](controls.md#canvas-and-charts)

| Feature | Import path |
| --- | --- |
| 2D tile characters, sprite animation, and game particles | `xrack/ui/game2d.xr` |
| 3D third-person camera collision avoidance and waypoint navigation | `xrack/ui/game3d.xr` |
| Fixed-step input recording and replay | `xrack/ui/replay.xr` |
| Orthographic minimap | `xrack/ui/minimap3d.xr` |
| glTF animation | `xrack/ui/animation3d.xr` |
| 3D dragging and marquee selection | `xrack/ui/drag3d.xr` |
| 3D transform handles and history | `xrack/ui/transform_gizmo3d.xr` |
| 3D surface measurement | `xrack/ui/measure3d.xr` |
| PDF preview | `xrack/ui/pdf.xr` |

With the published `0.13.0` version, you can copy the `.xr` files you need from the `xrack` crate's `ui/` directory into your app and import them by relative path. Run `cargo metadata --format-version 1` to find the crate's `manifest_path`.

### Preview PDFs in a Cargo project

A PDF host can use `xrack::pdf::PdfDocument` to parse a document and rasterize its pages, then pass the results to `PdfView`. [PDF preview](controls.md#pdf-preview)

### Load MLIR from Cargo

Enable the `interpreter` feature on `xrack` to load `.mlir` files generated with `xrackc --emit mlir` at runtime.

```toml
[dependencies]
xrack = { version = "<published-version>", features = ["interpreter"] }
```

```rust
use xrack::interpreter::load_mlir_file;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let program = load_mlir_file("counter.mlir")?;
    let ui = program.create("Counter")?;
    xrack::run(ui)?;
    Ok(())
}
```

Register `Fn` callbacks with `ui.on`. For a non-`pure` callback, use `ui.on_mut` to register an `FnMut` closure that modifies captured state.

Use `ui.get_snapshot("rows")` for a detached snapshot, like `get_rows()` in generated Rust. Use `record_model` or `string_model` to work with the shared model when updating rows in place or preserving row identities.

The published packages select Bazel-built MLIR static libraries for the target platform. Building an app requires Rust and the platform's ordinary linking tools. Resolve resource paths relative to the `.mlir` file. Verify release artifacts with `python3 tools/release/test_cargo_consumer.py .tools/dist <host-triple> --interpreter`.

### Play local video and HLS

With XRack's `media` feature enabled, `xrack::run` and `xrack::run_desktop` register the `MediaPlayer` and `SoundEffect` backend. You can also enable `interpreter`. Cargo selects a target-specific `xrack-media-bin-*` package containing the media libraries built by Bazel. The application build requires neither a system FFmpeg installation nor Bazel.

```toml
[dependencies]
xrack = { version = "=0.13.0", features = ["media"] }
```

The media libraries are shipped with the app executable. Supported targets are macOS arm64, Linux GNU arm64 and x64, and Windows MSVC arm64 and x64. Custom hosts register the backend by calling `xrack::install_media()`. To use a different media library, point `XRACK_MEDIA_LIBRARY` at the absolute path to a compatible library. Release assets include the corresponding FFmpeg source and build configuration. [MediaPlayer usage](controls.md#mediaplayer)

Use `MediaPlayer { source: "https://example.org/live.m3u8"; autoplay: true; }` to play an HLS stream. Run `python3 tools/release/test_cargo_consumer.py <host-triple> --media --published` to test an external Cargo project against crates.io. The test serves a local stream using small HLS segments from this repository.
