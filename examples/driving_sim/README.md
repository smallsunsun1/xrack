# Pilot 驾驶模拟

这个车机示例用 `SceneView3D` 渲染道路、车辆和规划轨迹。`assets/` 包含曲面车身、全景玻璃、轮毂和灯组等 glTF 网格，以及用于车漆反光的 HDR 环境贴图。规划轨迹用网格形变沿目标车道弯曲，变道时保留走廊宽度。

```sh
bazel run --repo_env=CARGO_BAZEL_ISOLATED=false //examples/driving_sim:driving_sim
```

- 点击 **跟车**、**俯视** 或 **自由** 变换视角。自由视角下拖动绕看，用滚轮缩放，点 **复位视角** 恢复默认镜头。
- 点选 3D 车辆，查看场景标注、车道和相对本车的纵向距离。
- 点 **开始演示** 或 **暂停演示** 控制交通与导航进度。暂停时可以 **单步**，驾驶辅助状态保留当时的值。领航辅助模式下可模拟向左变道，再回到中间车道。左侧车辆距本车小于 9 米时，变道请求会等到间距恢复。可以取消请求，切换到其他驾驶模式也会取消。
- 道路模式下点 **模拟车道线丢失** 可以复现辅助暂不可用、变道中止和接管提示。接管期间保留当时的横向位置，恢复车道线后仍需确认接管。
- 点 **城市路口** 切换到交叉口。红灯期间本车在停止线前停下，绿灯后直行。导航面板显示推荐车道与距停止线的距离，横向车辆、行人和骑行者会随回放推进。驶出路口后停在结束帧，点 **重新演示** 重播。路口底部的 **事件回放** 可拖动到任意帧，时间轴标题显示当前事件阶段，对应按钮下方显示阶段指示条。事件按钮以及 **上一事件**、**下一事件** 可在停车、绿灯、切入、遮挡、再捕获和结束之间前后跳转。拖动或跳转都会暂停回放。 顶栏的 **速率** 按钮按 1×、0.5×、2× 循环切换，时间轴显示原始回放时间。路口回放可用 **Ctrl+J** 和 **Ctrl+L** 跳转事件，用 **Ctrl+K** 播放或暂停。
- 城市路口默认关注模拟目标 **C-01**。它从右侧切入，遮挡时移出 3D 检测模型，面板保留同一目标身份并显示当前距离暂不可用。目标卡保留最后一次观测的纵向距离，并按回放时间显示该观测距今多久。最后一次观测位置仍在画面内时，座舱会用「上次位置」单独标出。再捕获后恢复同一个目标与距离。可点选车辆，或点 **选中目标** 返回 C-01。切入、遮挡和位置都由当前回放帧推导，拖回同一帧会恢复相同状态。
- 城市路口顶部的 **密集车流** 依次切换 48、96 和 192 辆车。俯视压力场景使用同一款车辆网格、两组有稳定序号的实例表以及连续的车流位移。
- 点 **泊车** 进入模拟 R 挡，再点 **开始倒车**。本车沿弯曲轨迹入位，面板分别显示左侧、后方、右侧的模拟距离。距离条随间距缩短，并从绿色变成琥珀色或红色。行人横穿时暂停倒车，行人通过后继续。后视与俯视共享场景，支持仅后视，演示到达终点会进入 P 挡。
- 点 **切至暮色** 降低 3D 画面的曝光。静止时切换会沿用已有的 HDR 场景结果，重新计算显示颜色。
- 开始后约 2 秒，左侧会从后方加入一辆超车车，检测数从 3 变成 4。它通过本车后会离开跟踪范围。如果此时选中了它，场景标记和跟踪面板会清除选中。每 8 秒循环一次，重置会恢复初始交通。

城市回放会保留已访问帧的准备场景，重新定位到该帧时直接复用。缓存覆盖这段固定时长的回放，自由视角移动后会使用当前相机姿态重新准备对应帧。

短时出现的车辆由 `passing-vehicles` 模型管理。进入时追加一行，移动时更新该行，离开时移除。视口的模型和拾取共用这张表，同款车辆继续复用嵌入的 glTF 资源。

