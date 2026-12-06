# XRack Credentials

点 **Save sample** 保存一段固定测试数据，点 **Read credential** 检查结果。点 **Replace sample** 后可以关闭并重新打开应用，验证已替换的凭据仍可读取。点 **Remove credential** 清除这条凭据。界面只显示操作状态。

## Android

```sh
bazel build --config=android --repo_env=CARGO_BAZEL_ISOLATED=false \
  //examples/mobile-credentials:android_app
apk="$(cd bazel-bin/examples/mobile-credentials && pwd -P)/android_app.apk"
bazel run //bazel:adb -- -s emulator-5570 install -r "$apk"
bazel run //bazel:adb -- -s emulator-5570 shell am start -W -n \
  dev.xrack.mobile_credentials/dev.xrack.platform.XRackActivity
```

Android 回归使用调试 APK，在已启动的模拟器上验证重新启动后读取、删除和持久化文件中的密文。

```sh
bazel test --repo_env=CARGO_BAZEL_ISOLATED=false \
  //examples/mobile-credentials:android_credentials_ui_test \
  --test_arg="--apk=$apk" --test_arg=--serial=emulator-5570
```

## iOS

```sh
bazel run --config=ios-sim --repo_env=CARGO_BAZEL_ISOLATED=false \
  //examples/mobile-credentials:ios_app \
  --@rules_apple//apple/build_settings:ios_simulator_device="iPhone Duo" \
  --@rules_apple//apple/build_settings:ios_simulator_version=27.2
```

把 `run` 和目标替换为 `test //examples/mobile-credentials:ios_credentials_ui_test` 可用 XCTest 检查 Keychain 写入、替换、重启读取和删除。选择本机安装的模拟器型号和运行时。

## 界面一致性

`bazel test //examples/mobile-credentials:parity_test` 会在 Rust AOT 和 MLIR 解释器上核对按钮回调和界面状态。
