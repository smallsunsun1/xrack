# Regression coverage and build measurements

Run from the repository root with Python 3.11 or newer. The [regression index](../../tests/README.md) maps sources to checks. The [benchmark index](../../benchmarks/README.md) covers comparison tools. On macOS, CI runs the headless table, property and transform cases and builds the hardware-only drawing harnesses. Measure GPU timing separately on an idle machine.

```sh
python3 tools/ci/test_inventory.py
python3 tools/ci/check_boundaries.py
python3 tools/ci/host_types.py
python3 -m unittest discover -s tools/ci
```

The boundary check also scans tracked and new Rust sources. Keep a leaf in `name.rs`. When adding child modules, move the entry point to `name/mod.rs` and update relative includes, Bazel lists and documentation links. Asset-only directories can share the name of a Rust file.

The inventory queries actual Bazel rules including generated and manual targets. Assign every new test to exactly one explicit suite in [the registry](../../tests/ci_suites.bzl). A Rust integration test that needs Bazel-generated crates belongs in `crates/<package>/tests/bazel/`. The inventory checks each top-level Rust file in that directory against an executable test's `crate_root`. Cargo continues to discover standalone tests in `tests/`. A new suite also needs an invocation in CI or a documented platform exception. Run a group with `bazel test //tests:ci_regression`. A manual tag on a suite leaves the ordinary wildcard behavior of individual rules intact.

| Stage | Selection |
| --- | --- |
| Push to main | Check changed Rust files, release metadata, module layout, host types, CI tools, core and syntax tests. A second job runs runtime, layout, interpreter, parity and affected host tests |
| PR, nightly, manual full CI and release candidates | Core, regression, media, host tests, editor, game smoke tests, software Vulkan pixel checks and macOS headless performance |
| Nightly, manual full CI and release candidates | Remaining game groups, GPU and damage tests |
| Scheduled Linux run | Examples, playthroughs, 3D and GPU examples using Vulkan software rendering |
| Specific environments | Mobile device tests and desktop window tests require their platform harnesses. Hardware spatial testing uses the `spatial-gpu` workflow input. Packaging and Python have separate steps. |

Changes to the media backend, FFmpeg build options and playback fixtures run `bazel test --config=media //tests:ci_media //tests:ci_voice` separately. The ordinary FFmpeg graph omits file and network protocols needed by these tests.

The five desktop hosts and Python wheels run on the scheduled build. Reproduce push selection locally with `python3 tools/ci/main_checks.py --before <previous-sha>`. Add `--run` to execute it. The selector follows the changed paths across the whole push, including deletions. It limits broad changes to mandatory, directly edited and domain-specific checks. A missing base triggers the full core suite.

Scheduled Mac runs compare each measurement with the median of the previous seven distinct commits on the same chip, architecture and macOS major version. After three comparable samples, a rise above 20% for median latency or query cost, or 30% for P95, triggers two additional runs. A GitHub warning requires confirmation by the three-run median. The artifact contains the samples, reference revisions and up to 30 observations per machine class. A missing cache starts a new series. Correctness and work-count assertions remain blocking on every run.

## Choose a run

