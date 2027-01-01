# Choose an extension point

| Responsibility | Owner | When to go deeper |
| --- | --- | --- |
| Compose existing controls | [XR examples](../../examples/) | Use [CustomItem](../controls.md#customitem) for an app-specific Rust drawing or event handler. |
| Declare the public API | [Item schema](../../crates/xrack-syntax/src/item_schema/controls.rs) | Put receiver-dependent rules in [IR](../../crates/xrack-ir/src/builtin_schema/context.rs). Ordinary members flow to completion and native verification. |
| Decide what an input means | [TypedItem](../../crates/xrack-layout/src/item/typed.rs) and [router](../../crates/xrack-layout/src/input/router.rs) | Keep system key mapping, IME and platform gestures in the host. |
| Apply a state change | [Shared behaviors](../../crates/xrack-runtime/src/controls/behavior/mod.rs) | Use typed storage adapters in [AOT](../../crates/xrack-codegen/src/control_actions/mod.rs) and [interpreter](../../crates/xrack-interpreter/src/evaluate/control_actions.rs). |
| Paint prepared geometry | [Local drawing commands](../custom-items.md#reuse-parts-of-a-control) and [renderer](../../crates/xrack-renderer-wgpu/src/items/custom_item/mod.rs) | Use local coordinates. Check pixels and ordering with a GPU test. |
| Implement simulation | [Game](../../crates/xrack-game/src/lib.rs) | Keep renderer and editor dependencies outside the simulation. [Studio extensions](../game-workflows.md#install-a-process-extension) can implement tools in a separate process. |
| Optimize expressions | [MLIR pipeline](../../mlir/lib/Pass/XrackPipeline.cc) | Use a new operation only if the existing IR cannot express the result. |

## Trace a key press

The native host and preview translate a key to `NavigationKey`. After host-specific processing, `Interaction::navigate` resolves a single `NavigationAction` for that key, press state and modifiers. Reordering, scrollbar, split, range and calendar operations precede row and group navigation. A release can finish a range adjustment without reapplying a selection. The [indicator item](../../crates/xrack-layout/src/item/page_indicator.rs) uses direction and orientation to produce `ControlAction::Select`. The storage adapter rechecks the input route, updates the linked value and calls `changed(index)`. The next prepared frame reflects that value. A test can enter at the key, the control action or the property. Choose the earliest step relevant to the bug.

## Trace one expression

Start with `out property <int> doubled <- root.count * 2;`. The [semantic dispatcher](../../crates/xrack-ir/src/semantic/expressions/mod.rs) checks the binary expression. [Reference resolution](../../crates/xrack-ir/src/semantic/expressions/references.rs) decides what `root.count` reads. For calls, inspect [call resolution](../../crates/xrack-ir/src/semantic/expressions/calls.rs) before changing a builtin. User names can shadow builtin namespaces.

After lowering and optimization, follow [interpreter evaluation](../../crates/xrack-interpreter/src/evaluate/expressions/mod.rs) or [Rust expression generation](../../crates/xrack-codegen/src/expressions/mod.rs). A helper should evaluate only the operands required by that operation. In particular, a successful model lookup must leave its fallback unevaluated. See [model reads](../../crates/xrack-interpreter/src/evaluate/expressions/models.rs) and the [game query tests](../../tests/game/game_queries_test.rs).

## Compare a rendered node

Use the same element ID in both backends. The AOT path emits Rust statements at compile time. The interpreter performs the corresponding work at runtime.

| Question | AOT | Interpreter |
| --- | --- | --- |
| Why is this element missing? | [Element guards and construction](../../crates/xrack-codegen/src/render/mod.rs) | [Visibility and instance placement](../../crates/xrack-interpreter/src/evaluate/render/mod.rs) |
| Why does a property have this value? | [Visual bindings and overrides](../../crates/xrack-codegen/src/render/bindings.rs) | [Binding evaluation](../../crates/xrack-interpreter/src/evaluate/render/bindings.rs) and [control properties](../../crates/xrack-interpreter/src/evaluate/render/properties.rs) |
| When is a timer or canvas callback registered? | [Registration code generation](../../crates/xrack-codegen/src/render/registrations.rs) | [Window registrations](../../crates/xrack-interpreter/src/evaluate/render/registrations.rs) |
| Who creates the children? | [Virtual views](../../crates/xrack-codegen/src/render/views.rs) and [child emission](../../crates/xrack-codegen/src/render/children.rs) | [Special content and child placement](../../crates/xrack-interpreter/src/evaluate/render/content.rs) |

To follow an input from all three hosts, see [scene inputs for a built-in item](item-properties.md). The [native binding slot](../../crates/xrack/src/ui/binding.rs) keeps dependency tracking with the Rust closure. The [scene writer](../../crates/xrack-runtime/src/node/edit.rs) handles snapshots and invalidation, and the [typed adapter](../../crates/xrack-layout/src/item/typed.rs) pairs the resulting inputs with the control.

## Trace a 3D draw

Start at [`SceneRenderer::draw_target`](../../crates/xrack-renderer-wgpu/src/scene3d/draw/mod.rs). The [destination](../../crates/xrack-renderer-wgpu/src/scene3d/target.rs) can be a viewport, a named capture or a reflection. An empty view can clear its target and return early. For a missing object, check [source geometry](../../crates/xrack-renderer-wgpu/src/scene3d/draw/setup.rs) before debugging the GPU.

Follow `record_view` in submission order. Both AOT and interpreter scenes use this path.

1. [Prepare](../../crates/xrack-renderer-wgpu/src/scene3d/draw/prepare.rs) resolves extensions, instances, visibility and surface requirements. [Attachment allocation](../../crates/xrack-renderer-wgpu/src/scene3d/draw/attachments.rs) uses the final sample count.
2. [Batch planning](../../crates/xrack-renderer-wgpu/src/scene3d/draw/visibility.rs) borrows the masks for the entire view. Depth, color and motion consume the same row ranges.
3. [Lighting](../../crates/xrack-renderer-wgpu/src/scene3d/draw/lighting.rs) prepares poses, the occlusion map, shadows and bind groups. The existing planner can place occlusion before or after shadows and prepare independent triangles early.
4. [Forward recording](../../crates/xrack-renderer-wgpu/src/scene3d/draw/forward.rs) handles geometry captures, material depth and color. A named capture ends here. The final color write precedes extension submission and motion history.
5. [Display](../../crates/xrack-renderer-wgpu/src/scene3d/draw/display.rs) receives only the outputs that survive forward recording. Reconstruction, effects and overlays run after the temporary color attachments have been released for reuse.

For streamed worlds, start at [`Resources::prepare`](../../crates/xrack-renderer-wgpu/src/scene3d/world/gpu/mod.rs). [Frame planning](../../crates/xrack-renderer-wgpu/src/scene3d/world/gpu/frame.rs) computes residency changes and dirty regions. [Uploads](../../crates/xrack-renderer-wgpu/src/scene3d/world/gpu/upload.rs) can request page feedback. [Compute recording](../../crates/xrack-renderer-wgpu/src/scene3d/world/gpu/commands.rs) finalizes the cache key after ingestion and uses the existing [graph](../../crates/xrack-renderer-wgpu/src/scene3d/world/graph/mod.rs). Keep camera matrices and per-level buffers out of the cache key.

| Symptom | Where to look | What to check |
| --- | --- | --- |
| Geometry disappears near a clipped edge | [Visibility](../../crates/xrack-renderer-wgpu/src/scene3d/draw/visibility.rs) | Frustum culling uses the camera before the raster crop. Extensions can take over rows that still need pose uploads. |
| A moving caster loses its shadow | [Shadow and occlusion inputs](../../crates/xrack-renderer-wgpu/src/scene3d/draw/auxiliary.rs) | A caster outside the camera frustum can affect a visible receiver. Check both eligibility and the prepared rows. |
| Transparent objects or panels hide each other | [Depth lifetime](../../crates/xrack-renderer-wgpu/src/scene3d/draw/depth.rs) and [color resolve](../../crates/xrack-renderer-wgpu/src/scene3d/draw/blending.rs) | Add the step to the ordered sequence in [forward recording](../../crates/xrack-renderer-wgpu/src/scene3d/draw/forward.rs) and specify its depth access in `Sequence::discard_at`. The same sequence records the commands. |
| A capture differs from the viewport | [Geometry passes](../../crates/xrack-renderer-wgpu/src/scene3d/draw/capture.rs) | A named target finishes after geometry and optional panels. An effect surface feeds the remaining color and display stages. |
| The right objects appear in unexpected batches | [Opaque recording](../../crates/xrack-renderer-wgpu/src/scene3d/draw/opaque.rs) and [mesh replay](../../crates/xrack-renderer-wgpu/src/scene3d/mesh_pass.rs) | Check the visible row ranges, then compare cached and direct submission. |

For example, follow `weighted_transparency_is_order_independent_and_reuses_opaque_depth` in the [transparency tests](../../tests/scene3d/cases/transparency.rs). Run the renderer unit tests and the 3D suite together with `bazel test --config=fast-ui //crates/xrack-renderer-wgpu:texture_budget_test //tests:scene3d_test`.

## Follow an event

Start at the [exhaustive event match](../../crates/xrack-platform-winit/src/application/user_events/mod.rs). Platform handlers own their redraw requests. Ready tasks and completed dialogs can trigger the shared model refresh. Keep input cancellation and stale Android token checks with [input handling](../../crates/xrack-platform-winit/src/application/user_events/input.rs).

For an accessibility issue, compare the same row key and scene path at [child placement](../../crates/xrack-layout/src/lib.rs) and [accessibility projection](../../crates/xrack-platform-winit/src/accessibility/mod.rs). `describe_role` fills in semantics and row headers before `register_actions` decides which controls can receive focus and input.

For Studio, [`mount_session`](../../crates/xrack-game-editor/src/desktop/bindings.rs) registers signals in one scene scope. Follow `Issue::dispatch` through playback, workspace and terrain before the document command. Each handler that consumes the command stops dispatch. [`project_scene`](../../crates/xrack-game-editor/src/desktop/presentation.rs) builds markers, effects and lamps for one view.

[Detailed architecture](../architecture.md) · [Contributor guide](../../CONTRIBUTING.md)
