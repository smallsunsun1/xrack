# Native Rust controls

A Rust control owns its state, input handling and drawing. Use it directly in a Rust view or export a public interface for `.xr` callers. Both paths use the same `CustomItem` implementation. The examples here target the source checkout.

## Use a control without a UI compiler

Enable `features = ["derive"]` on `xrack`. Keep one UI-thread registration alive while using the control. The [Trace example](../examples/rust-native/examples/trace.rs) draws a graph from a private Rust type. Click the graph to change its color or choose **Switch samples** to build new geometry. Its package has no build script or UI compiler dependency.

```sh
cargo run --manifest-path examples/rust-native/Cargo.toml --example trace
bazel run --config=fast-ui //examples/rust-native:trace
```

For a type with a constructor, the application can mount it directly in a Rust view.

```rust
use xrack::ui::{self, Window, px};

let _registration = xrack::register_item(CodeEditor::new)?;
ui::app(|| Window::new().child(
    ui::item::<CodeEditor>().id("source").width(px(480)).height(px(300))
)).run()
```

The factory creates one instance per mounted element. Construct separate fields for independent controls. Keep a cloned handle to a field to update that particular instance from Rust. `T::DESCRIPTOR` lists the implementation key, accessible name, public properties, write modes and signal argument types. Reading it needs no file access. `T::DECLARATION` provides the equivalent declaration as a string. Only the optional build script below writes an interface file.

## Private Rust data and custom drawing

```rust
use xrack::{XRackItem, ui::Property};

#[derive(PartialEq)]
struct Samples(Vec<f32>);

#[derive(XRackItem)]
pub struct Trace {
    #[property(local, paint)]
    samples: Property<Samples>,
    #[property(in_out)]
    selected: Property<bool>,
}
```

Only `selected` is part of the public interface. A client can type-check `selected` without knowing the layout of `Samples`. A host still needs the registered Rust implementation to draw the curve. Exporting an unsupported struct as a public field produces a compile-time error.

| Field | Use |
| --- | --- |
| Untagged Rust field | Private cache, parser or undo history. Request a paint or layout update explicitly when needed. |
| `#[property(local)]` | Private reactive value that can affect size. Writes request layout. |
| `#[property(local, paint)]` | Private reactive value that only changes drawing. Writes retain layout and invalidate paint. |
| `#[property]` | Input from the owner. An event handler cannot write through this field. |
| `#[property(in_out)]` | A public value which can also be updated from Rust. |

Use `xrack::ui::Property<T>` (also exported as `xrack::ItemProperty<T>`) for reactive fields. It wraps the runtime's lower-level `xrack::Property` storage. `get()` clones a value. For a large buffer, `read(|value| ...)` borrows it during a call, and `shared()` retains the current immutable value across changes. A private value needs `PartialEq` for `set` and can have any owned Rust representation. An unchanged value keeps the same allocation. A public string still crosses the DSL boundary as an owned string.

A linked `set` outside input handling writes to the live mount on the UI thread. Check its boolean result. An unavailable, disabled or detached target cannot receive a changed value. During `event_mut`, repeated writes stage the final value, which is visible to the handler. Accepting commits the value before forwarding signals to the UI. Rejecting drops the staged writes. External Rust signal subscribers still run synchronously.

