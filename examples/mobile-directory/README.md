# 目录笔记

这个独立 Rust 应用使用两端系统的目录选择器。点 **Remember writable folder** 后可以退出进程，重启并点 **Restore folder**，再保存并读回报告。报告保存在所选目录的 `exports/report.txt`。重复保存会提示重名，原报告保留。

```sh
bazel build --config=android --config=mobile-sdk --repo_env=CARGO_BAZEL_ISOLATED=false \
  //examples/mobile-directory:android_app
apk="$(realpath bazel-bin/examples/mobile-directory/android_app.apk)"
bazel run //bazel:adb -- install -r "$apk"
bazel run //bazel:adb -- shell am start -W \
  -n dev.xrack.mobile_directory/dev.xrack.platform.XRackActivity
```

Android 设备回归会准备独立的测试目录，验证只读和读写两种授权，再检查重复写入与移动目录后的错误。模拟器编号用实际设备替换。

```sh
bazel test --config=mobile-sdk --repo_env=CARGO_BAZEL_ISOLATED=false \
  //bindings/mobile/consumer:embedded_android_ui_test \
  --test_arg=--standalone-directory --test_arg=--serial=emulator-5570 \
  --test_arg="--apk=$apk"
```

```sh
bazel run --config=ios-sim --repo_env=CARGO_BAZEL_ISOLATED=false \
  //examples/mobile-directory:ios_app \
  --@rules_apple//apple/build_settings:ios_simulator_device="iPhone 16 Pro" \
  --@rules_apple//apple/build_settings:ios_simulator_version=18.2
```
