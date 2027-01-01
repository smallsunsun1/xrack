# XRack regression tests

Start with the smallest suite that can reproduce the issue. Run these commands from the repository root.

| What changed | Source and fixtures | First check |
| --- | --- | --- |
| Diagnostics and lowering | [compiler](compiler/) | `bazel test //tests:compiler_test` |
| Language semantics | [language](language/) | `bazel test //tests:expressions_test //tests:enum_payload_test` |
| Optimization and editor IR | [mlir](mlir/) and [FileCheck inputs](mlir/cases/) | `bazel test //tests:mlir_pass_test //tests:mlir_filecheck_test` |
| Components and loaders | [ui/components](ui/components/) | `bazel test //tests:loader_test` |
| AOT and interpreter parity | [ui/parity](ui/parity/) | `bazel test //tests:interpreter_parity_test` |
| Control state and input | [ui/controls](ui/controls/) and [ui/interaction](ui/interaction/) | `bazel test //tests:control_states_test //tests:ui_interaction_test` |
| Declarative test runner | [declarative_ui](declarative_ui/) | `bazel test //tests:declarative_ui_cli_test` |
| Generated gameplay and save continuity | [Reproduce a seed or mutant](../tools/ci/README.md#reproduce-a-generated-case) | `bazel test //crates/xrack-game:game_test` |
| Frame consistency and reference images | [Frame comparisons](rendering/oracle/README.md) | `bazel test //tests:frame_consistency_test` and `//tests:frame_golden_test` with a GPU |
| Game queries and world state | [game](game/) | `bazel test //tests:game_queries_test` |
| Transforms, damage and pixel output | [rendering](rendering/) | `bazel test //tests:transform2d_test` or `bazel test //tests:gpu_test` with a GPU |
| Models, picking and 3D captures | [scene3d](scene3d/) | `bazel test //tests:spatial_repeat_test` or `bazel test //tests:scene3d_test` with a GPU |
| Replay and diagnostics | [tooling](tooling/) | `bazel test //tests:ui_replay_test` |
| Media | [media](media/) | `bazel test --config=media //tests:ci_media` |
| Host integration | [C++](cpp/), [web](web/) and [mobile](mobile/) | [Host checks](../docs/development.md) and [device checks](../docs/testing/mobile.md) |

The largest suites share a test executable per domain. Keep the entry files
for fixtures and shared helpers. Put individual cases under
[3D](scene3d/cases/), [GPU](rendering/gpu/cases/),
[interaction](ui/interaction/cases/), [backend parity](ui/parity/cases/) or
[compiler](compiler/cases/). Each directory has a `mod.rs` inventory. A Rust
test filter such as `--test_arg=cases::table_editing::` selects one module.
Use the full module path with `--exact`.

## Add a regression

1. Put the test beside its fixture. For a public UI change, exercise the same input on both backends with [ParityHarness](support/parity_support.rs). See [writing a test](../docs/contributing/testing.md).
2. Declare the rule in the domain's `targets.bzl`. [BUILD.bazel](BUILD.bazel) loads the domain macros into one package, so the entry point stays `//tests:<name>`. Mobile has a separate Bazel package. The C++ consumer uses CMake and the web fixture uses Cargo. Declare compile-time inputs in `compile_data` and runtime assets in `data`.
3. Share neutral fixtures in [support](support/) only when multiple consumers use them. Keep assertions in the regression suite. Put timers, throughput comparisons, native peer applications and their build files in [benchmarks](../benchmarks/).
4. Register each new leaf test in exactly one [CI suite](ci_suites.bzl), including manual targets. Run `python3 tools/ci/test_inventory.py` and `python3 -m unittest discover -s tools/ci`.

For a wider host check run `bazel test //tests:ci_core //tests:ci_regression`. GPU, device and interactive checks have separate requirements. See [application testing](../docs/testing/README.md) and [development](../docs/development.md).
