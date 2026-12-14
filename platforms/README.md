# 原生平台适配

XRack 的移动端应用可以从 Rust 启动，也可以嵌入已有的 Android 或 iOS 窗口。这里放操作系统需要直接加载或调用的原生代码。Rust 负责可跨平台复用的状态和算法。

| 目录 | 负责的工作 |
| --- | --- |
| [android/host](android/host) | NativeActivity、应用生命周期与启动 Intent |
| [android/embedded](android/embedded) | SurfaceView、Kotlin 类型接口、嵌入式编辑器与 SDK 状态存储入口 |
| [android/input](android/input)、[android/accessibility](android/accessibility)、[android/window](android/window) | 输入法、拖放、无障碍与窗口行为 |
| [android/services](android/services) | 相机、通知、文档、音频焦点等系统服务。子目录 `sdk/` 包含只供嵌入式 SDK 使用的适配器 |
| [android/compose](android/compose)、[android/firebase](android/firebase) | 可选的 Compose 与 Firebase 适配器，由应用提供相应依赖 |
| [ios/host](ios/host)、[ios/input](ios/input) | 应用入口、场景配置、生命周期与输入 |
| [ios/embedded](ios/embedded)、[ios/services](ios/services)、[ios/share](ios/share) | Swift 类型接口、原生服务与分享扩展 |

## 开发边界

- UI 树、布局、绘制和通用事件处理留在 Rust。Android 与 iOS 的 Rust 适配层仍在 [xrack-platform-winit/src](../crates/xrack-platform-winit/src)。
- [语音抖动缓冲](../crates/xrack-media/src/voice/jitter.rs)按序号安排播放槽位，处理预缓冲、丢包、重放和大跨度跳跃。宿主保留各槽位的 PCM，播放时按 Rust 的结果取出音频或补静音。跨语言边界只传调度状态和序号。
- [移动端宿主协议](../bindings/host/mobile.rs)负责投递校验、128 条 FIFO、去重与队首确认，保留 v1 文件结构。Android 使用 AtomicFile 和协程，iOS 使用应用私有目录、原子写入和 actor。宿主成功处理消息后才确认。
- 帧采样由显示回调直接写入预分配的环形数组。Rust 在导出时统一处理时间顺序、分位数、预算计数与 CSV。热路径无需为记录样本再调用 JNI。
- 新增原生能力时先区分独立 Rust 宿主与嵌入式 SDK。依赖 `xrack_mobile_runtime` 的 JNI 接口只由 SDK 链接。保留 Rust 按名称加载的类，例如两种宿主都需要的 `XRackAudioFocus`。

## 构建与分发

`//platforms/android:native_host` 供 Rust 应用使用。`//platforms/android:activity.aar` 将共享源码与嵌入式接口一起编译，供 `//bindings/sdk:android_sdk` 组装 AAR。两者是互斥的宿主选择。旧 Bazel 标签通过 alias 兼容。Kotlin 目录按职责划分，JVM 包名保持 `dev.xrack.platform`。Maven 源码包按包名还原路径，Compose 仍可按需引入。

iOS 的 Objective-C 目标在 [ios/BUILD.bazel](ios/BUILD.bazel)。SwiftPM 分发时，[打包工具](../bindings/sdk/package_sdk.py)把平台文件映射到 `Sources/XRackMobile` 与 `Sources/XRackShareInbox`。编译插件见 [XRackCompile](../bindings/sdk/swift/Plugins/XRackCompile)。

```sh
bazel build --config=android --config=mobile-sdk //platforms/android:native_host //bindings/sdk:android_sdk
bazel build --config=mobile-sdk //bindings/sdk:XRackMobileCore
bazel test //bindings/mobile:saved_state_test //tests/mobile:package_sdk_test //crates/xrack-media:mobile_voice_test
```

平台专用的 Rust 接口见 [Android JNI](../bindings/mobile/android/mod.rs) 和 [iOS C 入口](../bindings/mobile/ios/mod.rs)。[SDK 打包](../bindings/sdk/README.md)和[验证工程](../tests/mobile/README.md)分别维护。端到端验证见 [Order Desk](../examples/mobile-extensions/README.md) 和 [移动端联调清单](../docs/mobile-validation.md)。
