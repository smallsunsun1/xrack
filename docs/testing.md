# 应用 UI 测试

[返回项目首页](../README.md)

`xrack-testing` 是业务项目的 Cargo 开发依赖，随 XRack 一起发布。它接受实现 `Component` 的实例，同一套操作可用于由 `xrack-build` 生成的 Rust 组件和从优化后 MLIR 创建的解释器实例。默认无窗口运行，使用与桌面共享的布局、命中测试和输入状态，无需显卡和系统字体。

## 在 Cargo 项目使用

在已有的 [Cargo 应用](cargo.md) 中加入与所用 XRack 版本一致的 `xrack-testing`。下面是仓库当前版本的配置，使用 crates.io 时以实际发布版本为准。

```toml
[dev-dependencies]
xrack-testing = "=0.13.0"
```

将下面的代码放在 `tests/ui_test.rs`。例子使用 [Counter](../examples/cargo-consumer/ui/counter.xr) 的控件 ID `increment`，由 `build.rs` 生成组件。运行 `cargo test`。

```rust
use xrack_testing::{ActivationKey, Size, UiDriver};

xrack::include_modules!();

#[test]
fn increments_from_mouse_and_keyboard() {
    let mut ui = UiDriver::headless(Counter::new(), Size::new(240.0, 120.0));

    ui.click("increment");
    assert_eq!(ui.component().get_count(), 1);
    assert_eq!(ui.focused(), Some("increment"));

    assert!(ui.activate(ActivationKey::Enter));
    assert_eq!(ui.component().get_doubled(), 4);
}
```

- `find_path("save")` 用来检查目标是否存在，返回缺失或重名错误。点击会经过命中测试，目标被遮挡或位于视口之外时测试会失败。
- `scroll`、`tab`、`fill_focused` 和 `activate` 可组合成用户操作。断言可以读取 `ui.node(id)` 的可见属性、`ui.focused()` 或 `ui.component()` 的业务状态。
- 虚拟列表和表格只查找当前已实例化的行。先滚到目标，再用模型的 `row_key(index)` 和 `find_row_path` 查找行。表格可用 `find_table_cell_path(view_id, key, column)`。路径反映当前布局，滚动、排序或数据更新后应重新解析。
- 测试可通过 `ui.update(|component| { … })` 注入业务结果并刷新场景。异步请求用测试桩控制完成顺序，DSL Timer 用 `advance_time(Duration)` 推进。该时钟用于 DSL Timer、编辑和测试驱动产生的交互时间，应用的 Tokio runtime 由应用测试自行控制。
- `UiDriver::headless` 使用近似字宽。需验证字体、像素输出、IME 或系统窗口行为时，应使用对应的原生测试。GPU 用例可复用驱动的 `scene()`、`layout()` 和 `input()`。

## 声明式 UI 测试

独立的场景文件可以选中任意一个 `.xr` 组件，用与 Rust 测试相同的无窗口驱动执行。解释器模式由 `xrackc --emit ui-test` 加载界面，失败时返回非零退出码，并输出包含步骤序号、操作、预期值、实际值和焦点的 JSON 报告。

```sh
xrackc --emit ui-test tests/declarative_ui/counter.xrtest
xrackc --emit ui-test tests/declarative_ui/tst_counter.xr
```

- [`counter.xrtest`](../tests/declarative_ui/counter.xrtest) 使用 JSON。填写 `version: 1`、`source`、`component` 和 `steps`。源路径相对场景文件解析。可用 `viewport` 设置逻辑尺寸。
- [`tst_counter.xr`](../tests/declarative_ui/tst_counter.xr) 使用普通 .xr 语法。导入 [`UiTestCase`](../tests/declarative_ui/test-case.xr)，填写 `source` 与 `component-name`，在 `run` 回调里写点击、输入和断言。测试组件用来描述步骤，可通过 `--test-definition` 选择同一文件中的一个测试组件。
- 支持通过唯一控件 ID 点击、填值和滚动，也支持 Tab 导航、Enter 或 Space 激活以及推进 DSL Timer。断言可以读取组件公开属性、节点值和焦点。JSON 数组可断言字符串和整数列表。
- `--emit ui-test-rust` 为同一场景生成完整的 Rust 测试源码，由 AOT 生成的类型化 getter 读取公开属性。使用与编译器同版本的 `xrack-runtime` 与 `xrack-testing` 编译该文件。仓库的 `//tests:declarative_ui_aot_test` 演示这条 Bazel 路径。
- Attach 的 **Save UI Test** 可把单一源码版本的录制保存为 `.xrtest`，然后添加断言。VS Code 的 **XRack: Run UI Test** 运行打开的测试文件并在输出面板显示报告。录制跨源码版本的热重载，以及需要注入业务回调或验证原生输入的场景，可继续使用专用回放和 Rust 测试。

