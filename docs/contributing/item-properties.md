# Adding a scene input to a built-in control

A plain input needs two edits. Declare it in the [item schema](../../crates/xrack-syntax/src/item_schema/mod.rs), then use it in the control. The compiler, language server, native widgets and scene generator read that declaration.

For example, [ComboBox](../../crates/xrack-syntax/src/item_schema/input.rs) declares an editable flag.

```rust
"editable": Bool => Binding default Bool(false),
```

An omitted flag and an explicit false have the same effective value. They differ when applying a default or enumerating authored inputs. The control's field block supplies the effective value. A lookup with the generated key returns `None` for an omitted input.

## Editing a frame

```rust
use xrack_runtime::{fields, Dimension, ItemKind, Length, Node, Percent, PropertyError, Value};

fn sample() -> Result<(), Box<dyn std::error::Error>> {
    use fields::combo_box::{EDITABLE, WIDTH};

    let mut builder = Node::builder(ItemKind::ComboBox, Some("choice"));
    builder.set_field(WIDTH, Dimension::from(Length(240.0)))?;
    builder.set_field(EDITABLE, true)?;
    let mut node = builder.build();
    let first = node.clone();

    let changed = node.edit(|edit| -> Result<bool, PropertyError> {
        edit.set_field(WIDTH, Dimension::from(Percent(0.5)))?;
        edit.set_field(EDITABLE, false)
    })?;
    assert!(changed);
    assert_eq!(first.field(EDITABLE), Some(true));
    assert_eq!(first.geometry().width, Dimension::Absolute(Length(240.0)));
    assert_eq!(node.geometry().width, Dimension::Relative(Percent(0.5)));
    assert_eq!(node.field(EDITABLE), Some(false));

    assert!(!node.try_set_property("editable", Value::Bool(false))?);
    assert!(node.try_set_property("editable", Value::Int(1)).is_err());
    assert!(node.clear_field(EDITABLE)?);
    assert_eq!(node.field(EDITABLE), None);
    let props = node.combo_box_properties().ok_or("missing ComboBox fields")?;
    assert!(!props.editable);
    Ok(())
}
```

Use `set_field` and `clear_field` for declared inputs. A key carries its Rust type and the set of receivers sharing this declaration. For example, `fields::spin_box::VALUE` takes an integer and `fields::slider::VALUE` takes a float. Read-only keys have no public scene setter. Computed outputs such as `current-text` are available through their control's observation API.

Use `NodeBuilder::try_property`, `Node::try_set_property` or `NodeEdit::try_set_property` for external values. An error reports an unknown name, a wrong receiver or type, a read-only field or a required projection. `Ok(false)` means the write was valid and the frame can keep the existing value. Validation happens before detaching a shared node or queuing an edit.

The lower-level `write_input` and `write_inputs` operations install prepared scene data. The latter preserves source order. `write_default_input` evaluates its producer only for an absent field. Only `replace_input` and `remove_input` request an owned previous input. Generic inspection uses `properties.entries()` to borrow scalars and resources in stable key order within this process.

## Implementing behavior

[TypedItem](../../crates/xrack-layout/src/item/typed.rs) is the single layout behavior interface. The [registry](../../crates/xrack-layout/src/item/builtin.rs) returns `&dyn TypedItem`. A control implements `measure`, `arrange`, `paint` and `event` as needed, plus the applicable capability methods. Plain containers can use common geometry directly.

[ComboBox](../../crates/xrack-layout/src/item/combo_box.rs) associates its descriptor with `ComboBoxProperties`. During measurement it borrows that block from the current node.

```rust
fn measure(&self, cx: &mut MeasureContext<'_>) -> Metrics {
    cx.with_properties(self, |cx, props| {
        let size = ComboGeometry::preferred_size(cx.node, props, cx.available, cx.layout);
        cx.intrinsic(size)
    })
}
```

The associated type and the borrowing helper require a concrete descriptor. The four callbacks themselves are object safe. An event can borrow the same fields through `self.properties(item.node)?`. A control needing one ordinary input can read it directly. For example, `node.field(fields::calendar::WEEK_START)` returns `Option<i64>`.

Keep the selected label and row identity in the prepared model snapshot. Keep popup state, focus, drafts and live connections on their interaction or mount owner. Geometry after measurement comes from the matching [prepared frame](../../crates/xrack-layout/src/engine/frame.rs). Typography and animation are available on `node.common`.

## How the generators share work

[Field groups](../../crates/xrack-syntax/src/item_schema/fields.rs) collect receivers that agree on the input type, access, rule and preparation plan. Defaults, effects and contextual reads still use the actual control. The [native widget generator](../../crates/xrack/build.rs) shares identical Rust methods. Different signatures remain separate inherent methods.

Both Cargo and Bazel run the [scene generator](../../crates/xrack-runtime/build.rs) with the same [field groups and storage policy](../../crates/xrack-runtime/schema/mod.rs). It emits typed keys for every declaration. Common geometry and frequently read control fields have dedicated blocks. Optional fields occupy compact typed slots only when present. A field has exactly one physical location, independent of how it is accessed. Add a specialized block only when its memory or access cost warrants one. The storage policy generates the family registration, borrowed accessors, writers, masks, iteration and comparison dispatch.

Use a `PropertyId` constant for a known field in layout or painting. For a fixed name without a constant, `scene_key!("name")` resolves it once at that call site. Names supplied by the host still go through the dynamic interface. [Reads and writes](../../crates/xrack-runtime/src/node/properties/mod.rs) choose the same block. Only a write needs a sorted insertion position for a missing key. A bit in the sparse header can rule out an absent ID, but a match still requires an exact key comparison. The [storage tests](../../crates/xrack-runtime/src/node/properties/tests.rs) cover collisions, removal, and reads from a retained snapshot.

[Frame and layer comparisons](../../crates/xrack-runtime/src/node/changes.rs) and the [scene index](../../crates/xrack-runtime/src/scene/scene_tracking.rs) share the same child walk. Short lists use a linear scan. A wide container can skip a block only when every corresponding child still has the same storage. A different handle needs a comparison even if its visible fields look identical. The scene index checks the logical column projection before using dense slots. This scan adds no data to a node and still takes linear time for a flat list.

[Generated Rust](../../crates/xrack-codegen/src/render/mod.rs) checks ordinary bindings against those field types. The [interpreter](../../crates/xrack-interpreter/src/load/element.rs) selects a converter when loading a binding. A logical element can materialize as a different node. For example, the declaration of `StandardTableView.multi-select` validates the boolean and the interpreter installs it on a `TableView`. [Native bindings](../../crates/xrack/src/ui/binding.rs) retain a typed write closure and track only the inputs read by that closure.

MLIR carries portable property names. Never persist the local ID of a field. Regenerate Rust UI code whenever the codegen ABI changes.

## Regression checks

```sh
bazel test //crates/xrack-runtime:property_test //crates/xrack-layout:layout_test
bazel test //crates/xrack-ir:builtin_properties_test //crates/xrack-lsp:xrack_lsp_test
bazel test //tests:host_behavior_test //tests:interpreter_parity_test
bazel test //tests:host_property_gpu_test
```

[PropertyScene](../../tests/ui/hosts/behavior.xr) uses the same controls and event sequence as the [native view](../../tests/ui/hosts/property_scenes.rs). The CPU test compares retained snapshots, incremental layout, a full layout, and hit regions. The GPU test compares all three hosts' pixels on one adapter, then replays the first frame. For a storage change, also measure empty nodes, an extra sparse field, edits to a single field, and the cost of rebuilding the host.
