# XRack 移动端语音输入

在示例里点击 **Start microphone**，按系统提示授予麦克风权限后，可以看到收到的 PCM 帧数和输入峰值。点击 **Stop microphone** 或切换到后台时，示例会停止采集。PCM 只在内存中用于计算电平。

```sh
bazel build --config=android --config=mobile-voice --repo_env=CARGO_BAZEL_ISOLATED=false \
  //examples/mobile-voice:android_app
apk="$(cd bazel-bin/examples/mobile-voice && pwd -P)/android_app.apk"
bazel run --repo_env=CARGO_BAZEL_ISOLATED=false //bazel:adb -- install -r "$apk"
```

```sh
bazel run --config=ios-sim --config=mobile-voice --repo_env=CARGO_BAZEL_ISOLATED=false \
  //examples/mobile-voice:ios_app \
  --@rules_apple//apple/build_settings:ios_simulator_device="iPhone 16 Pro" \
  --@rules_apple//apple/build_settings:ios_simulator_version=18.2
```

`VoiceCapture` 使用系统当前的输入路线，输出 48 kHz 单声道 `f32` PCM。`recv().await` 每次返回 10 毫秒的音频，应用可根据 `VoiceFrame::sequence` 检查是否发生丢帧。[语音 API](../../docs/desktop.md#移动端语音输入)

`//examples/mobile-voice:parity_test` 对照 AOT 和解释器的按钮、状态和电平。音频测试的虚拟设备不会打开麦克风。宿主可运行 `//crates/xrack-media:mobile_voice_test`，iOS 模拟器可运行 `//crates/xrack-media:voice_input_ios_test`，Android 设备可运行以 `--config=android` 构建的 `//crates/xrack-media:voice_input_android_probe`。

打开麦克风后可点 **Start local loopback** 把接收的帧送回本机。回环启动没有占用 UI 线程，确认播放设备消耗样本后会显示 **Playing PCM**。停止或切到后台会同时结束采集和播放。真实设备上建议佩戴耳机。
