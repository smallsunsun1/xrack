# Test a contribution

The [parity helper](../../tests/support/parity_support.rs) pairs a generated Rust component with an interpreter instance constructed from the same source. Each has its own `UiDriver`. Compare the behavior your patch changes explicitly. The helper checks the prepared scene tree, focus and interpreter errors after each step. It compares materialized values, including choice models and image frames.

```rust
let mut ui = navigation_pair();
let target = ui.capture("page-indicator");
ui.set("indicator-count", 2_i64, |c| c.set_indicator_count(2));
assert!(!ui.control(&target, Select(2)));
assert!(ui.control(&target, Select(1)));
ui.assert_property("swipe-page", NavigationDemo::get_swipe_page, 1);
ui.assert_event_count("indicator-changes", NavigationDemo::get_indicator_changes, 1);
```

See [the complete test](../../tests/ui/parity/parity_navigation.rs). A captured target holds the old scene and path for each backend. Use it to simulate input that crosses a state change. Use `click` and `navigate` for fresh input. To verify callback ordering, expose a trace or the value read by the callback and compare it with `assert_property`. Both drivers are available for row lookup, timing and backend-specific setup. For a repeated item, resolve its path by `RowKey` again after model changes.

| Check | Command |
| --- | --- |
| Source verification | `bazel test //tests:compiler_test --test_arg=compiler_navigation` |
| Both backends | `bazel test //tests:interpreter_parity_test --test_arg=parity_navigation` |
| Interaction | `bazel test //tests:ui_interaction_test //crates/xrack-layout:layout_test` |
| Actual pixels on a GPU host | `bazel test //tests:gpu_test --test_arg=gpu_navigation` |
| Changed files | `bazel run //tools/dev:xrack_dev -- check --changed` |
| Inventory | `python3.11 tools/ci/test_inventory.py` |

Headless text metrics are approximate. Exercise real rendering, IME and platform accessibility on the relevant device. A preview that fell back to AOT provides no independent interpreter coverage.

Keep test sources grouped by behavior. A new Rust submodule can share an existing test binary via `mod` and its Bazel `srcs`. Register a new test target in one CI suite only when it needs a distinct environment, dependency set or schedule.
