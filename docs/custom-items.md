# Native Rust controls

A Rust control owns its state, input handling and drawing. Use it directly in a Rust view or export a public interface for `.xr` callers. Both paths use the same `CustomItem` implementation. The examples here target the source checkout.

## Use a control without a UI compiler

Enable `features = ["derive"]` on `xrack`. Keep one UI-thread registration alive while using the control. The [Trace example](../examples/rust-native/examples/trace.rs) draws a graph from a private Rust type. Click the graph to change its color or choose **Switch samples** to change the data. Its package has no build script or UI compiler dependency.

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
| `#[property(accessible_name)]` | Public string input bound to the control's accessible name. Bind a translated action label in the consuming UI. |
| `#[property(accessible_description)]` | Public string input bound to the accessible description. Use it for context such as a changing count. |
| `#[property]` | Input from the owner. An event handler cannot write through this field. |
| `#[property(in_out)]` | A public value which can also be updated from Rust. |

Use `xrack::ui::Property<T>` (also exported as `xrack::ItemProperty<T>`) for reactive fields. It wraps the runtime's lower-level `xrack::Property` storage. `get()` clones a value. For a large buffer, `read(|value| ...)` borrows it during a call, and `shared()` retains the current immutable value across changes. A private value needs `PartialEq` for `set` and can have any owned Rust representation. An unchanged value keeps the same allocation. A public string still crosses the DSL boundary as an owned string.

A linked `set` outside input handling writes to the live mount on the UI thread. Check its boolean result. Visibility and input permissions gate user events. A live handle still accepts host writes while its item is clipped or disabled. A detached target rejects changes. During `event_mut`, repeated writes stage the final value, which is visible to the handler. Accepting commits the value before forwarding signals to the UI. Rejecting drops the staged writes. External Rust signal subscribers still run synchronously.

