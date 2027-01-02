# Compiler and runtime architecture

[Back to the project README](../README.md)

## Crate responsibilities

| Crate | Responsibilities |
| --- | --- |
| `xrack-syntax` | AST, types, source positions, and diagnostics |
| `xrack-parser` | Converts ANTLR4-generated Rust rule contexts into an owned AST |
| `xrack-ir` | Name resolution, type checking, binding cycle detection, and the HIR debug view |
| `xrack-mlir` | Lowers analyzed AST members to the `xr` dialect, runs MLIR passes, and exposes a borrowed read-only view of the native module |
| `xrack-codegen` | Reads optimized MLIR operations and SSA use-def chains and generates a Rust token stream with `quote!` |
| `xrack-compiler` | Compiler orchestration and the `xrackc` CLI |
| `xrack-resources` | Resource resolution, path checks, and content validation shared by the compiler and interpreter |
| `xrack-interpreter` | Loads shared component definitions from xr MLIR and evaluates bindings and events per instance |
| `xrack-preview` | Persistent editor preview host with dynamic loading and offscreen rendering |
| `xrack-core` | Shared value types, window geometry, and WGSL interfaces for tools and runtime |
| `xrack-runtime` | Lazy property bindings, repeater caches, and `Node` scene snapshots without a native compiler dependency |
| `xrack-assets` | Shader validation and file resolution. The default `render` feature adds image decoding, SVG rasterization, and path parsing. |
| `xrack-layout` | Logical-pixel layout, container placement, clipping, hit testing, pointer capture, and keyboard focus. Backends measure text. |
| `xrack-renderer-wgpu` | Display lists, font fallback, window and offscreen compositing, 3D rendering, and PNG readback |
| `xrack-painter` | Path rasterization, text metrics and glyph atlases, texture sampling, clipping, blending, and wgpu command encoding |
| `xrack-platform-winit` | Native windows, input events, DPI, presentation surfaces, and redraw on demand |
| `xrack-macros` | Optional ECS component and resource derives |
| `xrack-ecs` | Entities, typed storage, queries, scheduling and application-defined snapshots |
| `xrack-game` | Authoring, simulation helpers and presentation adapters for ECS data |
| `xrack-game-editor` | The source-only Studio desktop host, authoring tools, player integration and [connected session protocol](../crates/xrack-game-editor/IPC.md) |

The [native MLIR implementation](../mlir/README.md) separates dialect definitions, transformations, pass pipelines and code generation. `xrack-mlir` owns the module and context. References to operations and SSA values remain valid for the lifetime of the module.

## Browser ownership

The [WebAssembly host](../examples/web/README.md) uses `EmbeddedView` in place
of the native event loop. The same renderer and UI thread own a given scene.
A page can run each application in a separate worker by transferring the
canvas before creating the drawing context. Each worker creates its own
Wasm instance. Input crosses a private message port. A changed semantic
projection travels back to the document. The canvas image is presented by
the browser without a CPU readback.

Native accessibility and the DOM adapter share [item roles and click support](../crates/xrack-layout/src/semantics.rs).
The DOM adapter traverses the materialized children of the prepared frame,
keeps identity-aware targets, and validates an action against the latest route
revision. An animation can change pixels without changing the revision or
publishing a new accessibility tree.

[Web bindings](../bindings/web/README.md) use the portable compiler interface.
Wasm holds the component. The exported JS object keeps a weak handle for typed
access and owns the canvas controller. Dropping the controller removes event
handlers, observers, animation callbacks and the associated semantic nodes.

## Motion and gesture ownership

