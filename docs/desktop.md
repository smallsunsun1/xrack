# 桌面宿主与异步

[返回项目首页](../README.md)

## 嵌入到现有宿主

宿主保留自己的窗口和事件循环。Rust 可以用 `EmbeddedView::new` 将 AOT 组件或解释器实例绘制到同一 wgpu 设备的目标纹理。使用其他图形 API 的 Rust 宿主可通过 `offscreen_view` 获取 RGBA8 位图。C 和 C++ SDK 通过 `xrack_view_*` 或 `xrack::EmbeddedView` 提供位图路径。

所有调用都在组件所属的 UI 线程上完成。宿主按物理像素大小和缩放因子调整视口，按相对视图的逻辑坐标传递鼠标和滚轮，转发键盘、焦点及 IME 组合事件。IME 光标区域可用于放置系统候选框。宿主应在输入、组件状态或视口变化后重画，并根据 `next_frame_delay` 安排计时器和动画的下一帧。Rust 宿主还可以读取剪贴板请求和 AccessKit 树增量。无障碍系统适配及宿主事件调度由集成方负责。

```sh
bazel run //examples/native-modules:native_modules -- --embedded-check
```

macOS 的 C++ 示例用普通 AppKit 窗口同时显示原生标签和 XRack 子视图。通过已安装 SDK 中的 consumer 工程构建时，使用 CMake 的 `run_embedded` 目标。

## 编辑富文档

`RichDocument` 把样式段落、链接和图片保存在有稳定 ID 的文档块中。选择区用段落 ID 和 UTF-8 字节偏移表示，偏移必须落在字素边界。替换支持跨段落，样式命令、图片操作和文字编辑可以撤销与重做。

应用可以把段落的 `StyledText` 传给现有控件绘制，图片块用 `Image` 展示。示例用 `LineEdit` 接收单段输入，用 `StyledText` 展示样式结果。单一富文本编辑面的排版、跨块鼠标选区和分页打印仍是独立的编辑视图工作。

```sh
bazel run //examples/native-modules:native_modules
```

## 应用内 WebView

通过 Rust 的 `DesktopWindow::attach_web_view(WebViewOptions { … })`，把原生网页视图放在具名的 `.xr` 矩形上。锚点使用完整可见的无变换矩形。宿主随布局更新边界，在 XRack 菜单或弹层打开时隐藏对应视图。持有句柄可以保持挂载，释放句柄会移除视图。移动端窗口挂起时释放原生视图，恢复后按应用最后指定的 URL 重新加载。

| 平台 | 原生引擎和环境要求 |
| --- | --- |
| macOS | 系统 WebKit，在 AppKit 内容视图中挂载 |
| iOS | 系统 WebKit，在 UIKit 内容视图中挂载。通过 Bazel 链接 Rust 静态库的应用需链接 `WebKit.framework` |
| Windows | Microsoft Edge WebView2 Runtime。将对应架构的 SDK 文件 `WebView2Loader.dll` 放到应用可执行文件旁 |
| Linux | X11 会话、GTK 3 和 WebKitGTK 4.1，也兼容提供所用运行时符号的 4.0。现有 winit Wayland 窗口不支持这种子视图挂载 |
| Android | Android System WebView，通过 `XRackActivity` 在 Java UI 线程挂载。联网应用在自己的 manifest 中声明 `android.permission.INTERNET` |

macOS、iOS 和 Linux 使用临时网页数据存储。Windows 和 Android 使用各自应用的 WebView 数据目录。

Rust 可以用 `navigate` 加载 HTTP 或 HTTPS 地址。启用 `enable_messages` 后，消息受首次 URL 的同源主文档限制。网页在 Apple 平台调用 `window.webkit.messageHandlers.xrack.postMessage(text)`，在 Windows 调用 `window.chrome.webview.postMessage(text)`，在 Linux 和 Android 调用 `window.xrackPostMessage(text)`。Android 在传入消息端口后发出 `xrack-ready` 事件。Rust 用 `take_message` 读取字符串，也可用 `post_message` 向网页发送 `xrack` 事件。

桌面运行以下命令。消息检查使用本地网页，覆盖 Unicode 消息往返和 iframe 限制，还可通过 `--interpret` 使用解释器执行同一份布局。

```sh
bazel run //examples/native-modules:native_modules -- --web https://example.org/
bazel run //examples/native-modules:native_modules -- --web-check
```

iOS 和 Android 示例都加载同一个网页，并复用同一份 `.xr` 布局。

```sh
bazel build --config=ios-sim //examples/native-modules:webview_simulator
bazel build --config=android //examples/native-modules:webview_apk
```

## 异步 Rust