在 VS Code 打开 [driving_sim.xr](driving_sim.xr)，用 **XRack: Open Live Preview** 启动解释器预览。**3D Stats** 可查看视口的绘制和采样统计。所有驾驶状态和车辆数据都由示例模拟。 车速、限速和辅助状态集中在左上角仪表卡，路线与视角提示各自使用小型底板。

```sh
bazel test --repo_env=CARGO_BAZEL_ISOLATED=false //examples/driving_sim:driving_sim_test
```

## 回放外部录制

用同一个带时间戳的 JSON 文件启动 AOT 或支持热重载的解释器窗口。

```sh
bazel run //examples/driving_sim -- --recording "$PWD/examples/driving_sim/recording_sample.json"
XRACK_LIVE_PROJECT="$PWD" XRACK_PROFILE_UI=1 bazel run //examples/driving_sim:driving_sim_live
```

[录制样本](recording_sample.json) 是合成数据。版本 1 的文件在根级声明 `version`、`lanes` 和 `frames`。车道线与各帧的规划路径用 `[x, z]` 点列表表示，坐标单位为米。帧包含从零开始严格递增的 `time_ms`、以 km/h 表示的 `speed`、本车姿态、带稳定 ID 的目标列表和 `route`。姿态的 `yaw` 以度为单位。原始采样间隔不超过 300 ms 时，在两个样本共有的目标之间插值。更长的间隔保留前一份完整场景，直到下一份样本。界面每 50 ms 推进一个位置。 本版本在打开时准备每个显示刻的场景，因此单份录制最长 60 秒。

在解释器窗口打开 **XRack: Sync Editor to Running App**。原生窗口 Option-click 3D 物体后，附加面板的 **3D scene** 跟随它，显示模型行、世界坐标和材质槽。面板也可以选节点并查看视口源码。修改布局并热重载时，录制数据、播放刻和程序内的选中目标继续使用。即使某帧缺少目标，附加面板也保留目标 ID，等它重新出现时更新模型行。

用下面的测试在目标机器上校验同一份录制的渲染。启用硬件选项时，测试要求设备枚举为集成或独立 GPU。

```sh
bazel test --test_env=XRACK_SPATIAL_REQUIRE_HARDWARE=1 //examples/driving_sim:driving_sim_test
```


## 车速接入和 Metal 回放

宿主可以写入 `reported-speed`（单位 km/h）。负值恢复模拟车速。更新该属性只改变仪表显示，3D 视口沿用上一张纹理，摄像机和交通状态独立推进。

在 Apple Silicon 上使用带 Quick（含 Shapes）、Quick 3D、Quick Timeline 和 Balsam 的 Qt macOS SDK。下面用 Qt 6.8.3、CMake 和 Python 3.10+ 跑两套引擎。Qt SDK 只用于对照程序。

```sh
bazel build --repo_env=CARGO_BAZEL_ISOLATED=false //examples/driving_sim:driving_sim_bench
python3.11 examples/driving_sim/benchmark/compare.py \
  --qt /absolute/path/to/Qt/6.8.3/macos \
  --output .tools/driving-perf/results
```

