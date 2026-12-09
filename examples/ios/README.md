# Pocket Tasks for iOS

Pocket Tasks is a native inspection checklist built from [touch.xr](touch.xr). The same task data drives a stacked layout in portrait and a split layout in landscape. The project uses the UIKit window backend and renders with wgpu and Metal.

## Run in the simulator

On an Apple Silicon Mac with Xcode and an iOS Simulator runtime installed, run the following command from the repository root. Adjust the simulator name and runtime to match `xcrun simctl list devices available`.

```sh
bazel run --config=ios-sim //examples/ios:simulator \
  --@rules_apple//apple/build_settings:ios_simulator_device="iPhone 16 Pro" \
  --@rules_apple//apple/build_settings:ios_simulator_version=18.2
```

Tap a task to toggle its state, or swipe to reveal an explicit **Complete** or **Reopen** action. The **Notes** page exercises multiline input, selection, and the system edit menu. Try rotating the simulator, changing Dynamic Type, or enabling VoiceOver to see how the same interface responds.

## Tests

`bazel test //examples/ios:touch_parity_test` runs the shared screen through Rust AOT and the interpreter. The [detailed guide in Chinese](guide.zh-CN.md) covers simulator UI tests, hardware keyboard input, VoiceOver, clipboard access, file drag and drop, and device builds. For embedding an XRack view in a UIKit or SwiftUI project, see the [mobile SDK guide](../../docs/mobile-sdk.md#ios).
