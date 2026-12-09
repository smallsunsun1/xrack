# 用 XRack 开发移动 App

已有 Kotlin 或 Swift 应用可以使用 [XRack 移动 SDK](mobile-sdk.md)。以下内容适用于从同一份 Rust 和 `.xr` 源码构建两端的应用。

## 新建独立应用

在 XRack 仓库中运行脚手架，目标目录会成为独立的 Bazel 工作区。生成的 `MODULE.bazel` 通过 `local_path_override` 引用当前 XRack 源码，应用逻辑在自己的 `main.rs` 和 `main.xr` 中。

```sh
python3 tools/new_mobile_app.py ../my-xrack-app
cd ../my-xrack-app
bazel build --config=android //:android_app //:android_app_bundle
bazel run --config=ios-sim //:ios_app \
  --@rules_apple//apple/build_settings:ios_simulator_device="iPhone 16 Pro" \
  --@rules_apple//apple/build_settings:ios_simulator_version=18.2
```

在 macOS 上用 Xcode 编译 iOS 应用。Android SDK、NDK 和 JDK 由 Bazel 提供，编译器的 LLVM 和 MLIR 也由 Bazel 提供。应用的根模块配置了目标 Rust 工具链和 Bazel 规则补丁。移动 XRack 源码后，在应用的 `MODULE.bazel` 更新引用路径。[脚手架模块配置](../tools/mobile_app_template/MODULE.bazel.in) · [Bazel 模块覆盖](https://bazel.build/versions/9.2.0/external/module#overrides)

要从视频应用起步，用 `python3 tools/new_mobile_app.py --media ../my-xrack-player`。生成的项目带有 [移动 MediaPlayer 示例](../examples/video/MOBILE.md)、一段本地 MP4 和 `--config=mobile-media`，仍使用上面的 Android、iOS 构建命令。普通脚手架也提供 `--config=mobile-media`，可在自己的界面加上 `MediaPlayer` 后启用。应用根模块与 XRack 共用 FFmpeg 版本、补丁和解码配置。

`--config=android` 面向 `arm64-v8a`。在 Intel 模拟器上开发时，可用 `bazel build --config=android-x86_64 //:android_app` 构建 `x86_64` APK。保持平台目标名与实际 ABI 一致，`rules_android` 用它命名 APK 和 AAB 的原生库目录。主仓库和脚手架使用相同的 NDK 规则补丁。

在独立应用目录中，可用 Bazel 下载的 ADB 安装调试 APK。先在 `BUILD.bazel` 修改应用标识和显示名称，若已修改标识，也更新启动命令中的包名。

```sh
adb_path="$(bazel cquery --output=files @androidsdk//:platform-tools/adb)"
adb="$(bazel info execution_root)/$adb_path"
"$adb" install -r bazel-bin/android_app.apk
"$adb" shell am start -W -n dev.xrack.starter/dev.xrack.platform.XRackActivity
```

应用可以在自己的 `MODULE.bazel` 中声明 Rust 依赖。使用 crate_universe 时为应用的 crate 仓库取独立名称，例如 `app_crates`。把应用 crate 的 Bazel 目标放入 `xr_mobile_application` 的 `deps`。

## 规则用法

`xr_ui_library` 编译 `.xr` 界面，`xr_mobile_application` 用同一份 Rust 入口打包 Android APK、Android App Bundle 和 iOS App。从独立模块调用时，从 `@xrack` 加载相同规则。[仓库内的计数器源码](../examples/counter/BUILD.bazel)

`xr_ui_library` 默认从 XRack 源码构建编译器。已经有同版本、适配构建宿主的预编译 `xrackc` 时，可以把它放在应用工程中，用 `exports_files(["xrackc"])` 声明为工具文件，再为 `xr_ui_library` 设置 `compiler = ":xrackc"`。

```python
load("//bazel:mobile_app.bzl", "xr_mobile_application")
load("//bazel:xrack.bzl", "xr_ui_library")

xr_ui_library(
    name = "counter_ui",
    src = "counter.xr",
)

xr_mobile_application(
    name = "counter",
    src = "mobile.rs",
    android_application_id = "dev.xrack.counter",
    display_name = "XRack Counter",
    ios_bundle_id = "dev.xrack.counter",
    deps = [":counter_ui"],
)
```

```rust
use counter_ui::Counter;
use xrack_platform_winit::Desktop;

xrack_platform_winit::mobile_main!(setup);

fn setup(desktop: &Desktop) -> Result<(), String> {
    desktop.open(Counter::new())?;
    Ok(())
}
```

`setup` 负责创建窗口和绑定业务回调。`srcs` 可以添加其他 Rust 模块，`compile_data` 可声明 `include_str!` 等编译期输入，`deps` 用于添加 Rust 依赖。`.xr` 导入和图片资源分别在 `xr_ui_library` 中用 `sources` 和 `assets` 声明。

## Android

仓库的 `--config=android` 构建 arm64-v8a。规则生成的默认 Manifest 使用最低 API 26 和目标 API 36。

```sh
bazel build --config=android --repo_env=CARGO_BAZEL_ISOLATED=false \
  //examples/counter:android_counter //examples/counter:android_counter_bundle

apk="$(cd bazel-bin/examples/counter && pwd -P)/android_counter.apk"
bazel run --repo_env=CARGO_BAZEL_ISOLATED=false //bazel:adb -- \
  -s emulator-5570 install -r "$apk"
bazel run --repo_env=CARGO_BAZEL_ISOLATED=false //bazel:adb -- \
  -s emulator-5570 shell am start -W -n dev.xrack.counter/dev.xrack.platform.XRackActivity
```

替换设备编号后，上述 APK 可用于调试安装。`android_counter_bundle` 生成 `android_counter_bundle_unsigned.aab`，默认配置要求拆分包里的原生库按 16 KB 对齐。`bazel run //bazel:bundletool` 使用 Bazel 下载的 AAPT2 和 ADB 来生成、安装拆分包。上传 Play 时用项目的上传密钥签署 AAB。[Android 打包验证](../examples/android/README.md) · [bundletool](https://developer.android.com/tools/bundletool) · [Play 签名](https://developer.android.com/studio/publish/app-signing)

默认 Manifest 声明启动 Activity 和配置变更，并为生成的原生库填好 `android.app.lib_name`。独立 Rust 应用在运行时接收主题、字体大小、粗体文本、布局方向、对比度和动画偏好。自定义 Manifest 时，为应用保留 `android:supportsRtl="true"`，并在 Activity 的 `android:configChanges` 中保留 `uiMode|fontScale|fontWeightAdjustment|locale|layoutDirection`，让这些设置可以在同一 Activity 中更新。[系统外观示例](../examples/mobile-appearance/README.md)

用生成的 Manifest 时，可在 `xr_mobile_application` 传入 `android_permissions = ["android.permission.INTERNET"]` 来允许联网。使用自定义 Manifest 的应用在 XML 中声明对应的 `<uses-permission>`。

需要权限、深层链接、重启接收器或主题时，传入自己的 `android_manifest`，并在 `XRackActivity` 中保留如下元数据。`android_resources` 接收图标和主题等 Android 资源。`android_apk_options` 与 `android_bundle_options` 可分别设置底层 Bazel 规则的参数。[提醒示例 Manifest](../examples/mobile-notifications/AndroidManifest.xml)

```xml
<meta-data android:name="android.app.lib_name" android:value="${xrackNativeLibrary}" />
```

## iOS

```sh
bazel run --config=ios-sim --repo_env=CARGO_BAZEL_ISOLATED=false \
  //examples/counter:ios_counter \
  --@rules_apple//apple/build_settings:ios_simulator_device="iPhone 16 Pro" \
  --@rules_apple//apple/build_settings:ios_simulator_version=18.2
```

默认打包为 iPhone 和 iPad 应用，最低系统为 iOS 18.2。规则负责合入 XRack 的 UIKit 场景配置。用 `ios_infoplists` 传入自己的 plist，可以声明用量说明、URL Scheme 和应用配置。`ios_options` 可传入图标、entitlements 或 provisioning profile。[提醒示例配置](../examples/mobile-notifications/BUILD.bazel)

真机打包用同一个目标和 `--config=ios-device`。在 `ios_options` 中设置 `provisioning_profile`，并让 Xcode 可访问与 Bundle ID、描述文件及目标设备匹配的签名身份。开发安装和 App Store 分发使用各自匹配的签名材料。[rules_apple 真机打包](https://github.com/bazelbuild/rules_apple/blob/main/doc/tutorials/ios-app.md)

调用 `Desktop::credential_store()` 的应用可以在 `xr_mobile_application` 中设置 `ios_keychain = True`。未提供签名设置时，规则根据 Bundle ID 提供模拟器 Keychain 的应用身份。传入 `entitlements` 或 `provisioning_profile` 后，由应用的签名配置提供身份。[凭据示例配置](../examples/mobile-credentials/BUILD.bazel) · [Apple Keychain 访问组](https://developer.apple.com/documentation/security/sharing-access-to-keychain-items-among-a-collection-of-apps)

`version` 和 `build_number` 分别设置规则生成的 Manifest 与 plist 中的版本和构建号。使用自己的文件时，在其中维护对应的版本字段。

## 界面语言

独立 Rust 应用默认使用系统提供的应用语言偏好。Fluent 语言包按偏好顺序协商，数字格式使用首选语言的地区规则。需要在组件初始化时读取翻译时，使用 `MyApp::new_with_locale(desktop.locale_context()?)`。应用内的语言选择使用 `Desktop::set_locale`，再用 `Desktop::follow_system_locale` 恢复系统偏好。Android 可在当前 Activity 中更新语言，前提是清单处理 `locale|layoutDirection`。在默认 Android Manifest 中可用 `android_locale_config = "@xml/app_locales"` 注册应用语言，并通过 `android_resources` 提供 XML。iOS 根据系统和应用声明的语言偏好选择语言。[移动语言示例](../examples/mobile-localization/README.md)

## 独立窗口的动画调度

Android 和 iOS 的独立窗口通过系统刷新回调推进连续动画和绘制。延迟开始的动画和画面和视图尺寸未变化时，帧回调可以继续推进动画时钟。系统请求重绘或画面变化时，独立窗口会提交新帧。普通定时器仍按各自的截止时间唤醒。应用退到后台时会暂停待处理的刷新，回来后重新建立帧动画的时间基准。惯性滚动、边界回弹、滑动翻页和选择轮吸附也会在显示刷新时按实际经过的时间采样。可以用帧采样示例检查绘制前回调，并试用松手后的惯性滚动。[帧采样示例](../examples/mobile-frame-pacing/README.md)

## 移动端内存压力

独立应用收到 Android 的内存裁剪回调或 iOS 的内存警告时，会回收可以重建的渲染缓存，包括图片纹理、复用的图层、字形遮罩和临时绘制目标。进入后台时也会回收这些缓存。组件属性、业务数据和当前编辑不因这次回收而重置，下一次绘制按需重建资源。应用进程被系统结束时，由[应用会话恢复](../examples/mobile-session/README.md)保存业务状态。[Android 内存回调](https://developer.android.com/reference/android/content/ComponentCallbacks2) · [UIKit 内存警告](https://developer.apple.com/documentation/uikit/responding-to-memory-warnings)

## 接入系统功能

需要打开系统面板或申请授权时，在界面回调中用 `spawn_local` 等待 `DesktopWindow` 的异步接口。系统面板关闭后，可以在同一个任务中更新界面状态。

| 应用场景 | Android 和 iOS 用法 |
| --- | --- |
| 恢复被系统重建的应用会话和导航位置 | [会话恢复示例](../examples/mobile-session/README.md) |
| 保存并恢复离线草稿，用私有缓存暂存导出副本 | [离线笔记示例](../examples/mobile-notebook/README.md) |
| 保存刷新令牌，在退出登录时清除本地凭据 | [移动端凭据存储](desktop.md#移动端凭据存储) |
| 自动填充登录信息、联系人和收货地址 | [移动端自动填充示例](../examples/mobile-autofill/) |
| 打开敏感页面前让系统验证设备所有者 | [设备认证示例](../examples/mobile-authentication/README.md) |
| 拍照、从相册多选、保存照片 | [相机与相册示例](../examples/mobile-camera/README.md) |
| 从系统「打开方式」接收文档 | [接收文档示例](../examples/mobile-documents/README.md) |
| 从分屏中的其他应用拖入文件 | [系统文件拖放示例](../examples/mobile-file-drop/README.md) |
| 读取文件、记住目录、导出或分享文件 | [文件与分享接口](desktop.md#ios-文件与相册) |
| 用 `.xr` 的 `FileDialog` 导入项目目录和其中的相对路径资源 | [Android 目录导入](../examples/android/guide.zh-CN.md#声明式目录导入) · [iOS 目录导入](../examples/ios/guide.zh-CN.md#声明式目录导入) |
| 播放点击、确认和提示音 | [移动 SoundEffect 示例](../examples/sound_effect/MOBILE.md) |
| 播放本地视频和 HTTPS HLS、暂停和拖动进度 | [移动 MediaPlayer 示例](../examples/video/MOBILE.md) |
| 申请麦克风权限、接入语音输入 | [移动端语音输入](desktop.md#移动端语音输入) · [权限示例](../examples/mobile-permissions/README.md) |
| 打开浏览器、其他应用或当前应用的系统设置 | [外部链接和设置接口](desktop.md#打开外部链接和应用设置) |
| 进入播放页时请求横屏，退出时恢复系统旋转策略 | [屏幕方向示例](../examples/mobile-orientation/README.md) |
| 切换系统栏图标明暗和沉浸模式 | [系统栏示例](../examples/mobile-system-bars/README.md) |
| 显示离线状态，在按流量计费时调整同步策略 | [网络状态示例](../examples/mobile-network/README.md) |
| 在导航、阅读或播放期间保持屏幕常亮 | [屏幕常亮接口](desktop.md#移动端屏幕常亮) |
| 签到时读取当前坐标，在地图页面持续追踪位置 | [前台单次和连续定位](desktop.md#移动端定位) |
| 在前后台切换时保存状态、从链接打开指定页面 | [应用事件](desktop.md#移动端应用事件) |
| 计划本地提醒、点击通知跳转 | [本地通知示例](../examples/mobile-notifications/README.md) |
| 在选择变化、确认或错误时请求系统触觉反馈 | [触觉反馈示例](../examples/mobile-feedback/README.md) |