- `orbit` 和 `traffic` 都以 1174 × 550、4× MSAA 回放相同的 GLB、相机、交通和轨迹形变。共同光照使用方向光，关闭环境贴图、阴影和距离雾。渲染器对材质和光照的实现仍会造成像素差异。
- 纯 3D 视口夹具使用内嵌字体模式准备渲染器。整窗夹具使用系统字体模式绘制座舱文字和控件。
- `intersection` 和 `parking` 也使用共同光照配置。两条后端导出带版本的轨迹，记录对象标识、实际使用的网格、完整仿射变换和颜色。Qt 从同一份轨迹重放。路口回放包括信号灯、横向车流、行人和骑行者。泊车回放在两套引擎里都通过两个 587 × 550 视口绘制同一个场景，输出宽度共 1174 像素。
- `city-review` 使用固定的快进和回退序列，覆盖 C-01 切入、遮挡、再捕获和回放倒跳。`cockpit-city-review` 在 1240 × 736 的整窗里加入相同尺寸的 3D 视口、仪表、目标卡片和事件时间轴。两例都使用共同光照。Qt 以同一份状态记录驱动回放界面；XRack 的 AOT 与解释器还通过拖动、点击与逐帧回放的交互测试。
- `cockpit-traffic`、`cockpit-intersection` 和 `cockpit-parking` 在 XRack 的 1240 × 736 完整车机上运行，保留原界面的光照和仪表。
- `cockpit-parking-matched` 使用共同光照对照 1240 × 736 泊车整窗。Qt 用两台相机和同一份回放记录绘制距离条、行人等待与停车完成状态。每个视口保持 587 × 550 和 4× MSAA。
- `dense-48`、`dense-96` 和 `dense-192` 在共同光照下测量密集车流。Qt 既跑普通车辆节点，也跑显式实例化的同一组车辆。XRack 报告实际颜色绘制次数、顶点引用、实例缓冲上传和裁剪数。`viewport_bundle_hits` 和 `viewport_transparent_bundle_hits` 分别记录不透明命令包与独立排序透明命令包的复用次数。
- `telemetry` 在完整车机上只改变车速，对比启用和禁用视口缓存。
- `exposure` 在静止的完整车机上往返切换日间和暮色曝光。稳态报告的 `display_input_cache_hits` 应等于帧数，`color_draws` 应为零。
- 加 `--pixel-ratio 2` 可在两套引擎上测试高分屏。城市座舱仍使用 1240 × 736 的逻辑布局，整窗目标为 2480 × 1472 设备像素，主视口为 2348 × 1100 设备像素，依旧使用 4× MSAA。报告记录逻辑尺寸、设备像素尺寸和倍率，并检查两边实际渲染尺寸。
- 每项默认 5 轮，每轮预热后采集 144 帧，每轮轮换引擎执行顺序。记录纯渲染到 GPU 完成和含场景更新的 P50、P95，以及进程内首帧耗时。XRack 同时记录模拟推进、组件求值、场景准备、CPU 提交和等待 GPU 完成的分段数据。回读和写图不计入帧耗时。
- `setup_and_first_frame_median_ms` 先相加每轮的初始化和首帧耗时，再取中位数。XRack 另报 `first_submit_median_ms`，用于定位首帧在 CPU 提交前的开销。`entry_to_first_frame_median_ms` 从各自的 `main` 入口计到首帧 GPU 完成，覆盖应用初始化和准备步骤。Qt 的 `replay_read_median_ms` 单独记录读取和解析回放文件的耗时。
- 默认预热静止画面，保留第一次运动和变道的开销。给对照脚本加 `--warm-replay` 会先完整回放一次，复位后再测量稳态。
- 每轮保存原始帧时间和两张 RGBA8 快照。脚本验证回放数据在 AOT 和解释器间一致、快照可重复、XRack 后端和缓存开关之间逐像素一致。汇总在输出目录下的 `summary.json`。Qt 的完整车机回放快照允许跨进程最多 1 个 RGB 量化级的偏差，alpha 必须一致，报告记录最大偏差和变化通道数。原生窗口的呈现延迟需在打开的桌面会话里另测。
- 路口整窗可以加 `--isolate-viewport` 单独测量视口。该模式保留 1240 × 736 目标、视口位置和圆角裁剪，省去座舱叠层，适合定位 2D 绘制开销。
- 需要单独定位 XRack 的渲染开销时，可运行 `driving_sim_bench --workload traffic --diagnose --output <目录>`。GPU 查询会改变测量开销，这一轮只用于检查通道。报告中的 `cold_viewport_gpu_ns` 记录首帧各视口渲染通道的 GPU 耗时总和，`viewport_gpu_ns` 按回放帧列出可用的 GPU 时间戳。未返回时间戳的帧记为 `null`。
- 逐帧正确性检查加 `--verify-pixels`，在 `xrack.json` 写入每帧像素哈希。可以用 `XRACK_GENERIC_SCENE_SHADERS=1` 强制走通用 3D 着色器，与默认按场景和材质选择的管线对照。逐帧回读单独执行。
- 加 `--copy-target` 可用支持 GPU 拷贝的 XRack 目标纹理复测，模拟快照渲染的纹理能力。加 `--require-qt-parity` 会在保存结果后校验 AOT 和解释器的渲染 P50、P95 与进程内首帧耗时是否都达到 Qt。每项指标取该场景中普通节点与显式实例化的最快 Qt 数据作为门槛。
- `--require-aot-ahead` 在相同 Metal 适配器、目标尺寸和倍率下，要求 AOT 的初始化加首帧耗时和含场景更新的稳态 P50、P95 都严格低于匹配场景最快的 Qt 数据。解释器的测量结果照常写入报告，方便跟踪它与 Qt 的差距。
- 加 `--reuse-viewport-texture` 使用支持返回整帧纹理的离屏接口。符合条件的全屏视口可直接返回保留的 GPU 纹理，预览截图也使用这条路径。