## 帧准备与布局回归

`FrameCache` 产出 `PreparedFrame`，其中包含最终场景、对应的布局、逻辑视口和代次。桌面、预览和 `UiDriver::prepared_frame()` 都从这份结果读取布局。虚拟视图先布局视口，计算可见行与列，再请求委托内容并放入同一帧。事件、视口和虚拟化服务由组件实例持有，帧使用可失效的绑定。窗口通过 `PreparedFrame::window_effects()` 获取当前帧的注册，释放组件或替换注册后，旧帧无法继续调度效果。

Attach 性能面板分别报告直接复用布局、用原尺寸重算变换和裁剪、重新布局。虚拟视图的基础场景更换时会重新准备，因为可见行的内容可以依赖组件状态。`prepared_virtual_table_matches_fresh_layout_while_editing_in_both_backends` 用同一份表格场景验证滚动后的编辑、重绘、旋转和列宽变化，并逐次对照全新布局和命中结果。

## 帧性能分析

在原生窗口中复现卡顿，关闭窗口后每个窗口会生成一个 CSV。两种执行模式都从同一处采样。采集保留最近 240 帧。最大的一次超预算帧还会保留前 30 帧和后 15 帧。默认预算 16,667 微秒，可通过 `FrameProfileOptions::frame_budget` 调整。

```sh
XRACK_FRAME_PROFILE_DIR="$PWD/.tools/frame-profile" bazel run //examples/async_demo:async_demo
python3 tools/ui_frame_report.py .tools/frame-profile/window-*.csv -o .tools/frame-profile/report.html
```

在报告中选取最慢帧，再用滑块与前后帧比较。UI 准备阶段包含采样到的场景更新与布局，表面纹理获取单独计时。命令录制与提交记录 CPU 耗时。窗口采样截至提交。基准另有提交后等待 GPU 完成的耗时。报告的 P95 按导出的记录计算，可能包含保留下来的较早慢帧。需要实际呈现时间时，可使用下文的 Metal 呈现反馈。

点击产生的操作记录保存在同名的 `.actions.csv`。报告自动读取这份文件。选中一帧后，可查看其按钮激活方式、组件和元素、实例 ID 或虚拟行键、源码代次与回调分发耗时。源码路径在当前机器可读时，点击行列链接可用 VS Code 打开声明或处理器。用真实窗口点击异步示例中的「搜索」，再等结果返回。加载状态与结果帧通过同一个操作 ID 关联。

在 Rust 回调里通过 `spawn_local` 启动的 Future 每次轮询都会恢复操作上下文。业务结果写回当前窗口后，调用 `xrack::action_trace::mark_update()` 将结果关联到下一次提交。多个操作可合并到同一帧。操作日志有固定容量。

应用已经安装 `tracing` subscriber 时，筛选 `xrack::diagnostics`。通过 `window_id` 和 `frame` 对齐 `window_update`、`profile_frame_submitted` 与 CSV 文件名及帧编号。实时搜索示例的更新 span 还带有关联的请求 ID。

运行下面的万行表格基准后，Bazel 的 `test.outputs` 目录另外包含 `table-aot.csv` 和 `table-interpreter.csv`。可以将两份 CSV 一起传给报告脚本，在同一页面查看两个后端。传入 `--perfetto trace.json` 可另存按帧时间戳组织的计数器。

### 异步搜索的操作时间线

在 macOS 用同一套采集设置运行 AOT 与实时解释器。窗口启动后点击一次「搜索」，等搜索结果与补充详情出现，再正常关闭窗口。

```sh
XRACK_FRAME_PROFILE_DIR="$PWD/.tools/search-aot" \
  bazel run //examples/async_demo:async_demo -- --profile-present

XRACK_FRAME_PROFILE_DIR="$PWD/.tools/search-interpreter" \
  XRACK_LIVE_PROJECT="$PWD" bazel run //examples/async_demo:async_demo_live -- --profile-present

python3 tools/ui_frame_report.py .tools/search-aot/window-*.csv \
  .tools/search-interpreter/window-*.csv -o .tools/search.html \
  --perfetto .tools/search-trace.json
```

