# Your first XRack patch

Use a checkout with Git, Bazelisk or the Bazel version in [.bazelversion](../../.bazelversion) and a platform SDK. Run commands at the repository root. The first build downloads the pinned toolchains and builds MLIR. Later builds reuse the local disk cache.

```sh
git status --short
bazel run //examples/counter:counter_headless
bazel test //crates/xrack-layout:layout_test --test_arg=page_indicator
```

Start by opening [navigation.xr](../../examples/navigation/navigation.xr) and find `page-indicator := PageIndicator`. Set `spacing: 12px;` inside it and run `bazel run //examples/navigation:navigation`. Confirm that clicking a marker selects its page. A different color or spacing belongs in the example. A different rule for choosing a page belongs in the [control](first-control.md).

For a first test contribution, extend [the navigation suite](../../tests/ui/parity/parity_navigation.rs). Try changing the page count between capturing an input and releasing it. Assert the final page and how many times the handler fired. Run the [focused tests](testing.md), inspect `git diff` and `git status --short` and include new files in the patch. Keep local experiments separate from the submitted change.

Use the [architecture map](architecture-map.md) to choose the next layer. See [build troubleshooting](../development.md) for toolchain, cache and editor configuration.
