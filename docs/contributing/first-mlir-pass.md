# First MLIR pass

A small change can start with an existing fixture. [Game lookups](../../tests/mlir/cases/game_queries.xr) contains a positive example and an important counterexample. An index from a different list cannot be fused with a lookup. [GameQueries.cc](../../mlir/lib/Dialect/XR/Transforms/GameQueries.cc) uses property analysis to prove storage identity.

```sh
bazel test //tests:mlir_filecheck_test --test_env=XRACK_PASS_CASE=game_queries.xr
bazel test //tests:game_queries_test //tests:mlir_pass_test
```

To start a separate pass, try removing the outer call in `Math.abs(Math.abs(x))` for floats.

```sh
bazel run //tools/dev:xrack_dev -- new pass FuseAbsoluteValues --dry-run
bazel run //tools/dev:xrack_dev -- new pass FuseAbsoluteValues
bazel test //tests:mlir_filecheck_test --test_env=XRACK_PASS_CASE=fuse_absolute_values.xr
bazel test //tests:interpreter_parity_test --test_arg=contrib_fuse_absolute_values
```

Inspect the [TableGen definitions](../../mlir/include/xrack/Dialect/XR/Transforms/Passes.td), the generated source in `mlir/lib/Dialect/XR/Transforms/`, the [Bazel rule](../../mlir/build/xr.bzl) and the [pipeline](../../mlir/lib/Pass/XrackPipeline.cc). Choose the earliest stage with sufficient information.

| Stage | Contract |
| --- | --- |
| Early simplification | Simplify scalar expressions and records before matching consumers. |
| Game specialization | Specialize queries and control flow before state pruning. |
| State simplification | Canonicalize and remove dead branches before reading guard dependencies. |
| Loop planning | Respect nonempty loops, guards, writes and short-circuit reads. |
| Visual planning | Plan invalidations and caches before sharing repeat expressions. |
| Cleanup | Fuse strings and eliminate unused expressions. |

The FileCheck runner accepts `.xr` and `.mlir` under `tests/mlir/cases`. Use `RAW` for the input, `CHECK` for the result and scoped `CHECK-NOT` for unsafe rewrites. An unmatched file name fails the run. Run the full suite without the selector before submitting.

Use the [game query tests](../../tests/game/game_queries_test.rs) to compare unoptimized execution, optimized execution after serialization and Rust AOT. Check values, callback order and error paths. For a performance claim, include workload and measurements. See the [benchmark guide](../architecture.md).
