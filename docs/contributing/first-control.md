# First built-in control

Follow [PageIndicator](../../examples/navigation/navigation.xr) for a zero-based indexed picker. A composite `.xr` component is enough for app-specific styling. For an independent Rust item, see [CustomItem](../controls.md#customitem).

## Generate a working picker

```sh
bazel run //tools/dev:xrack_dev -- new control RatingBar --dry-run
bazel run //tools/dev:xrack_dev -- new control RatingBar
bazel test //tests:interpreter_parity_test --test_arg=contrib_rating_bar
bazel run //crates/xrack-lsp/vscode:grammar_generator -- --update
bazel build //site:pages //crates/xrack-renderer-wgpu:xrack_renderer_wgpu
```

Open `tests/ui/parity/contrib_rating_bar.xr`. The generated control has three square markers, a two-way `current-index` and a `changed(index)` handler. Clicking the middle marker selects 1. A second click leaves the callback count at one. The generated test also checks three square markers on the first draw and on replay in both backends. Change the marker drawing in `rating_bar_marker` in the [retained page indicator](../../crates/xrack-layout/src/item/page_indicator.rs) to give the picker its own appearance. Keep the hit bounds consistent with its geometry. Use the rebuilt compiler and renderer when previewing a new kind.

## How it works

The generator allocates the next stable dialect ID and creates a declaration based on [PAGE_INDICATOR](../../crates/xrack-syntax/src/item_schema/controls.rs). Check for ID conflicts when rebasing. The header `RATING_BAR => IndexedSelection` selects shared layout, input, accessibility and backend behavior. The `Focusable` capability exposes focus operations to the language and verifier. The build tool assigns the [same typed property block](../../crates/xrack-runtime/schema/mod.rs) to every `IndexedSelection` declaration. It checks that the picker inputs still agree on type, access, preparation and defaults. The contract needs an integer `count`, boolean `interactive`, two-way integer `current-index` and `changed(index: int)`.

[Selection](../../crates/xrack-runtime/src/controls/behavior/selection.rs) reads availability before count and current index. It rejects an invalidated input and publishes the write before the event. The [test](../../tests/ui/parity/parity_navigation.rs) exercises stale input. If your control needs different semantics, implement a dedicated behavior and bind it in both backends. Keep schema effects conservative until invalidation tests establish a narrower effect.

Check the [full built-in guide](../development.md#adding-a-built-in-control), update the example and docs, and verify the new entry in the generated site. Run `bazel test //crates/xrack-lsp:xrack_lsp_test //tests:compiler_test`. Add a GPU test for the custom appearance.


## Choose an existing behavior

Every public kind and delegate selects a [ControlBehavior](../../crates/xrack-syntax/src/item_schema/behavior.rs). Search for another declaration with the same behavior before adding a new one.

| Example | Behavior | Shared rule |
| --- | --- | --- |
| Button, RoundButton, ToolButton | `PushButton` | Checkable state depends on links and group membership. |
| TextInput, LineEdit | `TextEntry` | Store text and validate submission. |
| TabBar, TabWidget | `TabGroup` | Resolve selection, movement, closing and reselection. |
| ListView, GridView, StandardListView | `ListSelection` | Use a key for keyed models and the selected index or value otherwise. |
| TableView, StandardTableView | `TableSelection` | Route cell selection and row movement with stable row identities. |
| Calendar, MonthGrid | `CalendarSelection` | Track the selected date and displayed month. |
| RangeSlider | `RangeSlider` | Keep the lower and upper endpoints separate. |
| Text, Image | `Display` | Leave control storage empty. The layout item chooses measurement and drawing. |

The [field resolver](../../crates/xrack-resources/src/visual.rs) inspects actual links, models and actions before allocating storage. The [input router](../../crates/xrack-layout/src/input/router.rs) returns typed operations. The host supplies only its platform effects. For a new behavior, update the exhaustive storage and layout matches. Add a test of the declared properties in [builtin_contract.rs](../../crates/xrack-lsp/src/tests/builtin_contract.rs) and a paired interaction test for any new action.

Delegates keep their declared interface. The compiled item uses its base control for interaction. A picker popup stores the selected value on its declaration and renders a dialog. Keep these source and scene roles distinct when resolving input.

## Choose the visual layers

Each built-in [TypedItem](../../crates/xrack-layout/src/item/typed.rs) defines two drawing
methods. `paint_role` identifies the family for layout, input, damage and batch
eligibility. `paint` chooses the actual layers. A generated delegate
uses its base control's implementation. Include an explicit role even for a
structural item so future additions cannot silently omit their drawing.

The [visual node](../../crates/xrack-layout/src/item/visual.rs) describes a
surface, content, child clipping and overlays. Use `cx.plain()` for a shared
surface with no extra content, `cx.content(...)` for a typed resource such as an
image, and `cx.editor(...)` for editable text. Buttons can replace their content
without losing the background or focus treatment. See [Button](../../crates/xrack-layout/src/item/button.rs)
and [Slider](../../crates/xrack-layout/src/item/slider.rs) for input-dependent decisions.

Every family participates in [retention](../../crates/xrack-layout/src/item/paint_node.rs).
Equal typed layers share an immutable descriptor. Item-local paths have a
separate cache keyed by mount and drawing inputs. Position, text and actual
resource handles are read from the current prepared scene. A later update
cannot change the drawing held by a previous frame.

The [backend](../../crates/xrack-renderer-wgpu/src/items/visual/mod.rs)
replays the same node for every damage band. It owns glyph shaping, clipping,
texture lifetimes and device resources. Compatible plain primitives may go
straight into the display list. Use the existing resource caches for text,
images, video and 3D rather than storing live layout, editor or device state
in a local drawing.

### Retain local drawing commands

Start with `ItemPaintNode::default()` to supply the whole surface, as
[ToolSeparator](../../crates/xrack-layout/src/item/container.rs) does. Choose
`cx.plain()` to draw over the standard surface like
[ColorPreview](../../crates/xrack-layout/src/item/paint_node.rs).
Pass that node to `cx.retain(plan, inputs, |paint| { ... })`. Include every
value affecting the drawing in the key, including resolved theme colors and
interaction state. XRack checks kind and local size automatically. A virtual
row may reuse a path and a cache entry can be evicted. The closure must
handle an empty node.

Use `paint.fill` for a single color or `paint.rect` for a panel with a
gradient, rounded corners or a border. `paint.replace_drawings` replaces
an ordered list and keeps the prepared geometry of matching shapes. A tint
change can reuse the path. A marker moving between color groups can change
several paths. An external control can use the same drawing operations and
[retain independent runs](../custom-items.md#reuse-parts-of-a-control).

Run `bazel test //crates/xrack-layout:layout_test --test_arg=all_language_items`
to check coverage, and `bazel test //tests:window_damage_test --test_arg=paint_nodes`
to check pixels and frame ownership. See the
[offscreen comparison](../../benchmarks/paint_nodes/README.md) for performance workloads.

### Interactive drawing

[PageIndicator](../../crates/xrack-layout/src/item/page_indicator.rs) uses
the same local geometry as picking. Its key includes selection, the hovered
marker and resolved colors. [SplitHandle](../../crates/xrack-layout/src/item/parts.rs)
retains the divider until orientation, enabled or highlighted style, size or
content changes. When the user supplies child content it clears the default
drawing. Keep focus outlines and children in their usual scene order.
