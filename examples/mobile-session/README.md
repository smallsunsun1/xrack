# Mobile session restoration

This example reuses the SDK's `RestorationConsumer`. **Prepare draft** writes a draft with Chinese text and emoji, adds an order, and opens its detail page. The snapshot contains the draft, orders, and page stack. The transient counter keeps counting in the same process and starts from zero after restoration into a new process.

## Android

```sh
bazel build --config=android --config=mobile-sdk --repo_env=CARGO_BAZEL_ISOLATED=false \
  //examples/mobile-session:android_app
apk="$(cd bazel-bin/examples/mobile-session && pwd -P)/android_app.apk"
bazel test --config=mobile-sdk --repo_env=CARGO_BAZEL_ISOLATED=false \
  //examples/mobile-session:android_session_test --test_arg=--serial=emulator-5570 \
  --test_arg="--apk=$apk"
```

Use a dedicated Android emulator. Go to the home screen and return to the same task to verify that the process and transient counter survive. Then use `am kill` on the background process and resume from the same task to verify the new process and restored snapshot.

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

Run `testStandaloneSceneRecoversStateAfterProcessDeath` in the `XRackConsumer` scheme. It first checks the existing process returning to the foreground, and then stops the background app and launches it again.

[Rust session API](../../docs/desktop.md#移动端会话恢复) · [Embedded view restoration](../../docs/mobile-sdk.md#页面状态恢复)
