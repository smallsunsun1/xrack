# Choose an extension point

| Responsibility | Owner | When to go deeper |
| --- | --- | --- |
| Compose existing controls | [XR examples](../../examples/) | Use [CustomItem](../controls.md#customitem) for an app-specific Rust drawing or event handler. |
| Declare the public API | [Item schema](../../crates/xrack-syntax/src/item_schema/controls.rs) | Put receiver-dependent rules in [IR](../../crates/xrack-ir/src/builtin_schema/context.rs). Ordinary members flow to completion and native verification. |
| Decide what an input means | [Item](../../crates/xrack-layout/src/item/mod.rs) and [router](../../crates/xrack-layout/src/input/router.rs) | Keep system key mapping, IME and platform gestures in the host. |
| Apply a state change | [Shared behaviors](../../crates/xrack-runtime/src/controls/behavior/mod.rs) | Use typed storage adapters in [AOT](../../crates/xrack-codegen/src/control_actions/mod.rs) and [interpreter](../../crates/xrack-interpreter/src/evaluate/control_actions.rs). |
| Paint prepared geometry | [WGPU control drawing](../../crates/xrack-renderer-wgpu/src/items/controls.rs) | Reuse measurements and hit geometry. Check pixels with a GPU test. |
| Implement simulation | [Game](../../crates/xrack-game/src/lib.rs) | Keep renderer and editor dependencies outside the simulation. [Studio extensions](../game-workflows.md#install-a-process-extension) can implement tools in a separate process. |
| Optimize expressions | [MLIR pipeline](../../mlir/lib/Pass/XrackPipeline.cc) | Use a new operation only if the existing IR cannot express the result. |

## Trace a key press

The native host and preview translate a key to `NavigationKey`. After host-specific processing, `Interaction::navigate` resolves a single `NavigationAction` for that key, press state and modifiers. Reordering, scrollbar, split, range and calendar operations precede row and group navigation. A release can finish a range adjustment without reapplying a selection. The [indicator item](../../crates/xrack-layout/src/item/page_indicator.rs) uses direction and orientation to produce `ControlAction::Select`. The storage adapter rechecks the input route, updates the linked value and calls `changed(index)`. The next prepared frame reflects that value. A test can enter at the key, the control action or the property. Choose the earliest step relevant to the bug.

## Trace one expression

Start with `out property <int> doubled <- root.count * 2;`. The [semantic dispatcher](../../crates/xrack-ir/src/semantic/expressions/mod.rs) checks the binary expression. [Reference resolution](../../crates/xrack-ir/src/semantic/expressions/references.rs) decides what `root.count` reads. For calls, inspect [call resolution](../../crates/xrack-ir/src/semantic/expressions/calls.rs) before changing a builtin. User names can shadow builtin namespaces.

After lowering and optimization, follow [interpreter evaluation](../../crates/xrack-interpreter/src/evaluate/expressions/mod.rs) or [Rust expression generation](../../crates/xrack-codegen/src/expressions/mod.rs). A helper should evaluate only the operands required by that operation. In particular, a successful model lookup must leave its fallback unevaluated. See [model reads](../../crates/xrack-interpreter/src/evaluate/expressions/models.rs) and the [game query tests](../../tests/game_queries_test.rs).

## Compare a rendered node

Use the same element ID in both backends. The AOT path emits Rust statements at compile time. The interpreter performs the corresponding work at runtime.

| Question | AOT | Interpreter |
| --- | --- | --- |
| Why is this element missing? | [Element guards and construction](../../crates/xrack-codegen/src/render/mod.rs) | [Visibility and instance placement](../../crates/xrack-interpreter/src/evaluate/render/mod.rs) |
| Why does a property have this value? | [Visual bindings and overrides](../../crates/xrack-codegen/src/render/bindings.rs) | [Binding evaluation](../../crates/xrack-interpreter/src/evaluate/render/bindings.rs) and [control properties](../../crates/xrack-interpreter/src/evaluate/render/properties.rs) |
| When is a timer or canvas callback registered? | [Registration code generation](../../crates/xrack-codegen/src/render/registrations.rs) | [Window registrations](../../crates/xrack-interpreter/src/evaluate/render/registrations.rs) |
| Who creates the children? | [Virtual views](../../crates/xrack-codegen/src/render/views.rs) and [child emission](../../crates/xrack-codegen/src/render/children.rs) | [Special content and child placement](../../crates/xrack-interpreter/src/evaluate/render/content.rs) |

## Trace a 3D draw

Start at [`SceneRenderer::draw_target`](../../crates/xrack-renderer-wgpu/src/scene3d/draw/mod.rs). The [destination](../../crates/xrack-renderer-wgpu/src/scene3d/target.rs) can be a viewport, a named capture or a reflection. An empty view can clear its target and return early. For a missing object, check [source geometry](../../crates/xrack-renderer-wgpu/src/scene3d/draw/setup.rs) before debugging the GPU.

| Symptom | Where to look | What to check |
| --- | --- | --- |
| Geometry disappears near a clipped edge | [Visibility](../../crates/xrack-renderer-wgpu/src/scene3d/draw/visibility.rs) | Frustum culling uses the camera before the raster crop. Extensions can take over rows that still need pose uploads. |
| A moving caster loses its shadow | [Shadow and occlusion inputs](../../crates/xrack-renderer-wgpu/src/scene3d/draw/auxiliary.rs) | A caster outside the camera frustum can affect a visible receiver. Check both eligibility and the prepared rows. |
| Transparent objects or panels hide each other | [Depth lifetime](../../crates/xrack-renderer-wgpu/src/scene3d/draw/depth.rs) and [color resolve](../../crates/xrack-renderer-wgpu/src/scene3d/draw/blending.rs) | Trace consumers in draw order. When adding a depth consumer, update `LastUse::discard_at` in reverse order and test the new combination. |
| A capture differs from the viewport | [Geometry passes](../../crates/xrack-renderer-wgpu/src/scene3d/draw/capture.rs) | A named target finishes after geometry and optional panels. An effect surface feeds the remaining color and display stages. |
| The right objects appear in unexpected batches | [Opaque recording](../../crates/xrack-renderer-wgpu/src/scene3d/draw/opaque.rs) and [mesh replay](../../crates/xrack-renderer-wgpu/src/scene3d/mesh_pass.rs) | Check the visible row ranges, then compare cached and direct submission. |

For example, follow `weighted_transparency_is_order_independent_and_reuses_opaque_depth` in the [3D tests](../../tests/scene3d_test.rs). Run the renderer unit tests and the 3D suite together with `bazel test --config=fast-ui //crates/xrack-renderer-wgpu:texture_budget_test //tests:scene3d_test`.

[Detailed architecture](../architecture.md) · [Contributor guide](../../CONTRIBUTING.md)
