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

Open `tests/contrib_rating_bar.xr`. The generated control has three square markers, a two-way `current-index` and a `changed(index)` handler. Clicking the middle marker selects 1. A second click leaves the callback count at one. Change the marker drawing in `rating_bar_marker` to give the picker its own appearance. Keep the hit bounds consistent with its geometry. Use the rebuilt compiler and renderer when previewing a new kind.

## How it works

The generator allocates the next stable dialect ID and creates a declaration based on [PAGE_INDICATOR](../../crates/xrack-syntax/src/item_schema/controls.rs). Check for ID conflicts when rebasing. The header `RATING_BAR => IndexedSelection` selects shared layout, input, accessibility and backend behavior. The `Focusable` capability exposes focus operations to the language and verifier. The contract needs an integer `count`, boolean `interactive`, two-way integer `current-index` and `changed(index: int)`.

[Selection](../../crates/xrack-runtime/src/controls/behavior/selection.rs) reads availability before count and current index. It rejects an invalidated input and publishes the write before the event. The [test](../../tests/parity_navigation.rs) exercises stale input. If your control needs different semantics, implement a dedicated behavior and bind it in both backends. Keep schema effects conservative until invalidation tests establish a narrower effect.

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