应用可通过 `xrack::run_with_frame_profile` 或 `xrack::run_desktop_with_frame_profile` 传入 Rust 配置。Android 的原生入口可通过 `xrack::platform::run_android_with_frame_profile` 传入相同配置。未设置 `output` 时，可用 `XRACK_FRAME_PROFILE_DIR` 指定输出目录。默认帧预算为 16,667 微秒，默认只采样到提交。[移动端采样示例](../examples/mobile-frame-pacing/README.md#查看帧报告)

```rust
let options = xrack::FrameProfileOptions {
    frame_budget: std::time::Duration::from_micros(8_333),
    presentation: xrack::PresentationProfile::Presented,
    ..Default::default()
};
xrack::run_with_frame_profile(ui, options)?;
```

选择 `PresentationProfile::PresentedAndGpu` 可额外采集 Metal GPU 依赖完成探针。异步搜索示例接受 `--profile-present --profile-gpu` 用于这个对照。示例的 `--trace` 开启结构化终端日志，Attach 采样由 `XRACK_PROFILE_UI` 控制。

报告的操作选择器用同一个 ID 展示点击送达、回调、Tokio 等待及计算、UI 写回和相关帧的提交与呈现。应用通过 `action_trace::timing()` 将操作标识带进后台任务，通过 `TimingKind` 记录后台区间和 UI 写回区间。平台把 Metal drawable 的 `presentedTime` 写入 `.timeline.csv`，用帧号关联回填结果。支持原生呈现反馈时，报告才显示点击至结果呈现耗时。两份采集在 Perfetto 中按各自第一条点击对齐，分别位于两个进程组。

## 运行仓库基准

`//tests:ui_scenario_test` 验证万行表格滚动、修改一条可见记录、键盘编辑和插入后保持行身份。同一用例运行 AOT 和解释器两次，还验证键盘激活和确定性的 DSL Timer。

```sh
bazel test //tests:ui_scenario_test
bazel test //tests:ui_frame_benchmark -c opt --nocache_test_results \
  --test_arg=--nocapture --test_output=all
```

macOS CI 跑同一份万行表格的无窗口版本，覆盖 AOT 和解释器。该用例约束每次更新的布局次数、可见行数量和模型扫描、克隆次数，并在日志中记录 CPU 帧准备的 p50、p95 和 p99。托管 runner 上的耗时用于对照趋势。真实 GPU 的离屏结果在下述基准中测量。

基准固定 640×360 逻辑像素、2 倍渲染比例和 10,000 行。每帧滚动并修改一条可见记录。每个后端预热 30 帧，再统计 240 帧。JSON 报告包含 GPU、后端、p50/p95/p99、绑定求值、布局和渲染计数，保存在测试的 `test.outputs/ui-frame-benchmark.json` 中，也会写入测试日志。

两条后端共享 GPU 设备，各自创建 renderer 和离屏目标。加 `--test_env=XRACK_BENCH_INTERPRETER_FIRST=1` 可反转执行顺序，报告会记录实际顺序。比较 DSL 执行开销时先看 `prepare_ms`。它包括滚动、更新与布局。`gpu_wait_ms` 是提交后等待设备完成的墙钟时间，包含主机等待开销。

基准通过真实 GPU 绘制到离屏纹理，并串行等待提交完成。结果可对比场景准备、提交及 GPU 等待开销。桌面合成器呈现、掉帧率和输入到实际显示的延迟需要另外做原生窗口测量。比较时使用同一台机器、同一 GPU 后端和相同构建参数，先重复运行测出正常波动范围，再设性能回归门槛。

跨框架离屏对照的整帧计时截至 GPU 完成。Qt Quick 的 QRhi 测试在提交后调用 `finish()` 再读取计时，像素读回单独执行。[Qt QRhi 文档](https://doc.qt.io/qt-6/qrhi.html#endOffscreenFrame)

矢量绘制基准在 640×480 逻辑像素的窗口内绘制 192 个带描边的三次曲线路径，像素比例为 2。路径位置和尺寸固定，填充色逐帧切换。分别测一种和十二种轮廓，每种场景对照直接绘制、轮廓缓存和 GPU 覆盖纹理缓存。预热 10 帧后，统计 60 帧的绘制提交和 GPU 完成耗时。

```sh
bazel test //tests:gpu_test -c opt --nocache_test_results --test_output=all \
  --test_arg=--ignored --test_arg=--nocapture --test_arg=benchmark_vector_geometry
```

在同一命令上加 `--test_env=XRACK_VECTOR_BENCH_GRADIENT=1`，将填充改成逐帧更新色标的线性渐变。路径、位置、描边和采样数与纯色场景一致。

矩形动画基准使用相同的视口和像素比例，更新 600 个不同颜色的矩形。分别测量移动和同时改变透明度的帧，记录布局、提交和等待 GPU 完成的整帧耗时。

```sh
bazel test //tests:gpu_test -c opt --nocache_test_results --test_output=all \
  --test_arg=--ignored --test_arg=--nocapture --test_arg=benchmark_rectangle_animation
```

加 `--test_env=XRACK_RECTANGLE_BENCH_ROUNDED=1` 可测 2 逻辑像素圆角的同一场景，保留抗锯齿与半透明混合。同时设置 `--test_env=XRACK_RECTANGLE_BENCH_SUBPIXEL=1` 可测小数像素位移与透明度动画，覆盖圆角缓存缺失时的透明度图集路径。

同时开启圆角和小数位移时，可以再设 `--test_env=XRACK_RECTANGLE_BENCH_MIXED=1`，让矩形交替使用六种尺寸和圆角组合。加上 `--test_env=XRACK_RECTANGLE_BENCH_OVERLAP=1` 可缩小列间距以覆盖重叠和绘制顺序。用 `--test_env=XRACK_RECTANGLE_BENCH_OVERLAP=tight` 可测更紧密的长重叠链。

卡片动画基准在同一视口中绘制 24 张含文字和圆角色块的卡片。分别测量只改变整组透明度和同时移动卡片，记录纹理重新栅格化次数、复用次数及整帧耗时。

```sh
bazel test //tests:gpu_test -c opt --nocache_test_results --test_output=all \
  --test_arg=--ignored --test_arg=--nocapture --test_arg=benchmark_translucent_card_animation
```

在同一命令上加 `--test_env=XRACK_CARD_BENCH_SHADOW=opaque` 测试不透明卡片的模糊阴影，加 `--test_env=XRACK_CARD_BENCH_SHADOW=fade` 测试带同样阴影的整组透明度动画。阴影基准还会保留已预热的 GPU 管线，每帧清空已保留的纹理，测量缓存全部失效时的帧开销。

再加 `--test_env=XRACK_CARD_BENCH_DYNAMIC=1` 可以逐帧更新正文，观察独立阴影纹理的复用次数、整组捕获次数，以及临时透明图集记录和提交的次数。

用 `--test_env=XRACK_CARD_BENCH_COUNT=1` 或 `--test_env=XRACK_CARD_BENCH_COUNT=4` 可缩小卡片数量。加 `--test_env=XRACK_CARD_BENCH_NO_OPACITY_ATLAS=1` 可在同一二进制中对照常规透明层。

首帧的 `layer captures` 统计整层纹理的首次捕获次数。加上 `--test_env=XRACK_CARD_BENCH_NO_TILE_SHARING=1` 可对照共享关闭时的首次捕获。

用 `--test_env=XRACK_CARD_BENCH_SUBPIXEL=1` 测连续的小数平移，或用 `--test_env=XRACK_CARD_BENCH_SUBPIXEL=independent` 测四组不同的采样位置。

加上 `--test_env=XRACK_CARD_BENCH_WINDOW_ENTRY=1` 可经由桌面宿主使用的 `FrameCache` 准备场景，并走窗口绘制入口。再同时设置 `XRACK_CARD_BENCH_SCROLL_PROGRESS=1`、`XRACK_CARD_BENCH_STATIC_SCROLL_CONTENT=1` 和 `XRACK_CARD_BENCH_STEADY_SCROLL=1`，可测试圆角裁剪下滚动半透明卡片的稳态开销。回到相同设备像素相位时，完整图层的跨帧复用计入 `reuses`。图集内的复用单独计入 `opacity tiles reused`，跨帧保留的图集块计入 `retained opacity tiles reused`。整层纹理与跨帧保留的图集块共用窗口合成图集。空间不足时，图集在下一次窗口合成开始前按现有显存预算扩容，并保留已分配的图块位置。

普通绘制也可复用同相位的图集块。合成时应用当前位置的外部裁剪，图块内部的裁剪需要与图块一起移动。

设置 `--test_env=XRACK_CARD_BENCH_NO_LAYER_COMPOSITING=1` 可以在同一二进制中测量普通绘制路径，对照窗口合成器直接使用保留纹理和当帧图集的收益。

跨框架对照时，日志中的 `cache_rendering_hint` 和 `window_entry` 记录了缓存设置和绘制入口。对照启用了 `layer.enabled` 的 Qt Quick 卡片时，可以用 `--test_env=XRACK_CARD_BENCH_CACHE_LAYERS=1` 补测 XRack 的显式缓存路径。显式缓存允许在小数设备像素位移时对已有纹理重新采样，因此应单独记录这组耗时和像素输出。

长富文本滚动基准在 640×480 逻辑像素的视口中，以 2 倍像素比例滚动 1,200 段带链接、混合文字方向和 Emoji 的 Markdown。分别记录完整绘制和按字体墨迹裁剪的布局、提交与整帧耗时。

```sh
bazel test //tests:gpu_test -c opt --nocache_test_results --test_output=all \
  --test_arg=--ignored --test_arg=--nocapture --test_arg=benchmark_long_styled_text_paint
```

富文本追加基准使用同一文档和视口。每帧追加一段并滚动，分别测量全量排版和增量排版。报告独立统计 Markdown 解析、布局、绘制提交、GPU 完成等待和整帧耗时。

```sh
bazel test //tests:gpu_test -c opt --nocache_test_results --test_output=all \
  --test_arg=--ignored --test_arg=--nocapture --test_arg=benchmark_styled_text_append
```

加上 `--test_env=XRACK_STYLED_TEXT_PARAGRAPHS=6000` 可测更长文档。`--test_env=XRACK_STYLED_TEXT_LATEST=1` 使滚动位置跟随末尾，`--test_env=XRACK_STYLED_TEXT_TRANSFORM=rotate` 或 `zoom` 让视口在追加时旋转或缩放。`--test_env=XRACK_STYLED_TEXT_OPTIMIZED_ONLY=1` 只测默认的增量路径。输出包含复用和裁掉的片段数。

加 `--test_env=XRACK_STYLED_TEXT_STREAM=1` 使用 `MarkdownStream` 增量解析，测量流式更新下的同一组阶段耗时。

会话基准把历史消息和同一条持续增长的富文本回复绘制到两倍像素密度的离屏纹理，调用桌面窗口使用的渲染入口。

```sh
bazel test //tests:transcript_layout_benchmark -c opt --nocache_test_results --test_output=all \
  --test_arg=--nocapture --test_env=XRACK_PEER_ROWS=2048 \
  --test_env=XRACK_PEER_PARAGRAPHS=2400 --test_env=XRACK_PEER_LOAD_DOCUMENT=1 \
  --test_env=XRACK_PEER_TRACE_FRAMES=1
```

`XRACK_PEER_LOAD_DOCUMENT=1` 在首帧计时内装载整条回复并滚到末尾。使用 `XRACK_PEER_LIVE_START=1` 可以在计时前解析原有 Markdown，再从首次追加开始计时。每帧输出分别报告更新、布局、提交和 GPU 等待，稳态分位数从第 11 帧开始统计。做跨框架对比时，各框架应在相同的装载边界开始计时。设置 `XRACK_PEER_VERIFY_LAYOUT=1` 可对照关闭富文本增量与剔除的渲染结果。同时启用逐帧跟踪时，输出还会附上采样帧的像素哈希，供同一机器上的构建间对照。

设置 `XRACK_PEER_VERIFY_ONLY=1` 运行 CI 使用的像素检查。用例以 100 段 Markdown 对照加载和首次追加两帧的裁剪绘制与完整绘制。Ubuntu CI 通过 Vulkan 软件适配器执行该检查和 Canvas 清除用例。

对照已装载文档的首个追加帧时，单独记录首次设置整份文档的耗时。有些框架在设置文本时同步完成部分排版，这段工作属于全量装载。

加上 `--test_env=XRACK_PEER_SELECTABLE=1` 可为流式回复开启文字选择，测量装载和追加时准备选区几何的成本。

Bazel 与 Cargo 消费测试使用同一套 XRack 绘制核心。比较构建之间的渲染性能时，固定 GPU 后端、字体和基准参数。

富文本交互基准预先布局 10,000 段文档并滚到末尾，分别测链接矩形枚举、鼠标命中、Tab 导航、选区命中和水平光标移动。输出包含普通和旋转视口的 CPU 耗时。

```sh
bazel test //tests:gpu_test -c opt --nocache_test_results --test_output=all \
  --test_arg=--ignored --test_arg=--nocapture --test_arg=benchmark_long_styled_text_interaction
```

宽表格基准用 50,000 行和 512 或 8,192 列测试横向滚动。表格包含冻结列和隐藏列，以 2 倍像素比例绘制，分别报告准备、提交和 GPU 完成耗时。

```sh
bazel test //tests:gpu_test -c opt --nocache_test_results --test_output=all \
  --test_arg=--ignored --test_arg=--nocapture --test_arg=benchmark_wide_table_scroll
```

加 `--test_env=XRACK_TABLE_BENCH_VERTICAL=1` 可用同一份数据测量每帧滚动 17 个逻辑像素的纵向路径。加 `--test_env=XRACK_TABLE_BENCH_TEXT=mixed` 测试混合中文和希伯来文及部分居中单元格。`--test_env=XRACK_TABLE_BENCH_TEXT=cjk` 会随行变化使用不同的汉字，配合纵向滚动会绘制 1,080 帧，用来观察持续引入新字形时的帧耗时。

设 `--test_env=XRACK_TABLE_BENCH_TARGET=bgra` 或 `bgra-srgb` 可使用窗口常见的目标格式，也可用 `rgba` 或 `rgba-srgb`。读回文件统一存为 RGBA 通道顺序。运行同一测试目标并将过滤名改为 `benchmark_wide_table_resize` 可量测拖动冻结列宽的开销。

加 `--test_env=XRACK_TABLE_BENCH_STEP=13.125` 可测试小数像素的横向滚动。数值是每帧移动的逻辑像素数。

加 `--test_env=XRACK_TABLE_BENCH_WINDOW_ENTRY=1` 会交替使用两个离屏目标调用窗口渲染入口，并报告全量、局部和未变化的帧数。计时截至 GPU 完成。基准报告稳定阶段的整帧 P99，以及前 20 帧的整帧 P95 和最大值，便于分别观察持续滚动的长尾和预热开销。

设 `XRACK_TABLE_BENCH_PIXELS` 为已有的输出目录，可以在计时结束后从最后绘制的目标读回包含混合文字和居中单元格的 RGBA 帧。加 `XRACK_TABLE_BENCH_RTL=1` 可保存右向左布局的对照帧。


帧报告的渲染计数包含图元分发、四边形和字形批次、渲染器队列提交、已观测的图像上传字节与保留几何的上传和命中。四边形顶点字节按实际提交的 XYUV 顶点计算。绘制核心内部展开的全部 GPU draw call 和上传需要使用后端追踪。CPU 准备计数另含模型扫描行和投影创建时的行克隆。实时附加快照的 `renderSamples` 还报告输入批次到调用 `present` 的耗时。真正显示到屏幕的时间需要平台呈现时间戳。离屏基准报告准备、提交和等待完成的耗时。


### GPU 命令与屏幕呈现

需要验证 3D 渲染在每个着色阶段最多绑定 16 个采样纹理时的行为，可在有图形适配器的机器上运行以下测试。它会实际绘制材质、捕获和阴影通道。

```sh
cargo test --release --locked -p xrack-renderer-wgpu \
  a_sixteen_texture_device_uses_only_the_current_material_budget -- --ignored
```

令 `XRACK_GPU_TRACE_DIR` 指向本地目录，设备会记录提交给 wgpu 的完整命令。正常退出进程后，用分析器读取设备子目录中的 `trace.ron`。

```sh
bazel run //crates/xrack-renderer-wgpu:xrack-gpu-trace -- /path/to/capture/trace.ron
```

报告按提交统计绘制命令，并展开 render bundle 中实际执行的命令。标准交换链的 `Present` 和 Metal 的呈现标记会划分统计区间。GPU 决定数量的间接多绘制单独计数，避免把上限当作实际数量。驱动内部的命令拆分由平台 GPU 捕获验证。追踪文件可能包含上传的资源，仅应在需要诊断时开启。

macOS Metal 窗口使用 `XRACK_PROFILE_UI=1` 并选用 `PresentationProfile::Presented` 可在 Live Attach 的 `presentedFrames` 中读取同一 drawable 的真实呈现时间，也可通过 MCP 的 `get_update_plan` 获取。它与 `renderSamples` 以帧 ID 对应。AOT 应用启用 `PresentationProfile::Presented` 后可通过 `xrack::diagnostics` 的 `frame_presented` 事件读取反馈，异步搜索示例可同时传入 `--trace` 打印事件。一帧未收到呈现回调时，Live Attach 保留提交采样。未暴露等价平台反馈的后端仍提供 `inputToPresentSubmitMicros`。