- `xrack::invoke_from_event_loop(move || { … })` 可以从任意线程投递一次 `Send + 'static` 闭包。桌面事件循环在 UI 线程执行它。投递成功表示入队，队列满或事件循环关闭时返回错误。
- `ui.as_weak().upgrade_in_event_loop(move |ui| { … })` 适合更新指定组件。弱句柄可发送到后台，组件本身仍留在 UI 线程。如果执行时组件已销毁，闭包会跳过。
- `xrack::spawn_local(async move { … })` 在 UI 线程轮询 Future，支持捕获 `Rc` 等 `!Send` 状态。可以在 UI 回调、投递到事件循环的闭包或其他本地任务中调用。返回的 `LocalTask<T>` 可以等待或用 `abort()` 取消，丢弃句柄会让任务继续运行。从窗口回调启动的本地任务会在该窗口关闭时取消。

先注册组件的 `on_*` 回调，再通过普通的 `run(ui)` 或 `Desktop::open(ui)` 启动界面。`bazel run //examples/async_demo:async_demo` 使用多线程 Tokio runtime 运行后台搜索，再用 `spawn_local` 等待 Tokio 的 `JoinHandle`。请求完成后，UI Future 核对请求 ID，再更新结果列表、候选和单行数据。也可以在后台拿到结果后直接调用弱句柄的 `upgrade_in_event_loop`。网络请求由应用的 Tokio runtime 驱动。

## 桌面语音

启用 Cargo 的 `media` feature 后，桌面 Rust 应用可通过 `xrack::voice` 接入麦克风和语音输出。Bazel 使用 `--config=media`。采集调用原生 FFmpeg `libavdevice`，每帧提供 10 毫秒的 48 kHz 单声道 PCM。应用负责连接通话传输，收到远端帧后把它们送到播放队列。

```rust
use xrack::voice::{VoiceCapture, VoicePlayback};

let microphone = VoiceCapture::start(None)?;
let playback = VoicePlayback::open()?;
let remote_audio = playback.sender();
```

`VoiceCapture::start` 会在工作线程打开设备。异步任务可以用 `recv().await` 取帧，设备停止时收到 `Ok(None)`，打开设备或采集失败时收到错误。等待收帧期间，Tokio 可以继续处理网络 I/O。同步调用可用 `try_frame()` 或在后台用 `wait_frame(timeout)`。用 `status()` 可以查看设备状态。`VoiceFrame::sequence` 可用于发现积压时被丢弃的帧。停止通话时调用 `stop()`，或者释放采集句柄。如果要在重开设备前确认上一次采集已退出，可在后台用 `wait_stopped(timeout)` 等待。保持 `VoicePlayback` 存活，把可克隆的 `remote_audio` 交给收包线程，调用 `push(&frame)` 播放。采集和播放队列各保留最多 12 帧。