只跑密集车流时可重复指定 `--case`。

```sh
python3.11 examples/driving_sim/benchmark/compare.py \
  --qt /absolute/path/to/Qt/6.8.3/macos \
  --output .tools/driving-perf/dense \
  --case dense-48 --case dense-96 --case dense-192 \
  --warm-replay --reuse-viewport-texture
```


只测新版路口回放，包括纯视口和车机界面。

```sh
python3.11 examples/driving_sim/benchmark/compare.py \
  --qt /absolute/path/to/Qt/6.8.3/macos \
  --output .tools/driving-perf/city-review \
  --case city-review --case cockpit-city-review \
  --warm-replay --reuse-viewport-texture
```

泊车对照可以同时跑纯视口和整窗。

```sh
python3.11 examples/driving_sim/benchmark/compare.py \
  --qt /absolute/path/to/Qt/6.8.3/macos \
  --output .tools/driving-perf/parking \
  --case parking --case cockpit-parking-matched \
  --warm-replay --reuse-viewport-texture
```

### macOS 原生呈现记录

```sh
XRACK_PROFILE_PRESENT=1 bazel run --repo_env=CARGO_BAZEL_ISOLATED=false \
  //examples/driving_sim:driving_sim -- --city-replay
```

这条命令打开窗口并自动播放城市路口。日志里的 `frame_presented` 使用 Metal drawable 的实际呈现时间戳，适合检查按回放节拍显示的帧。离屏基准继续以 GPU 完成为计时终点。

### 原生窗口呈现对照

在已解锁的 macOS 桌面会话中运行以下命令。各引擎会轮流打开窗口，以 50 ms 为一个回放刻推进城市座舱，使用同一份 179 步轨迹、共同光照和 4× MSAA。脚本按实际 drawable 大小校验倍率，默认每个引擎跑三轮。

```sh
bazel build --repo_env=CARGO_BAZEL_ISOLATED=false \
  //examples/driving_sim:driving_sim //examples/driving_sim:driving_sim_bench
python3.11 examples/driving_sim/benchmark/native_compare.py \
  --qt /absolute/path/to/Qt/6.8.3/macos \
  --output .tools/driving-perf/native --pixel-ratio 2
```

加入 `--compare-interpreter` 可同时测量解释器的原生窗口。解释器使用同一个回放组件和窗口计时器。

`native-summary.json` 记录相邻 Metal `presentedTime` 的间隔，也记录每次定时回放更新开始至首次实际呈现该更新的耗时。延迟由同一个 drawable 携带的更新序号和开始时间计算，首尾各十次更新用于过渡。报告列出稳态期间未呈现的更新序号。

加 `--require-aot-ahead` 会在保存报告后要求 AOT 和 Qt 使用同一 Metal 适配器，两边均呈现每次稳态更新，并且 AOT 的更新至呈现 P50、P95 低于 Qt。这个指标包含回放更新和交换链等待，20 Hz 帧间隔用于检查显示节奏。离屏吞吐另用 `compare.py` 测量。
