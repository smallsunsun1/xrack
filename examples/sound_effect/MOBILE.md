# 移动端 SoundEffect

独立 Rust 应用和嵌入 SDK 共用 [SoundDemo](sound_effect.xr)。点击「播放确认音」播放预加载的 WAV，也可开启循环、静音或停止。Android 和 iOS 的 Bazel 构建使用 miniaudio 完成解码和输出，预加载阶段只读取和转换采样，首次播放才打开输出设备。音效播放使用本地 WAV，文件大小上限 16 MiB，时长上限 10 秒。

独立应用用 `include_bytes!` 把示例 WAV 随二进制打包，并在应用缓存目录中准备可读取的路径。嵌入 SDK 在构建 `.xr` 时将 WAV 纳入运行时资源包，保持 `ui.mlir` 与 `XRackResources.bundle` 相邻。iOS 仍由宿主应用设置音频会话类别和路由。

## Android

```sh
bazel build --config=android --config=mobile-sdk --repo_env=CARGO_BAZEL_ISOLATED=false \
  //examples/sound_effect:android_mobile //bindings/mobile/consumer:android_sdk_consumer
apk="$(cd bazel-bin/examples/sound_effect && pwd -P)/android_mobile.apk"
sdk_apk="$(cd bazel-bin/bindings/mobile/consumer && pwd -P)/android_sdk_consumer.apk"
bazel test --config=mobile-sdk --repo_env=CARGO_BAZEL_ISOLATED=false \
  //examples/sound_effect:android_mobile_sound_test --test_arg=--serial=emulator-5570 \
  --test_arg="--apk=$apk" --test_arg="--embedded-apk=$sdk_apk"
```

安装后可直接启动 `dev.xrack.mobile_sound/dev.xrack.platform.XRackActivity`，或给 SDK 示例的 `.EmbeddedActivity` 加上 `--ez xrack-sound-effect true`。设备测试验证循环、主动停止和离开前台后停止播放。

## iOS

```sh
bazel run --config=ios-sim //examples/sound_effect:ios_mobile \
  --@rules_apple//apple/build_settings:ios_simulator_device="iPhone 16 Pro" \
  --@rules_apple//apple/build_settings:ios_simulator_version=18.2
```

使用同版本的本地 SDK 生成 Xcode 消费项目，并把独立应用装到同一台模拟器。

```sh
python3 bindings/mobile/verification/make_ios_consumer.py --sound-effect \
  --out /tmp/xrack-sound-consumer --local-package /path/to/XRackMobile --version X.Y.Z
```

`XRackConsumer` scheme 中的 `SoundEffectUITests` 会分别验证独立应用和嵌入 SDK。手动启动消费应用时用 `--sound-effect`。

`SoundEffectUITests/testAudioInterruptionStopsLoopingEffect` 在模拟器中向 iOS 音频会话发出中断和结束通知，验证中断会停止循环音效，用户重新触发后才播放。
