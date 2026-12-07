# XRack 移动应用语言

示例把英文和法文 Fluent 资源编进独立应用和嵌入 SDK 使用的组件。应用选择系统语言列表里第一个能匹配语言包的语言。界面同时显示启动时的语言、当前语言和本地化数字。**Use English** 设置应用内覆盖，**Follow system** 重新使用系统偏好。切换语言后，**Add item** 修改的计数会保留。

## Android

```sh
bazel build --config=android --config=mobile-sdk --repo_env=CARGO_BAZEL_ISOLATED=false \
  //examples/mobile-localization:android_app //bindings/mobile/consumer:android_sdk_consumer
apk="$(cd bazel-bin/examples/mobile-localization && pwd -P)/android_app.apk"
embedded_apk="$(cd bazel-bin/bindings/mobile/consumer && pwd -P)/android_sdk_consumer.apk"
bazel test --config=mobile-sdk --repo_env=CARGO_BAZEL_ISOLATED=false \
  //examples/mobile-localization:android_localization_test \
  --test_arg=--serial=emulator-5570 \
  --test_arg="--apk=$apk" --test_arg="--embedded-apk=$embedded_apk"
```

设备回归使用 Android 13 或更新的专用模拟器，并恢复应用原来的语言设置。直接运行嵌入示例时，启动 `dev.xrack.sdk.consumer/.EmbeddedActivity` 并加上 `--ez xrack-locales true`。

## iOS

```sh
bazel run --config=ios-sim //examples/mobile-localization:ios_app \
  --@rules_apple//apple/build_settings:ios_simulator_device="iPhone 16 Pro" \
  --@rules_apple//apple/build_settings:ios_simulator_version=18.2
```

通过系统设置更改 App 语言，或者在 Xcode 的 Run Scheme 中选择法语。嵌入 SDK 的 Xcode 消费项目可用 `make_ios_consumer.py --localization` 生成。手动启动时加 `--locales`，也可以在 `XRackConsumer` scheme 中直接运行随项目生成的 XCUITest。