macOS 使用 AVFoundation，`None` 选择系统默认麦克风，显式名称可用设备名或序号。Windows 使用 DirectShow，自动选择可用音频输入，也可传入音频设备名。Linux 使用 ALSA，支持例如 `default` 或 `hw:0,0`。macOS 应用包的 `Info.plist` 需要 `NSMicrophoneUsageDescription`，启用 App Sandbox 时还需音频输入 entitlement。 [Apple 麦克风权限](https://developer.apple.com/documentation/bundleresources/information-property-list/nsmicrophoneusagedescription)

通话连接、信令、编解码和回声消除可以放在独立的业务层。通过组件弱句柄更新静音状态和电平等显示数据，PCM 在后台传递。

用 [桌面语音示例](../examples/voice/main.rs) 检查本机麦克风。默认采集 3 秒，只在终端输出帧数、丢帧数和峰值电平。可用 `--device` 选设备，用 `--seconds` 调整时长。戴上耳机后可加 `--monitor`，把采集到的声音送到本地输出设备。

```sh
bazel run --config=media //examples/voice:voice
```

## 移动端语音输入

Android 和 iOS 的 Bazel 应用用 `--config=mobile-voice` 启用 `xrack::voice`。从用户操作中调用 `window.start_voice_capture().await`，由当前窗口处理麦克风授权，再打开系统输入设备。返回的 `VoiceCapture` 提供与桌面一致的 48 kHz 单声道 `VoiceFrame`，每帧 480 个 `f32` 样本。应用可用 `recv().await` 接入自己的传输或信号处理逻辑。原生音频回调通过固定容量队列向采集线程交付数据，丢帧会留下序号间隔。

Android 应用需在 Manifest 声明 `RECORD_AUDIO`，iOS 应用需在 `Info.plist` 提供 `NSMicrophoneUsageDescription`。进入后台时可调用 `stop()` 或释放采集句柄。移动端可用 `VoicePlaybackWorker::start()` 在工作线程打开默认输出路径，再用 `push(&frame)` 播放 `VoiceFrame`。设备启动期间返回 `Opening`，准备好后返回 `Accepted`。用 `played_samples()` 查询音频回调已消耗的单声道样本数。[双平台语音示例](../examples/mobile-voice/README.md)

## 移动端拍照

Android 和 iOS App 可以从点击等用户操作中调用 `window.capture_photo().await`。确认拍摄后返回 `Ok(Some(CapturedPhoto))`，取消时返回 `Ok(None)`，权限不足、相机不可用或输出失败时返回错误。`CapturedPhoto::path()` 指向应用私有目录中的 JPEG，保留 `CapturedPhoto` 直到文件读取、分享或导出结束。释放它时会清理临时文件。[拍照与保存示例](../examples/mobile-camera/README.md)

Android 把拍摄交给系统相机应用，并按本次拍摄授予临时输出 URI 的访问权。应用如果已经在 Manifest 声明 `CAMERA`，XRack 会先处理该权限。iOS 使用 UIKit 的相机界面，在相机可用后请求授权，并要求在 Info.plist 配置 `NSCameraUsageDescription`。[Android 相机 Intent](https://developer.android.com/guide/components/intents-common#Camera) · [UIKit 相机界面](https://developer.apple.com/documentation/uikit/uiimagepickercontroller)

### 保存到系统相册

`DesktopWindow::save_photo_to_library(path).await` 将一张本地图片保存到系统相册。请保留源文件或持有它的 `CapturedPhoto`、`PhotoSelection`，直到返回结果。Android 10 及以上用 MediaStore 发布副本。Android 8 至 9 须在 Manifest 声明 `WRITE_EXTERNAL_STORAGE` 并将 `maxSdkVersion` 设为 28，XRack 会在保存时请求该权限。iOS 须声明 `NSPhotoLibraryAddUsageDescription`，并使用系统的仅添加权限。授权拒绝或保存失败会返回错误。[Android 共享媒体](https://developer.android.com/training/data-storage/shared/media) · [iOS 添加照片权限](https://developer.apple.com/documentation/avfoundation/requesting-authorization-to-capture-and-save-media)

## 移动端应用事件

Android 和 iOS 的 Rust 宿主可以用 `Desktop::application_state()` 查询应用状态，并在启动闭包中用 `on_application_state_changed` 接收后续变化。`Active` 表示应用正在前台接收输入，`Inactive` 包括仍可见但暂时失去输入的状态，`Background` 表示已离开前台。应用可以按这些状态暂停动画轮询、恢复刷新或保存草稿。回调在 UI 线程执行，进入后台后可运行的时间由操作系统决定。

### 移动端系统栏

独立 Android 和 iOS 应用可通过 `window.set_system_bars(MobileSystemBars { ... })` 设置系统栏的可见性和图标文字的明暗。设置绑定到当前 XRack 窗口，表面重建时会重新应用。内容继续使用系统提供的安全区。Android 隐藏状态栏或导航栏后，可以通过边缘手势临时显示。iOS 的导航栏选项对应 UIKit 的 Home 指示条自动隐藏偏好，状态栏独立控制。[系统栏示例](../examples/mobile-system-bars/README.md) · [Android 沉浸模式](https://developer.android.com/develop/ui/views/layout/immersive) · [UIKit 控制器系统栏](https://developer.apple.com/documentation/uikit/uiviewcontroller#Managing-the-status-bar)

### 移动端会话恢复

独立 Rust 应用可在启动闭包调用 `desktop.on_session_state(save, restore)?`，把草稿、选择或页面路径交给系统保存。两个回调都在 UI 线程执行。保存回调返回 `Ok(Some(bytes))`，大小上限为 64 KiB。返回 `Ok(None)` 时跳过快照。恢复回调接收应用自己的编码格式，可先校验版本与字段，再一次写入界面状态。

Android 使用系统的 Activity 保存状态，iOS 用 UIKit 场景的 `NSUserActivity`。 iOS 应用在 `Info.plist` 的 `NSUserActivityTypes` 中声明 `dev.xrack.session-state`。回到原进程时沿用已有组件。系统交付的恢复快照只在启动阶段应用一次。会话快照适合临时界面状态，需要长期保留的业务数据可存到应用目录。[可运行示例](../examples/mobile-session/README.md) · [Android 保存 UI 状态](https://developer.android.com/topic/libraries/architecture/saving-states) · [iOS 场景恢复](https://developer.apple.com/documentation/uikit/uiscenesession/staterestorationactivity)

### 移动端网络状态

`desktop.watch_network()?` 订阅当前应用的默认网络路径。用 `current()` 读取最新状态，或在 `spawn_local` 任务中循环等待 `next().await`。初始状态可能为 `Unknown`，后续由系统报告 `Available` 或 `Unavailable`。短时间内多个更新会合并为最新状态。释放 `NetworkWatch` 会停止原生观察。

`metered` 表示 Android 的计费属性或 iOS 的昂贵路径提示，`constrained` 在 iOS 表示低数据模式。缺少有效值时返回 `None`。Android 应用在 Manifest 声明 `android.permission.ACCESS_NETWORK_STATE`。业务服务的连通性仍以实际请求结果为准。[网络状态示例](../examples/mobile-network/README.md) · [Android 默认网络](https://developer.android.com/develop/connectivity/network-ops/reading-network-state) · [Apple Network.framework](https://developer.apple.com/documentation/network/nwpathmonitor)

### 移动端屏幕常亮

导航、阅读和播放等需要持续显示的场景可以用 `window.keep_screen_awake()?` 申请屏幕常亮。在任务存续期间保存返回的 `ScreenAwakeGuard`。释放句柄或关闭窗口时会解除对应请求。应用失去前台活跃状态时恢复原有息屏行为，返回前台后重新应用仍有效的请求。多个请求各自管理生命周期。[双平台笔记示例](../examples/mobile-notebook/README.md) · [Android 屏幕常亮](https://developer.android.com/develop/background-work/background-tasks/awake/screen-on) · [iOS 空闲计时器](https://developer.apple.com/documentation/uikit/uiapplication/isidletimerdisabled)

### 移动端应用目录

`Desktop::application_data_dir()` 返回应用的私有持久化目录。Android 使用应用内部数据目录，iOS 使用沙箱里的 `Library/Application Support`。应用可以在工作线程创建所需的子目录和文件。Pocket Tasks 用它保存文件选择器授予的目录引用。[Apple Application Support](https://developer.apple.com/documentation/foundation/url/applicationsupportdirectory) · [Android 应用专属存储](https://developer.android.com/training/data-storage/app-specific)

`Desktop::application_cache_dir()` 返回系统可清理的应用私有缓存目录。Android 使用 `Context.getCacheDir()`，iOS 使用 `Library/Caches`。在工作线程创建所需子目录，并在读取缓存时处理文件缺失。离线笔记示例将原稿保存在持久化目录，用缓存目录准备导出副本。[离线笔记示例](../examples/mobile-notebook/README.md) · [Android 缓存目录](https://developer.android.com/reference/android/content/Context#getCacheDir()) · [Apple Caches](https://developer.apple.com/documentation/foundation/filemanager/searchpathdirectory/cachesdirectory)

### 移动端凭据存储

通过 `desktop.credential_store()?` 获得 `MobileCredentialStore`。在 `spawn_local` 任务里等待 `write(name, bytes)`、`read(name)` 或 `remove(name)`，系统存储操作在工作线程执行。写入同名条目会替换旧值。读取缺失条目返回 `Ok(None)`，读取已存的空字节值返回 `Ok(Some(vec![]))`。退出登录时可删除该会话的凭据，即使条目已经清除，删除也会成功。[双端凭据存储示例](../examples/mobile-credentials/README.md)

iOS 用应用的 Keychain，条目设为设备解锁时可读、仅限当前设备。Android 由 Android Keystore 持有 AES 密钥，私有的 `no_backup` 目录只保存 AES-GCM 加密记录。适用于保存刷新令牌等小段数据，存取内容在内存中仍以原始字节交给应用。[Apple Keychain 可访问级别](https://developer.apple.com/documentation/security/ksecattraccessiblewhenunlockedthisdeviceonly) · [Android Keystore](https://developer.android.com/reference/android/security/keystore/KeyGenParameterSpec) · [Android 备份排除目录](https://developer.android.com/reference/android/content/Context#getNoBackupFilesDir())

## 移动端相机和麦克风权限

Android 和 iOS 应用可以从当前窗口用 `permission_status(MobilePermission::Microphone).await` 查询授权，再在用户选择功能时用 `request_permission(...).await` 请求系统授权。相机对应 `MobilePermission::Camera`。在 `spawn_local` 中等待结果，获得 `PermissionStatus::Granted` 后再建立媒体会话。Android 的查询会将尚无授权的情况统一报告为 `Denied`，iOS 也会返回 `Undetermined` 或 `Restricted`。已授权的请求直接返回当前状态。[Android 运行时权限](https://developer.android.com/training/permissions/requesting) · [Apple 媒体授权状态](https://developer.apple.com/documentation/avfoundation/avauthorizationstatus)

用 `window.observe_permission(permission)?` 创建观察，在界面任务里调用 `updates.next().await`。窗口激活和授权请求完成后会重新查询，只交付变化的结果。返回应用设置时即可更新界面。观察本身不会弹出系统提示，关闭窗口或释放观察对象会结束观察。

应用仍需声明实际使用的权限。Android 在自己的 Manifest 声明 `android.permission.CAMERA` 或 `android.permission.RECORD_AUDIO`，iOS 在自己的 `Info.plist` 提供 `NSCameraUsageDescription` 或 `NSMicrophoneUsageDescription`。配置缺失会作为错误返回。[双平台权限示例](../examples/mobile-permissions/README.md)

在同一个启动闭包中用 `Desktop::on_open_url` 注册链接入口。系统创建应用时送来的链接和运行中打开的链接都会交给同一个回调。XRack 将 URL 传给业务代码，页面选择由业务代码根据允许的协议和路径决定。Pocket Tasks 用 `xrack-pocket://notes` 打开备注，用 `xrack-pocket://tasks` 回到任务页。

Android 使用 `XRackActivity`，在 Manifest 的 Activity 上为链接声明 `VIEW`、`DEFAULT` 和 `BROWSABLE`。单窗口应用可采用 `singleTop`，把新入口传给栈顶的现有 Activity。iOS 将 XRack 的 `SceneInfo.plist` 合并到 App 的 Info.plist，并通过 `CFBundleURLTypes` 声明自定义协议。HTTPS 链接使用系统配置的 Android App Links 或 iOS Universal Links。 [Android 深层链接](https://developer.android.com/guide/navigation/design/deep-link) · [iOS Universal Links](https://developer.apple.com/documentation/xcode/supporting-universal-links-in-your-app)

### 移动端接收文档

在启动闭包里通过 `desktop.on_open_documents(max_total_bytes, handler)?` 接收由系统打开的文档。XRack 在后台使用系统授权复制，每批最多 32 份文档且共用一个字节上限。UI 线程回调收到 `OpenedDocuments` 或导入错误。用 `paths()` 读取本地缓存路径，并保持对象存活直到业务读取或归档完毕。释放对象会清理临时副本。相同文件名保存在不同目录中。

Android 应用在 Manifest 里注册支持的 `VIEW`、`SEND`、`SEND_MULTIPLE` 和 MIME 类型，发送端提供 `content://` 读取授权。iOS 应用在 Info.plist 声明 `CFBundleDocumentTypes`，并按需要配置自定义文档类型。XRack 的场景代理会接收启动和运行中的文件 URL。[接收文档示例](../examples/mobile-documents/README.md) · [Android Intent](https://developer.android.com/reference/android/content/Intent/) · [iOS 文档打开](https://developer.apple.com/documentation/UIKit/synchronizing-documents-in-the-icloud-environment)

### 打开外部链接和应用设置

在用户点击后，可用 `DesktopWindow::open_external_url(url).await` 请系统打开绝对链接。网页、邮件、电话和自定义协议会交给系统注册的应用。`Ok(true)` 表示系统接受了请求，`Ok(false)` 表示系统无法打开该目标。对业务输入可按场景校验协议和目标。文件可通过系统分享接口交给其他应用。[Android 打开链接](https://developer.android.com/training/package-visibility/use-cases#open-urls) · [iOS 打开链接](https://developer.apple.com/documentation/uikit/uiapplication/open(_:options:completionhandler:))

用 `DesktopWindow::open_app_settings().await` 打开当前应用的系统设置。用户可以在那里重新授予相机或麦克风权限，应用恢复前台后可调用 `permission_status` 重新读取状态。[双平台权限与设置示例](../examples/mobile-permissions/README.md) · [iOS 应用设置](https://developer.apple.com/documentation/uikit/uiapplication/opensettingsurlstring)

### 移动端定位

先在用户操作中调用 `window.request_permission(MobilePermission::Location).await`。获准后，在应用前台活跃时用 `window.current_location().await` 获取一次 `LocationFix`，其中包含经纬度、水平精度（米）和系统测量时间。应用失去活跃状态、窗口关闭或调用方释放 Future 时，XRack 会取消正在等待的定位。应用可根据精度决定是否接受这次结果。[双平台定位示例](../examples/mobile-location/README.md) · [Android 定位授权](https://developer.android.com/develop/sensors-and-location/location/permissions/runtime) · [iOS 单次定位](https://developer.apple.com/documentation/corelocation/cllocationmanager/requestlocation())

Android 应用须声明 `ACCESS_COARSE_LOCATION`。同时声明 `ACCESS_FINE_LOCATION` 时会一起请求，用户可在支持的系统上选择大致位置。iOS 应用须在 Info.plist 声明 `NSLocationWhenInUseUsageDescription`，系统按用户选择的精度提供位置。[iOS 使用期间授权](https://developer.apple.com/documentation/corelocation/cllocationmanager/requestwheninuseauthorization())

用 `location_authorization().await` 查询当前授权级别，或用 `observe_location_authorization()` 观察窗口激活后变化的授权。两者都区分 `Approximate` 和 `Precise`，只读取授权与精度设置。[Android 定位精度切换](https://developer.android.com/develop/sensors-and-location/location/testing)

地图、运动等需要持续更新的页面可以调用 `window.watch_location(5.0)?`，请求按约 5 米的移动距离接收定位。传入 `0.0` 时采用系统的更新节奏。持有返回的 `LocationUpdates`，在 UI 任务中循环调用 `next_fix().await` 即可更新界面。消费速度低于系统回调速度时，这个接口保留最新的一笔位置。

停止追踪时释放 `LocationUpdates`。应用失去前台活跃状态也会结束订阅，恢复后可按业务需要重新订阅。系统服务失败、授权撤销或订阅结束时，`next_fix()` 返回错误。[Android 持续定位](https://developer.android.com/reference/android/location/LocationManager#requestLocationUpdates(java.lang.String,long,float,android.location.LocationListener)) · [iOS 持续定位](https://developer.apple.com/documentation/corelocation/cllocationmanager/startupdatinglocation())

### 移动端本地通知

在 Android 或 iOS 上，用 `window.request_permission(MobilePermission::Notifications).await` 处理用户主动开启通知的操作。获得 `PermissionStatus::Granted` 后，将 `LocalNotification` 交给 `window.schedule_local_notification(reminder).await`。`delay` 为零时请求立即送达。应用可以安排多个 ID。预约相同 ID 会替换待送达的提醒，调用 `window.cancel_local_notification(id).await` 会取消等待中的提醒并移除已显示的同 ID 通知。

通知可携带 `route`，点击后由 `Desktop::on_open_url` 在 UI 线程交给应用。应用根据路由字符串定位业务内容。Android 应用需声明 `POST_NOTIFICATIONS`，Android 13 及以后可从应用内请求授权。在较早的 Android 上查询系统通知开关。系统使用 **Reminders** 通知渠道，延迟触发遵循 Android 的非精确调度。iOS 应用通过 `UserNotifications` 请求授权，XRack 宿主会在启动前注册通知代理。如果宿主已经拥有原生代理，由宿主处理通知呈现与点击。[Android 通知权限](https://developer.android.com/develop/ui/views/notifications/notification-permission) · [iOS 通知代理](https://developer.apple.com/documentation/usernotifications/unusernotificationcenterdelegate) · [可运行示例](../examples/mobile-notifications/README.md)

`notification_settings().await` 读取当前通知设置，`observe_notification_settings()` 在窗口激活、请求授权或成功安排提醒后刷新。Android 返回应用开关和提醒渠道状态，iOS 返回授权级别及提醒、声音、角标设置。用 `open_notification_settings().await` 打开系统设置。Android 应用级通知已开启且提醒渠道存在时会直达该渠道。[Android 渠道设置](https://developer.android.com/reference/android/provider/Settings#ACTION_CHANNEL_NOTIFICATION_SETTINGS) · [Apple 通知设置](https://developer.apple.com/documentation/usernotifications/unnotificationsettings)

Android 应用可以在自己的 Manifest 中声明 `RECEIVE_BOOT_COMPLETED`，并为 `dev.xrack.platform.XRackNotifications` 添加 `BOOT_COMPLETED` 过滤器，启用重启恢复。恢复从本版新建或更新的预约开始生效。系统解锁后，XRack 读取应用私有存储里的待发提醒。未来提醒按预约时间重新登记，已经到期的提醒进入系统投递队列。系统只恢复每个 ID 最新的未取消预约。[示例 Manifest](../examples/mobile-notifications/AndroidManifest.xml) · [Android 闹钟恢复](https://developer.android.com/develop/background-work/services/alarms#boot)

## 多窗口

`Window` 可绑定 `no-frame: true;` 隐藏系统标题栏。`WindowMoveArea` 可包住自定义标题栏，空白位置拖过 4 个逻辑像素后开始系统移动，里面的按钮和其他交互控件仍处理各自的输入。设置 `enabled: false;` 只停用该区域的窗口拖动。打开菜单、下拉框或对话框时会暂停窗口手势。

无边框窗口可用 `resize-border-width: 8px;` 在四边和四角启用缩放命中区。该区域避开可交互控件，`resizable: false;` 关闭缩放。窗口的 `min-width`、`min-height`、`max-width` 和 `max-height` 长度会传给桌面宿主。Windows 和 Linux 使用 winit 的系统边缘缩放，macOS 通过 AppKit 更新窗口边框并保留对侧边缘。运行 `bazel run //examples/layout:layout -- --frameless` 可体验。

回调可以调用 `root.minimize()`、`root.maximize()`、`root.restore()`、`root.toggle-maximized()`、`root.set-full-screen(bool)` 和 `root.toggle-full-screen()`。`restore()` 请求恢复普通窗口。窗口的 `window-active`、`minimized`、`maximized` 和 `full-screen` 是只读的响应式状态，由宿主从原生窗口采样。`minimized-known` 表示当前后端能否报告最小化，例如 Wayland 上该值为 `false`。同一批切换请求按发出顺序解析，退出全屏后需要调整最大化状态时，宿主会等待退出确认。自定义标题栏可用这些属性更新按钮文字和无障碍名称。

`xrack_platform_winit::run_desktop` 在同一个 winit 事件循环中运行多个顶层组件。通过 `Desktop::open` 可在启动时或任意窗口的 UI 回调中创建新窗口。`DesktopWindow::close` 关闭指定窗口。所有窗口关闭、所有托盘图标隐藏或移除后，事件循环退出。

顶层 `.xr` `Window` 可实现 `close-requested() => { … }`，返回 `true` 允许关闭，返回 `false` 保留窗口。标题栏、Rust 的 `DesktopWindow::close()` 和 `.xr` 的 `root.close()` 都经过这个处理器。`root.close()` 在当前回调结束后提交关闭请求。处理器可先拒绝，再打开 `MessageDialog`，由确认回调清除未保存标记并重新请求关闭。运行 `bazel run //examples/form:form -- --close-guard` 体验。

在根 `Window` 下声明命名的 `SecondaryWindow`，并在其中放一个继承 `Window` 的组件实例。`visible <-> root.show-inspector;` 把显示状态和父组件同步，`show()`、`hide()` 控制显示，`close()` 提交子窗口的关闭请求。子窗口批准关闭后会将 `visible` 写回 `false`。隐藏会释放原生窗口并保留子组件实例，重新显示时可继续编辑。父窗口退出时，宿主先释放它拥有的辅助窗口。运行 `bazel run //examples/counter:counter -- --secondary` 体验。

每个窗口维护自己的焦点、编辑状态、计时器、原生对话框和本地任务。共享的响应式模型变化后，宿主在同一轮事件中刷新依赖失效的窗口，并合并各窗口的唤醒时间。兼容的 surface 复用 GPU 设备。运行 `bazel run //examples/counter:counter -- --windows` 可验证独立计数、共享状态、异步更新、动态开窗和关闭。

### iPad 指针输入

iPadOS 上，UIKit 将鼠标和触控板悬停送入 `HoverHandler`，滚轮和双指滚动使用 XRack 的 `WheelHandler` 与视口滚动路径。鼠标右键、触控板次要点击和 Control-click 可打开 `ContextMenuArea`。手指也可以长按打开菜单或滑动列表。[Pointer inspection 示例](../examples/ios/guide.zh-CN.md#ipad-鼠标与触控板)

### iOS 文件与相册

iOS 上，同一 XRack 窗口的 `.xr` 原生对话框与 Rust 发起的 Files、相册和分享面板一起排队。排队期间取消 Rust 请求会跳过对应面板。面板已经打开时，取消 Rust 请求会关闭它，UIKit 完成关闭后才展示下一个。文件导出在开始复制前取消时不会写入目标目录。已开始的文件复制和照片导入在后台处理。

发起 `.xr` 对话框的组件离开活动场景时，iOS 宿主会关闭它已打开的系统面板。该请求的结果会被丢弃，其余有效请求继续排队。

`DesktopWindow::select_color(initial, show_alpha).await` 会排队打开 iOS 系统色板，返回用户关闭面板时的最终 `Color`。隐藏透明度控件时，返回值保留初始 alpha。色板输出转换为 XRack 使用的 8 位 sRGB RGBA，超出 sRGB 范围的通道会裁剪。丢弃 Future 会取消请求。

`DesktopWindow::select_color_with_preview(initial, show_alpha, on_preview).await` 也会把编辑中的颜色交给回调。相邻的快速更新可能合并，回调由等待 Future 的任务执行。可以在 `spawn_local` 中更新临时色块，等 Future 返回后再提交最终颜色。

`DesktopWindow::select_directory().await` 打开 Files 并返回用户授权的 `IosDirectory`，取消时返回 `Ok(None)`。在工作线程用 `directory.with_read_access(relative_path, callback)` 读取目录或文件，传空路径可枚举目录。访问在回调结束时释放。

`directory.bookmark_data()` 可以生成由应用保存在私有存储中的系统书签。应用下次启动后，在工作线程用 `IosDirectory::from_bookmark(&bytes)` 恢复目录，再协调读取。书签失效、目录不可用或用户撤销授权时会返回错误，应用可以再次打开 Files 请求选择。

### Android 目录授权

对系统目录选择器返回的 `AndroidDirectory`，可在工作线程调用 `persist_read_access()`，保留该目录的读取授权。把返回值保存在应用私有目录，再次启动时用 `AndroidDirectory::from_persisted_uri(&android_app, &saved)` 恢复目录。Android 会检查保存的读取授权。用户撤销授权、目录被移走或文档提供方不可用时，可以重新打开选择器。应用更换已记住的目录时可以用 `release_persisted_read_access()` 释放旧授权。[Android Storage Access Framework](https://developer.android.com/training/data-storage/shared/documents-files#persist-permissions)

### 独立 Rust 应用的可写目录

两端都用 `DesktopWindow::select_writable_directory().await` 选择保存目录。目录操作和书签恢复在工作线程执行。新建文件遇到同名项目会报错，已有数据保留。[目录笔记示例](../examples/mobile-directory/README.md)

- Android 用 `persist_write_access()` 保存读写授权，重启后用 `AndroidDirectory::from_persisted_writable_uri(&android_app, &saved)` 恢复。`create_directory("exports")` 返回子目录，随后可以调用 `create_file("note.txt", "text/plain", bytes)`。用 `release_persisted_access()` 撤销根目录的读写授权，目录移走后也可以用保存的 URI 调用 `AndroidDirectory::release_persisted_uri()`。
- iOS 用 `bookmark_data()` 保存书签，重启后调用 `IosDirectory::from_writable_bookmark(&saved)`。`create_directory("exports")` 后可调用 `create_file("exports/note.txt", bytes)`。每次操作都在 Files 的协调访问期间打开 security scope。

### Android 和 iOS 相册选图

`DesktopWindow::select_photos(limit).await` 打开系统照片选择器，`limit` 必须大于零。成功时返回 `PhotoSelection`，取消时返回 `Ok(None)`。`selection.paths()` 按系统返回的顺序提供图片的应用私有副本。读取、分享或保存这些文件时，保留 `PhotoSelection` 存活。[拍照与选图示例](../examples/mobile-camera/README.md)

Android 优先使用系统 Photo Picker，不需要整个相册的读取权限。设备缺少 Photo Picker 时，使用只显示图片的系统文件选择器。文件选择器返回的数量超过 `limit` 时，XRack 会报错并让应用重新提示选择。[Android Photo Picker](https://developer.android.com/training/data-storage/shared/photo-picker)

iOS 上，`IosPhotoSelection` 是同一类型的现有名称。`selection.thumbnail(index, maximum_edge)` 可在后台线程用 ImageIO 解码预览，再把结果交回 UI 线程。调用缩略图的 `into_image()` 得到可写入 `.xr` 图像属性的 `Image`。Bazel 构建的 iOS 应用应链接 `PhotosUI` 和 `ImageIO`。[Pocket Tasks 相册示例](../examples/ios/guide.zh-CN.md#系统相册选图)

### Android 和 iOS 分享文件

`DesktopWindow::share_file(path).await` 和 `DesktopWindow::share_files(paths).await` 将一个或多个已有的绝对路径文件交给系统分享面板。调用方需保留源文件直到等待结束。iOS 在系统活动完成后返回 `Ok(true)`，Android 在用户选定接收应用后返回 `Ok(true)`。关闭分享面板时返回 `Ok(false)`。

Android 使用应用缓存中的副本和临时只读 `content://` 授权。在应用仍有缓存空间且系统授权有效时，接收应用可以在选择器关闭后读取副本。XRack 的共享副本最长可读取一天，准备新分享时会清理过期副本。Bazel 应用通过 `//crates/xrack-platform-winit/android:activity` 合并对应的 provider 声明。

两个平台都可以用 Pocket Tasks 的 **Notes → Share files** 将备注和摘要交给同一个分享面板。

### Android 和 iOS 批量导出文件

`DesktopWindow::export_files(paths).await` 让用户通过系统文件选择器指定一个目标目录，再在后台复制一批本地文件。路径列表必须非空，所有路径都必须指向已有的绝对路径文件。调用方需保留源文件直到等待结束。所有副本写入后返回 `Ok(true)`，取消选目录时返回 `Ok(false)`。遇到同名文件，副本会增加数字后缀。若文件提供方在写入中途失败，`Err` 包含出错信息，先前成功保存的文件会留在选定目录中。

两个平台的 Pocket Tasks 都可从 **Notes → Export bundle** 导出原始备注和摘要。在 `spawn_local` 中等待结果，再更新界面状态。Android 使用系统授予的目录 URI 写入，iOS 使用 Files 提供的协调访问。

### 系统托盘

Linux、macOS 和 Windows 桌面宿主可用 `Desktop::register_tray` 注册继承 `SystemTrayIcon` 的顶层组件。托盘应用可以独立运行，也可从菜单打开窗口。`icon` 接收 PNG 或 SVG 图像，`title` 和 `tooltip` 支持响应式绑定。`visible: false` 隐藏图标，组件和本地任务仍保留，`DesktopTray::close()` 释放它。最后一个窗口和托盘都关闭后，桌面事件循环退出。

托盘可声明一个静态 `Menu`，菜单内容支持子菜单、分隔线、动态可见性、勾选状态和共享 `Action`。在 macOS 上，`icon-template` 启用 AppKit 模板图标，带菜单的图标打开原生菜单，纯图标可处理 `clicked()`。在 Windows 上，左键激活触发 `clicked()`，右键或键盘菜单键打开原生菜单，空的 `tooltip` 使用 `title`，Explorer 重启后会重新注册图标。

Linux 使用会话 D-Bus 上的 StatusNotifierItem 和 DBusMenu，需要支持该协议的面板或桌面扩展。面板请求激活时触发 `clicked()`，菜单由面板呈现。面板稍后启动或重启时，应用会重新注册图标。D-Bus 回调通过事件队列交给 UI 线程，面板缓存的旧菜单命令会在菜单更新后失效。

托盘回调可通过 `spawn_local` 调度 UI 线程任务。运行 `bazel run //examples/tray:tray`，在系统托盘打开 **XRack** 菜单。Linux 可用 `dbus-run-session -- bazel run //crates/xrack-platform-winit:async_test -- status_notifier_round_trip --ignored` 在独立会话中运行协议测试。