The list model owns row identities. When a row moves, the shared [transition engine](../crates/xrack-runtime/src/component/animation.rs) resolves the old and new paths within the same parent. It samples an interrupted animation at its current visual value. Both the desktop host and live preview use this path. [Animation sequences](controls.md#animationsequence-and-springcurve) build on the frame clock and timeline.

The [swipe router](../crates/xrack-layout/src/input/swipe_routing.rs) collects eligible handlers at press time. Direction, priority and scope determine the owner once a drag crosses the threshold. A changed revision invalidates a stale gesture. [RangeGestureHandler](../crates/xrack/ui/range_gesture.xr) supplies preview and commit behavior above that shared input layer.

## Internal module boundaries

A default desktop application uses `xrack` without pulling in `xrack-ecs`, `xrack-game` or the derive crate. Feature `game` enables `ecs`. The runtime still contains the native algorithms used by standard XR components, scene data and physics. The optional crates provide a simulation API and adapters. Ironwood shares the replay and battle workloads in [workload.rs](../examples/ironwood/workload.rs). Use `//examples/ironwood:simulate_core` for native scenarios, Tiled maps, game directories, portable world archives and cooked bundles. It excludes Studio, the interpreter, the compiler, the renderer and the window host. Use `//examples/ironwood:simulate` for linked workspaces, scripted actors and their recordings. The [parity test](../examples/ironwood/simulation_parity_test.py) compares both hosts with the same commands on built-in and imported maps. [Dependency checks](../tools/ci/check_boundaries.py) enforce these edges.

The [game catalog](../crates/xrack-game/src/project/mod.rs) owns game IDs, default levels and schema checks. A host supplies a bounded read callback for each requested file. A [project reader](../crates/xrack-assets/src/project/mod.rs) can supply those bytes from a standalone `world.xra` or a cooked bundle with an installed base. Studio still owns source expansion, cooking and player installation. [The native asset guide](native-game-assets.md#headless-project-loading) shows the same public API available to servers.

A [`FrontendSession`](../crates/xrack-ir/src/frontend.rs) belongs to one document, preview host or persistent build worker. The editor retains file-local paths for diagnostics. Compilers rebase imported assets against the entry and the modular AOT worker also assigns stable declaration names. Every request resolves the current graph, rechecks the declared sources and records attempted imports, including failed reads. Standalone buffers cannot import disk files. Index snapshots retain their own file budgets and prevalidated import edges.

After symbol and composition checks succeed, consumers share immutable component bodies. The LSP reads them without linking MLIR. AOT lowering copies an operation only if its last successful build used that exact checked body in the same file and MLIR context. Failed edits leave the prior valid generation available for repair. Preview and AOT refresh text assets and translations before checking the optimized bytecode cache. The watcher can move checked components and verified bytecode between threads. Raw MLIR operations stay on the compiler thread. One-shot CLI jobs keep no generation for a future request.

The [Native operation catalog](../crates/xrack-syntax/src/native/mod.rs) supplies signatures for semantic checks, the editor and lowering. Generated Rust calls typed native functions. The interpreter validates and converts dynamic records before calling the shared runtime. Test both adapters against the same observable outputs with `//examples/beacon-relay:planner_parity_test`.

`xrack-core` contains GPU layouts and primitive values. The adapter in `xrack-syntax/src/uniforms.rs` maps source types to shader fields. The Bazel UI generator uses the [compiler library profile](../bazel/compiler_library.bzl). Build-time code imports the [runtime data root](../crates/xrack-runtime/src/compiler_data.rs) and the [offline asset root](../crates/xrack-assets/src/compiler_data.rs). Both roots select the same Rust source files used by applications. The public compiler, interpreter and Cargo builds link the complete libraries.

- Put control command types, operand checks and immutable values in [data](../crates/xrack-runtime/src/data/mod.rs). Keep reads from properties, callbacks, timers and input handling in the implementing modules. The generation tool cannot construct a live `Node` or `Value`.
- Material, lens, light and animation inputs are shared. Computing mesh LODs needs sampled joint transforms, so pose math also runs at import time. Application-side model queries and picking trees stay out of the driver. A decoded instance file becomes a live table only when attached to a runtime. Repeated URLs share the mounted table and its row keys.
- List shared sources in `data_srcs`. Files used only for execution belong exclusively to the full profile. The dependency check rejects execution modules in the generation graph. The [profile check](../tools/ci/performance.py) compares byte-for-byte Rust and native packs from the full CLI and the generation driver, including styled text, skinned meshes and instance tables.

The [SDK matrix](../bindings/host/README.md) is generated from `bindings/host/types.json` and `bindings/host/capabilities.json`. The same declarations drive the host version, C ABI kind tags, scalar list verification, typed mappings and target checks. [HostSchema](../crates/xrack-ir/src/host/mod.rs) owns the public properties, mutability, callable kinds, parameter types and reachable records, including enum payloads. [MLIR extraction](../crates/xrack-mlir/src/interface.rs) and live reload use the same traversal. Mobile and Web generators consume typed declarations. Python and C++ SDK tools read the serialized JSON contract. Validation checks the discriminant, nested references and record cycles before generation. Run `python3 tools/ci/host_types.py --write` when changing shared names. The checked-in sections make the C++ SDK and Python wheel self-contained.

`BindingPlan` on an intrinsic declaration chooses how a property is projected into a runtime value. AOT resolves the plan during code generation and the interpreter stores it during loading. The semantic checker uses the same plan for alternative wire types. For example, `SceneView3D.model` can use a record list or a prepared scene. `PropertyEffect` separately describes whether geometry may be reused. The two backends keep their own typed accessors and share the runtime's domain algorithms.

`Value::MeshNode3D` keeps names, paths and transforms behind an `Arc` to reduce the size of every `Value`. The frozen Python wrapper shares this allocation with the interpreter. Cloning the handle adds an atomic reference count operation. Cloning a `Box` would copy the node and its strings. A UI-only `Rc` would require a separate owned copy at the Python boundary. The overall `Value` still includes UI-thread models and stays on the UI thread.

Construct a dynamic value with `Value::from(node)`. AOT getters continue to return owned `MeshNode3D` values. Regenerate Rust UI code when the runtime codegen ABI changes.

### Update plans and cache ownership

The [item schema](../crates/xrack-syntax/src/item_schema/mod.rs) declares the strongest allowed effect of each intrinsic property. The native MLIR verifier tables are generated from those declarations, including the parent kinds that measure fixed-size children independently of their contents.

| Layer | Responsibility |
| --- | --- |
| MLIR | Prove facts about the authored binding and its surroundings. A verified update can carry `xr.update_effect` and a conditional `xr.layout_guard`. |
| AOT and interpreter | Decode the same one-byte [UpdatePlan](../crates/xrack-mlir/src/plan_attributes.rs) per element during Rust generation or program loading. Folded literals and evaluated values share that plan. |
| Rust views | Use unconditional declared paint and accessibility rules. Embedded generated components retain their own plans, mounted identities, events and registrations. |
| Runtime | Track reactive reads. Compare actual changes with [NodeChanges](../crates/xrack-runtime/src/node/changes.rs), including measurement, transform, clipping, input, paint and accessibility. Only permissions shared by both snapshots apply. |
| Layout | Check the viewport, interaction and observed dependencies. Choose direct reuse, reprojection or layout, then publish the matching scene and geometry as one frame. |

The plan holds permissions for property families. Each changed key must independently match its declaration. A fixed text proof still requires plain text and valid dimensions on both snapshots, and a specialized parent can veto reuse. An image with no size proof can still retain geometry if the runtime establishes matching intrinsic dimensions. The runtime checks actual window layers even after a host overrides the compiled render mode. Missing or unknown metadata takes the runtime checks. A plan never skips publishing a changed value.

Reactive subscriptions and cached values belong to the runtime. The layout cache owns prepared geometry and virtualized content. Neither backend retains a second layout cache. See [frame diagnostics and parity tests](testing/README.md#frame-preparation-and-layout-regressions).

### Native Rust view boundaries

A [native view](cargo.md#update-a-rust-subtree-independently) has a local builder and a composed scene. Both use runtime `Property` tracking. The local builder reads only the state needed to create its own widgets. Its [template](../crates/xrack/src/ui/application/scope.rs) records insertion paths and timer order for deferred children. The enclosing scene observes each immediate child's output. An edit therefore invalidates the child and the composition of its ancestors while unrelated builders stay cached.

[Typed property inputs](../crates/xrack/src/ui/binding.rs) use the same dependency tracker. A constant is written as the widget is built. A reactive setter stores the typed write operation together with the read function and property key. A single input on a plain leaf uses the node output tracker directly. Multiple inputs, nested placements and projections track reads separately so changing a child does not reevaluate the parent’s properties. The authored node holds the values. Generated setters bind a [typed field](../crates/xrack/src/ui/mod.rs). The shared scene writer applies the declared invalidation rule. Only explicit `bind_*` links install input writers.

A bound widget keeps its mount and handlers. After composition the runtime projects virtual lists and 3D views from the authored values and refreshes clock registrations. Timer slots are allocated in mount order even if the running state is deferred. A generated component retains its MLIR plan when Rust changes its placement or supplies children to a slot.

[`State::select`](cargo.md#subscribe-to-a-field-or-a-derived-value) gives a projection its own runtime `ChangeSignal`. A selection owns its source, and the source keeps only weak references back to its selections. A read tracks the selection signal. Each update compares observed results and installs new values before notifying listeners. Dormant selections drop their cached value on the next write and sample again on demand. Whole-state readers retain their existing behavior. The runtime still owns dependency tracking and invalidation.

Composition checks the direct child placements of each affected scope and uses copy-on-write along changed paths. It does not rerun clean child builders. The number of immediate view placements still matters. Indexed writes to wide published child lists copy only the affected page paths. 3D projections subscribe to their own authored children before preparing a viewport. Timers stay in declaration order and are filtered out of the published visual tree. Native views preserve embedded component routing and share the same `Node`, `UpdatePlan` and `FrameCache` as the rest of XRack.

A change to an element binding usually crosses three stages. The following entry points keep the order of those stages visible.

| Stage | Where to make a change |
| --- | --- |
| Source validation | `xrack-ir/src/semantic/element/mod.rs` sets up the element scope. The `element/` modules check handlers, links, templates, and scene records. |
| MLIR verification | `mlir/lib/Dialect/XR/IR/Verify/Element.cc` verifies placement and visits members in declaration order. `ElementBindings.cc` and `ElementControls.cc` validate individual bindings. Counts and conflicting targets belong to the current element. |
| Execution | `xrack-codegen/src/component/mod.rs` assembles the Rust component. `expressions/` emits operations. The interpreter decodes the same operations in `xrack-interpreter/src/load/`, with one cache for shared expression values. |

[Editor analysis](../crates/xrack-lsp/src/analysis.rs) retains a parse cache and semantic analysis cache per open entry point. Resolution reads current editor buffers, including imported files. Structured diagnostic kinds carry the missing type or property into quick fixes, so changing the displayed message does not change how the editor identifies the symbol.

For completion, `xrack-lsp/src/completion/imports/mod.rs` owns the workspace and module lookup. The modules in `imports/` share token context and row parsing. Use the workspace when resolving another file so unsaved buffers take precedence.

Scene and physics code stays in `xrack-runtime/src/scene3d/`. The hierarchy owns placement and inverse transforms. `physics/authored/records.rs` converts host records, then `physics/authored/reconcile.rs` validates a complete batch with shared access to the simulation before applying changes. The simulation queues transitions. `physics/transitions/routes.rs` resolves mounted listeners and releases the simulation borrow before calling application code.

## The Item interface for built-in controls

The language surface of a built-in item starts at `ItemKind` and its declaration in `xrack-syntax`. The compiler combines declarations with the semantic rules for shared capabilities and model-dependent properties. `xrack_ir::builtin_schema` builds a `BuiltinSpec` for each requested kind on demand. Completion, hover, signature help and the generated API reference all use these descriptors. The compiler can still validate a single binding without enumerating the entire catalog.

`mlir/tools/xrack-tblgen/item_schema.rs` emits a table of shared fields and a sorted index for each built-in and delegate. The dialect checks handler signatures, access modes and binding types against that table. It also checks structural constraints before general binding diagnostics, so an invalid parent or model field points to the underlying error.

MLIR stores names so files remain portable. The interpreter resolves visual binding names to process-local `PropertyId` values when loading a program. Rust code generation selects a typed field such as `fields::spin_box::VALUE` from the declaration. The field carries the allowed receivers and the Rust type. A projected binding installs a prepared resource. `NodeProperties` stores intrinsic keys by ID. The same key is used for a named lookup, an interpreted binding and a generated constant. Custom properties that have no intrinsic ID retain their original names. They stay local to the node. Layout and drawing can read intrinsic values by ID without hashing names. Regenerate Rust UI code after changing the runtime ABI. [How to add a built-in control](development.md#adding-a-built-in-control)

The [TypedItem trait](../crates/xrack-layout/src/item/typed.rs) defines how built-in controls measure, arrange, paint and handle input. A declaration such as `BUTTON => PushButton` in [the item schema](../crates/xrack-syntax/src/item_schema/controls.rs) selects a [ControlBehavior](../crates/xrack-syntax/src/item_schema/behavior.rs). Every built-in and delegate makes this choice. Related kinds share storage and event handling while geometry and painting can still differ. A new behavior must define its state and layout strategy. Follow the [ComboBox implementation](../crates/xrack-layout/src/item/combo_box.rs) for a control that supplies all four methods.

### Item view data and invalidation

A component descriptor can implement two parts of the same contract. The runtime owns the typed state and the rules for comparing snapshots. The layout crate implements `TypedItem` on the shared descriptor and handles geometry, paint and input. This keeps generated Rust, the interpreter and native Rust on the same update path without a dependency from the runtime back to layout.

[`ItemViewState`](../crates/xrack-runtime/src/items/mod.rs) selects one active payload. An item without view data starts at `Empty`. A table and a tree each contain a [`ListViewState`](../crates/xrack-runtime/src/items/rows.rs), so list measurement and virtualization share one set of rules. Small values such as a cell editor kind or media frame handle fit inside the enum. A larger variant holds an `Rc` to its own state. Reading a missing view borrows an empty state without allocating.

A table shares its column definitions, manual width overrides and selection independently. [`TableColumnWidths`](../crates/xrack-runtime/src/controls/behavior/table.rs) starts empty without an allocation. Scrolling updates the visible row window. Changing the sort arrow keeps both column slices. A call to `TableHeader::columns_mut()` detaches the definitions when an earlier frame or a weak cache identity still refers to them. The sizing cache tracks both slices and the viewport width, so it can reuse the fitted tracks when only manual widths change.

For a hand-built table, collect the column iterator directly into `Rc<[Node]>` or use `Rc::from([first, second])` for a fixed set of columns. Converting an existing `Vec<Node>` also works, but it has to move the handles into the shared allocation.

```rust
use xrack_runtime::{ItemKind, ItemViewState, ListMetrics, Node};

let mut table = Node::new(ItemKind::TableView, Some("inventory"));
table.set_visible_rows(ListMetrics { row_count: 10_000, first_row: 20 }, 0);
let previous = table.clone();
table.set_model_stamp(Some((1, 7)));
assert!(previous.changes_to(&table).input);
assert!(previous.same_frame_inputs(&table));
if let ItemViewState::Table(state) = table.item_view_state() {
    assert_eq!(state.list.metrics.unwrap().first_row, 20);
}
```

| Edit | Work announced by the owning item |
| --- | --- |
| Replace the source revision | Revalidate input and the exposed list model |
| Move the selection or change the sort indicator | Update paint, input and accessibility |
| Change column widths, row heights, a tree projection or split sizes | Measure and paint the affected content |
| Replace a media frame | Refresh the pixels |
| Change a stack revision while keeping the active route and its arguments | Refresh transition and interaction state without remeasuring the page |

These rules cover the item's own data. New children, viewport changes, or a frame with materialized delegates can still require preparation. A frame always publishes the latest scene even when it reuses geometry.

[`SceneIndex`](../crates/xrack-runtime/src/scene/scene_tracking.rs) stops at shared branches and leaves. A projected row must also retain its mapping from stored cells to logical columns. For example, changing the visible columns from `[0, 2]` to `[0, 3]` keeps two cells on screen but retires the old path for column 2. The index validates every changed branch before publishing a patch.

[`NodeProperties`](../crates/xrack-runtime/src/node/properties/mod.rs) holds shared geometry, the current control's typed fields, and a sorted collection for sparse inputs. A field has one owner. Generic lookups and [typed controls](contributing/item-properties.md) read the same snapshot. The comparison skips shared blocks, then visits changed common fields and candidate control or extension fields in key order. The [item view benchmark](../benchmarks/README.md) checks which edits require measurement and which snapshots still share their columns.

[`NodeViewState`](../crates/xrack-runtime/src/node/metadata.rs) contains common typography and motion declarations. Embedded and loaded fonts are already handles. A node stores them directly and a change to either invalidates measurement. Motion is allocated on demand and shared independently of the item payload. One standalone animation fits in the motion record. Additional declarations stay sorted by property name. Read them with `node.common.animation(name)`, `node.common.animations()` and `node.common.state_timings()`. Changing timing alone preserves geometry. Starting or stopping an animation on a placement axis can invalidate row placement.

A named node stores one [`ElementId`](../crates/xrack-runtime/src/node/mod.rs). Generated code supplies a static string and the interpreter can share an owned string. Read both with `node.element_id()`. The input router uses the same representation when it keeps an ID beyond the lifetime of a frame.

The [control field resolver](../crates/xrack-resources/src/visual.rs) turns a storage rule into concrete fields after resolving links, action owners and model keys. Both backends consume those fields. For example, a range has two explicit endpoints, and a calendar tracks a selected date and a displayed month. [Shared control logic](../crates/xrack-runtime/src/controls/behavior/mod.rs) handles decisions, while generated code and the interpreter supply typed reads, writes and callbacks.

The [navigation router](../crates/xrack-layout/src/input/router.rs) accepts a key, modifiers and press state. It resolves one action across the native host, preview and headless driver. A release can end a range edit. A consumed key at a boundary cannot fall through and activate another widget. Hosts apply platform-specific focus and redraw work after routing.

`TypedItem::layout` selects the container algorithm. Other hooks describe focus eligibility, hit regions and accessibility. A control can turn a hit into an action such as selecting a tree row. The input router owns focus, scrolling and validation of the target identity.

`ItemRef` pairs a `Node` with its `LayoutNode` from one prepared frame. `ItemPaint` describes drawing work. Rendering consumes those requests for normal draws, retained layers and damage updates. The component owns property changes and callback dispatch.

`local_rect()` starts at the control’s top-left corner. `local_to_window()` and `window_to_local()` account for ancestor transforms. Use `map_to_item()` for two items in the same frame. Inverse mapping returns `None` for a singular transform. Layout, clipping and hit testing use the same geometry.

The layout crate organizes input, overlays, views, text and layout algorithms separately. The renderer implements drawing for items, frames, text, images and 3D scenes. The runtime owns models and control state, including [combo selection](../crates/xrack-runtime/src/controls/combo.rs).

## Component responsibilities

A handwritten [Component](../crates/xrack-runtime/src/lib.rs) implements `render` and `dispatch`. The [capability traits](../crates/xrack-runtime/src/component/capabilities.rs) allow a host to query additional behavior. Implement the capability on your type and expose it inside `impl Component` with `xrack_runtime::component_capabilities!(VirtualContent, ComponentInspector);` for the capabilities you supply.

| Capability | Owner's responsibility |
| --- | --- |
| `WindowController` | Window commands, application state, locale, secondary windows and platform observations |
| `VirtualContent` | Row materialization for a requested range |
| `ComponentInspector` | Source generation and window inspection |
| `TableOperations` | Table queries, paste validation and undo or redo |
| `InputRouter` | Typed control, editing, focus, pointer, keyboard and drag handling |

At a concrete call site, import `xrack_runtime::ComponentExt` for convenience methods such as `control_at`. Generic hosts can keep a `T: Component` bound. Each call resolves the capability on the current instance. A live reload can replace that instance between calls. The [table ordering code](../crates/xrack-runtime/src/controls/behavior/table_order.rs) owns bounds checks, row identity, cursor updates and callback order. The AOT and interpreter adapters supply model access and callback dispatch.

## Instance identity and frame updates

### Native property observations

`xrack_runtime::PropertyTracker` is a leaf in the same dependency graph used by lazy bindings. A Rust host can call `tracker.evaluate(|| ui.get_count())` on either a generated component or an interpreted getter. The next change to an input read during that call invokes the tracker's wake function once. The wake function runs inside invalidation and must only schedule work. Calling the getter, editing state or running application code belongs on the next UI turn.

The [native host](../bindings/host/lib.rs) holds a weak reference to the observed instance. Its getter tracks the currently selected branch, row edits and nested model contents. The Kotlin and Swift adapters post to the main queue, compare the decoded snapshot with the previous one and notify subscribers only if its contents changed. Replacing a list with an equal list updates dependencies without notifying the subscriber. Unsubscribing detaches the graph edges and invalidates pending deliveries. See [mobile property observations](mobile-sdk.md#observe-a-property).

A formula such as `out property <bool> ready <- root.distance >= 10;` can absorb
a change from 1 to 7. A write marks its consumers for validation and may
wake the host. The next read recomputes the formula and updates its
subscriptions even if the result is still false. In that case downstream
bindings keep their cached results. A separate direct dependency still
invalidates the consumer. Both hosts [select the same scalar types](../crates/xrack-mlir/src/module/mod.rs)
and compare floating-point values by bits. Models, resources and projected
stack reads keep their own invalidation rules.

### Scene updates

AOT and the interpreter assign identities to mounted items and stateful repeated rows. Reordering can change a path while preserving identity. Validate the target before delivering old input. A scene snapshot may share handles with a live mount, so retaining an old node does not freeze all interaction state.

The component provides row and cell renderers. Layout determines the visible rows and columns, requests their content, and measures the resulting children. Rendering, accessibility and hit testing consume the final scene and layout together.

The [prepared frame](../crates/xrack-layout/src/engine/frame.rs) carries a
[scene delta](../crates/xrack-runtime/src/scene/scene_delta.rs) between the
last and current **prepared** snapshots. Paths use logical table columns.
The scene index and the [fixed render graph](../crates/xrack-renderer-wgpu/src/frame/render_graph/schedule.rs)
each check their own previous snapshot before consuming this delta. Skipped
frames, row moves, reordered declarations and patches over 512 entries can
require a normal comparison. An empty patch never proves that hover, focus,
animation or a render target is unchanged.

A panel color change can [reuse the materialized rows](../crates/xrack-layout/src/view/projection.rs)
of a table without retaining the old panel. This requires a stable provider,
compatible geometry, clean reactive inputs and the same view state.
`ListRowRenderer::tracked_window` makes the dependency contract explicit.
Handwritten providers with untracked mutable inputs must use the regular
constructors. Cell selection updates check the visible flags of each row
before reusing its wrapper.

A transform update can retain local placement for unaffected branches.
When a grid needs measurement, [spans connect tracks](../crates/xrack-layout/src/engine/grid.rs).
Only a changed track and its connected spans need new contributions.
A change in available width can still reflow text across several rows.
[Anchors](../crates/xrack-layout/src/engine/anchors.rs) validate each axis
and propagate changes to dependent siblings. Both caches require a stable
typography revision. They keep bounded snapshots and still inspect the
current constraints before reusing any results.

The component owns geometry observers, scroll endpoints and control bindings. Frames borrow these handles. The window owns input sessions and schedules active timers, animation, media and dialog registrations. Removing a component releases its registrations even if an older frame still exists.

The native window, embedded view, editor preview, and headless `UiDriver` each own a `WindowSession`. The host publishes logical geometry before rendering so bindings see the new content size immediately. The session applies insets and layout direction, tracks typography changes, and prepares a matched scene and layout through `FrameCache`. Hosts supply their own clocks and text metrics. They reconcile input before publishing observations and synchronizing timer registrations from the presented frame.

The [frame driver](../crates/xrack-layout/src/frame_driver.rs) starts with the host's prepared frame. It applies corrections, refreshes geometry if necessary, publishes observations, delivers component events and processes host commands. A callback may invalidate the scene. The driver retries up to eight passes, then refreshes the final scene and reports whether lifecycle events remain pending. The host owns time and the next redraw. A retry does not advance a loader or simulation clock.

Generated Rust Live bindings retain the compiled host interface for the lifetime of the session. Both startup and reload check the active component's required properties, callback and signal signatures, and reachable record and enum payloads. Additional UI properties can change between saves. Their values carry forward only when the name, write access and full type still match. A standalone `ReloadableInstance::new` keeps the exact active-component check. The full interface check used by native SDK bindings remains strict. Read-only model handles preserve row keys and notifications. Rows exposed to the host also restrict write access to nested models.

## MLIR pipeline

[The XR pipeline](../mlir/lib/Pass/XrackPipeline.cc) assembles the passes declared in [Passes.td](../mlir/include/xrack/Dialect/XR/Transforms/Passes.td). [Render graph and shader pipelines](../mlir/lib/Pass/RenderPipelines.cc) have a separate experimental entry point.

`OperationRef::kind()` maps the native MLIR identifier to `OperationKind` for analysis, asset resolution, Rust generation, and interpreter loading. Add operations to `mlir/include/xrack/Dialect/XR/IR/Xrack.td` and `xrack-syntax/src/operation.rs` together. The dialect uses the expression trait on `XR_ExpressionOp` and `//mlir:operation_schema_test` checks both the operation names and the expression set.

```text
.xr → ANTLR4 Rust parse tree → Rust AST
    → semantic analysis → TableGen builders → xr dialect (UI IR)
    → MLIR verify + XR schema checks
    → xr-collapse-private-aliases → xr-fold-constants → xr-simplify-expressions
    → xr-fold-record-projections → xr-specialize-game-dispatch
    → xr-prune-static-actions → xr-fuse-game-lookups
    → xr-specialize-spatial-queries → xr-plan-spatial-loops
    → xr-fuse-spatial-norms → xr-fuse-spatial-guards
    → xr-specialize-rotation-tracks → xr-simplify-visuals → canonicalize → CSE
    → xr-prune-constant-states → xr-simplify-state-transitions
    → xr-merge-state-cases → xr-materialize-static-states
    → xr-prune-expressions → xr-hoist-spatial-guards
    → xr-batch-spatial-queries → xr-hoist-game-invariants → xr-remove-unused-properties
    → xr-specialize-hidden-visuals → xr-specialize-empty-repeats
    → xr-precompile-static-paths → xr-plan-static-grid
    → xr-cache-static-gradients
    → xr-plan-update-effects → xr-plan-fixed-text-updates → xr-plan-fixed-image-updates
    → xr-plan-static-z-order → xr-plan-repeat-rows
    → xr-cache-static-subtrees → xr-specialize-static-repeats → xr-share-static-subtrees
    → xr-hoist-repeat-invariants → xr-hoist-repeat-subexpressions
    → xr-share-visual-bindings → verify
    → generate a proc_macro2::TokenStream from operations and SSA use-def chains
    → xrackc emits Rust source
```

The parser calls ANTLR’s `document()` rule and builds the `ast::Document` defined in `xrack-syntax`. Inspect it with `--emit ast`. Semantic analysis resolves names, types and access permissions. Use `--emit hir` to inspect the result before lowering.

The [TableGen definitions](../mlir/include/xrack/Dialect/XR/IR/Xrack.td) describe the `xr` dialect. Bazel invokes `mlir-tblgen` to generate C++ operations, builders and types. Operations such as `xr.instance`, `xr.read` and `xr.assign` carry typed values such as `!xr.int`. Compare `--emit mlir-raw` with `--emit mlir` to see what optimization changed.

### Expression semantics

Both backends use signed 64-bit wrapping addition, subtraction, multiplication and negation for `int`. Division and remainder by zero, or dividing the minimum signed value by `-1`, are errors. The interpreter reports an error and generated Rust panics. Both paths share floating-point literal decoding, including negative zero and hexadecimal notation such as `0x1p-10`.

| Pass | What it can safely change |
| --- | --- |
| `xr-fold-constants` | Evaluate constant arithmetic, comparisons, conversions, concatenations and supported value projections. Leave invalid integer division and non-finite results for execution. |
| `xr-simplify-expressions` | Reduce identities such as `x + 0` and `!!x`. Preserve short-circuit evaluation when rewriting `condition ? value : false` as `condition && value`. |
| `xr-fold-record-projections` | Replace a field read on a known record with the corresponding value when the remaining expressions can be discarded safely. |
| `xr-specialize-game-dispatch` | Select a known enum arm, recognize exact event equality and expose immutable results to MLIR common subexpression elimination. |
| `xr-prune-static-actions` | Inline the selected branch of a constant `if` and remove loops over zero or empty literal arrays. |
| `xr-fuse-game-lookups` | Replace a first-match lookup on the same stored model with `xr.model_find`. Mark eligible standalone index queries with `xr.indexed`. |
| `xr-specialize-spatial-queries` | Select bounded distinct-body counts and nearest hits when the consumer can discard the full list. |
| `xr-plan-spatial-loops` | Feed an owned physics snapshot directly to a loop, preserving order and iteration indices. |
| `xr-hoist-spatial-guards` | Test an invariant spatial condition once before a nonempty integer loop with only local scalar updates. |
| `xr-batch-spatial-queries` | Count matching agents with one physics query pipeline and one shared filter. |
| `xr-hoist-game-invariants` | Compute invariant scalar math and model queries once in eligible counting loops. |
| `xr-fuse-spatial-norms` | Combine repeated projections of stable points and vectors into `xr.spatial_norm`. Preserve the subtraction order and left-associated `hypot` calls. |
| `xr-fuse-spatial-guards` | Combine adjacent coordinate checks into `xr.spatial_finite` while retaining any preceding short-circuit condition. |
| `xr-collapse-private-aliases` | Collapse eligible alias chains within one component while preserving the target of writes. |
| `xr-remove-unused-properties` | Remove unread private properties after checking writes and links. |
| `canonicalize`, `CSE` and `xr-prune-expressions` | Simplify constant branches, share equivalent computations and discard unused pure expressions. Preserve observable calls and their ordering. |

### Game decisions and queries

The [dispatch fixture](../tests/mlir/cases/game_dispatch.xr) exercises named
payloads in a different order from their declaration, nested captures, and
callbacks with visible effects. Static dispatch requires an immutable value.
For a dynamic match, equal constant results can share one SSA definition.
Generated Rust combines fieldless alternatives that use the same result.
The interpreter prepares immutable decision records during loading.
Calls, mutable handles and dynamic fields remain in their original arms.

The animation event comparison in [GameAnimationGraph](../crates/xrack/ui/animation_graph.xr)
compares two parameters with exhaustive nested matches. The pass recognizes
equality only when every off-diagonal result is false and each diagonal checks
its complete payload. Supported variants have zero fields or one string,
integer or boolean field. A test that deliberately ignores a signal name
keeps its original matches.

Both AOT and the interpreter consume the optimized XR module. These passes
apply to ordinary expressions, including callbacks and fixed-step loops.
They do not rewrite the host's Rust ECS schedule or compile render graphs.

```xr
let unit = Model.at(root.roster,
    Model.index-of(root.roster, "tag.id", root.target), root.missing);
let range = Math.hypot(Math.hypot(a.x - b.x, a.y - b.y), a.z - b.z);
let valid = enabled && Math.is-finite(v.x) && Math.is-finite(v.y) && Math.is-finite(v.z);
```

The compiler checks the storage behind both operands. A shared SSA value
alone is insufficient because XR expressions can execute at each use.
Calls, fresh model projections and computed properties keep their original
evaluation. A matching row is selected in current model order. Only a miss
evaluates the fallback. A model edit between separate instructions remains
visible to the next lookup.

The runtime shares exact text columns with model projections. Small models
and cold queries use linear scans. Without a reactive observer, an unchanged
model can reuse the last matching position after rechecking its key. Repeated
scans on a shared mutable model can build an index. Column maintenance costs
memory and work on edits, especially inserts near the start of a long list.

Compare `--emit mlir-raw` with `--emit mlir` on
[`game_queries.xr`](../tests/mlir/cases/game_queries.xr). Run
`bazel test //tests:mlir_filecheck_test //tests:game_queries_test` for
the rewrite checks, raw and optimized interpretation, and generated Rust.

For a CPU microbenchmark run
`bazel test //benchmarks:compiler_benchmark --test_arg=--ignored --test_arg=benchmark_game_queries --test_output=all`.
Use the default optimized build for AOT measurements. The benchmark checks
the sum of hit points for a fixed target and two alternating targets. It
reports the first 16 lookups, the next 256 (including possible index
construction), and a warm median separately. These times exclude rendering.

### Spatial queries in game logic

Both backends accept the ordinary `.xr` model operations. The optimizer
looks at the consumer of a direct `Physics3D.shape-overlap`,
`Physics3D.ray-cast-all` or `Physics3D.shape-cast-all` expression.

| Consumer | Execution |
| --- | --- |
| `Model.is-empty(hits)` or `Model.count(hits) > 0` | Stop at the first valid body. |
| `Model.count(hits) >= 3` | Stop after three distinct bodies. |
| `Model.count(hits) == 3` | Stop after four distinct bodies, since the fourth disproves equality. |
| A count used as an integer | Count distinct handles without sorting or storing contact records. |
| `Model.at(hits, 0, fallback)` on ordered casts | Use the nearest cast and evaluate the fallback only on a miss. Overlap order is by handle and is not a distance ordering. |
| `for hit[index] in ...` | Finish the query before entering the body and consume its snapshot without a temporary reactive model. |

Here `hits` stands for the direct query expression. Explicit list locals,
returned models and nonzero row indices keep their list semantics.
The verifier checks the positive `xr.count_limit` on scalar physics queries
and the direct source of a loop marked `xr.spatial_snapshot`.

For a counting loop with one invariant spatial guard and no else branch,
the compiler can move the guard outside the loop. A positive trip-count
test keeps zero-trip loops lazy. The pass excludes callbacks, loop-dependent
queries, mutable guard inputs, world changes and writes to UI properties.
It does not cache hits across simulation steps.

See the [shared fixture](../tests/mlir/cases/spatial_queries.xr) and
[backend tests](../tests/game/spatial_queries_test.rs). Run
`bazel test //benchmarks:compiler_benchmark --test_arg=--ignored --test_arg=benchmark_spatial_presence --test_output=all`
to measure repeated queries with a moving probe. The benchmark checks each
batch's result, excludes setup and rendering, and reports median nanoseconds
per iteration. Use an optimized build for AOT measurements.

### Batch queries and scalar loops

The [agent fixture](../tests/mlir/cases/batch_queries.xr) contains both
ray and overlap reductions. An eligible loop has one conditional increment
of an integer accumulator. The query reads a point column from the current
row. Its world, direction or rotation, extent, mask and sensor settings are
stable for the entire operation.

```xr
let mut blocked = 0;
for agent in root.agents {
    if !Model.is-empty(Physics3D.shape-overlap(
        root.world, agent.position, root.zero, root.boxes)) {
        blocked += 1;
    }
}
```

`xr.spatial_batch` counts rows, so two agents at the same position count
twice. The runtime takes the row snapshot before borrowing the world. An
empty input skips evaluating query arguments. Per-agent callbacks, additional
writes and early exits keep ordinary iteration. Vehicle suspension also
batches its rays against the same pre-step geometry before applying loads.

For strict integer loops, scalar math, model counts and text key lookups
that are independent of the induction variable and mutable locals can become
guarded `xr.local` values. The guard protects zero and negative trip counts.
The pass skips loops with calls, model edits, short circuits and potentially
trapping division. Run the manual benchmark with
`bazel test //benchmarks:compiler_benchmark --test_arg=--ignored --test_arg=benchmark_agent_batches --test_output=all`.

### Inspecting the pass pipeline

Run `xrackc path/to/file.xr --emit optimization-report`. This command enables
MLIR pass instrumentation for this invocation. The JSON includes the operation
counts of each pass, elapsed microseconds, source-linked changes, remaining
calls or writes of interest and the visual update plan. The timer excludes
the two operation snapshots. Timings describe compilation. An operation delta
alone cannot predict application performance. Some passes add a guard and a
local to reduce work at runtime.

The report limits source changes to 128 per pass and 1,024 overall, with
omission counts. Retained-expression examples are capped at 128. For an
unsaved editor buffer, append `--editor-buffers` and send the preview JSON
object with `text` and an optional `buffers` map of absolute paths to contents
on standard input. The compiler does not save or execute the draft.

### Visual planning

- `xr-plan-fixed-text-updates` classifies eligible changes to fixed-size `Text` and `Label` content as paint updates. The new scene still supplies the current text to accessibility. Text that can change intrinsic size retains its measurement dependency.
- `xr-materialize-static-states` resolves unconditional visual states. `xr-simplify-state-transitions` removes disabled transitions. `xr-merge-state-cases` combines compatible adjacent cases while preserving precedence.
- `xr-specialize-empty-repeats` can replace an inert, provably empty ordinary repeat with a placeholder. Virtual views keep their template. `xr-specialize-static-repeats` can prebuild small, noninteractive constant repeats of up to 128 rows.
- `xr-plan-static-z-order` records a proven child ordering, including declaration order. A later change to an ordering input invalidates that decision.
- `xr-share-visual-bindings` assigns `xr.visual_cache_group` to eligible equivalent expressions in one render scope or repeat template. Both backends retain reactive dependencies on the values they actually read.
- `xr-hoist-repeat-invariants` moves computations independent of the row and index outside the loop. `xr-hoist-repeat-subexpressions` can move just the shared prefix of `("Caption " + root.caption) + item`. Row-dependent reads remain inside the loop.
- `xr-specialize-hidden-visuals` and `xr-cache-static-subtrees` avoid rebuilding eligible invisible or constant subtrees. Mounted identity, lifecycle registrations and addressable elements constrain reuse.

`xr-plan-update-effects` reads the generated `PropertyEffect` for each binding. The native pass keeps the checks that need IR data, such as whether a render mode can move between window layers. Both backends publish new values on the scene, even when the layout can be reused. For example, `SceneView3D.render-scale` changes texture resolution while `width` changes geometry. Materialized virtual rows and changes to viewport inputs still require independent checks.

`Node::set_field`, `clear_field` and `try_set_property` invalidate only dependent snapshot caches. Unrestricted mutable access also covers changes to the children, so it clears structural plans conservatively. `NodeChanges` compares the ordered property keys of two snapshots. Layout stops at the first relevant difference. Scene tracking collects measurement, transform, clip, input, paint and accessibility changes in one pass. A change limited to a declared and marked accessible name leaves pixel caches valid. Live inspection reports it as `sceneChanges.accessibility`.

### Editing scene snapshots

[NodeChildren](../crates/xrack-runtime/src/node/children.rs) stores small
sequences contiguously and pages wide published lists from 512 children.
Use indexing, iteration or a batched edit for sparse changes. A logical path
uses `child_at_mut`. Use `stored_at_mut` only for known dense template slots.
Requesting a contiguous slice can materialize the entire sequence.
An insertion or removal in the middle renumbers later siblings. Appends,
tail removal and swaps preserve other pages.

A [`Node`](../crates/xrack-runtime/src/node/mod.rs) shares its storage until a write. Construct an unpublished node with [`Node::builder`](../crates/xrack-runtime/src/node/edit.rs). Use `edit` for an existing subtree. Child indices in this API are logical scene indices, including in a row that only materializes some columns.

```rust
use xrack_runtime::{ItemKind, Node, PropertyId};

let mut window = Node::builder(ItemKind::Window, None)
    .child(Node::builder(ItemKind::Text, Some("title"))
        .input(PropertyId::TEXT, "Before")
        .build())
    .build();
let previous = window.clone();
window.edit(|root| {
    root.child(0, |title| {
        title.write_input(PropertyId::TEXT, "After");
    });
});
assert_eq!(previous.children[0].text(PropertyId::TEXT), Some("Before"));
```

A child callback commits only when it returns normally. A single write to an exclusive child is deferred until the callback finishes. For multiple writes the editor uses a private working copy. A panicking child callback leaves its parent unchanged, including when the caller catches the panic and continues. Completed siblings stay committed. Prefer one callback per common parent for related edits.

`Node` dereferences to a read-only view. Use `set_field` or `clear_field` for declared inputs. Pass dynamic values to `try_set_property`. Prepared scene writes use `write_input`, `write_inputs`, `remove_input` and `write_default_input`. Use `Node::edit` for a retained path. A dense child slice from `children_mut()` permits replacement or reordering without resizing. Getting that slice invalidates child-dependent plans. A property edit through the scoped editor can keep them.

A projected table row exposes only the cells in its column window. Edit those cells by their logical column indices. A projected row rejects every operation that could change its dense length. The index and extraction methods return `None`. The boolean methods such as `set_children` and `retain_children` return `false` before touching the existing cells. Use `project_table_cells` or `try_project_table_cells` to replace the projection. A failed projection leaves the old cells and their addresses intact. Dense children appended to a frozen node inherit its frozen state.

[`NodeData`](../crates/xrack-runtime/src/node/mod.rs) pairs the child list with the values of a single item in `ItemData`. A sibling `SnapshotState` holds publication flags, renderer hints and caches. Those bookkeeping values do not participate in equality. A write still detaches the current node when an earlier frame retains it. Large [item payloads, motion declarations, input bindings, frame services and spatial state](../crates/xrack-runtime/src/node/metadata.rs) detach independently. A snapshot keeps its input targets, but the owner controls the lifetime of a mounted service. Keeping an old node does not freeze the application or keep a removed owner alive.

- [NodeCache](../crates/xrack-runtime/src/node/cache.rs) stores facts about a single snapshot. Changing styled content can add or remove a link anywhere on the edited path. The link hit-test pass depends on the resulting subtree flag.
- [NodePlans](../crates/xrack-runtime/src/node/plans.rs) stores precomputed geometry. The node keeps the compiler's update permissions and natural-order flag next to its other small flags. Structural edits discard affected grid and paint-order plans.
- [NodeChanges](../crates/xrack-runtime/src/node/changes.rs) compares two snapshots. Replacing a focus target changes input and accessibility. [FrameCache](../crates/xrack-layout/src/engine/frame.rs) can pair the new scene with the previous geometry. A changed geometry observer still requires preparation. Rebinding a timer updates the current window registrations with the existing layout. Changing a Canvas request also invalidates paint.
- `PaintComparison` names the inputs resolved separately by the caller. A composited layer can reuse its texture when only its root position or opacity changes and the relative geometry matches. The same changes on a descendant invalidate that texture.

Declare the use of each new mounted input in [`item_bindings!`](../crates/xrack-runtime/src/node/bindings.rs). The declaration supplies the owner slot, getter, setter, frame comparison and optional scene feature. Regenerate Rust UI code when [the codegen ABI](../crates/xrack-runtime/src/data/mod.rs) changes. Handwritten code reads `node.element_id()`, `node.common.fonts` and `node.list_view().metrics`. For table definitions, `node.table_view().header.as_ref()` returns the current header. Handwritten scene code now reads `node.list_view().metrics`, `node.table_view().header`, `node.tree_view().snapshot`, `node.stack_view().snapshot` and `node.split_view().weights`. Use the corresponding typed mutable accessor for the owning item. Pass `Some(fonts)` or `None` to `set_embedded_fonts` or `set_loaded_fonts` when changing the font source. The operation preserves unrelated item state and triggers measurement only if the source changed.

### Resource and layout plans

- `xr-precompile-static-paths` prepares constant `Path.commands` and their source bounds. The destination size and `fit` still determine the final transform. `xr-plan-static-grid` records fixed grid placements.
- `xr-cache-static-gradients` shares immutable gradient inputs. `xr-share-static-subtrees` reuses scene fragments whose identity and dependencies permit sharing.
- `xr-plan-repeat-rows` enables per-row caching for eligible ordinary repeats and virtual lists. Each row tracks its own reads. The layout engine validates row identity, inherited inputs and available space before reusing geometry.
- `xr-plan-fixed-image-updates` lets an eligible fixed-size `Image` change its source without repeating intrinsic measurement. If either dimension depends on the image, measure it again.

Bazel uses `rules_rust_bindgen` and the LLVM toolchain to generate `c_bindings.rs`. The `xrack_mlir_bindings` target exposes the bindings to `xrack-mlir` and Rust Analyzer. MLIR’s analysis manager caches reference and scene analyses until a pass invalidates them.

### Frame preparation and drawing

A stable `z` order avoids sorting on each frame. Virtual rows use `RowKey` for identity. Visible table cells can reuse local geometry during scrolling. Column resizing or a change in wrapping can invalidate the affected measurements. Linear layouts accumulate sizes and offsets at double precision before producing final rectangles.

`Transform2D<From, To>` represents an affine transform between named coordinate spaces. The layout stores local, accumulated and inverse transforms. Hit testing maps a window point into item space and checks ancestor clips. An axis-aligned bounding box provides a quick rejection test. A precise hit still requires the local geometry.

Window hosts, preview and `UiDriver` share the frame preparation contract. Scene comparison accounts for the mounted item, parent, declaration position and row identity. Enable `XRACK_PROFILE_UI=1` for diagnostic work counts. Native renderers retain eligible subtree meshes automatically.

Built-in `TypedItem::paint` methods and registered `CustomItem::update_paint_node` callbacks can both produce [local commands](../crates/xrack-runtime/src/scene/paint_node/mod.rs). The [renderer](../crates/xrack-renderer-wgpu/src/items/custom_item/mod.rs) also accepts immediate geometry from `CustomRender`. It resolves placement and clipping at replay. Simple built-in rectangles can still borrow their input fields directly. A local fill between two strokes cannot move across either stroke to join a batch.

A control can [retain separate runs](custom-items.md#reuse-parts-of-a-control) under keys it owns. A completed recording sets the draw order and removes missing keys. The [damage comparison](../crates/xrack-renderer-wgpu/src/frame/window_damage/parts.rs) can use old and new local commands only when the mount, layout, generation, coverage and environment are known. It may redraw an isolated run once when several small scissors would repeat the same mesh. Group opacity, effects, clipping and resource dependencies still constrain the enclosing draw.

The [indexed mesh path](../crates/xrack-renderer-wgpu/src/items/custom_item/mod.rs) separates source edits from CPU preparation. Vertex and index data have
independent shared owners. Editing one channel keeps the other intact in
every retained snapshot. CPU preparation can share the original index
array with the painter. The encoder can use an edit range only if it still has the exact base of that edit. A different renderer, a skipped frame or an evicted buffer requires a fresh comparison or upload. See the [renderer experiments](../benchmarks/paint_nodes/README.md#local-commands-and-sparse-mesh-edits) for the controls, input sequence and counters.

[Admission](../crates/xrack-renderer-wgpu/src/frame/retained_geometry.rs)
depends on past reuse. A stable tree can grow from 1,024 to 2,048 local
nodes while the cache has room. Frequent edits increase the delay before
recording another tree. The [GPU mesh cache](../crates/xrack-painter/src/renderer/wgpu/subtree/admission.rs)
shortens its idle lifetime under pressure. A large new mesh that would
displace existing buffers can stream once before promotion. The byte and
slot limits still apply. These hints never authorize a draw to reuse
unverified data.

A paint tree records a compatible group of solid fills in local paint order. The UI thread checks the current scene and relative layout against that record before skipping child painting and tessellation. A clean group submits one indexed draw with a shared transform. The render thread owns the GPU buffer. An in-flight frame keeps its immutable mesh alive if the UI drops or replaces the record. Changes to the display scale, scene generation or cache lifetime discard the UI records. A changed group can still reuse individual ranges of its previous mesh. See [geometry reuse and validation](../benchmarks/paint_nodes/README.md#reuse-and-invalidation).

For [mixed image and text panels](../benchmarks/paint_nodes/README.md#image-and-text-panels-on-metal), image quads and glyph masks can be replayed separately. The UI checks each leaf’s local placement and the runtime change flags before replay. A text edit leaves image geometry intact. The UI reshapes each changed label using its actual glyph range. Short single-line edits can reuse shaped words across measurements and draws. Layout still checks the line against the available width. Edits in the same panel share a mask preparation pass and can share a staging allocation without uploading unchanged glyphs. The encoder compares its resident glyph slots against the submitted snapshot and copies only the differing spans. A repeatedly edited slot can be drawn from the frame stream. Layout, clipping and material changes can require rebuilding the run. Renewing an atlas lease is required even when all node inputs match.

The renderer groups compatible draws in paint order. Clip and transform changes constrain batching. It can reuse offscreen layers for transitions and opacity changes, keep compatible shadow masks, and return temporary textures to a bounded pool. A change in content, scale or clipping can require new pixels even when the outer bounds stay fixed.

Rich text keeps glyph ink and decoration bounds in local coordinates. Scrolling and transforms map those bounds into the current frame. Selection geometry is computed when needed. Edits near the end of a long document can retain unaffected paragraphs whose text, styles, links and layout inputs still match.

Run the offscreen benchmarks on a machine with a GPU adapter.

```sh
bazel build //benchmarks:drawing_benchmark
"$(bazel info bazel-bin)/benchmarks/drawing_benchmark" --ignored --nocapture --test-threads=1 benchmark_
```

Run LLVM FileCheck with `bazel test //tests:mlir_filecheck_test`. Use the `tests/mlir/cases/` example, support `.mlir` and `.xr` files. Validate the optimized result with `CHECK` and `RAW` at the same time verify the IR before the optimization. Tests to optimize primary IR and lower IR from DSL by the same stream line.


### Render dependency graphs

[PassKind and PassId](../crates/xrack-renderer-wgpu/src/rdg/pass.rs) give built-in stages a typed role and distinguish separate screen passes. A capture label is display text. A custom pass named `Forward` cannot inherit the built-in packet ordering rules.

After scene preparation, the renderer can reason about the work needed for a frame at two levels. The [UI render graph](../crates/xrack-renderer-wgpu/src/frame/render_graph/mod.rs) tracks paint invalidation and reuse. The [render dependency graph (RDG)](../crates/xrack-renderer-wgpu/src/rdg/mod.rs) tracks which passes produce and consume ranges of GPU resources. A clean viewport can supply a retained image to the current frame. The consumer still needs a valid binding for that image.

1. **Declare work.** A window [captures packets](../crates/xrack-renderer-wgpu/src/frame/window_job.rs) and [links their bindings](../crates/xrack-renderer-wgpu/src/rdg/window.rs) to the painter's submission stages. A managed graph can instead supply its own [programs and transfers](../crates/xrack-renderer-wgpu/src/rdg/external.rs). Both paths use `FrameGraph`. Simple submissions can use a precomputed stage order without building an expanded graph.
2. **Find the required values.** Each read depends on the latest writer of every interval it covers. The compiler walks back from exports, visible writes to imports and explicitly retained work. A full overwrite can eliminate the previous write. A load must preserve it.
3. **Protect the surviving accesses.** The planner orders conflicting readers and writers, then computes transitions, lifetimes and reusable slots. With live compilation, [XRG](../mlir/lib/Dialect/XRG/Transforms/PlanFrame.cc) can propose an order and alias chain. Rust checks the placement against the actual dependencies and queue clocks. Reusing storage requires every previous user to finish before any new owner begins.
4. **Bind and submit.** A plan holds IDs and descriptors. The [scene recorder](../crates/xrack-renderer-wgpu/src/rdg/scene.rs) moves complete packets within permitted regions. The [managed executor](../crates/xrack-renderer-wgpu/src/rdg/overlap/mod.rs) binds device resources and selects a supported queue policy. CPU recording concurrency, the queue assignment and measured GPU overlap are separate observations.

The [API guide](../mlir/docs/FrameGraph.md) covers graph construction and capture. The [validation record](../mlir/docs/FrameGraphValidation.md) lists measured workloads and backend limits.

### Indexed models, string concatenation and cached defaults

`Model.lookup` tracks the relevant key group. Edits update affected entries. Insertions, removals and reordering can shift the indices of subsequent rows.

`xr-fuse-string-concats` combines consecutive string additions after visual cache planning. Both backends evaluate operands left to right, borrow static segments and allocate space for the result. The runtime tracks reads used by cached defaults and reevaluates a default when one of those inputs changes.

Local layout caches validate row identity, available size, inherited state and measurement inputs. A text change can require measuring the affected range again. Independent transforms and translated rectangle batches share one geometry cache. It compares freshly prepared commands with a reference mesh. Exact motion needs one placement per root. Coordinate-only changes preserve UVs and fan indices, while incompatible draws stream normally. Materials and clips are evaluated every frame. The separate opaque-layer policy caches pixels for compositing. See the [subtree probe](../benchmarks/paint_nodes/README.md#subtree-geometry-on-metal) for cache limits and comparison instructions.