- For local feedback run `python3 tools/ci/quick.py` and `cargo test --locked --lib -p xrack-core -p xrack-syntax`.
- To reproduce Windows ARM64 ray query failures, run `gh workflow run ci.yml --ref main -f focus=windows-arm64-ray`. This only builds the renderer regression on that host. It saves the dependency cache before the test, checks the exact test name and requires a fourth frame.
- For the clearcoat, nested glass and MSAA material tests on Windows x64 and ARM64, run `gh workflow run ci.yml --ref main -f focus=windows-materials`. This uses the pinned software drivers and the same release configuration as the full runtime matrix.
- To run all desktop tests use `gh workflow run ci.yml --ref main -f focus=full`. On each platform, the compiler produces its archive before the independent Clippy and consumer jobs start. The Web build follows the Linux x64 compiler.
- To retest a compiler fix on one host use `gh workflow run ci.yml --ref main -f focus=compiler -f host=macos-26 -f package-vsix=true`. This also runs that host's Clippy and Cargo consumer checks. Selecting Ubuntu x64 includes Web.
- After a late benchmark or package failure, use `gh workflow run ci.yml --ref main -f focus=packages -f host=ubuntu-24.04 -f package-vsix=true`. This starts at the frame benchmarks on supported hosts, rebuilds the packages and runs their downstream checks. Use this only for diagnosis. The release workflow always runs the full test suites.
- To rerun the full Cargo runtime suite on one platform use `gh workflow run ci.yml --ref main -f focus=runtime -f host=ubuntu-24.04-arm`. Selecting Ubuntu x64 also checks publishable crates. A focused run cannot authorize a release.
- To check a Clippy fix without repackaging the compiler or running consumers use `gh workflow run ci.yml --ref main -f focus=lint -f host=windows-11-arm`. This includes media lint and the Cargo lock check.
- For a stable release use [Release candidate checks](../../docs/release.md#check-a-candidate-before-tagging). This includes full desktop CI, Python wheels, both mobile SDKs and release verification. Each manual run keeps its original commit even when main advances.

For a failed or cancelled job in a completed run, use `gh run rerun RUN_ID --failed`. Retrying that run preserves successful jobs and artifacts. A source fix creates a new candidate. Do not mix artifacts between commits.

## Verify a game change locally

Run `python3.12 -B tools/ci/game_reliability.py --repeat 2` from the checkout you want to verify. One pass is the default. Use `--jobs 2` to limit concurrent build actions. The [runner](game_reliability.py) selects nine targets for the compiler, interpreter parity, frame consistency, game core, hosted sessions, Studio, export, Watchtower and Emberwatch. Add `--gpu` for the [offscreen reference images](../../tests/rendering/oracle/README.md). It uses the fast UI configuration and keeps the Bazel build cache.

The runner checks each Bazel test result. A retry, cache hit, missing run, duplicate result or failed execution fails the run. Inspect the printed `.tools/game-verification/run-*/report.json` for per-run statuses, errors, revision and source digest. Stable local edits are supported. The runner compares HEAD, tracked files and non-ignored untracked files before and after Bazel. A change makes the result inconclusive and returns a nonzero exit status. The checks cannot see a transient edit reverted before the final snapshot, ignored inputs or changes outside the checkout.

On Ubuntu x64 the host step runs [Watchtower](../../examples/game-editor/acceptance/README.md) and [Emberwatch](../../examples/emberwatch/README.md) twice each. Both executions must pass. The step keeps the other suites at their normal run count. On failure, inspect the `game-reproduction` artifact for logs and any Watchtower inputs retained before the sandbox closed. A build failure may occur before any test can write evidence.

## Reproduce a generated case

The [game tests](../../crates/xrack-game/src/play/reliability.rs) compare route cost with a separate all-pairs algorithm and compare simulation ticks with an integer clock model. The save test sends the same commands to two worlds. One runs continuously. The other drops its world, decodes a saved byte stream and resumes before the next step. It checks the complete checkpoint bytes and the IDs and order of ready and cinematic events on every subsequent step. Each case starts at its own seed. A failing prefix can be reproduced without playing earlier cases.

~~~sh
bazel test --config=fast-ui --nocache_test_results --test_env=XRACK_TEST_SEED=42 --test_output=errors //crates/xrack-game:game_test //tests:frame_consistency_test
python3.12 -B tools/ci/game_reliability.py --seed 42 --repeat 2 --gpu
~~~

Omit the seed flag to run the full default corpus. The selected seed applies to generated cases, leaving ordinary tests enabled.

## Check that the tests detect a regression

~~~sh
python3.12 -B tools/ci/game_mutations.py
python3.12 -B tools/ci/game_mutations.py --case clock-boundary
python3.12 -B tools/ci/game_mutations.py --case tick-clock --case tick-snapshot --case tick-mailbox
~~~

The [mutation runner](game_mutations.py) copies the game package into temporary Bazel package roots. It first runs the exact test names selected by the cases on the unmodified package, then rebuilds one faulty production expression at a time. It disables optimization for the game test binary during this experiment. The regular regression gate still uses the optimized build.

| Area | Faults exercised |
| --- | --- |
| Failed ticks | Leave the ECS clock ahead of the app, publish an incomplete world, consume mail before admission |
| Simulation and navigation | Miss an exact clock boundary, cross a closed passage, ignore a wait cost |
| Saves and diagnostics | Lose the film clock and pending cues, drop the ready queue, report mana for health |
| Controls and combat | Drop a release during a rapid re-press, undercharge a skill |
| Animation and cinematics | Reverse queued playback, accept an extra clip, misinterpret the scale unit |
| Audio | Leak a routed signal into the direct mix, accept feedback |
| Replication | Interpolate across a session change, keep a hidden actor visible |

A kill requires a failed assertion in the named test. Generated cases also report the seed. Each selected test must execute exactly once. A survivor, missing case, duplicate source site, unexpected panic, build failure, retry or timeout fails verification. Repeat `--case` to select several faults. The JSON report and per-case logs are in `.tools/game-mutations/`. These 15 samples measure only the listed faults.

The [image tests](../../tests/rendering/oracle/README.md) independently compile three faulty scenes in memory. They run in the pixel suite and are excluded from the Rust mutation score.

The Linux nightly playthrough job runs the mutation check after the normal suites. On a deliberate code change, update the fault site and its expected failing test together. Pull requests run offline checks for the mutation sites and classification rules.

## macOS measurement

To reproduce the macOS measurement, first run the following commands on a single host.

```sh
bazel build --profile=/tmp/xrack-ui.gz --generate_json_trace_profile \
  //crates/xrack-compiler:xrack_codegen_driver //crates/xrack-compiler:xrackc \
  //tests:table_workload_ui //tests:table_workload_probes
bazel test --nocache_test_results --test_arg=--exact --test_arg=--nocapture \
  --test_arg=headless_table_preparation_work_stays_bounded \
  --test_arg=table_batches_with_known_rows //benchmarks:ui_frame_benchmark
bazel test --nocache_test_results --test_arg=--nocapture //benchmarks:item_property_benchmark
python3 tools/ci/performance.py --profile /tmp/xrack-ui.gz --output /tmp/xrack-ui.json
```

The JSON report includes phase timings, property lookup data, code generation medians, generated bytes and the slowest Bazel actions. Compare timings only for similar hosts and cache states. Structural work counts, missing benchmark samples, generated byte limits and output stability are hard checks. The initial size limits allow approximately five percent headroom on the selected fixtures. Review fixture growth and generator changes before adjusting them.

The report also checks the compiler-only Bazel driver against the full CLI for physics worlds, joints, repeated 3D nodes, host records, tables and signals. Each writes a separate Rust file. The report records the size only after the outputs match byte for byte.

On a Mac, keep the history file between commits to exercise the same trend comparison as the scheduled job.

```sh
python3 tools/ci/ui_trend.py --report /tmp/xrack-ui.json \
  --history /tmp/xrack-ui-history.json --output /tmp/xrack-ui-trend.json
```

To verify incremental compilation locally, build both table targets twice. Change a literal in `PropertyEffectProbe` only, rebuild with `--execution_log_json_file=/tmp/xrack-actions.json`, and inspect the `Rustc` target labels. Only `table_workload_probes` should need a new Rust compilation. Both generation actions may run. Restore your edit afterward.

## Software Vulkan pixel regressions

Linux runs one Rust test at a time on llvmpipe. For AOT and interpreter parity, use matching renderer histories and compare the rendered bytes exactly. [GPU readback helpers](../../tests/support/gpu_readback.rs) report the worst pixel instead of printing both images.

Use `assert_recomposited` only when comparing a cached draw with a differently composited reference. Only the CPU Vulkan driver named `llvmpipe` may differ by one RGBA8 step, at up to one pixel per 1,024 pixels rounded up. Hardware comparisons remain exact. Multi-stage opacity tests separately check channel peaks and mean squared error. Layout, material order and cache counter assertions are independent of these checks.

The default synchronous readback deadline is 15 seconds. On a CPU Vulkan timeout, XRack continues waiting on the same submission for a total of up to 120 seconds. Explicit frame queue deadlines are unchanged.

## Function length

Run `bazel run //tools/ci:function_length` from any directory in the workspace. CI runs this on Linux for pull requests and pushes to main. Bazel supplies Python and the parsers. Run `bazel test //tools/ci:function_length_test` to check the policy itself.

The limit is **1,000 physical lines per function**. Both endpoints count, as do comments and blank lines inside the function. A 1,001-line function fails the check. Extract a named operation with its inputs and results. For example, keep the order of Studio commands in the dispatcher and move document edits into their own handler.

The check scans Git-tracked files and new unignored files, including tests and examples. Tree-sitter identifies Rust functions and methods, C/C++ definitions and JavaScript functions, methods and arrows. Python uses its standard AST. Nested functions count toward the containing function and are checked individually. Rust conditional branches are parsed together. Macro expansions and generated Bazel outputs are outside this source check.

## Host contracts

The [host contract runner](host_contracts.py) groups existing Bazel tests by the environment they require. The test inventory still owns each target once. Use the desktop group on Linux, Windows and macOS. Use the pixels group on machines with an adapter and system fonts.

```sh
python3.12 -B tools/ci/host_contracts.py desktop
python3.12 -B tools/ci/host_contracts.py pixels
python3.12 -B tools/ci/host_contracts.py ios --device "iPhone 16 Pro" --version 18.2
python3.12 -B tools/ci/host_contracts.py android --serial emulator-5570
```

Use the path printed by an Android run to retry its failed or unexecuted tests. The runner copies the original APKs into a new result directory, checks each SHA-256 digest before installation and leaves the previous report intact. Use a fresh run after changing the app itself.

```sh
python3.12 -B tools/ci/host_contracts.py android --serial emulator-5570 --retry-failed .tools/android/device-suite-EXAMPLE/results.json
```

The iOS group queries registered XCTest targets in `//tests:ci_device`. Supply one or more explicit labels to narrow the run. The remote-image case gets a temporary loopback server on a free port. It can read only the test photograph. Video and voice tests run with the mobile media backend enabled. The Android group runs the [APK suite](../../examples/android/guide.md) against a dedicated emulator. Python tests that require preinstalled SDK consumers, special permissions or separate app fixtures still use their own runners.

| Contract | Main evidence |
| --- | --- |
| Control behavior | Focus, hover, press, recovery after disable or hide, popup ownership and accessible roles in the shared control matrix |
| Editing | Native IME preedit and commit, reversed selection, external replacement, stale clipboard replies and application suspension |
| Window host | Independent DPI coordinates and callback lifetime per native window, platform menu and accessibility routes |
| Painting | Retained and uncached snapshots after the same real input sequence |

The native adapter exposes `xrack::platform::host::capabilities()` for service discovery. A selected backend can still return a permission error. Cross-platform policy tests check routing on every host. Actual OS behavior requires that platform's integration tests.
