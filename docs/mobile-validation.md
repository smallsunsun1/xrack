# Android 和 iOS 联调与验收

这份清单针对 XRack 的嵌入式 SDK、独立应用和 [Order Desk](../examples/mobile-extensions/README.md)。本地测试使用合成订单、专用模拟器和独立应用目录，不需要云端账号、推送密钥或实际付款。

## 本地验证

自动保存测试用 60 秒的合并间隔，让应用进入后台前仍有一次待提交的修改。测试先确认界面显示 **Updating preferences**，再回到主屏幕并重新激活应用，要求 30 秒内观察到冲突。这个时间包含进程调度、切换界面和自动化读取的开销。普通应用的默认合并间隔仍是 300 毫秒。

| 场景 | 入口 | 验收条件 |
| --- | --- | --- |
| Compose 和 SwiftUI 双向绑定 | `//bindings/mobile/consumer:composition_host_parity_test`、Android `embedded_android_ui_test --test_arg=--compose-bindings`、iOS `make_ios_consumer.py --swiftui-bindings` | 原生和 XRack 分别递增一次，双方都显示 2，派生属性显示 4。两侧都可切换全局收藏。原生写入后同一轮撤回，两边仍显示 2。替换组件后计数和收藏恢复新实例默认值。 |
| 异步订阅 | Android `embedded_android_ui_test --test_arg=--record-models`、iOS `RecordModelsUITests` | 两个订阅者独立读取，取消其中一个后另一个仍能收到更新。暂停消费时只保留最新值。窗口列表和全局计数共同驱动 Stream 标签，整表替换后显示 Fresh row 和 2 saved。页面重开或释放后旧订阅结束。 |
| 属性订阅 | `//crates/xrack-runtime:property_test`、`//bindings:parity_test`、Android 和 iOS 的订单模型示例 | 首次显示第一行。内容相同的列表替换不通知。连续插入、移动、修改、删除只通知一次，列表整表替换后继续通知。关闭连接或重新打开组件后，已排队的通知失效。 |
| 原生宿主访问全局对象 | `//bindings:parity_test`、`//bindings/mobile/consumer:embedded_parity_test`、Android `embedded_android_ui_test --test_arg=--record-models`、iOS `make_ios_consumer.py --record-models` | 窗口和全局对象的同名属性相互独立。恢复深色模式、闰日、时间和订单后，点击 Pin order，确认原生回调和信号更新列表、行键和主题。旧 Android 句柄不能写入新组件。 |
| 共享状态和主题 | `//bindings/mobile/consumer:live_types_test`、`//tools:mobile_live_test` | 同一窗口的不同页面共享主题，第二个窗口独立。热更新保留显式设置、回调和信号订阅，未改动的默认值按新声明求值。拒绝不兼容的全局属性和嵌套类型后，上一版继续工作。 |
| Live 界面重载 | `//tools:mobile_live_test`、`//tools:mobile_live_device_test`、`//bindings/mobile/consumer:live_types_test` | 新增属性或其他导出组件后仍能输入。修改已有属性的写权限时保留上一版界面。结束进程后直接启动上次接受的版本，移除新增属性后仍能继续热重载。 |
| 页面参数和多实例 | `//examples/mobile-quick-actions:link_test`、`//examples/mobile-extensions:parity_test` | 同一页面的不同参数各自保留草稿。重复打开同一订单时，按访问 ID 区分实例。返回时恢复前一个草稿。数据不变时组件能稳定复用场景。 |
| 系统返回与恢复 | [StackView](controls.md#stackview-navigation)、[会话示例](../examples/mobile-session/README.md) | 取消返回不调用离开检查。拒绝返回不改变栈。接受返回只移除一个实例。重建时先恢复路径和参数，再处理启动链接。 |
| 自动保存冲突 | [偏好设置](mobile-sdk.md#protect-autosave-across-editors)、Android `embedded_android_ui_test --test_arg=--state-store`、iOS `testApplicationStateStoreSurvivesColdLaunchAndClearsSelectedPreferences` | 两个编辑器读到同一版本。另一个编辑器先提交。切后台后本地草稿仍可见，选择 **Use device** 不写入，选择 **Keep mine** 重新检查已查看的版本。冷启动后读到用户选中的值。 |
| 多笔订单的草稿恢复 | [订单示例](../examples/mobile-quick-actions/README.md#test-both-installed-versions)、`//tools:mobile_link_device_test` | Live 热重载保持原进程。两种构建在后台结束进程后，返回同一任务或场景，确认进程 ID 已改变。订单 57 显示 573，返回订单 81 显示 812，链接接收次数仍为两次。 |
| 原生视图 | `//tools:mobile_extension_device_test` | 真实输入两份草稿。原生控件随锚点移动，裁剪区外的触摸落在后面的 XRack 按钮上。禁用、释放后不再拦截触摸。 |
| Android 消息 | 同一设备测试及 [Firebase 适配器](../bindings/mobile/firebase/README.md) | 消息 ID 重放不重复打开订单。前台时 JobScheduler 写入新事件，无需切换应用即可消费。 |
| Apple 消息与任务 | 同一设备测试及 `--check-services` | 模拟前台通知，检查不同订单和重复 ID。模拟令牌轮换与失败，后台任务过期、失败、成功都只回调一次。 |
| 性能 | [性能采集命令](#帧采样) | 热身后每次操作取得一份提交样本。回调链路互斥分段，阶段和与总时间一致。 |

### 帧采样

按 [示例构建说明](../examples/mobile-extensions/README.md) 准备优化前后的四个包。使用相同的界面、系统版本、设备型号和窗口方向。关闭其他重负载构建。将包放到同一个目录，命名为 `base.apk`、`base.ipa`、`fast.apk`、`fast.ipa`。指向专用的 ARM64 Android 模拟器和 iOS 模拟器，测试会重新安装订单示例并停止该应用的旧进程。

```sh
d="$PWD/.tools/order-benchmark"
for pair in base:1 fast:1 fast:2 base:2 base:3 fast:3; do
  version=${pair%:*}
  n=${pair#*:}
  bazel run //tools:order_profile -- --serial "$serial" --package "$d/$version.apk" --out "$d/$version-android-$n.csv"
  bazel run //tools:order_profile -- --udid "$udid" --package "$d/$version.ipa" --out "$d/$version-ios-$n.csv"
done
bazel run //tools:order_profile -- --compare "$d" --rounds 3 --out "$d/report.html"
```

每轮用 SDK 的 `invoke` 交替调用 `open-order("57")` 与 `pop-visit()`，共 72 步。页面初始帧单独等待，前 8 步作预热。每次操作等待新的提交，检查深度为 2 或 1。统计 64 个样本。重新安装不等于清空系统着色器缓存。初次安装和持续交互请分开记录。

使用 `view.frameProfiler = XRackFrameProfiler()` 开始采集，`summary()` 查看汇总，`csv()` 导出最近的样本，`reset()` 开始新一段。将属性置为 `null` 或 `nil` 可以停止采集。仅在宿主线程读取。CSV 不存放输入文本和路由参数。

| 列 | 计时范围 |
| --- | --- |
| `action_ns` | 示例调用业务回调的同步时间，在显示回调之外单列 |
| `total_ns` | 一次宿主显示回调的墙钟时间 |
| `scene_ns` | 动画、绑定、事件派发和场景更新，扣除布局 |
| `layout_ns` | 准备布局、查缓存、文本测量和几何刷新，含同一帧内多次准备 |
| `acquire_ns` | 获取交换链纹理 |
| `paint_ns` | 准备绘制和资源、生成绘制命令，扣除单列的编码和提交 |
| `encode_ns` | 最终画布编码、图集和场景命令的整理 |
| `submit_ns`、`present_ns` | 调用 wgpu 队列提交命令和请求呈现的同步时间 |
| `bridge_ns`、`host_ns` | 其余原生桥接，以及 Rust 调用之外的宿主同步工作 |

P95 采用最近秩。逐项 P95 不可相加。报告不包括输入等待下一个显示回调的时间，也不能单独判定 GPU 执行、VSync 等待和系统合成时长。真机上配合 Android FrameTimeline 或 Instruments 检查实际呈现。

### 列表、连续动画与拖动

使用上面的 Order Desk 安装包和专用模拟器。安装包需包含三个 `Motion` 根组件。Android 的 ADB 由 Bazel 提供。iOS 需要和设备测试相同的 idb 工具。采集会重装示例应用并结束它之前的进程。

| 场景 | 输入 | 正确性检查 |
| --- | --- | --- |
| `MotionList` | 对 10,000 行、每行 76 逻辑像素的订单列表向上滑动两次。每行包含多段文字、圆角背景、编号和进度条 | 检查滚动回调。双后端用例还会远距离滚动再回到顶部，检查可见行和实例化数量。 |
| `MotionCards` | 同时启动 18 张卡片的 3.6 秒横向动画 | 检查动画实际产生多帧，分别验证解释器和 AOT 的中间位置。 |
| `MotionDrag` | 在 18 行时间轴上往返拖动指示线 | 检查触摸移动事件和实际提交帧，双后端用例另行检查指示线坐标。 |

```sh
bazel test //examples/mobile-extensions:parity_test //tools:order_profile_test
bazel test //tests:gpu_test --test_arg=moving_card_groups
for pair in base:1 fast:1 fast:2 base:2 base:3 fast:3; do
  version=${pair%:*}
  n=${pair#*:}
  bazel run //tools:motion_profile -- --serial "$serial" --package "$d/$version.apk" \
    --out "$d/android-$version-$n"
  bazel run //tools:motion_profile -- --udid "$udid" --package "$d/$version.ipa" \
    --idb-python "$idb_python" --idb-companion "$idb_companion" \
    --idb-site-packages "$idb_site_packages" --out "$d/ios-$version-$n"
done
```

可加 `--scene MotionDrag` 单独采集。每次等待首帧后预留 450 ms，再记录 5 秒。CSV 包含所有完成的显示回调，统计时只取 `submitted=1` 的行，去除前 8 个提交帧。对应的 `.count` 文件记录场景响应次数。手势派发和合帧随平台调度而变，每轮应同时检查帧数、响应次数、P50 和 P95。报告不会把模拟器的提交次数当成真机帧率。

## 真机联调清单

每次使用测试账号、测试应用标识和测试后端。只在授权的测试设备上安装。设备令牌、私钥和真实用户载荷不要放进仓库或报告。

### Android

- [ ] 使用发行签名的测试 APK，在 Android 8、13、14 及以上设备检查键盘、系统返回、进程回收、分屏、原生控件遮挡和旋转。
- [ ] 配置 Firebase 测试项目并注册应用自己的消息服务。分别验证首次注册、更新、退出账号和重新登录。区分安装 ID 与旧式注册令牌。
- [ ] 从测试后端发送数据消息和带通知的消息，分别覆盖前台、后台、点击冷启动和通知权限拒绝。检查重复投递、乱序、过期和越权订单。
- [ ] 断网后重连，验证网络约束、任务停止、重新提交、重试退避和取消。若启用跨重启任务，重启设备后核对持久化任务。
- [ ] 用真机 Perfetto 同步记录 60/120 Hz 下的列表滚动和页面切换，核对调度、CPU、GPU 和 SurfaceFlinger 的逐帧时间。

### iOS

- [ ] 使用带 Push Notifications 和所需 Background Modes 的测试描述文件。核对应用标识、签名环境和 APNs topic。
- [ ] 仅在明确的通知启用操作后调用注册接口，验证同意、拒绝、重新授权、注册错误、令牌更新与后端解绑。
- [ ] 分别发送前台提示、后台提示、点击进入和纯后台更新。核对 `UNUserNotificationCenterDelegate`、冷启动 `connectionOptions` 及后台回调。记录未送达情况，不把通知注入命令成功视作页面已经处理。
- [ ] 使用应用自身的 `BGTaskSchedulerPermittedIdentifiers` 注册刷新，开启 Background Fetch。在系统实际调度、超时取消及网络失败时检查完成回调和下次调度。
- [ ] 在 iPhone、iPad 分别检查返回手势取消和完成、输入焦点、画面旋转、VoiceOver、内存警告与切后台。使用 Instruments 记录冷启动、Metal GPU 工作和实际呈现。

[Apple 远程通知注册](https://developer.apple.com/documentation/usernotifications/registering-your-app-with-apns) · [Apple 后台任务](https://developer.apple.com/documentation/backgroundtasks/using-background-tasks-to-update-your-app) · [Firebase 消息分发](https://firebase.google.com/docs/cloud-messaging/android/receive-messages) · [Android 任务](https://developer.android.com/reference/android/app/job/JobService)
