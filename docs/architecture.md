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

The native MLIR implementation lives in `mlir/`. `xrack-mlir` owns the module and context. References to operations and SSA values remain valid for the lifetime of the module.

## Internal module boundaries

`xrack-core` contains GPU layouts and primitive values. The adapter in `xrack-syntax/src/uniforms.rs` maps source types to shader fields. Code generation depends on parts of the runtime for shared projections, while normal Bazel UI generation excludes the interpreter, test driver, window host and renderer. `tools/ci/check_boundaries.py` checks these edges.

The scalar table in `bindings/host/types.json` supplies generated Rust, Python, C++, Swift and Kotlin names. Model support and C++ availability are explicit. Structural records, tagged enums and method signatures still come from the module's host interface. Run `python3 tools/ci/host_types.py --write` when changing shared names. The checked-in sections make the C++ SDK and Python wheel self-contained.

`BindingPlan` on an intrinsic declaration chooses how a property is projected into a runtime value. AOT resolves the plan during code generation and the interpreter stores it during loading. The semantic checker uses the same plan for alternative wire types. For example, `SceneView3D.model` can use a record list or a prepared scene. `PropertyEffect` separately describes whether geometry may be reused. The two backends keep their own typed accessors and share the runtime's domain algorithms.

`Value::MeshNode3D` keeps names, paths and transforms behind an `Arc` to reduce the size of every `Value`. The frozen Python wrapper shares this allocation with the interpreter. Cloning the handle adds an atomic reference count operation. Cloning a `Box` would copy the node and its strings. A UI-only `Rc` would require a separate owned copy at the Python boundary. The overall `Value` still includes UI-thread models and stays on the UI thread.

Construct a dynamic value with `Value::from(node)`. AOT getters continue to return owned `MeshNode3D` values. Rebuild generated Rust against codegen ABI 123.

### Update plans and cache ownership

The [item schema](../crates/xrack-syntax/src/item_schema.rs) declares the strongest allowed effect of each intrinsic property. The native MLIR verifier tables are generated from those declarations, including the parent kinds that measure fixed-size children independently of their contents.

| Layer | Responsibility |
| --- | --- |
| MLIR | Prove facts about the authored binding and its surroundings. A verified update can carry `xr.update_effect` and a conditional `xr.layout_guard`. |
| AOT and interpreter | Decode the same one-byte [UpdatePlan](../crates/xrack-mlir/src/plan_attributes.rs) per element during Rust generation or program loading. Folded literals and evaluated values share that plan. |
| Rust views | Use unconditional declared paint and accessibility rules. Embedded generated components retain their own plans, mounted identities, events and registrations. |
| Runtime | Track reactive reads. Compare actual changes with [NodeChanges](../crates/xrack-runtime/src/node_changes.rs), including measurement, transform, clipping, input, paint and accessibility. Only permissions shared by both snapshots apply. |
| Layout | Check the viewport, interaction and observed dependencies. Choose direct reuse, reprojection or layout, then publish the matching scene and geometry as one frame. |

The plan holds permissions for property families. Each changed key must independently match its declaration. A fixed text proof still requires plain text and valid dimensions on both snapshots, and a specialized parent can veto reuse. An image with no size proof can still retain geometry if the runtime establishes matching intrinsic dimensions. The runtime checks actual window layers even after a host overrides the compiled render mode. Missing or unknown metadata takes the runtime checks. A plan never skips publishing a changed value.

