# XRack 移动端本地提醒

页面显示系统当前的通知设置。Android 分别显示应用通知开关和提醒渠道状态，iOS 显示声音设置。点击 **Open reminder settings** 后从系统设置返回，页面会自动刷新。

打开示例后点击 **Enable notifications** 并授予权限。**Show now** 立即请求通知。用 **Reminder delay** 选择 8、30 或 90 秒，再点击 **Schedule reminder**。回到主屏幕后等待系统通知。点击 **Water the plants** 会返回示例并显示 **Opened plant reminder**。用 **Cancel reminder** 可取消等待中的提醒或移除已经显示的通知。

## Android

```sh
bazel build --config=android --repo_env=CARGO_BAZEL_ISOLATED=false \
  //examples/mobile-notifications:android_app
apk="$(cd bazel-bin/examples/mobile-notifications && pwd -P)/android_app.apk"
bazel run --repo_env=CARGO_BAZEL_ISOLATED=false //bazel:adb -- install -r "$apk"
bazel run --repo_env=CARGO_BAZEL_ISOLATED=false //bazel:adb -- shell am start -W \
  -n dev.xrack.mobile_notifications/dev.xrack.platform.XRackActivity
```

提醒由系统非精确调度，App 退到后台或进程退出后仍可送达。示例开启了重启恢复。设备重启并解锁后，未来的提醒会按预约时间重新登记，关机期间到期的提醒会尽快送达。Android 15 及以后，用户再次打开被强行停止的应用后，系统也会触发恢复。[Android 闹钟调度](https://developer.android.com/develop/background-work/services/alarms#boot) · [Android 15 应用停止规则](https://developer.android.com/about/versions/15/behavior-changes-all#stopped-state)

在专用模拟器上运行下列回归。测试会实际重启该模拟器，验证替换后的预约时间、取消后重启，以及打开在重启期间到期的提醒。

```sh
bazel test --repo_env=CARGO_BAZEL_ISOLATED=false \
  --test_arg=--serial=emulator-5570 --test_arg="--apk=$apk" \
  //examples/mobile-notifications:android_reboot_ui_test
```

## iOS

```sh
bazel run --config=ios-sim --repo_env=CARGO_BAZEL_ISOLATED=false \
  //examples/mobile-notifications:ios_app \
  --@rules_apple//apple/build_settings:ios_simulator_device="iPhone 16 Pro" \
  --@rules_apple//apple/build_settings:ios_simulator_version=18.2
```

系统通知权限、专注模式和横幅设置决定提醒的呈现方式。[Apple 本地通知](https://developer.apple.com/documentation/usernotifications/scheduling-a-notification-locally-from-your-app)

`bazel test //examples/mobile-notifications:parity_test` 验证同一份 `.xr` 的 AOT 与解释器路径，包括延迟选择、回调参数、操作期间的禁用状态和打开提醒后的文案。[Rust API](../../docs/desktop.md#移动端本地通知)
