# Mobile session restoration

This example reuses the SDK's `RestorationConsumer`. **Prepare draft** writes a draft with Chinese text and emoji, adds an order, and opens its detail page. **Clear draft** clears the draft and orders, returns to the home page, and increments the saved count. The snapshot contains the draft, saved count, orders, and page stack. The transient counter remains in the live process and starts from zero after restoration into a new process.

Try **Prepare draft** directly from Home, then **Back from details**. Next, choose **Order history** before **Prepare draft**. Even after process recreation, Back returns to History on the second path. The page stores `navigation.route-path` when navigation commits and uses `reset-to` to restore it. [Shared UI](../../bindings/mobile/consumer/consumer.xr) · [StackView state](../../docs/controls.md#navigation)

## Android

```sh
bazel build --config=android --config=mobile-sdk --repo_env=CARGO_BAZEL_ISOLATED=false \
  //examples/mobile-session:android_app
apk="$(cd bazel-bin/examples/mobile-session && pwd -P)/android_app.apk"
bazel test --config=mobile-sdk --repo_env=CARGO_BAZEL_ISOLATED=false \
  //examples/mobile-session:android_session_test --test_arg=--serial=emulator-5570 \
  --test_arg="--apk=$apk"
```

Use a dedicated Android emulator. The test returns to the same task after backgrounding, then restores the original draft in a new process. It also cold-starts from `xrack-session://home`. The link handler reads the restored draft while opening the home page, and the final restart verifies the cleared snapshot.

## iOS

```sh
bazel run --config=ios-sim //examples/mobile-session:ios_app \
  --@rules_apple//apple/build_settings:ios_simulator_device="iPhone 16 Pro" \
  --@rules_apple//apple/build_settings:ios_simulator_version=18.2
```

After installing the example on the simulator, generate the XCTest consumer from a local SwiftPM package. The test drives the installed standalone app.

```sh
python3 bindings/mobile/verification/make_ios_consumer.py --session-restoration \
  --out /tmp/xrack-session-consumer --local-package /path/to/XRackMobile --version X.Y.Z
```

Run `testStandaloneSceneRecoversStateAfterProcessDeath` in the `XRackConsumer` scheme. It checks live resume, process recreation, and a cold launch through `xrack-session://home`. The last restart verifies the cleared draft.

[Rust session API](../../docs/desktop.md#移动端会话恢复) · [Embedded view restoration](../../docs/mobile-sdk.md#页面状态恢复)