Reactive subscriptions and cached values belong to the runtime. The layout cache owns prepared geometry and virtualized content. Neither backend retains a second layout cache. See [frame diagnostics and parity tests](testing.md#frame-preparation-and-layout-regressions).

### Native Rust view boundaries

A [native view](cargo.md#update-a-rust-subtree-independently) has a local builder and a composed scene. Both use runtime `Property` tracking. The local builder reads only the state needed to create its own widgets. Its [template](../crates/xrack/src/ui/application/scope.rs) records insertion paths and timer order for deferred children. The enclosing scene observes each immediate child's output. An edit therefore invalidates the child and the composition of its ancestors while unrelated builders stay cached.

[Typed property inputs](../crates/xrack/src/ui/binding.rs) use the same dependency tracker. A constant is written as the widget is built. A reactive setter stores a read function and a property key. A single input on a plain leaf uses the node output tracker directly. Multiple inputs, nested placements and projections track reads separately so changing a child does not reevaluate the parent’s properties. The authored node holds the values. Setters call `Node::set_property` so the shared invalidation rules still decide whether layout can be reused. Only explicit `bind_*` links install input writers.

A bound widget keeps its mount and handlers. After composition the runtime projects virtual lists and 3D views from the authored values and refreshes clock registrations. Timer slots are allocated in mount order even if the running state is deferred. A generated component retains its MLIR plan when Rust changes its placement or supplies children to a slot.

[`State::select`](cargo.md#subscribe-to-a-field-or-a-derived-value) gives a projection its own runtime `ChangeSignal`. A selection owns its source, and the source keeps only weak references back to its selections. A read tracks the selection signal. Each update compares observed results and installs new values before notifying listeners. Dormant selections drop their cached value on the next write and sample again on demand. Whole-state readers retain their existing behavior. The runtime still owns dependency tracking and invalidation.

Composition checks the direct child placements of each affected scope and uses copy-on-write along changed paths. It does not rerun clean child builders. The cost still depends on the immediate view count and the width of copied child arrays. 3D projections subscribe to their own authored children before preparing a viewport. Timers stay in declaration order and are filtered out of the published visual tree. Native views preserve embedded component routing and share the same `Node`, `UpdatePlan` and `FrameCache` as the rest of XRack.

A change to an element binding usually crosses three stages. The following entry points keep the order of those stages visible.

| Stage | Where to make a change |
| --- | --- |
| Source validation | `xrack-ir/src/semantic/element.rs` sets up the element scope. The `element/` modules check handlers, links, templates, and scene records. |
| MLIR verification | `mlir/verify/element.cc` verifies placement and visits members in declaration order. `element_bindings.cc` and `element_controls.cc` validate individual bindings. Counts and conflicting targets belong to the current element. |
| Execution | `xrack-codegen/src/component.rs` assembles the Rust component. `expressions/` emits operations. The interpreter decodes the same operations in `xrack-interpreter/src/load/`, with one cache for shared expression values. |

For editor support, `xrack-lsp/src/completion/imports.rs` owns the workspace and module lookup. The modules in `imports/` share token context and row parsing. Use the workspace when resolving another file so unsaved buffers take precedence.

Scene and physics code stays in `xrack-runtime/src/scene3d/`. The hierarchy owns placement and inverse transforms. `physics/authored/records.rs` converts host records, then `physics/authored/reconcile.rs` validates a complete batch with shared access to the simulation before applying changes. The simulation queues transitions. `physics/transitions/routes.rs` resolves mounted listeners and releases the simulation borrow before calling application code.

## The Item interface for built-in controls

The language surface of a built-in item starts at `ItemKind` and its declaration in `xrack-syntax`. The compiler combines declarations with the semantic rules for shared capabilities and model-dependent properties. `xrack_ir::builtin_schema` builds a `BuiltinSpec` for each requested kind on demand. Completion, hover, signature help and the generated API reference all use these descriptors. The compiler can still validate a single binding without enumerating the entire catalog.

`mlir/item_schema.rs` emits a table of shared fields and a sorted index for each built-in and delegate. The dialect checks handler signatures, access modes and binding types against that table. It also checks structural constraints before general binding diagnostics, so an invalid parent or model field points to the underlying error.

MLIR stores names so files remain portable. The interpreter resolves visual binding names to process-local `PropertyId` values when loading a program. Rust code generation uses the same IDs when choosing the code for a binding. `NodeProperties` stores intrinsic keys by ID. The same key is used for a named lookup, an interpreted binding and a generated constant. Custom properties that have no intrinsic ID retain their original names. They stay local to the node. Layout and drawing can read intrinsic values by ID without hashing names. Regenerate Rust UI code after changing the runtime ABI. [How to add a built-in control](development.md#adding-a-built-in-control)

`xrack-layout/src/item/mod.rs` Definition `Item`. Controls provide size, widget placement, drawing requests and special events by `measure`, `arrange`, `paint` and `event`. New built-in controls are registered `item/builtin.rs` by scene node `kind` and the required method is covered by the corresponding module. `item/combo_box.rs` contains an example of four methods used simultaneously. The default is achieved using a common absolute layout and generic drawings.

`Item::layout` Select container algorithms for shared layoutrs. `Item` also provides focus eligibility, hit range and special reading order. For example, the tree control calculation expands or selects the action, enter the router processing focus, scroll and hit the target identification. menu item provides row type and keyboard navigation through `MenuItem`. Drag the control to declare the source or landing role, and capture and cancel are managed by drag session.

`ItemRef` Use pairs `Node` and `LayoutNode` from the current frame. Ordinary drawing, batch processing, layer retention and damage redrawing are done through the same `ItemPaint` judgement control. Render to execute the drawing request, which belongs to `Component` execute properties updates and returns.

The pointer position in `ItemRef::local_rect()` and `ItemEvent` is the top left corner of the control. `local_to_window()` and `window_to_local()` Use ready ancestor transformation. `map_to_item()` Converts the coordinates between the two in the same window frame. The reverse map returns `None` when the variable is irreversible. Layout and cropping algorithms continue to access layout coordinates via `LayoutNode`.

The layout crate `input/`, `overlay/`, `view/`, `text/` and `engine/` store these shared realizations. Rendering crime drawings with `items/`, `frame/`, `text/`, `image/` and `scene3d/` tissues. Selective values, models and callback syntax for running time can be found `controls/`, `views/` and `component/`, for example `xrack-runtime/src/controls/combo.rs` models and submission rules for handling drop-down options.

## Instance identity and frame updates

### Native property observations

`xrack_runtime::PropertyTracker` is a leaf in the same dependency graph used by lazy bindings. A Rust host can call `tracker.evaluate(|| ui.get_count())` on either a generated component or an interpreted getter. The next change to an input read during that call invokes the tracker's wake function once. The wake function runs inside invalidation and must only schedule work. Calling the getter, editing state or running application code belongs on the next UI turn.

The [native host](../bindings/host/lib.rs) holds a weak reference to the observed instance. Its getter tracks the currently selected branch, row edits and nested model contents. The Kotlin and Swift adapters post to the main queue, compare the decoded snapshot with the previous one and notify subscribers only if its contents changed. Replacing a list with an equal list updates dependencies without notifying the subscriber. Unsubscribing detaches the graph edges and invalidates pending deliveries. See [mobile property observations](mobile-sdk.md#observe-a-property).

### Scene updates

AOT and the interpreter assign the element identity in the example of the component and in the repeated row with the status. The scene node saves non-owned identities and static shared subtrees can continue to be reused across examples. The path within the frame can be changed with the rearrange. The frame is prepared to first verify the path of the capture and then search for new locations by example. The index is only constructed when repositioning or identity search is required. Use the position cache to repeat the attachment by pressing line keys and chute resolution through the same interface.

The ability to generate virtual lines, subsections and options is held by the example of components. The layout is based on the current projection search service, which produces subnodes according to the current viewer and column range. The weak references in the scene node and in the reserved layout are invalidated with the release of the component.

The component example holds visual observation properties, two-way offset endpoints and control input bindings. The scene and layout borrows the endpoint, and the scrolling in line resolves the endpoint during consumption. Window maintains the current input, scroll and actual media session. Retains old scenes to continue to use already projected drawing data, such as video frames and texture cache keys.

Timers, animation pictures, media and raw dialogue boxes are registered and published in the module example. The window resolves the current registration through a ready frame and determines the schedule according to visibility, usability and tailoring. The reference to registration in the old scene lapses after the example has been released or the registration has been replaced.

The native window, embedded view, editor preview, and headless `UiDriver` each own a `WindowSession`. The host publishes logical geometry before rendering so bindings see the new content size immediately. The session applies insets and layout direction, tracks typography changes, and prepares a matched scene and layout through `FrameCache`. Hosts supply their own clocks and text metrics. They reconcile input before publishing observations and synchronizing timer registrations from the presented frame.

Generated Rust Live bindings retain the compiled host interface for the lifetime of the session. Both startup and reload check the active component's required properties, callback and signal signatures, and reachable record and enum payloads. Additional UI properties can change between saves. Their values carry forward only when the name, write access and full type still match. A standalone `ReloadableInstance::new` keeps the exact active-component check. The full interface check used by native SDK bindings remains strict. Read-only model handles preserve row keys and notifications. Rows exposed to the host also restrict write access to nested models.

## MLIR pipeline

`OperationRef::kind()` maps the native MLIR identifier to `OperationKind` for analysis, asset resolution, Rust generation, and interpreter loading. Add operations to `mlir/Xrack.td` and `xrack-syntax/src/operation.rs` together. The dialect uses the expression trait on `XR_ExpressionOp` and `//mlir:operation_schema_test` checks both the operation names and the expression set.

```text
.xr → ANTLR4 Rust parse tree → Rust AST
    → semantic analysis → TableGen builders → xr dialect (UI IR)
    → MLIR verify + XR schema checks
    → xr-collapse-private-aliases → xr-fold-constants → xr-simplify-expressions
    → xr-fold-record-projections → xr-simplify-visuals → canonicalize → CSE
    → xr-prune-constant-states → xr-simplify-state-transitions
    → xr-merge-state-cases → xr-materialize-static-states
    → xr-prune-expressions → xr-remove-unused-properties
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

`xrack-parser` calls the generated `document()` and constructs the `ast::Document` defined directly from the context of the typed rule `xrack-syntax`. It collects syntax and syntax diagnostics and maintains a base type. `--emit ast` allows you to view AST for single files, and the compiler also resolves the import and merges the document.

`xr` The dialect is the UI IR for the compilation of the main link. Semantic analysis validates the AST member and gives it to the original MLIR Builder. `xr.instance` Use a symbol to refer to the specified components, `xr.read` and `xr.assign` to carry the attribute-owned elements or examples after the resolution. MLIR checks the reference to the target, the attribute type and access rights. Expressions are of the types SSA Operant/Result and `!xr.int` and the source location is maintained as MLIR location. Rust backends search for definition of operan through MLIR C API, and generate expressions in the position where you get, bind, or assign to keep the reading and writing order of inert requests, short circuits, and echoes. `--emit hir` Provides a front-end debug view.

`mlir/Xrack.td` Use the TableGen ODS definition `xr` dialect. Bazel Generates the operation and type of C++ builder and checker by `mlir-tblgen`. Rust transfers the generated `Op::create` and `Type::get` by C ABI to the SSA handle, type, attribute and location. MLIR printer is responsible for generating text `--emit mlir-raw` and `--emit mlir`.

`int` The addition, subtraction, multiplier and weight are marked 64-bit around, and the interpreter and generated Rust use the same rules. An error occurred when the integer division and the balance were divided by zero or the minimum integer was divided `-1`. The interpreter returns an error, the generated Rust triggers a Panic with the same wrong text.

When loading the MLIR text, dialect verification, constant folding, interpreter and Rust code generate a common floating point font decode. Limited hexadecimal writing (for example, `0x1p-10` ) and negative zero are read at original values.

`xr-fold-constants` Collapse integer algorithms based on the same rule and also folds the expressed float and length algorithms, comparison, Boolean expression, integer float, percentage transfer ratio, integer and Boolean spin string and constant string aggregating. The integer division and extraction that causes error, and the expression that produces a non-limited floating point result retains the original operation. `xr-simplify-expressions` Removes the constant operation `x + 0`, `x && true`, `!!x` and empty string aggregating, etc. while retaining the requirement for dynamic operational numbers. `xr-simplify-visuals` Remove the constant element guard and keep the element and its event path.

`canonicalize` Simplify the constant condition selection, `CSE` Merges the same fonts of the same type. `xr-prune-expressions` Cleanup optimized without user expressions such as constant short-circuited `xr.call`. An independent call `xr.invoke` indicates that dynamic conditions may require value even if they are the same arms. `--emit mlir-raw` The result before the output is optimized, `--emit mlir` the result of the optimization of Rust backend consumption. The compiler returns token stream, `xrackc` only converts to text when writing `.rs` files or standard outputs.

`xr-simplify-expressions` will also recast the selection expression of the Boolean font branch to a short-circuit operation, for example, `condition ? value : false` to `condition && value`. Skipped branches remain inert for value.

`xr-fold-record-projections` Replaces a record field that is completely constructed from a word to a word, and also supports the reading of embedded fields through private, non-written properties. Replace and continue folding algorithms and bindings that rely on the field, removing unquoted private constant records during the clean-up phase. Keeps the original search path for writing properties, two-way links and records with dynamic fields.

`xr-collapse-private-aliases` Collapse the private aliases chain within the same component, which is stored to the root properties, into a direct reading and writing, and the public aliases can still be accessed by their original name. Corrupted constant properties that are read only by private aliases can also continue to be involved in constant diffusion.

`xr-remove-unused-properties` Removes unread private attributes that are not written or linked. The removal of binding followed by initialized expression tracking can remove the useless private chain together. Open attributes and writable endpoints continue to be stored in their original storage.

`xr-plan-fixed-text-updates` Updates to the content of the marked text with fixed absolute width `Text` and `Label` need only be redrawn. The eligible window frames can be re-engineered and the barrier-free tree can still read the latest complete text. Layout measurements also use a visible width, with font layouts reserved for the drawing phase. Retains the general invalid path by binding on natural sizes or sizes affected by state, animation.

`xr-materialize-static-states` Rewrite the word visual status selected unconditionally for the compilation period into a normal binding. Grids, element size equivalents can continue to be involved in static scenario planning and the old bindings that are covered can be cleaned up. Selectors that contain dynamic values, component input overlay or state transitions continue to follow the original path.

`xr-simplify-state-transitions` Deletes the always disabled switch and saves the constant enabler check. `xr-merge-state-cases` Merges the adjacent state of the same selector and overwrites the target with the same SSA value. Merged conditions are short-circuited in the order of the declaration, and only one overlay operation is kept for multiple states. There is still a status group that keeps an index for each state.

`xr-specialize-empty-repeats` Generates a stable placeholder for common duplicate items that can be shown to be empty and for which the subtree has no address node or status registration, and saves the Rust backend for repeater storage and request. Virtual view retains the template.

`xr-specialize-static-repeats` Compiles an inert scene snapshot of up to 128 rows of anonymous integers with constant content and no interactive status. Generates Rust and the interpreter to construct templates only once, store them with snapshots and subnodes, and keep the key and normal layout or location container for each row. Virtual view creates rows by visible range.

`xr-plan-static-z-order` also records static sub-items that are already listed in the order of the declaration, so that the layout follows that order directly. Modifys the scene node to invalidates the static sequence tag.

`xr-fold-constants` can be read by folding fields constructed from a font volume `Date`, `Time` and `Font` containing read on private unwritten properties. `Time` The time, minutes, seconds range at running time is unified. Visual binding caches also identify records and these types of landmark fields, which can be read with an equal price binding or lifting of fields unrelated to the line.

`xr-share-visual-bindings` is the same structured and shared visual expression mark `xr.visual_cache_group` in the same component render field or in the same duplicate template. For example, two `Text` `text: "Count " + root.count;` will share an inert `Property<String>` cache. Shared expressions can refer to constants, root properties and current line parameters. Saves by line the cache of the current line, and expressions containing callbacks or navigational readings are still sought independently.

Visual binding sharing and circular non-variant upgrading also recognize responsive gradients and fluent translations. Multiple use points can be used to share a coloured array or translation results, and subject colour, translation parameters or language changes fail by relying on tracking. Expressions that are independent of line parameters only require value when they are actually used for the first time.

`xr-hoist-repeat-invariants` Place visual bindings fully independent of line parameters on the inert cache of components, which can be shared by repeating intra- and extra-facility bindings in the same component. The empty list does not have a line-level request, read `item`, `index`, or keep the original request in the form of an expression with sub-element status or callback. `xr-specialize-hidden-visuals` Reduces the rendering of constant false conditions to `Node::hidden()`, saves the generation of unattainable rendering subtrees, and maintains node slots and event paths.

`xr-hoist-repeat-subexpressions` also lifts invariant prefixes in mixed bindings, for example the prefix of `("Caption " + root.caption) + item`. Evaluation stays lazy at the original branch. `xr-cache-static-subtrees` lets repeated instances share immutable scene data until a write detaches it.

`xr-plan-update-effects` reads the generated `PropertyEffect` for each binding. The native pass keeps the checks that need IR data, such as whether a render mode can move between window layers. Both backends publish new values on the scene, even when the layout can be reused. For example, `SceneView3D.render-scale` changes texture resolution while `width` changes geometry. Materialized virtual rows and changes to viewport inputs still require independent checks.

`Node::set_property`, `remove_property` and `set_properties` invalidate only dependent snapshot caches. Unrestricted mutable access also covers changes to the children, so it clears structural plans conservatively. `NodeChanges` compares the ordered property keys of two snapshots. Layout stops at the first relevant difference. Scene tracking collects measurement, transform, clip, input, paint and accessibility changes in one pass. A change limited to a declared and marked accessible name leaves pixel caches valid. Live inspection reports it as `sceneChanges.accessibility`.

`xr-precompile-static-paths` Mark constant `Path.commands` with the resource phase re-engineered to the existing solver to generate line segments and source coordinate boundaries and embedded in Rust. The drawing phase is still based on the actual size, `fit`, frame and fill transformation paths. The dynamic command continues to be parsed by running-time values. `xr-plan-static-grid` Anticipated cell position for sub-structures, visibility and fixed range `GridLayout`. The layout still measures text, allocates orbital sizes and maintains an index of the original scene. Handwritten nodes, dynamic grids and edited grid snapshots continue to use the same running-time biting algorithm.

`xr-cache-static-gradients` The colour marker and angle are constant gradients. The same constant gradient shares an inert initial coloured array in the generated Rust module. Gradients relying on responsive properties are still updated with the properties. `xr-share-static-subtrees` Allows the same anonymous static sub-tree to share a copy of the snapshot while writing. Keeps the independent handle of the example of the node bound by the layout geometry or focus.

`xr-plan-repeat-rows` Allows eligible common duplicate entries and virtual lists to be used to reset a line cache. The branches of binding and conditionality record their own dependence. Recreates the line that actually reads the change value or index when the model is updated or changed. When executing the callback provided by the host, the line continues to seek value at the time the component is updated to preserve the reading and side effects on the host state.

When the scene changes continuously, the scrolling container repeats the line layout of the independent life, skips the entire scrolling content cache that is scrapped at each frame. When the scene stabilizes, the whole cache is restored, and the layout is moved directly by rolling.

Linear layouts accumulate natural dimensions and sub-positions with double precision. When the size of the packaging corresponds to the natural size measured, the preferred size of the sub-section is retained to avoid the rounding of the floating points in the large rolling area to the historical rows.

`xr-plan-fixed-image-updates` Reuse the image layout and skip the inherent image size measurement when the absolute width of the normal `Image` can be shown to be fixed. The adaptation, tailoring and mapping of the new map still read the current resource. The nodes that rely on the intrinsic dimensions of the picture continue to update the layout as resources change.

Bazel uses `rules_rust_bindgen` and clang/ libclang `c_bindings.rs` of the same LLVM 23. `xrack_mlir_bindings` Use it as a crime root file for project maps `xrack-mlir` and Rust Analyzer. Rust holds a primary module on which construction and optimization are done. The C++ interface is responsible for registering dialects, calling the generated bilder, configuration pass and cross-operation.

MLIR's AnalysisManager Cache Properties Reference and scene analysis. Read to continue folding when the primary value of the private nominal property is constant and there is no assigned value or two-way link. Unquoted constant private attributes saves storage. State cropping keeps the first constant branch to reach, and remagnifies the index used to overwhelm and rotate the field.

A fixed brother node can be carried with a precalculated `z` order, which is used in the layout and the index of declarations is maintained. The valid component-type virtual line press `RowKey` caches the visible line scene, and the template that reads the location index is re-claimed when the line moves.

When scrolling, the layout caches the local layout of the table cells of the eligible list row and the tape tree. Line identity and table logic bar determines the cache position, and each frame is repositioned and cropped according to the current deviation. Emerging items on the edges of the vivo, changes in size and transformation or complex tailoring still follow the normal layout. Generates Rust and the interpreter to access this path through shared renderers.

The table repeats the column width solution under the same scene and the same view width. After generating the cells of the current rows and columns, you continue to use the already defined surface header and frozen column geometry of the same frame. The compiler shares the storage of the column definition with the interpreter, and the tablehead is drawn to check whether the column intersects with the viewer, and then calculates the exact cut range of the column.

Single-line controls obtain the required measurement of text in alignment when displaying text. Left alignment directly uses the starting point of the content area. Edit, select and auto-completion using the full cursor and font geometry.

The static sub-tree in a smooth or transparent animation also uses a local layout cache. The host uses the Cache Layout of the Clip place according to its current position, the hit test and the drawing of the updated coordinates. Changes in size, text, font and other layout input are remeasured. The absolute location and width of the nodes can be calculated directly from the outer frame, and the internal layout is still measured at the size available.

`Transform2D<From, To>` Saves a 2D imitation transformation with a fixed matrix and vector of nalgebra. The layout saves the local transformation of nodes, accumulates the transformation of logical pixels in windows, and its reverse matrix. The hit test and the ancestral shearing chain use this map. The modified encirclement box is used to see the boundary, and the precise tailoring uses the changed shape. Draws a conversion factor at an interface that combines the same local transformation to the current target pixel space. The screen and the offscreen target DPI are both effective at this rendering border.

Raw windows, previews and test-driven common frame preparation caches. The window and preview use their respective frame time through the same animated sample entry. The results of the preparation are reported in a series of rendering samples, which can be used for re-use by the Regional Distribution Bureau and for re-drawing the same scene.

Rendering scenes with parent example, declared location, dynamically mounted identity and `RowKey` against the previous frame. The remaining off-screen lines in the model can retain node identities and caches in the budget, and the model will be deleted and its identity will retire. Enables `XRACK_PROFILE_UI=1` real-time additional sampling to read structure, measure input, transform, crop, draw and input changes. On `XRACK_RETAINED_GEOMETRY=1`, static non-transparent graphic groups that meet the condition for cropping and drawing can keep composite textures across the frame and check layout and pixel sampling positions when moving.

Customizes the temporary GPU texture pool for mapping and retaining geometric commons. Texture enters the available list after the corresponding GPU is submitted, and the texture of complex scenes is still managed by their respective rendering life cycle.

Shares whether virtual lists, window floats, connected scrollbars and font selections are included in the scenario node cache subtree. When you prepare a virtual list, you can skip non-related sub-trees such as General Message and keep the original shared node. When the scene node is separated and modified, the cache of the node is removed. The position of the scrollbar, the visibility of the float and the interaction are still determined by the layout of the current frame.

`StackView` The slideshows can reset the off-site grid to the GPU texture, then reset the frame texture and update the bit shift and cropping. Animated interruptions continue to present frames and textures are recovered after release from the off-site snapshot. GPU texture can also be used for transparency subtrees with static drawing nodes only. When fully visible sub-trees are moved to the whole physical pixels, the relative layout and cropping is checked, the original texture is used and the bit transfer and transparency is updated. The texture is updated by content, size, sampling location, font or theme change.

The shadows of the static sub-tree can be kept in text with text, and the textual range contains a vague extension. A mixture of the whole set of transparency when synthesized; Altitude verification contains shadow ranges. Shadow parameters, sub-node content, or the required cropping changes are recaptured or general drawings are taken.

The external shadow can also be separated by the cache over texture. The contours of the same dimensions, round angles, edges and source transparency can be shared textures, and colours are applied in synthesis. The wide and blurry shadow that extends to zero and is not more than 50% transparent allows direct linear sampling and the same texture to be applied in decimals. A sharper or more contrasting shadow matches the sample position with a rounded graph within the device pixels by `1/256` pixels. When the text changes consecutively, the shadow is used and the text is stabilized before the whole text is retained. Only local layouts of fixed size nodes can be used to influence text updates drawn.

Desktop renderingers can record the continuously changing sets of transparent sub-trees in a separate area of the same temporary texture, which can then be synthesized in order and in transparency. The temporary area is bounded by the device pixels, where the original drawing coordinates are retained and the decimals are applied to the synthesis. The collection is enabled and distributed according to the number of clusters and pixel area in the previous frame, using the general transparency layer for a single group. Temporary texture and permanent texture shared the visible budget. (a) Submit the recorded temporary area first in case of a resident capture that requires immediate submission; The same texture can continue to be used in the successor area of this frame. Complex shears, excess capacity or unsupported drawings use the general transparency layer.

Rectangular shears a rectangle that is filled with only one pure colour and submitted in batch in the original drawing order. The color texture within the frame of the straight-angle rectangle of pixel alignment; A small rounded rectangle shares texture atlases that retain anti-saw cover. The symmetrical shift allows the sharing of rounded graphs at the same device pixel sampling position. The interim transparency layer can also be processed in a rounded batch. Paths continue to be used for mapping exceeding capacity, cutting with additional decimals or using gradients.

The rendering records the same cropping and transformation range between the layout and the GPU command code. The list order is maintained and the material and resources determine whether the adjacent items can be merged. Pure rectangle repeats colours or rounded drawings. The same normal PNG texture, pixel alignment and shared sample status images can be used to synthesize a batch. Normal text, within a single cropping range, synthesizes glyph run with compatible lines of the same brush, the same static font and no overlapping ink tracks. Images and text reproduces existing GPU textures and font atlases, respectively. Crop, transform, draw complex controls and customize GPU commands to end the current list and then start a new batch with the next figure. GPU expands its own texture to the node, and the canvas samples the texture in the drawing order by the graph. Keeps the original order within the current range, and the GPU vertex is still generated while you are drawing.

Pixels align, and complex `Path` rectangles can be used to refill gPU over texture. Pure colour and a mechanism of linearity and gradient sharing with uniform alpha. Enter the source alpha when creating the overlay texture, and the frame is coloured by current position and colour on the GPU, and fills and frames in order. There is a gradient, transformation or non-rectraction crop between the colours using a direct vector. Cover texture, transposition and transparency layers share a visible budget, and cover texture also limits the number of additions per frame. The following is a compression of the rolling frame preparation, the drawing of submissions and the waiting time for the completion of the GPU, and the synthesis costs of the page rotation.

Desktop long rich text draws the font ink and decorative line ranges in the local coordinates of the cache text. Reuse these ranges on scrolling, scaling and rotation, and convert the anti-saw cortex amount to the current transformationed reverse matrix, repositioning the visible fraction. A complete paragraph layout is available to selections, links and accessibility. Font configuration, registered fonts, and text clip changes update ink track measurements. The layout caches are charged on the basis of the actual allocated footage and selection data to control the memory occupancy of long documents.

The natural dimensions of the rich text are measured and the results of the shared layout are selected. If you want to choose, fill the word position only for the absence of the geometric selection. In the same layout, the same text and style segments can share these positions. Cuts the cache by which documents are retained, using the saved text and snippet metadata occupation, and long documents can be drawn by visible range.

When you update at the end of a long document, a complete paragraph with text, styles and links can be reused with layout, selection geometry and ink range. Re-formulates the full text when the limited height, cut-off, vertical alignment depends on the overall height of the content or the font reverses.

```sh
bazel build //tests:gpu_test
"$(bazel info bazel-bin)/tests/gpu_test" --ignored --nocapture --test-threads=1 benchmark_
```

Run LLVM FileCheck with `bazel test //tests:mlir_filecheck_test`. Use the `tests/pass_cases/` example, support `.mlir` and `.xr` files. Validate the optimized result with `CHECK` and `RAW` at the same time verify the IR before the optimization. Tests to optimize primary IR and lower IR from DSL by the same stream line.


### Model index, string spell-back defaults

The model projection of a string field shares the index maintained by the field. `Model.lookup` Read with precision keys and subscribe only to the corresponding key groups. The model updates the affected index when adding or editing, inserting, deleting and reordering the corresponding suffix. Substrings filters re-incorporated keys in the index, and string sequences follow the line order of the key groups. Multiple projectors share snapshots of changes in the same line, and visible acquisition of model snapshots of ownership continues to copy line values.

`xr-fuse-string-concats` Collect continuous video additions after visual cache planning. The two backends are left-to-right, static clips are available for borrowing, and the result string is assigned to the total length. A collage can be used to share caches when a normal root attribute is read, without having to copy each paragraph of the text first. The planned cycle variable is still read from the original cache. Runtime scene node shared attribute storage, normal host properties and return values are still used for Rust `String`.

The scene analysis is also a certified non-synthesis backmark default cache. Candidates are only allowed for constants and simple expressions, and read the private attributes of the current component, which is limited to the direct initialization of a text volume. The default trackes the properties that you actually read. The registration of the host is carried out as usual, and the change in registration would invalidate the binding that relies on recall. The colours of Label and StyledText and the link colours of StyledText can be reused.

Set `XRACK_RETAINED_GEOMETRY=1` to enable an experimental GPU rectangular geometry cache. Compatible pixel alignment is not transparent batched to preserve the top point buffer at local coordinates. Integers can be used as buffers when they are flat and local geometry and colours are the same. Batches are drawn back through separate GPU textures to preserve the cropping and drawing sequences. The path is currently matched by local geometry and colour, and texture is still frame-by-frame.


Ordinary containers that do not drive can also participate in local layout caches. Virtual line cross-scenario version to check the cache by line identity, size, inheritance status and layout input. Changes in text or other layout changes reorder the relevant range.

Rectangular geometry is present in a virtual line `RowKey` that distinguishes the view and continues to validate local geometry, colours and dimensions. The line that rolls out of the window can be used to retain the GPU buffer within the budget and reuse it when you return. The shared attribute string is also used for `Strings` operations. A simple pure function with a reference achieves the planned optimization by a verified default, the intra-AOT call path, and the interpreter directs the default expression. The call may still be replaced by the host.