Implement `CustomItem::update_paint_node(&self, cx, node)` for drawing. The renderer provides local bounds, scale, enabled state and a retained command list. It can skip the callback when all inputs match. The [graph](../examples/rust-native/examples/trace.rs) checks size and sample identity, then calls `node.set_color` to keep prepared paths when only the color changed. When the sample count and size stay fixed, it edits the top vertices, line and markers at the changed indices. Changing the count or size rebuilds all three. The [word meter](../examples/document-editor/word-meter/src/lib.rs) uses the same hook from an imported component. For a GPU pass with custom shaders see [CustomRender](controls.md#customrender).

A plain `String`, `bool` or private Rust field has no change notifications. In a Rust-only control, call `cx.request_update(CustomItemUpdate::Paint)` after changing untracked drawing state in an event. Use `Layout` when measurement changes. In a declarative host, a public plain in-out field also participates in write-back on acceptance. Choose `Property<T>` if other Rust code needs a live handle.

To inspect the graph after the example sends two pointer clicks, run the following from the checkout root.

```sh
cargo run --manifest-path examples/rust-native/Cargo.toml --example trace -- --snapshot .tools/trace
```

The example writes `trace.png`, `tinted.png` and `samples.png`. The first click changes the area material, polyline and marker colors without replacing their geometry. The second click replaces the sample set from a normal Rust button.

## Reuse parts of a control

Try the [Candles example](../examples/rust-native/examples/candles.rs). Drag across 500 simulated intervals, release to remove the crosshair and use **Switch series** to change all the prices. The example uses a private Rust property for the cursor. The grid and prices have independent keys.

```sh
bazel run -c opt //examples/rust-native:candles
cargo run --manifest-path examples/rust-native/Cargo.toml --example candles
```

To replay the drag without a window, pass `--snapshot` and a directory to the example. It uses `EmbeddedView::mouse_contact` with one contact ID for the whole drag. The test checks that the vertical line follows the selected interval and that releasing it restores the original pixels.

Consider a chart with a stationary plot and a moving crosshair. Rebuilding both on every pointer event spends most of the time on the plot. Record each run under a local key. Keep all the points of one series together.

```rust
use xrack::{
    Color, CustomItemRect as Rect, PaintNode, PaintNodeContext, PaintPartError, RectPaint,
};

#[derive(PartialEq, Eq)]
enum Part { Series, Cursor }

fn record(
    cx: PaintNodeContext<'_>,
    paint: &mut PaintNode,
    series: &[Rect],
    revision: u64,
    cursor: Option<[f32; 2]>,
) -> Result<(), PaintPartError> {
    let mut parts = cx.parts(paint);
    parts.retain_part(Part::Series, revision, |out| {
        for &rect in series {
            out.rect(RectPaint::solid(rect, Color(0x107664ff)));
        }
    });
    if let Some([x, y]) = cursor {
        parts.retain_part(Part::Cursor, [x, y], |out| {
            let ink = Color(0x122136ff);
            out.fill(Rect::new(x, 0., 1., cx.bounds.height), ink);
            out.fill(Rect::new(0., y, cx.bounds.width, 1.), ink);
        });
    }
    parts.finish()?;
    Ok(())
}
```

Call `record` from `CustomItem::update_paint_node`. Request a paint update when the pointer moves. The series revision must change whenever any rectangle in `series` changes. For a graph that also reads a palette or a visible range, include those values in the inputs alongside the revision. Text measurements and resource versions used by the closure belong there too. Use ordinary commands if you cannot describe all the dependencies. The framework also checks local size, scale and enabled state.

`finish` replaces the entire command list. Put all drawing operations inside the runs when using this interface. Keys live on a single mounted control. Order comes from this call to `record`. The next successful `finish` removes any omitted key, so the cursor disappears when `cursor` is `None`. Dropping the recorder early, repeating a key or nesting a recording keeps the last complete drawing. Report errors from `finish` to the application. The next paint visit retries the update. A cache hit or a clipped item does not commit a deletion.

Use `PaintNode::fill` for a plain color, or pass a `RectPaint` with a `Brush`, optional `PaintBorder` and four corner radii to `rect`. A solid, square, borderless panel occupies the same command as `fill`. The immediate `CustomRender` geometry callback can return `Geometry::from(panel)`. These operations draw the surface only. Draw foreground content after the panel and let the item supply any group opacity and clip.

The renderer can join aligned fills to the preceding and following siblings in their paint order. It observes a large run of opaque fills before preparing an indexed mesh for repeated use. Sparse damage is possible when both frames prove the changed rectangles are inside the same mount and clip. A small window may still be cheaper to repaint in full. Text, images, transforms and GPU passes keep their own coverage and ordering constraints. See the [chart workload](../benchmarks/paint_nodes/retained.rs) and the [two execution paths](../tests/rendering/damage/parts_backends.rs).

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

Validate geometry when it is created and use the checked range operations for later updates. `PaintGeometry::new` rejects empty or incomplete triangle lists, out-of-range indices, non-finite coordinates and packed geometry larger than 128 MiB. Indices are `u32` and both winding orders work. Cloning a geometry shares immutable storage. The painter can bind it at several placements, including different controls in one frame. Use `PaintVertex::with_color` for per-vertex straight RGBA. The shader interpolates premultiplied vertex colors and multiplies them by the material.

| Material | Result |
| --- | --- |
| `Solid(tint)` or a `Color` | Multiply by the tint. White preserves vertex colors. |
| `Gradient { start, end }` | Interpolate the endpoint colors using U clamped to 0–1. Use the vertex's normalized Y for a vertical gradient. |
| `Image { image, tint }` | Sample the first frame of an `ImageAsset` with normalized UVs clamped to the image and multiply by the tint. |
| `Shader { name, uniforms, image }` | Run registered WGSL with four float parameters and one optional texture. |

Keep the slot returned by `node.mesh`. On the next `update_paint_node`, `node.set_material(slot, material)` preserves the vertex and index buffers. `node.set_geometry(slot, geometry)` keeps the material. A fresh geometry replaces the whole mesh. Editing a clone with `update_vertices(first, slice)` or `update_indices(first, slice)` preserves its buffer family. The renderer compares the incoming snapshot with the resident one and coalesces changes per stream. This saves GPU bandwidth and still involves CPU comparison and packing. `set_counts(vertices, indices)` changes the active prefix without reallocating. Index counts must be multiples of three, and all active indices must reference active vertices. Both return `false` for a missing or non-mesh slot. Calling `clear` invalidates all slot numbers. Use `set_color` to update a solid color or image tint. For gradient endpoints, use `set_material`. Mesh edges follow triangle rasterization. For smooth contours use an alpha fringe in the vertices or a separate stroke.

A sparse change to a large mesh can reuse the last packed CPU snapshot. The renderer compares the edited ranges with the mesh resident on its own device. If it skipped a frame, it checks the actual buffer contents before patching. A new device, an eviction or a mesh above the cache budget can require a full upload. Keep the current source data available.

`Renderer::paint_node_stats()` reports full CPU builds, partial updates and the number of converted vertices in `mesh_builds`, `mesh_patches` and `packed_vertices`. Inspect `Renderer::subtree_geometry_stats()` for full uploads (`mesh_uploads` and `mesh_bytes`) and range writes (`mesh_writes` and `mesh_patch_bytes`). The sums exclude per-draw transforms, uniforms and texture transfers. See [CustomRender](controls.md#customrender) for a custom GPU pass.

### Mesh programs

Register functions on the UI thread and keep the returned guard. The renderer validates the WGSL and caches a pipeline by program and draw state. The optional `mesh_vertex` function takes local position and UV and returns a new local position. Keep positions within the original mesh bounds. `mesh_fragment` receives UV, premultiplied base color (including image, tint and opacity) and four parameter values. Return premultiplied RGBA. The painter applies its clip after shading. These functions cannot declare new resource bindings.

```rust
use xrack::XRackMaterial;
#[derive(XRackMaterial)]
#[material("chart.fade")]
struct Fade {
    #[uniform]
    strength: f32,
}

let _program = xrack::renderer::register_mesh_material("chart.fade", r#"
    fn mesh_fragment(uv: vec2f, base: vec4f, data: vec4f) -> vec4f {
        return base * mix(1.0, uv.y, data.x);
    }
"#)?;
node.set_material(slot, Fade { strength: 0.6 });
```

Uniform fields are `f32` values in declaration order. Missing lanes are zero. One `#[texture]` field may hold an `ImageAsset` or `Option<ImageAsset>`. See the [GPU regression tests](../tests/rendering/gpu/gpu_paint_mesh.rs).

### Preparation, IME and accessibility

`polish_mut` prepares instance-local resources before a measurement or paint. Identical data, revision and captured inputs share preparation for that mount. Use `changed_mut` for placement and mount notifications. `release_resources` runs when the observed mount leaves the scene. Drop UI-side references there and let the renderer retire device resources.

For editable controls, implement `text_input` and return a `TextClient` with committed text, a document `revision: u64`, UTF-8 selection endpoints, a local caret rectangle, multiline status, edit permissions and composition status. Handle `CustomItemEvent::Text` for marked text, commit, cancellation, range replacement and selection. Keep IME preedit separate from the committed document and signal a caret move only after updating the document. Window hosts translate the local caret rectangle to window coordinates. AccessKit uses the selection and accessible text to expose the editor. See the [CodeEditor control](../examples/code-editor/provider/src/lib.rs).

Keep the revision stable while preedit, scrolling or caret geometry changes. Increment it when committed text changes through editing, undo, redo or external replacement. The revision belongs to the mounted editor and survives replacement of its document object. A selection can change independently. Hosts validate its anchor and focus separately, including the direction. When an old IME or clipboard reply arrives after a document has changed away and back, the revision prevents it from editing the restored text.

The [editor tests](../examples/code-editor/src/tests.rs) replay composition through `UiDriver` in both backends. Use a fresh session ID per composition. An empty preedit may precede a valid commit. Finish with an empty string to cancel.

Built-in editors also expose an integer `document-revision` binding. Use that binding for document or section replacements. Keep it stable during normal typing so text undo and composition remain associated with their owner. A custom `TextClient` uses the finer-grained revision above. See the [desktop editor](../examples/document-editor/README.md) for the built-in protocol and [platform checks](testing/document-input.md) for input and assistive-technology verification.

Use a static `#[xrack(accessible_name = "…")]` for an invariant label, or mark a public string field with `#[property(accessible_name)]` and pass a translated label from the UI. Declare only one name and one description per item. The [word meter](../examples/document-editor/word-meter/ui/word-meter.xr) uses the current count as its accessible description and reports its state through `CustomItemRole::Switch`. The generated bindings work with the same accessibility adapters as built-in controls.

### Typed records and slots

```rust
#[derive(Clone, PartialEq, XRackEnum)]
pub enum Tone { Dark, Light }

#[derive(Clone, PartialEq, XRackValue)]
pub struct EditorStyle {
    pub tone: Tone,
    pub accent: Color,
}

#[derive(XRackItem)]
#[xrack(slots = "header,content,overlay")]
pub struct Panel {
    #[property(in_out)]
    style: Property<EditorStyle>,
    #[signal]
    style_changed: Signal<EditorStyle>,
}
```

Declare the exported types at the top level of the file consumed by `item_source!`. The server and compiler see ordinary `export struct` and `export enum` declarations. The Rust and interpreter adapters use the original declaration name even when an imported type has a different internal symbol. Public names use hyphens where Rust uses underscores. Keep caches, native handles and implementation-only models private.

Each named slot supplies one container with `content-slot` set to its name. The `content` slot uses ordinary unnamed children. In `arrange`, use `cx.slot_indices("header")` to position matching children by index. Pure Rust children can set `.content_slot("header")`. The [control template](../crates/xrack/ui/control_template.xr) also works in declarative components.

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

Public fields and their reactive equivalents support `String`, `bool`, `i32`, `i64`, `f64`, `Length`, `Color`, `Point2D`, `Point3D`, `Date`, `Time`, `ColorScheme` and `StyledText`. Both integer widths map to `int`. Decoding a value outside the `i32` range fails without truncation. Signals support `Signal<()>`, `Signal<T>` and tuples of supported values. Use `XRackValue` for named records and `XRackEnum` for enums with unit variants. List ports support `VecModel<i64>`, `VecModel<String>`, `VecModel<Date>` and models of derived records. Publish a replacement model for write-back. The control boundary transfers row snapshots, so a mutation to the private copy does not write through to the owner. Generic control declarations and enum payloads are outside this derive interface.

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

## Discover a package and register its implementation

The [CodeEditor package](../examples/code-editor/README.md) exports with `xrack_build::export_package`. Its provider defines `pub fn register() -> Result<CustomItemRegistration, String>`. After `xrack_build::compile` the application calls `let _packages = xrack::register_packages!()?;` once before rendering. Keep the guards alive. Direct dependencies can be renamed in the app's manifest. Providers using `export_items` retain manual registration.

For a path dependency, put a checked interface in `ui/<package-name>.xr` inside the provider. The compiler and LSP can discover this file from the application's `Cargo.toml` without running a build script. The built interface takes precedence when compiling through Cargo. Use an explicit import map for Bazel, other package sources and projects with nonstandard layouts. In a trusted VS Code workspace, **XRack: Run Native Cargo Preview** launches the nearest saved application's Cargo host with its real Rust registrations. The normal standalone preview cannot instantiate arbitrary application code.

### Inheriting a renamed provider in Cargo

Declare the provider once in the workspace manifest. Its path is relative to that manifest.

```toml
[workspace.dependencies]
editor_kit = { package = "code-editor", path = "provider" }
```

Opt in from the application's own manifest.

```toml
[dependencies]
editor_kit.workspace = true
```

The application imports `code-editor.xr`, and the generated Rust registration calls `editor_kit::register()`. A sibling crate cannot see an interface just because it appears in `workspace.dependencies`. The compiler and LSP read the checked interface without running Cargo. The editor also accepts a new interface in an unsaved buffer at the declared path. Native previews still require a trusted application build to load the implementation.

## Editors, Bazel and standalone interpreters

A local file beside the import wins. Cargo then looks for an exact filename among exported dependencies. For other tools, place [`xrack-imports.json`](../examples/document-editor/xrack-imports.json) beside the importing `.xr` file. It maps an import filename to a relative interface path. The language server reads the map for import completion, property and signal completion, navigation and diagnostics. Include the map and interface in Bazel `sources` and runtime data for a source-based preview. Keep the copy synchronized with `T::DECLARATION` in a test. A preview host needs to register the Rust implementation to draw the native control.

If you already maintain an `export component ... inherits CustomItem` declaration, give it a literal `implementation` key and call `xrack_build::item_api("ui/meter.xr")` from the provider instead. `xrackc --emit item-api` generates the adapter included by `xrack::include_item_api!()`. For `Meter`, use `MeterApi::register`, typed `get_*` methods, `set_*` for writable in-out fields and `emit_*` for public signals. This path works without deriving a second Rust interface.
