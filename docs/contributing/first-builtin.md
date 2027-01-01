# First language builtin

Generate a unary function with a float input and a float result. The sample computes the square, so `Math.squared(-3.0)` returns `9.0`.

```sh
bazel run //tools/dev:xrack_dev -- new builtin Squared --dry-run
bazel run //tools/dev:xrack_dev -- new builtin Squared
bazel test //tests:interpreter_parity_test --test_arg=contrib_squared
bazel test //crates/xrack-lsp:xrack_lsp_test //tests:compiler_test
bazel build //site:pages
```

1. Look at the signature and documentation in [the standard function catalog](../../crates/xrack-syntax/src/builtins/functions/standard.rs) and the [operation names](../../crates/xrack-syntax/src/builtins/operations.rs). The CLI maps `Squared` to the member `squared`. Multiple words get hyphens.
2. Edit the shared Rust implementation in `crates/xrack-runtime/src/lib.rs`. The generated AOT expression and interpreter call the same function. Put nontrivial algorithms in a dedicated module.
3. The example uses the existing `xr.math_function` operation. Its [verifier](../../mlir/lib/Dialect/XR/IR/Verify/Literals.cc) checks the operand count and types even when loading MLIR from disk. Change the signature, type rules, verifier and adapters together if you need a different shape.
4. Change the input in `tests/ui/parity/contrib_squared.xr`. Add a boundary case in the companion Rust test and a rejected call in the compiler tests. Verify that typing `Math.sq` suggests the function and hover shows its signature. Check [editor tooling](../editor.md) for grammar updates.

When the function has effects or needs lazy arguments, use a dedicated lowering. Evaluating every argument eagerly would change the meaning of the program.
