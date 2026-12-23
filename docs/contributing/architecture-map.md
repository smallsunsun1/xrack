# Choose an extension point

| Responsibility | Owner | When to go deeper |
| --- | --- | --- |
| Compose existing controls | [XR examples](../../examples/) | Use [CustomItem](../controls.md#customitem) for an app-specific Rust drawing or event handler. |
| Declare the public API | [Item schema](../../crates/xrack-syntax/src/item_schema/controls.rs) | Put receiver-dependent rules in [IR](../../crates/xrack-ir/src/builtin_schema/context.rs). Ordinary members flow to completion and native verification. |
| Decide what an input means | [Item](../../crates/xrack-layout/src/item/mod.rs) and [router](../../crates/xrack-layout/src/input/router.rs) | Keep system key mapping, IME and platform gestures in the host. |
| Apply a state change | [Shared behaviors](../../crates/xrack-runtime/src/controls/behavior/mod.rs) | Use typed storage adapters in [AOT](../../crates/xrack-codegen/src/control_actions.rs) and [interpreter](../../crates/xrack-interpreter/src/evaluate/control_actions.rs). |
| Paint prepared geometry | [WGPU control drawing](../../crates/xrack-renderer-wgpu/src/items/controls.rs) | Reuse measurements and hit geometry. Check pixels with a GPU test. |
| Implement simulation | [Game](../../crates/xrack-game/src/lib.rs) | Keep renderer and editor dependencies outside the simulation. [Studio extensions](../game-workflows.md#install-a-process-extension) can implement tools in a separate process. |
| Optimize expressions | [MLIR pipeline](../../mlir/lib/Pass/XrackPipeline.cc) | Use a new operation only if the existing IR cannot express the result. |

## Trace a key press

The native host and preview translate a key to `NavigationKey`. After host-specific processing, `Interaction::navigate` resolves a single `NavigationAction` for that key, press state and modifiers. Reordering, scrollbar, split, range and calendar operations precede row and group navigation. A release can finish a range adjustment without reapplying a selection. The [indicator item](../../crates/xrack-layout/src/item/page_indicator.rs) uses direction and orientation to produce `ControlAction::Select`. The storage adapter rechecks the input route, updates the linked value and calls `changed(index)`. The next prepared frame reflects that value. A test can enter at the key, the control action or the property. Choose the earliest step relevant to the bug.

[Detailed architecture](../architecture.md) · [Contributor guide](../../CONTRIBUTING.md)
