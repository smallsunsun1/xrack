# Contribute to XRack

[Run a first test](docs/contributing/getting-started.md) or [trace a change through the engine](docs/contributing/architecture-map.md). Start with a small, observable behavior. A compiler change can often start with a single failing example.

| I want to… | First file or guide | Fast feedback |
| --- | --- | --- |
| Adjust an example | [Navigation](examples/navigation/navigation.xr) | `bazel run //examples/navigation:navigation` |
| Change an existing control | [First control](docs/contributing/first-control.md) | `bazel test //tests:interpreter_parity_test --test_arg=page_indicator` |
| Add a function to the language | [First builtin](docs/contributing/first-builtin.md) | `bazel test //crates/xrack-lsp:xrack_lsp_test` |
| Add a simulation system | [First game system](docs/contributing/first-game-system.md) | `bazel test //crates/xrack-game:game_test` |
| Optimize a DSL expression | [First MLIR pass](docs/contributing/first-mlir-pass.md) | `bazel test //tests:mlir_filecheck_test` |
| Fix a backend discrepancy | [Testing](docs/contributing/testing.md) | `bazel test //tests:interpreter_parity_test` |

## Before opening a pull request

Run `bazel run //tools/ci:function_length` to check the [1,000-line limit](tools/ci/README.md#function-length). When splitting a long function, keep the order of operations visible at the call site. For example, [`effect_call`](crates/xrack-ir/src/semantic/effects.rs) checks each family of commands before falling back to an ordinary callback.

1. Describe a way to reproduce the old behavior. Add a regression that observes the new behavior. Keep unrelated changes out of the patch.
2. Run `bazel run //tools/dev:xrack_dev -- check --changed`. Review the recommended tests and any unmatched files. Include `--base origin/main` to include local commits, `--graph` to expand to Bazel reverse dependencies, or `--run` to execute the selection. Broader checks are listed in [development](docs/development.md#release-checks).
3. For observable controls, exercise AOT and the interpreter with the same input. For public APIs, cover completion, diagnostics, highlighting, reference docs and the site. For rendering changes include a screenshot or pixel test. State which platforms you checked.
4. Follow the [repository conventions](AGENTS.md). Add each new test target to one [CI suite](tests/ci_suites.bzl). Include the exact commands and any gaps in your PR.

Generators edit this checkout and leave the patch uncommitted. Use `--dry-run` to inspect their scope first. The generated implementations are working examples to adapt. Give each feature a distinct name.
