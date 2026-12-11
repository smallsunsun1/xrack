# 移动端 MediaPlayer

[MobileVideo](mobile.xr) 用 `MediaPlayer` 播放随应用打包的 H.264／AAC MP4。进度滑块可以在暂停时拖动，音量滑块绑定到 `volume`。退到后台会暂停播放，回来后用 **Play video** 从当前位置继续。

点击 **HTTPS sample** 可打开 Apple 的 Bip Bop HLS 样片，也可以在 **Media URL** 中输入自己的地址。直播源会显示当前可回看范围，并提供 **Go live**。HTTPS 连接同时检查服务器名称和证书链。iOS 使用 Security.framework，Android 使用宿主应用的默认 TrustManager。需要联网播放的 Android 宿主应声明 `android.permission.INTERNET`。 [Apple HLS 样片](https://developer.apple.com/streaming/examples/)

从 XRack 仓库根目录用 `--config=mobile-media` 构建。Bazel 将 FFmpeg 的解码器和 miniaudio 输出编入原生应用或嵌入 SDK。独立 Rust 应用从缓存目录读取打包的 MP4，SDK 示例从 `ui.mlir` 旁的 `XRackResources.bundle` 读取同一份素材。

## Android

```sh
bazel build --config=android --config=mobile-sdk --config=mobile-media \
  --repo_env=CARGO_BAZEL_ISOLATED=false \
  //examples/video:android_video //bindings/mobile/consumer:android_sdk_consumer
apk="$(cd bazel-bin/examples/video && pwd -P)/android_video.apk"
sdk_apk="$(cd bazel-bin/bindings/mobile/consumer && pwd -P)/android_sdk_consumer.apk"
bazel test --config=mobile-sdk --repo_env=CARGO_BAZEL_ISOLATED=false \
  //examples/video:android_mobile_video_test --test_arg=--serial=emulator-5570 \
  --test_arg="--apk=$apk" --test_arg="--embedded-apk=$sdk_apk"
```

安装后可启动独立应用 `dev.xrack.mobile_video/dev.xrack.platform.XRackActivity`。在 SDK 消费应用里，启动 `dev.xrack.sdk.consumer/.EmbeddedActivity` 时传入 `--ez xrack-media-player true`。

在设备测试命令中加入 `--test_arg=--https`，可在两种宿主中追加 HTTPS HLS 播放测试。

## iOS

```sh
bazel run --config=ios-sim --config=mobile-sdk --config=mobile-media \
  --repo_env=CARGO_BAZEL_ISOLATED=false //examples/video:ios_video \
  --@rules_apple//apple/build_settings:ios_simulator_device="iPhone 16 Pro" \
  --@rules_apple//apple/build_settings:ios_simulator_version=18.2
```

嵌入应用使用同样启用了 `--config=mobile-media` 的 `//bindings/mobile:XRackMobileCore`，按 [移动 SDK 打包说明](../../docs/mobile-sdk.md) 生成本地 Swift 包。用该包生成外部测试项目，并在同一台模拟器中安装独立示例。

```sh
python3 bindings/mobile/verification/make_ios_consumer.py --media-player \
  --out /tmp/xrack-video-consumer --local-package /path/to/XRackMobile --version X.Y.Z
```

运行 `XRackConsumer` scheme 的 `MediaPlayerUITests` 可测试两种宿主。手动运行 SDK 示例时用 `--media-player` 启动参数。

## 验证音频焦点和中断

Android 测试可构建额外的焦点测试应用，再用 `--test_arg=--focus-apk=/绝对路径/focus_probe.apk` 运行 `android_mobile_video_test`。该应用通过后台广播向系统申请音频焦点，保持被测播放器窗口在前台。测试验证 XRack 收到焦点丢失后暂停，并在用户再次点击播放后继续。

```sh
bazel build --config=android --config=mobile-sdk --repo_env=CARGO_BAZEL_ISOLATED=false \
  //examples/video:focus_probe
```

iOS 消费示例在 `--audio-interruption` 模式下可发出 `AVAudioSession` 中断和结束通知。`MediaPlayerUITests/testAudioInterruptionPausesEmbeddedPlayer` 用它验证暂停和手动继续。

Android 的 `android_mobile_video_test` 加上 `--test_arg=--audio-route`，可在专用模拟器中模拟有线耳机插拔，验证独立应用和嵌入 SDK 都会暂停，等用户再次点击 **Play video** 后继续。iOS 用 `MediaPlayerUITests/testRemovingAnAudioOutputPausesEmbeddedPlayer` 发送模拟路由通知，验证输出断开会暂停，设备接入或现有输出保持时播放继续。

如果模拟器的系统镜像不向 AudioService 报告有线耳机，使用 `--test_arg=--audio-route-fixture` 在 SDK 消费应用内触发同一个路由接收器。这个用例验证接收事件后的暂停与手动恢复。

## 测试直播、回看和切档

在 Mac 上启动直播生成脚本。它用带 `libx264` 编码器的 FFmpeg 生成 120 kbps 和 480 kbps 两档直播，每秒更新一次回看窗口。

```sh
python3 examples/video/live_server.py
bazel run //bazel:adb -- -s emulator-5570 reverse tcp:8785 tcp:8785
```

Android 模拟器通过上面的 ADB 映射访问测试流。iOS 模拟器直接使用同一个本地服务。点击 **Local live** 打开直播，再点 **Go live** 开始播放。进度滑块显示当前回看范围，状态显示当前码率与落后时间。拖动到较早的位置可回看，点 **Go live** 回到直播播放点。直播状态会容许播放列表前进约一个分片的误差。

播放升到 480 kbps 后，点 **Simulate weak network**，把播放器读入缓冲的速率限制到 180 kbps，观察它降到 120 kbps。点 **Restore network** 后，播放缓冲恢复时会重新升档。Android 设备测试可以追加 `--test_arg=--live`，iOS 运行 `MediaLiveUITests`。两者都会验证降档、恢复升档、拖动回看和回到直播。

## 验证证书拒绝

生成仅用于本地测试的自签证书并启动一个可播放的 HLS 服务。证书带有正确的 `127.0.0.1` SAN，测试设备无需安装或信任该证书。

```sh
test_tls_dir="$(mktemp -d)"
openssl req -x509 -newkey rsa:2048 -nodes -days 1 -subj /CN=127.0.0.1 \
  -addext subjectAltName=IP:127.0.0.1 -keyout "$test_tls_dir/key.pem" \
  -out "$test_tls_dir/cert.pem"
python3 examples/video/tls_test_server.py \
  --cert "$test_tls_dir/cert.pem" --key "$test_tls_dir/key.pem"
```

在 iOS 模拟器上运行 `MediaHttpsUITests`，覆盖可信 HLS 和证书拒绝。Android 模拟器可用 `bazel run //bazel:adb -- -s emulator-5570 reverse tcp:9447 tcp:9447` 映射测试端口，然后在 Android 设备测试命令中加入 `--test_arg=--untrusted-url=https://127.0.0.1:9447/untrusted.m3u8`。服务端应记录 TLS 握手被拒绝。
