---
name: xrack-component-parity
description: Implement XRack components, controls and observable UI changes in both the MLIR interpreter and Rust AOT, then verify both paths with one .xr fixture.
---

# XRack component parity

- Start with a runnable `.xr` example defining public properties, defaults, write permissions, callback signatures and event order. Check semantics, lowering and verification in `xrack-ir`, `mlir/include/xrack/Dialect/XR/IR/Xrack.td`, `mlir/lib/Dialect/XR/IR/XrackDialect.cc` and `xrack-mlir`.
- Implement the optimized IR semantics in both `xrack-codegen` and `xrack-interpreter`. The interpreter loads and evaluates modules through `crates/xrack-interpreter/src/load/mod.rs` and `evaluate/mod.rs`. Share defaults, state updates and event rules in the existing runtime or resource layer.
- Layout, hit testing, drawing and native accessibility must consume the same prepared scene. Cover relevant disabled, focus, keyboard, touch and two-way binding paths. Check local invalidation and row identity for model changes. Verify laziness, short-circuit evaluation and side-effect order after optimization.
- Exercise the same input sequence on generated and interpreted components in `tests/ui/parity/interpreter_parity_test.rs` or a focused suite. Compare observable results. Use [UiDriver](../../../crates/xrack-testing/src/lib.rs) for layout and input. Run explicit GPU tests for behavior that depends on rendered pixels.
- Run the interpreter directly. Live preview may use AOT fallback. For public `.xr` control or component API changes, also follow [XRack language and LSP](../xrack-language-lsp/SKILL.md).

```sh
bazel test //tests:interpreter_parity_test //crates/xrack-interpreter:interpreter_test
```