Implement `CustomItem::update_paint_node(&self, cx, node)` for drawing. The renderer provides local bounds, scale, enabled state and a retained command list. It can skip the callback when all inputs match. The [graph](../examples/rust-native/examples/trace.rs) checks size and sample identity, then calls `node.set_color` to keep prepared paths when only the color changed. A new data set rebuilds its indexed area, polyline and circles. The [word meter](../examples/document-editor/word-meter/src/lib.rs) uses the same hook from an imported component. For a GPU pass with custom shaders see [CustomRender](controls.md#customrender).

A plain `String`, `bool` or private Rust field has no change notifications. In a Rust-only control, call `cx.request_update(CustomItemUpdate::Paint)` after changing untracked drawing state in an event. Use `Layout` when measurement changes. In a declarative host, a public plain in-out field also participates in write-back on acceptance. Choose `Property<T>` if other Rust code needs a live handle.

To inspect the graph after the example sends two pointer clicks, run the following from the checkout root.

```sh
cargo run --manifest-path examples/rust-native/Cargo.toml --example trace -- --snapshot .tools/trace
```

The example writes `trace.png`, `tinted.png` and `samples.png`. The first click changes the area material, polyline and marker colors without replacing their geometry. The second click replaces the sample set from a normal Rust button.

## Draw indexed geometry

Use an indexed mesh when the control already knows its triangles. The [Trace area chart](../examples/rust-native/examples/trace.rs) shares two vertices between adjacent sample intervals. It keeps the grid behind the mesh and draws an antialiased line and markers on top. All coordinates are local logical pixels. The normal item transform, scale, opacity, clipping and paint order still apply.

```rust
use xrack::{Color, PaintGeometry, PaintGeometryError, PaintMaterial, PaintNode, PaintVertex};

fn add_panel(node: &mut PaintNode) -> Result<usize, PaintGeometryError> {
    let positions = vec![
        PaintVertex::new(0., 0.).with_uv(0., 0.),
        PaintVertex::new(80., 0.).with_uv(1., 0.),
        PaintVertex::new(0., 40.).with_uv(0., 1.),
        PaintVertex::new(80., 40.).with_uv(1., 1.),
    ];
    let geometry = PaintGeometry::new(positions, vec![0, 1, 2, 2, 1, 3])?;
    Ok(node.mesh(geometry, PaintMaterial::Gradient {
        start: Color(0x0a7869ff),
        end: Color(0x7148bfff),
    }))
}
```

Validate geometry once, ideally when data changes. `PaintGeometry::new` rejects empty or incomplete triangle lists, out-of-range indices, non-finite coordinates and packed geometry larger than 128 MiB. Indices are `u32` and both winding orders work. Cloning a geometry shares immutable storage. The painter can bind it at several placements, including different controls in one frame. Use `PaintVertex::with_color` for per-vertex straight RGBA. The shader interpolates premultiplied vertex colors and multiplies them by the material.

| Material | Result |
| --- | --- |
| `Solid(tint)` or a `Color` | Multiply by the tint. White preserves vertex colors. |
| `Gradient { start, end }` | Interpolate the endpoint colors using U clamped to 0–1. Use the vertex's normalized Y for a vertical gradient. |
| `Image { image, tint }` | Sample the first frame of an `ImageAsset` with normalized UVs clamped to the image and multiply by the tint. |

Keep the slot returned by `node.mesh`. On the next `update_paint_node`, `node.set_material(slot, material)` preserves the vertex and index buffers. `node.set_geometry(slot, geometry)` keeps the material and replaces the full geometry for that slot. Both return `false` for a missing or non-mesh slot. Calling `clear` invalidates all slot numbers. Use `set_color` to update a solid color or image tint. For gradient endpoints, use `set_material`. Mesh edges follow triangle rasterization. For smooth contours use an alpha fringe in the vertices or a separate stroke.

Geometry reuses the renderer's bounded subtree cache. An eviction, device change or mesh larger than the cache budget can cause another upload. `Renderer::paint_node_stats().mesh_builds` counts CPU packing. `Renderer::subtree_geometry_stats()` reports `mesh_draws`, `mesh_uploads` and `mesh_bytes` per renderer. These byte counts exclude per-draw transforms, uniforms and texture transfers. For an application-defined shader or GPU pass use [CustomRender](controls.md#customrender).

## Declare the public interface for DSL clients

For a package named `code-editor`, set a unique `links = "code_editor"` in `[package]`. Enable `features = ["derive"]` on `xrack` in `[dependencies]` and on `xrack-build` in `[build-dependencies]`. See the [example manifest](../examples/document-editor/word-meter/Cargo.toml) for paths. The example imports the procedural macro crate directly so the same source also builds with Bazel.

```rust
use xrack::{Length, Signal, XRackItem};

#[derive(XRackItem)]
pub struct CodeEditor {
    #[property(in_out)]
    text: String,
    #[property]
    language: String,
    #[property]
    font_size: Length,
    #[signal]
    cursor_changed: Signal<(i32, i32)>,
}
```

The derive implements `XRackItem`. Add a constructor and implement [`CustomItem`](controls.md#customitem) to handle measurement, input and paint. The [tested declaration and activation handler](../examples/document-editor/src/derive_example.rs) illustrate the split. Unannotated fields stay private to the instance. Replacing `text: String` with `text: xrack::ui::Property<String>` leaves the exported type unchanged.

| Rust declaration | Generated interface | Behavior |
| --- | --- | --- |
| `#[property] language: String` | `in property <string> language` | Read the current input. Changing this field locally does not write to the host. |
| `#[property] font_size: Length` | `in property <length> font-size` | Rust underscores become hyphens. |
| `#[property(in_out)] text: String` | `in-out property <string> text` | Accepted events write the changed value back. |
| `#[signal] cursor_changed: Signal<(i32, i32)>` | `signal cursor-changed(arg0: int, arg1: int)` | Each tuple element becomes one argument. |

Public fields and their reactive equivalents support `String`, `bool`, `i32`, `i64`, `f64`, `Length`, `Color`, `Point2D`, `Point3D`, `Date`, `Time`, `ColorScheme` and `StyledText`. Both integer widths map to `int`. Decoding a value outside the `i32` range fails without truncation. Signals support `Signal<()>`, `Signal<T>` and tuples of supported values. Generic controls, models and user-defined records are outside this interface.

## Optionally export a file from the provider

Put the public, unconditional struct at the top level of the named file. The build script reads declarations in that file without loading a Rust library or traversing modules. Use a single call per package.

```rust
// code-editor/build.rs
fn main() -> std::io::Result<()> {
    xrack_build::export_items(xrack_build::item_source!("src/lib.rs"))?;
    Ok(())
}
```

The output is `OUT_DIR/code-editor.xr`. The provider only extracts its public interface and has no need to compile it back to Rust. The consuming app runs `xrackc` when compiling its own UI. Cargo passes the file path to direct dependents through the package's `links` key. The default implementation name is `code-editor.CodeEditor`. To share a stable key with another build system, add `#[xrack(implementation = "example.code-editor")]` to the struct.

## Use it from the app

Add the control as a normal dependency and compile the UI with `xrack_build::compile("main.xr")` from the app's build script. Keep the registration alive on the UI thread and register before the first render.

```rust
let _registration = xrack::register_item(code_editor::CodeEditor::new)?;
xrack::run(Host::new())
```

```xr
import { CodeEditor } from "code-editor.xr";

export component Host inherits Window {
    in-out property <string> draft: "start";
    out property <int> line: 0;
    out property <int> column: 0;
    editor := CodeEditor {
        width: 360px;
        height: 180px;
        text <-> root.draft;
        language: "rust";
        font-size: 18px;
        cursor-changed(row, col) => {
            root.line = row;
            root.column = col;
        }
    }
}
```

A factory creates one native instance per mounted control. XRack loads inputs from the prepared scene before calling the control. In `event_mut`, change `self.text` and call `self.cursor_changed.emit(&(line, column))`. On `EventResult::Accept` XRack releases the mutable borrow, applies changes to in-out fields and then notifies the UI in emission order. On rejection it discards the queued UI changes. This forwarding applies during event handling only. It does not roll back unannotated Rust state or private Rust signal subscribers.

## Editors, Bazel and standalone interpreters

A local file beside the import wins. Cargo then looks for an exact filename among exported dependencies. For other tools, place [`xrack-imports.json`](../examples/document-editor/xrack-imports.json) beside the importing `.xr` file. It maps an import filename to a relative interface path. The language server reads the map for import completion, property and signal completion, navigation and diagnostics. Include the map and interface in Bazel `sources` and runtime data for a source-based preview. Keep the copy synchronized with `T::DECLARATION` in a test. A preview host needs to register the Rust implementation to draw the native control.

If you already maintain an `export component ... inherits CustomItem` declaration, give it a literal `implementation` key and call `xrack_build::item_api("ui/meter.xr")` from the provider instead. `xrackc --emit item-api` generates the adapter included by `xrack::include_item_api!()`. For `Meter`, use `MeterApi::register`, typed `get_*` methods, `set_*` for writable in-out fields and `emit_*` for public signals. This path works without deriving a second Rust interface.
