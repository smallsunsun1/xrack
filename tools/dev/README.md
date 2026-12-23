# XRack contributor commands

Run `bazel run //tools/dev:xrack_dev -- --help` inside this repository. See [Contributing](../../CONTRIBUTING.md) for first patches and tests.

| Command after `--` | Generated example |
| --- | --- |
| `new control RatingBar` | A native zero-based picker with square markers, shared indexed selection, a DSL fixture, reference text and a parity test |
| `new builtin Squared` | A float function, Rust implementation, MLIR verifier entry, interpreter and AOT adapters, documentation and a parity test |
| `new game-system WeatherCycle` | A headless tick counter with a unit test in the game crate |
| `new pass FuseAbsoluteValues` | A TableGen pass, C++ rewrite, pipeline entry, Bazel source registration, FileCheck fixture and a parity test |

Use a new ASCII identifier. Add `--dry-run` to print the proposed files and commands without writing. The generator checks every insertion point before writing and rejects existing destinations. Review your diff, including untracked files. Rename the example or adapt its implementation to the feature you intend to submit.

## Select checks

```sh
bazel run //tools/dev:xrack_dev -- check --changed
bazel run //tools/dev:xrack_dev -- check --changed --base origin/main --graph
bazel run //tools/dev:xrack_dev -- check --changed --run
```

The default compares the working tree to HEAD and includes staged, deleted and untracked files. The command prints the files responsible for each recommendation. `--run` executes the resulting Bazel test command and returns its exit code.

`--graph` also reads the first-party Bazel rule graph across configurations, including tool dependencies. A deleted source falls back to its package. A change to a shared build macro can select all non-manual tests. The graph omits external rules, implicit edges and dynamic runtime file access. Review unmatched files and run manual GPU or device checks separately. This is a local aid. CI still uses [explicit suites](../../tests/ci_suites.bzl).

## Maintain the generators

Run `bazel test //tools/dev:dev_test` and `python3.11 -m unittest discover -s tools/ci`. The latter checks insertion points against the current checkout. When changing generated code, create an example in a disposable copy and run its printed checks.
