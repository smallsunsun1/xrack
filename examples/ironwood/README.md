# 铁木 · 暮岭围城 | Ironwood

这是原创的 1 对 1 即时战略遭遇战。玩家从西堡出发，电脑从东堡出发。摧毁对方主堡获胜。普通启动先进入自定义对局，选择战场、对手后按 Enter。对局中点右上角“对局”可以更改设置，按 Esc 返回原局，开始新对局才会重置战场。

- **三桥河谷**中路开阔。**雾松林道**使用相同的河道和高地，增加阻挡视线和移动的密林，可以砍树开路。
- **静态陪练**保留对方守军但不经营。**简单、普通、困难**改变决策频率、采集者目标和出征条件。双方起始均为 185 赤金、145 木材、6/9 人口，拥有主堡、哨塔、两名工匠、两名铁卫、一名星术师和守望者。双方主堡均有 600 生命，兵营、训练、科技、复苏和人口遵循相同约束。
- 命令行可用 `--map ford|forest`、`--bot passive|easy|normal|hard` 跳过大厅。联机观战、指定种子与录像也会直接开始。未指定时选择三桥河谷和普通电脑。

```sh
bazel run --config=fast-ui //examples/ironwood:play_live
bazel run --config=fast-ui //examples/ironwood:play
bazel run //examples/ironwood:play -- --4k
```

首次构建会从 [Ironwood v1](https://github.com/smallsunsun1/xrack-assets/releases/tag/ironwood-v1) 下载约 17.5 MiB 的模型和贴图压缩包。Bazel 校验 SHA-256 并缓存。AOT 和自动化测试直接使用固定版本，`play_live` 会把缺少的资源放到本地 `assets/`。单独使用编辑器预览或解释器时，先执行 `bazel run //examples/ironwood:prepare_assets`。本地二进制内容有冲突时会停止并提示保留修改。详见[资源更新和离线构建](../../tools/example_assets/README.md)。

- **调界面**。第一条命令启动后保持游戏运行，直接保存 [ironwood.xr](ironwood.xr)。布局、颜色、文案或已引用的 SVG 变动会触发热重载。兼容的修改会保留 Rust 对局、已有资源和动作连接。输入错误或接口不兼容时，上一版界面会继续运行。
- **验证 AOT**。第二条命令使用编译后的界面。模型和共享贴图单独编译到 `ironwood_ui_meshes`。只改标题或布局时，Bazel 可以复用整个模型库。修改 Rust 逻辑或组件对外接口后，重新运行相应命令。
- **测帧率和发布**。第三条命令使用默认优化级别。`--config=fast-ui` 只降低生成的 UI 和模型库的编译优化级别。

普通窗口使用 1280 × 720 逻辑像素，`--4k` 会请求全屏并使用 3840 × 2160 的战场渲染纹理。实际显示取决于屏幕分辨率和缩放。完整对局由 Rust 宿主运行，单独预览 .xr 只会显示界面。

### 窗口帧率与输入

本地对局按 20 Hz 推进模拟，显示帧在上一次与当前模拟姿态间插值。移动和动画因此最多落后一个模拟步。命令、选中状态、冷却及伤害仍使用当前游戏状态。新增实体、瞬移、跨步和模型切换直接采用当前姿态。`--fixed-poses` 可禁用插值。联网、观战和录像播放沿用各自的时钟。

- `--queue-depth 2` 是默认值。GPU 最多并行处理两个在途提交，队列满时原生事件循环继续接收输入。`--queue-depth 1` 可以单独测量缩短队列的效果。
- `--fps 0` 使用显示器允许的节奏，`--fps 60` 为动画设置频率上限。输入仍可请求刷新。在支持的 macOS Metal 层上，60 Hz 及其整数分频还使用最短显示时间约束，降低短帧之后错过刷新时机的概率。GPU 完成与实际呈现分开计时。
- `--window-bench 14` 使用正式窗口启动固定种子对局，静音并从小地图下达移动指令，第 134 步切换英雄镜头，14 秒模拟时间后关闭。默认在窗口中请求 4K 战场，加上 `--4k` 则请求全屏。`--window-bench` 的参数范围为 8 到 120 秒。测试时不要暂停对局。

以下命令在 macOS 上采集真实 Metal 呈现时间。先构建再采集，避免并发构建干扰。重复时请使用新目录。

```sh
bazel build //examples/ironwood:play
recording=$(mktemp -d)
XRACK_FRAME_PROFILE_DIR="$recording" "$(bazel info bazel-bin)/examples/ironwood/play" --window-bench 14 --4k
python3 tools/profiling/window_presentations.py --warmup 3 --seconds 9 "$recording"
```

以报告的 `raster` 确认场景实际像素尺寸和 MSAA 采样数，以 `surface` 确认最终呈现表面。每次均从第一次提交后预热三秒，再取连续九秒。测试输入时，在这九秒内按方向键。事件计时从窗口收到键盘等事件起，到对应 Metal drawable 呈现为止，不能覆盖物理设备延迟。无实际呈现反馈时工具会报告缺失。

### 2026-12-17 原生窗口实测

Apple M1 Max，24 核 GPU，内置屏幕最高 120 Hz。正式构建使用默认 Rust 路径，未链接 XRG 编译器。战场渲染纹理为 3840 × 2160，保留 4× MSAA、环境光遮蔽和 PCF16。窗口呈现表面为 2560 × 1440，全屏为 3456 × 2168。未测试外接 4K 显示器。窗口内的上下不透明面板遮住了战场的一部分，渲染器通过裁剪减少了隐藏区域的颜色绘制及 AO 计算，完整深度仍供邻域采样使用。

| 场景 | 轮数 | 实际呈现 FPS | 间隔 P95 | 间隔 P99 |
| --- | ---: | ---: | ---: | ---: |
| 窗口，默认 | 3 | 78.81 | 20.83 ms | 25.00 ms |
| 全屏，默认 | 3 | 79.37 | 20.83 ms | 25.00 ms |
| 窗口，限 60 FPS | 2 | 59.85 | 16.67 ms | 16.67 ms |
| 全屏，限 60 FPS | 2 | 60.00 | 16.67 ms | 16.67 ms |

FPS 取各轮平均帧率的中位数，间隔百分位合并同组各轮数据计算。限帧的全屏组最长间隔 20.83 ms。未限帧的全屏组三轮范围为 75.55 到 79.41 FPS。另起进程仅向测试程序投递左右方向键的按下与释放事件。全屏默认组共采集 143 个输入样本，事件到呈现耗时 P50、P95、P99 依次为 32.89、40.51、47.27 ms。全屏限帧组 142 个样本为 41.20、45.84、59.20 ms，输入期间帧率中位数为 59.68 FPS，帧间隔 P99 为 25.00 ms。每轮先预热三秒，再取连续九秒。后台构建或测试与测量重叠时重跑整轮。一轮全屏测量的呈现回调提前停止，629 帧只匹配 277 帧，已排除并补测。


## 第一次上手

### 2026-12-17 渲染器分组对照

同一台 Apple M1 Max，使用上述 14 秒固定种子窗口回放。内部纹理 3840 × 2160、4× MSAA、环境光遮蔽、2048 方向光阴影、PCF16 和两帧队列。此次系统锁屏，未取得完整显示时间戳。即使请求全屏，运行记录中的窗口表面仍然是 2560 × 1440。下面统计的是窗口提交节奏，不能和前面解锁时的实际呈现 FPS 直接对比。

| 对照范围 | 基线提交 Hz | 候选提交 Hz | 基线 P99 ms | 候选 P99 ms |
| --- | ---: | ---: | ---: | ---: |
| 237a5c22 渲染器与加入簇流送等改动后的工作区 | 84.41 | 84.54 | 24.83 | 23.94 |
| 同期工作区与精简 HDR 输出路径 | 84.29 | 85.09 | 24.18 | 23.85 |
| 同期工作区与增加共享深度、接收点和蒙皮支持的版本 | 84.31 | 85.14 | 24.47 | 23.89 |
| 237a5c22 渲染器与本轮最终版 | 84.34 | 85.01 | 24.83 | 23.34 |

前三组各版本两轮，末组各版本四轮。采用交替顺序，末组一轮检测到后台编译，单独保留并补测。每轮预热三秒后采样九秒，频率取逐轮算术平均，P99 合并同组同版本的帧间隔计算。基线通过 Bazel 包路径只替换渲染器源码。游戏输入、战场和画质一致。最终版对照的频率增幅约 0.79%，样本不足以证明跨设备或不同地图上的稳定增益。

运行时视图计划的 `world` 为 `false`，本例走普通 `SceneView3D`，未注册虚拟几何批次。发生变化的常规路径是无色调映射的等尺寸不透明 HDR 输出。它保留线性 HDR 中间纹理和 MSAA，在最终 sRGB 写出时省去调色、采样缩放等通用逻辑。存在透明合成、动态调色或后处理时保留对应的通用路径。两次英雄镜头切换附近的 14 帧离屏 4K RGBA 数据在五个构建中逐字节相同。

最终版四轮中有两轮在约 7.34 秒出现 66.89 和 68.47 ms 的提交间隔。第二轮第 636 帧绘制耗时 54.67 ms，前一帧为 3.05 ms，获取表面分别为 0.062 和 0.045 ms。独立的 GPU 标记运行也有一次相近的停顿。离屏回放在第 147 步有资源上传，尚未确定两者的因果关系。

要区分命令提交和 GPU 完成，可在 macOS 单独使用 `--gpu-timing`。它只用于 `--window-bench`，增加 Metal 标记和诊断日志，默认关闭。标记的完成时间间隔表示 GPU 完成节奏，不能视为单帧着色器耗时。下面的离屏回放另行收集阶段计时。

```sh
export CARGO_BAZEL_ISOLATED=false
bazel build //examples/ironwood:play //examples/ironwood:frame_bench
bin="$(bazel info bazel-bin)/examples/ironwood"
recording="$(mktemp -d)"
XRACK_FRAME_PROFILE_DIR="$recording" "$bin/play" --window-bench 14 --gpu-timing 2>"$recording/metal.log"
XRACK_XRG_DUMP=1 "$bin/frame_bench" --uhd --profile --skip 102 --warmup 18 --frames 68 >"$recording/probe.csv" 2>"$recording/probe.log"
```

### 统一几何与交战预加载

战场使用 `preload-meshes` 在开局分帧预热角色、建筑和地图据点。首批十个网格覆盖常规交战，后续七个覆盖泉水、岗哨、信标、商队、铁匠铺、民居和兵营。第 145 和 147 个模拟步原本合计有 10 次网格上传、604,152 字节顶点数据、2 次场景图片上传和 20 层材质纹理上传，预热后这些计数均为零。第 134 和 183 步切换镜头前后的 14 帧离屏回放保留了同样的 4K RGBA 输出。

普通网格沿用原生材质。较大的合格模型自动使用[共享 GPU 三角形筛选](../../docs/engine-production.md#普通模型与流送几何共用主颜色管线)。可用 `frame_bench --triangles auto`、`--triangles hardware` 和 `--triangles hybrid` 分别检查自动选择、原始硬件路径和强制候选。保留现有的 4× MSAA 设置。使用 `--profile` 时，标准错误中 `triangles` 行的列依次为模拟步、新筛选次数、复用次数、经过共享路径的批次数和预加载的网格数。

可选的几何校准比较直接绘制、1,024 组和 128 组两个筛选阈值。手动指定 `hardware`、`hybrid` 或同时开启 XRG 的 `tune` 模式会被拒绝。可用以下命令查看每组校准的 GPU 中位数和最后选择。

```sh
bazel build //examples/ironwood:frame_bench
XRACK_TRIANGLE_TRACE=1 "$(bazel info bazel-bin)/examples/ironwood/frame_bench" --uhd --skip 101 --warmup 24 --frames 200 --calibrate-triangles
```

`threshold=4294967295` 表示该组直接绘制。某候选没有对应模型时会跳过，中位数列记为 0。`saved_source_bytes` 累计统计省去的重复几何源缓冲字节。视口 GPU 时间不含宿主模拟和窗口呈现。

```sh
bazel build //examples/ironwood:frame_bench
bench="$(bazel info bazel-bin)/examples/ironwood/frame_bench"
out="$(mktemp -d)"
for strategy in auto hardware hybrid
do
  "$bench" --uhd --triangles "$strategy" --skip 102 --warmup 18 --frames 68 --profile >"$out/$strategy.csv" 2>"$out/$strategy.log"
  "$bench" --uhd --triangles "$strategy" --skip 101 --warmup 24 --frames 100 --queue-depth 2
done
```

在 86 帧诊断中，自动策略有 86 个批次使用共享路径，其中 83 次直接复用现有索引，只需要三次重新筛选。强制使用时有 3,844 个合格批次，其中 2,666 次需要重新计算。双缓冲离屏对照各两轮，自动、硬件和强制候选的平均吞吐分别为 77.37、77.24 和 67.79 帧/秒。小网格的额外工作会抵消可见性筛选的收益。可选的 [MLIR 校准](../../mlir/docs/FrameProfile.md#在-ironwood-核对-gpu-反馈) 另行运行。

#### 同机原生窗口对照

本组使用本轮修改前保存的 Ironwood 构建为基线。每个版本 4 轮，按两种相反顺序交替运行。每轮 14 秒，预热 3 秒后分析 9 秒。Apple M1 Max、Metal、3840 × 2160 战场、2560 × 1440 的窗口表面，保留 4× MSAA、环境光遮蔽和 PCF16。锁屏期间没有完整屏幕呈现回执，表中只统计提交间隔。

| 版本 | 平均提交 Hz | P95 ms | P99 ms | 全部样本最长 ms | 7.20–7.50 秒内峰值 ms |
| --- | ---: | ---: | ---: | ---: | ---: |
| 同期基线 | 85.24 | 18.16 | 23.61 | 31.72 | 30.18 |
| 自动策略和索引复用 | 85.56 | 17.55 | 22.75 | 30.04 | 29.94 |

平均提交频率变化约 0.37%。独立采集完成标记时，GPU 完成频率为 85.45 Hz。早期基线 A1 在第 636 帧出现 70.73 ms 间隔，前一帧为 11.82 ms。最终版四轮交战采样未复现该尖峰，同期基线也未复现。预加载确实消除了相关模拟步的网格和图像上传，尚不能断言长帧已彻底解决。排除首次绘制后，开局 59 帧中最大绘制时间的逐轮中位数从 4.59 ms 升至 9.11 ms。

最终版 C6 第 567 帧接近英雄镜头切换，间隔 30.04 ms，其中准备 13.51 ms、获取表面 0.07 ms、绘制 10.67 ms。第 566 帧分别为 12.28、3.06、0.07、3.50 ms。后续应分开追踪切换镜头时的 UI 重新布局和首批可见物体准备开销。

#### 复用原生缓冲后的对照

在同一台 M1 Max 上另取上一版已预加载、可复用索引的程序作对照。沿用上面的窗口设置，排除与编译任务重叠的轮次。每版保留两轮，上一版和直接读取顶点及索引的版本平均提交分别为 85.51 和 85.34 Hz，P99 分别为 22.60 和 23.00 ms。新版另开 Metal 标记测得 85.14 Hz 的完成频率。没有有效的显示回执，不能据此断言达到了稳定的到屏帧率。

86 帧诊断中默认策略省去 2,887,680 字节重复源数据，依然只重新筛选 3 次。双缓冲离屏吞吐为上一版 76.99、新版 77.17、在线校准 76.50、直接绘制 77.11、强制筛选 68.20 帧/秒。新版默认取四轮，其余各两轮。当前样本没有显示出可靠的整帧提速，默认保持固定阈值。可选 MLIR 单独校准，下一进程恢复了同一份 Joint 方案。六种配置在两次切换附近的 14 帧 RGBA 摘要一致。

新版一次回放的第 563 到 564 帧，间隔从 11.51 增至 30.14 ms。准备耗时从 2.85 增至 13.41 ms，绘制耗时从 3.26 增至 10.40 ms，获取表面约 0.05 ms。第 565 帧的准备耗时又降到 2.55 ms。进一步定位长帧时应同时检查镜头切换的场景准备和绘制录制。

#### 地块和实例的增量更新

普通玩家窗口用地块坐标、LOD 和格内序号作为场景装饰的稳定行键。载入另一张地形时重置这些键。实时编辑入口保留相同内容的值快照。实例数量变化时，渲染器可以继续使用容量足够且没有被本帧其他绘制引用的缓冲。缩短只读前缀时不必覆盖尾部，重新增长时会显式写入新出现的行。

`frame_bench --profile` 的 `stage` 行中，模拟步后依次为输入和推进耗时（纳秒）、网格上传次数、顶点字节、实例字节、材质 mip 层数、场景图片上传次数、颜色压缩上传次数、视口缓存分配次数及临时池缓存和在途字节。复测切换镜头时同时核对第 133、134、136、183 和 185 步。对原生窗口可用 `--window-bench 8` 让切镜位置保留在短期绑定和布局记录内，较长的 `--window-bench 14` 则用于统计稳态提交间隔。

同机再次比较增量更新和额外资源预热。上一版已包含最初十个网格的预热。M1 Max、Metal、4K 光栅、4× MSAA，窗口表面 2560 × 1440。各两轮，窗口按上一版、本版、本版、上一版运行。窗口每轮统计第 3 到第 12 秒，离屏队列深度为 2，每轮预热 24 帧后连续计时 100 帧。

| 版本 | 窗口提交 Hz | P99 ms | 切镜峰值均值 ms | 离屏完成 Hz |
| --- | ---: | ---: | ---: | ---: |
| 上一版 | 85.32 | 23.38 | 30.51 | 77.34 |
| 增量更新和额外预热 | 85.46 | 22.50 | 29.87 | 76.74 |
| 可选 MLIR 自动调度 | 未测 | 未测 | 未测 | 76.99 |

切镜列取每轮第 6.32 至 6.68 秒的最长提交间隔，再取均值。独立 Metal 标记测得新版 GPU 完成频率 85.34 Hz。系统没有返回可用的呈现时间戳。四种配置（另含固定联合调度）在两次切镜附近各 14 帧的 4K RGBA 摘要一致。独立诊断里第 136 和 185 步的网格上传合计从 504,840 字节降至零，预先准备仍会产生开局开销。吞吐变化较小，不能据此判断哪条路径普遍更快。

8 秒回放中，第 563、564、565 帧间隔分别为 11.46、29.12、6.21 ms，绑定求值次数分别为 517、4,390、517。第 564 帧有两次布局，准备和绘制耗时分别为 12.97 和 10.22 ms。额外预热常用字形的独立对照没有降低切镜峰值，未启用该方案。仍需检查相同模拟步内的输入发布、绑定重新求值和布局复用。

#### 增量更新对照

后续版本为普通记录重复行增加字段级依赖，为带变换的 HUD 重复行复用局部布局。角色插值直接使用固定步的剩余比例，动画回调仍按顺序派发。游戏只在列表内容发生变化时替换相同归属的快照。切换选中对象、英雄、聚焦兵种或编队页时会重新发布交互列表。通用实现与边界见[固定模拟步和 UI 增量更新](../../docs/engine-production.md#固定模拟步和-ui-增量更新)。

在 Apple M1 Max、Metal 上，使用上一节已经包含几何预热的最终版本为基线。窗口与离屏都保持同一组战斗指令。以下正式计时排除了检测到编译或其他测试并发的轮次。

| 指标 | 上一版 | 增量更新版 |
| --- | ---: | ---: |
| 720p 离屏双缓冲完成速率 | 113.80 FPS | 135.35 FPS |
| 4K 离屏双缓冲完成速率 | 77.24 FPS | 78.81 FPS |
| 原生窗口平均提交频率 | 85.52 Hz | 85.74 Hz |
| 每帧平均准备耗时 | 3.47 ms | 2.37 ms |
| 每帧平均绘制耗时 | 3.55 ms | 3.55 ms |
| 提交间隔 P95 | 17.36 ms | 14.31 ms |
| 提交间隔 P99 | 22.13 ms | 19.40 ms |
| 切镜附近的最长提交间隔均值 | 29.72 ms | 27.30 ms |

窗口使用 3840 × 2160 光栅、4× MSAA 和 2560 × 1440 表面，每版三轮。每轮 14 秒，分析第 3 至 12 秒。取每轮第 6.3 至 6.7 秒内最大提交间隔，再对三轮取平均。峰值附近仍有明显的 CPU 准备和绘制开销。另开 Metal 完成标记时新版测得 85.58 Hz。系统没有提供可用的显示回执，以上结果无法证明稳定的到屏帧率。

8 秒短回放每版两轮，核对第 5.50 至 7.55 秒。按布局执行和复用之和分类，多次准备帧的绑定求值中位数从 3,365 降至 251，布局由执行两次变成一次执行和一次复用。单次准备帧的求值中位数从 517 降至 158。新版一个切镜样本的第 564、565、566 帧间隔依次为 11.86、27.15、5.75 ms，绑定求值分别为 158、3,469、159 次。不要用普通模拟帧的中位数代表切镜帧。

离屏使用队列深度 2，预热 24 帧后取 100 帧。每版每个分辨率四轮，按两种相反顺序交替运行。每帧推进一次固定模拟步。两次切镜附近的 14 个 4K RGBA 摘要和绘制负载一致。

```sh
bazel build //examples/ironwood:play //examples/ironwood:frame_bench
bin="$(bazel info bazel-bin)/examples/ironwood"
out="$(mktemp -d)"
XRACK_FRAME_PROFILE_DIR="$out" "$bin/play" --window-bench 14
XRACK_FRAME_PROFILE_DIR="$out" "$bin/play" --window-bench 8
"$bin/frame_bench" --skip 101 --warmup 24 --frames 100 --queue-depth 2
"$bin/frame_bench" --uhd --skip 101 --warmup 24 --frames 100 --queue-depth 2
```

### 查看 ECS 系统耗时

在本地单人对局中按 **F7** 打开系统分析，再按一次 F7 或 Esc 关闭。工坊顶部的「系统 F7」会用当前草稿的独立副本试算第一步，点击「重新试算」可重复采样。试算保留暂停的对局、随机数状态和编辑历史。联网、录制和回放模式关闭此入口。

面板显示阶段、调度波次、直接前置系统、匹配行数、延迟命令数和耗时。横条以本次采样中最慢的系统为基准。计时只覆盖已注册到 ECS 的系统，渲染、AI、网络和调度器外的移动结算另计。暂停时保持上次结果。

### 开局操作

1. 开局已选中守望者。按 **K** 进入技能页，再按 **Q** 学习星落。回到主指令卡后按 **Q**，在目标位置左键施放。每个英雄初始有一个技能点。
2. 按 **2** 选工匠，右键主堡西侧赤金矿。交付一趟后，按 **B → B** 选择兵营，在主堡东南的空地左键落地。施工需要 5 秒，其他工匠可以右键工地协建。
3. 左键选中完工的兵营。按 **Y → L** 研究符文学。6 秒后按 **Esc** 返回兵营主卡，按 **L** 招募霜语者。可以在训练期间右键指定集结点。
4. 按 **F2** 选中霜语者，按 **K → W** 学习星幕，再按 **W** 保护附近部队。按 **1** 选择全军，**Tab** 切换分组，或点击下方兵种头像。选择英雄分组后可以单独施法，移动时仍然整队行动。
5. 按 **C** 找到低级营地，按 **A** 后点击营火。东堡派出已训练的部队，依据实际兵力、经济和侦察情况决定出征。注意留兵守家。

## 巡卫、空地配合与野外补给

- 选中英雄按 **T** 花 45 法力召唤一只巡卫。持续时间为 12 秒加每级 2 秒，冷却 45 秒。它会加入当前选择，按 Tab 切换分组后可用 Q，实际占用的分组顺序以头像为准。召唤物不占人口，不提供击杀奖励。主动技能页仍可用 K → E 学习被动。
- 要塞阶段，兵营 **T** 消耗 85 金、40 木，7 秒训练一只常驻巡卫，使用一个人口。它能越过树木与河道，有自己的空中碰撞范围，不能夺取据点或阻止地面占领。弓手、术师、医师、霜语者、巡林使、哨塔、祭坛和巡卫可以对空。地面近战不能跟随集火空中目标。
- 青藤翼的 Q 给予周围 3.6 格友军 40 护盾，持续 6 秒。疾风翼的 Q 提速 35%，持续 6 秒。赤焰翼的 Q 加快攻击，持续 4.5 秒，自己对建筑额外造成 12 点基础伤害。三者冷却均为 20 秒。
- 每升 3 级，守望者增加 1 点护甲，霜语者每秒额外回复 1 法力，巡林使额外获得 1 格基础视野。霜语者冰缓目标后，破阵者命中可消耗冰缓，增加 18 点伤害并眩晕半秒。同时携带雾纱坠和清泉铃可触发共鸣，护盾提升到 95，群疗提升到 50。
- 占领商队后英雄在 3.5 格内按 V 可以交易和雇佣。铁木盟、逐风庭、熔火誓分别可雇佣医师、弓手、骑士，每次 95 金，按阵营共用 30 秒补货时间。主堡按 J 可以花 90 金让第一位等待复苏的英雄在己方月辉泉立即回归，泉边 3.6 格内不能有敌军或野怪。
- 普攻从转身、前摇进入命中或弹道，前摇期间可用移动指令打断，出手后可以立即移动。骑士与巡卫前摇 3 步，铁卫、守望者、弓手和巡林使 4 步，破阵者 7 步，其余 5 步。每步 50 毫秒。长距离行军优先让近战靠前，过桥队列在拥堵时会缩短步幅。

## 阵营与主堡

在大厅点己方或对方阵营按钮循环切换。对局内双方都沿用相同的建造、招募、视野和支付规则，阵营加成对双方都生效。

| 阵营 | 指令行名称 | 特性 |
| --- | --- | --- |
| 铁木盟 | `grove` | 铁卫减伤 2，二级起建筑额外减伤 2。工匠每次交木多得 3 木。 |
| 逐风庭 | `gale` | 远程移动单位的速度提高 12%，英雄自然回蓝间隔缩短一个模拟步。 |
| 熔火誓 | `ember` | 铁卫、破阵者和熔火骑士攻击 +4。破阵者训练时间由 7 秒缩至 5 秒。 |

按 Home 选主堡，用 U 从据城升到要塞，再升到王城。要塞需要 95 金、55 木和 16 秒，王城需要 155 金、90 木和 24 秒。每次升级增加 3 人口上限和 2 点建筑护甲。升级时仍可训练工匠，再按 U 取消并退款。训练队列最多五个位置。

### 祭坛与英雄

1. 开局分配工匠采集金矿和树木。建祭坛、升要塞和招募第三名英雄合计需要 305 金、155 木。开局的 145 木不够，请至少交付一次木材。
2. 选工匠按 **B → L**，在空地建造星火祭坛。祭坛竣工后自动攻击附近敌军，攻击力 17，射程 4.5 格。敌方可右键集火祭坛，工匠可维修。只要还有一座己方祭坛存活，英雄复苏倒计时就以双倍速度推进。
3. 要塞竣工后选祭坛按 **R** 招募巡林使。按 **F3** 选中，连按定位。Q 藤缚使范围内敌人定身 2 秒，W 顺风使附近友军加速 30%，R 复苏林净化并治疗 110 生命。

英雄承受普通攻击时，在原护甲之后减伤 35%。刚受击后的 0.4 秒内，再次受到普通攻击还会减伤 35%，两次减免相乘。生命降至四分之一时触发护命，提供约四分之一最大生命的护盾并加速 35%，持续 3 秒，冷却 45 秒。护盾不足以抵消的伤害仍会扣血。受伤后脱战 5 秒，每秒恢复 5 点生命。

碰撞按水平面上的圆形占地计算。移动检查整条路径上的接触，近战距离考虑双方半径。若训练出口不足以容纳单位，保留队列并在空位出现后出兵。单人模式按 I 显示占地，选中后用 [ 和 ] 调整半径，0 恢复。联机禁用调试修改。

### 新装备与兵种

- 选英雄按 V，在交易范围内购买雾纱坠（90 金）或清泉铃（105 金）。雾纱坠提供 75 点护盾，持续 7 秒，冷却 30 秒。清泉铃治疗周围 3.5 格内友军 38 生命并解除控制，冷却 24 秒。左键或 Alt 加格号发动，使用后保留，同一英雄的同类装备共享冷却。
- 要塞阶段在兵营按 D 招募逐风弓手，射程 4.4 格，Q 齐射在 6 秒内缩短攻击间隔。王城阶段按 R 招募熔火骑士，Q 疾驰在 5 秒内加速 40%。

### 战役任务

在「战场工坊 → 战役任务」添加最多六个依次执行的阶段。选中阶段后可更换目标、调整数量、金币奖励、上移或删除。交金和清营从阶段开始重新计数，集结按当前存活部队人数计算，主堡升级看当前等级，驻守要求连续拥有至少一个据点。双方独立推进，率先完成全部阶段或先摧毁对方主堡获胜。阶段奖励各发一次。清空列表即可恢复普通遭遇战。

### 双人对战

双人使用按固定步同步输入的直接 TCP 连接，和只读观战分开。以下命令适合在同一台机器的两个终端测试。主机在另一方接入后打开窗口，两端分别控制西堡和东堡。

```sh
bazel run //examples/ironwood:play -- --duel-host 127.0.0.1:43171 --house gale --map forest
bazel run //examples/ironwood:play -- --join 127.0.0.1:43171 --house ember
```

在可信局域网中，两端将 127.0.0.1 换成主机的局域网 IP。主机可用 `--map-file` 提供自定义地图，客机自动接收。双方各自用 `--house` 选择阵营。单人用 `--opponent` 直接指定电脑阵营。

联机要求相同版本，停用电脑、暂停、重开、工坊和录像。每步最多 48 条输入，连接超时或检测到状态摘要不一致会停止推进。没有账号认证、加密、中途加入或重连，只在可信网络中使用。双方都模拟完整世界，适合好友对局，不能防止修改客户端查看隐藏状态。


### 局域网协同指挥和观战

同盟房间中两军各有一位主将和一位副将。同一方共享单位、生产、资源和战场视野。镜头、选区、编队和指令页独立。每侧至少一个席位在线即可开战。先运行第一行，再按需要启动后面的客户端。本机测试可直接使用回环地址，局域网对战改用主机的实际局域网地址。

```sh
bazel run //examples/ironwood:play -- --room-host 127.0.0.1:43172 --map forest --house grove --opponent ember
bazel run //examples/ironwood:play -- --room-join 127.0.0.1:43172 --seat east
bazel run //examples/ironwood:play -- --room-join 127.0.0.1:43172 --seat west-support
bazel run //examples/ironwood:play -- --room-join 127.0.0.1:43172 --seat east-support
bazel run //examples/ironwood:play -- --room-join 127.0.0.1:43172 --seat watch
```

同盟房间使用 `IR02` 协议。主机为每批输入分配生效帧，重复发送仍返回原确认帧。客户端用临时副本预览本地指令，主机帧生效后撤掉预览。预览期间不修改正式对局的资源、队列和摘要。新主机兼容 `IR01` 客户端，新客户端连接旧主机时关闭输入预览。

每隔 32 个模拟步，客户端会保存一份独立的内存检查点。摘要不一致时，客户端从检查点重演已确认的指令并逐步校验。恢复成功后显示纠偏次数。若重演仍无法匹配，房间将停止，以免继续运行错误状态。该机制只修复能由本地重演恢复的偏差。

观众可中途进入，按 F6 在四个席位之间切换，不能下达指令。短暂断线后，保留进程的客户端会自动重连，按序补齐缺失的命令并校验状态摘要。重试窗口约 24 秒，席位预留 30 秒。主机关闭即结束房间。房间使用两张内置地图，暂不支持工坊地图、录像或主机迁移。最多同时连接 12 个客户端，历史命令上限 64 MiB。仅用于可信网络，不提供账号认证、加密和防作弊。原有双人模式仍使用独立协议。

## 部队微操和基地生产

- 双击战场上的友军，或按住 Ctrl / Command 点选，选中同屏同类单位。再按住 Shift 可以把同类单位加入当前选择。多选后底栏按个体显示血条，每页 12 人，超过一页时点页码轮换。点击单兵头像只选这一人，Shift 点击移出，Ctrl / Command 点击保留当前选择中的同类，Alt 点击只定位。需要让残血铁卫撤退时，点击他的头像后右键后方空地，其他人继续原来的指令。
- 点击视野内的敌军、野怪、树木或矿场查看生命、基础攻击或资源余量。失去视野就结束查看。受袭时小地图亮起红圈，点击警报或按 F5 跳到事发地点。警报保留 8 秒，英雄或主堡生命不足三分之一时优先显示。定位不改变选兵和已有指令。
- Home 选中主堡后，右键矿场或林木，再按 W。新工匠从出口出来就会采集。砍完树后自动寻找 5 格内已探索的下一棵树，手动排队的命令优先。矿场枯竭后不自动跨矿。主堡、兵营和祭坛都可右键友军，让新兵跟随。右键空地恢复定点集结。
- 在生产建筑的五格队列里，金框标出正在训练的单位。悬停查看时间和费用，点击任意一格退款并释放人口。取消等待中的单位会保留当前训练进度。按 X 仍可撤销队尾，研究页的 X 撤回研究。

## 边境规则与操作

在「战场工坊 → 技能规则」修改三名英雄的 Q、W、R。每次调整 5 点法力或 1 秒冷却。法力范围 0–100，冷却范围 1–120 秒。带星号的技能使用地图覆盖值，点击还原可恢复默认。玩家与电脑读取同一份技能配置。

- **编队**　Ctrl 或 Command 加 0–9 保存，Shift 加数字向该队追加当前选择，按数字召回，快速连按定位。未设置 1、2 队时分别选择全军和工匠。左下角两个按钮始终选择全军和工匠。调试时 0 优先恢复碰撞半径。
- **经济**　按 F8 或点击左上角空闲工匠逐个定位。选中工匠后右键受损的己方建筑，每 0.5 秒支付 1 木，最多恢复 8 点生命。木材耗尽时停止。采金收入按在场存活单位计算，训练队列和等待复苏者不计维护费。11 人及以下全额，12–17 人保留 80%，18 人起保留 60%。只影响工匠交金。
- **战令**　F4 显示本方任务。交付四次金矿奖励 30 金，击败两个营地的最后一名守卫奖励 35 木，持续拥有至少一个据点 10 秒奖励 45 金。双方独立计数，各项只结算一次。
- **背包**　Alt 加 1–6 使用物品。商店新增踏风鼓（45 金）和归城行印（70 金）。踏风鼓使附近 4 格内的友军加速 30%，持续 7 秒。归城需要原地引导 2 秒，最多带走身边 2.8 格内的 5 名友军。移动或眩晕会中断，成功后才消耗行印。

### 兵种战技

选中混编部队后，按 Tab 或点击兵种头像切换当前分组。Q 只对该组可行动的单位生效。

| 兵种 | Q 指令 | 规则 |
|---|---|---|
| 铁卫 | 列盾 | 5 秒内普攻减伤 40%，移动速度降低 28%，冷却 15 秒 |
| 星术师 | 净化 | 解除自身周围 3.2 格内友军的减速与眩晕，冷却 14 秒 |
| 破阵者 | 震地 | 6 秒内攻击建筑增加 18 点基础伤害，冷却 18 秒 |
| 林歌医师 | 启疗或停疗 | 默认自动治疗。每 3 秒为 3.6 格内生命比例最低的受伤友军恢复最多 18 点，要求视线畅通 |

建筑受到非破阵者普通攻击时，先减少 20% 伤害，再结算防御。两方破阵者都保留针对建筑的克制。电脑采用守家、侦察和分波出击的优先顺序，开局要先支付费用、实际完成建造与训练，才会有可派出的新兵。


## 英雄与指令卡

选中对象决定右下角四列三行的指令。图标、键帽、悬停说明和键盘共用一份指令表。选中英雄时只显示部队与英雄指令，工匠的建造目录、兵营生产和研究各有独立页面。灰色指令可查看未满足的条件。

| 操作 | 守望者 · F1 | 霜语者 · F2 |
| --- | --- | --- |
| Q，点地面 | 星落，范围伤害与短暂眩晕，30 法力 | 霜环，范围伤害与 4 秒减速，35 法力 |
| W，立即生效 | 春潮，恢复附近友军生命，40 法力 | 星幕，为附近友军提供 6 秒护盾，35 法力 |
| E，被动 | 铁腕，每级普攻 +4 | 铁腕，每级普攻 +4 |
| R，3 级可学 | 战吼，附近友军 10 秒内普攻 +12 | 极夜，附近可见敌军受 85 点伤害并冻结 3 秒 |

每名在击败地点 7 格内的存活英雄独立获得经验。每 90 经验升一级，新对局最高 10 级。每升一级获得 1 点技能点。按 K 再按对应键学习，普通技能的第二级和终极技能需英雄达到 3 级，普通技能第三级需英雄达到 5 级。守望者和霜语者的终极技能需 60 法力，冷却 45 秒。巡林使的终极技能需 70 法力，冷却 40 秒。三名英雄的法力、冷却、背包、等级、技能和 20 秒复苏计时分别保存。阵亡期间保留人口。按一次 F1 或 F2 选中对应英雄，再按一次定位。

## 探索暮岭

开场已选中守望者。按 **N** 或点右上角探索进度，定位一个未控制的据点。右键小地图西北的 **?** 就能派他出发。小地图可以先看地形，移动镜头不会驱散迷雾。发现据点后，靠近中心 2.2 格以内，连续驻留 2 秒即可控制。周围 3.6 格内有敌军时进度会重置。两岸共有八个据点，电脑和玩家都能占领、反夺。商队奖励每处只发放一次。

| 据点 | 收益 |
| --- | --- |
| 西北的北岭烽台 | 永久照亮北桥一带，部队可以离开 |
| 西南的月辉泉 | 3.5 格内友军每秒回复 12 生命，守望者额外回复 8 法力 |
| 东北的矿场前哨 | 指派工匠采集附近金矿，交货时会在前哨和主堡中选择较近的一处 |
| 东南的失落商队 | 一次获得 120 赤金和 80 木材 |

河道只能从三座桥通过。直接右键对岸会自动找桥，也可以按住 Shift 依次指定桥头和终点。已探索的地形、资源和据点会保留在地图上，敌军离开视野后隐藏。

## 登高与清剿营地

按 **C** 或单击右上角的营地计数，镜头会按难度轮看未清剿营地。小地图上绿、橙、红三个颜色分别表示一至三级。开局选中守望者，按 **C** 找到松烟坡，再按 **A** 左键点营火。战斗结束后按 **G**，守望者就会走到最近的已发现宝箱旁拾取物品。先去南风岗或月辉泉补给，再决定何时挑战岩王。

八处高地都可以沿坡面登上去。爬坡会减速，过陡的地面不能建造。高地延伸视野，树冠与山脊遮挡视线。守望者或其他侦察单位靠近坡顶才能看清高处的敌人。哨塔和已控制的烽台可以越过部分树冠。砍掉树木后，穿过林地的视线随之改变。星落和霜环需要施法者亲自看清目标区域。

野怪会攻击进入警戒范围的双方单位。引开野怪超过营地的追击范围，它们会返回出生地并恢复生命。击败最后一只野怪后，营地只结算一次。每次开局的掉落结果由主机种子决定，观战端沿用同一个种子。

| 营地 | 驻守 | 随机装备池 |
| --- | --- | --- |
| 一级 · 松烟坡、白杉坡 | 两只碎岩灵 | 月牙坠、岩纹甲、鹰眼石、踏风靴 |
| 二级 · 南风岗、北风岗、残星顶、月岩台 | 岩卫与两只碎岩灵 | 青藤心、岩纹甲、月牙坠、烬火印 |
| 三级 · 鸦巢岭、赤石峰 | 岩王、岩卫与两只碎岩灵 | 烬火印、青藤心 |

营地按中心旋转配对，同局同一对的掉落内容相同，先后顺序不改变结果。夜间未进入战斗的野怪缩小警戒范围。二级岩卫可治疗附近受伤的同营守卫。三级岩王重踏前会在地面预警 1.2 秒，离开红圈可以躲避。击败首领或打断可取消蓄力。

每处营地必掉一件装备。一、二级有 35% 的机会附带药剂，三级必掉一瓶。宝箱标签可以直接点击，选中守望者后也可以右键宝箱。守望者必须到达物品附近才能拾取。背包满时物品留在原地。离开后，小地图的金色方框会标出已发现的宝箱，可以再按 G 回去取。

### 英雄背包

底栏的六格背包跟随当前英雄分组，随复苏保留。悬停查看说明，左键用药，右键放下物品。装备放入背包后生效，同类效果可叠加。

用左键拖到另一格交换位置。拖到左上角另一位英雄的头像可交接物品。两人必须在场且能直接通行，相距不超过 2.8 格，接收方需要空位。眩晕、归城引导或出售模式会阻止交接。冷却中的主动装备可以换位，暂时无法放下或交接。

| 物品 | 效果 |
| --- | --- |
| 月牙坠 / 岩纹甲 | 普攻 +6 / 每次普通攻击受到的伤害减少 3，至少扣 1 生命 |
| 鹰眼石 / 踏风靴 | 视野 +2 格 / 移速 +15% |
| 青藤心 / 烬火印 | 每秒恢复 6 生命 / 普攻 +10 且 Q 技能伤害 +20 |
| 赤露 / 蓝露 | 使用后恢复 100 生命 / 60 法力，相应数值已满时保留药剂 |

## 出征与补给

- **先夺视野**。英雄可以向友军发现的高地目标靠近。真正出手时仍需自身视线通畅。失去团队视野后只会前往最后看见的位置。
- **切断补给**。东堡与玩家一样由工匠实际运回金木，建兵营、扩人口、排队训练。袭扰矿区、拆毁兵营可以切断生产，野怪和战斗赏金也能带来收入。
- **昼夜轮换**。每 180 秒循环一次。第 60 秒开始入夜，第 80 秒进入黑夜，第 130 秒开始天亮，第 150 秒恢复白昼。深夜移动单位基础视野缩小 27%，主堡、哨塔和北岭烽台仍能照明，野怪主动警戒范围也会缩小。
- **军需交易**。选中英雄按 V。主堡 5 格内或已控制的矿场前哨 3.5 格内可以交易。月牙坠和鹰眼石加 30 金可合成烬火印。点“出售物品”后左键点背包格出售，Esc 取消。
- **排队行军**。选中队伍时，战场上的连点提示领队当前行进方向，数字表示排队目标的顺序。排队指令之间的连线仅显示意图，部队会在执行时按实际地形重新规划。建造和星落模式下，红框会提示当前落点不可用的原因。

## 指令和资源

工匠、铁卫、星术师与霜语者训练耗时 4 秒，弓手 5 秒，医师 6 秒，破阵者和骑士 7 秒，巡林使 9 秒，入队时预占人口。选中生产建筑按 X 取消最后一项训练，返还费用。下表的费用按赤金和木材排列。

| 选中对象 | 按键 | 指令 | 赤金 | 木材 |
| --- | --- | --- | ---: | ---: |
| 主堡 | W | 工匠 | 25 | 0 |
| 工匠 | B → B | 兵营 | 35 | 60 |
| 工匠 | B → F | 民居，提升人口上限 5，最多 30 | 10 | 35 |
| 工匠 | B → T | 哨塔 | 25 | 45 |
| 工匠 | B → L | 星火祭坛 | 70 | 45 |
| 祭坛 | R | 巡林使，需要塞 | 140 | 55 |
| 兵营 | D | 逐风弓手，需要塞 | 50 | 15 |
| 兵营 | R | 熔火骑士，需王城 | 85 | 35 |
| 兵营 | Q | 铁卫 | 40 | 10 |
| 兵营 | W | 星术师 | 60 | 20 |
| 兵营 | E | 林歌医师，需符文学 | 65 | 25 |
| 兵营 | J | 破阵者，需重构 | 75 | 30 |
| 兵营 | L | 霜语者，需符文学，全军限一名 | 120 | 40 |

选中兵营按 **Y** 打开研究页，一次只能研究一项。所有兵营被毁时研究暂停，重建后继续。研究页按 **X** 取消并退款。

| 研究键 | 科技 | 前置 | 效果 | 赤金 / 木材 |
| --- | --- | --- | --- | --- |
| U | 锻造 | 兵营 | 部队普攻 +4，最多三级 | 65 / 35 |
| A | 列阵 | 锻造一级 | 铁卫、破阵者和哨塔减伤 2 | 55 / 35 |
| J | 重构 | 列阵 | 解锁破阵者 | 90 / 50 |
| L | 符文学 | 兵营 | 解锁霜语者 | 50 / 25 |
| W | 灵泉 | 符文学 | 加快三名英雄的自然回蓝 | 80 / 45 |

步兵克制术师，术师克制重装，重装克制步兵。普通攻击顺向造成 125% 伤害，逆向 80%，重装攻击建筑为 150%，伤害取整后再结算防御。英雄和野怪不参与三类兵种之间的克制。东堡研究重构之后也可以训练灰烬巨像。

| 操作 | 效果 |
| --- | --- |
| 左键点选或框选 | 选择友方建筑或部队，按住 Shift 增减选择 |
| 右键 | 移动、跟随未选中的友军、集火、采集、协建或设置集结点 |
| Shift + 右键 | 每个单位可追加 16 条指令，退格撤回最后一条 |
| M / S / H / A / P | 移动 / 停止并清空队列 / 在射程内坚守 / 进攻 / 往返巡逻 |
| 1 / 2 / Home | 全军 / 工匠 / 定位并选中主堡 |
| Ctrl 或 Command + 0 至 9 | 保存编队，单按数字召回，连按两次定位队伍 |
| Shift + 数字 | 追加到指定编队，忽略重复成员 |
| 双击 / Ctrl 或 Command + 左键 | 选择同屏同类友军 |
| F5 / F8 | 定位受袭位置 / 轮换空闲工匠 |
| C / N | 轮看营地 / 未控制据点 |
| G | 英雄拾取最近的已发现宝箱，工匠指定采集点或工地 |
| F | 选中主堡或兵营后设置集结点 |
| 小地图左键点按或拖动 / 右键 | 移动镜头 / 向目标位置下令 |
| 滚轮或触控板纵向滚动 / Z | 围绕指针缩放 / 切换三档视野 |
| 中键拖动、方向键、指针贴近战场边缘 | 平移镜头 |
| I | 显示碰撞范围，用 [ 和 ] 调整所选半径，0 恢复 |
| Esc / 空格 / O | 取消操作或返回主卡 / 暂停或继续 / 音效开关 |
| 右上角“对局” | 暂停并选择对手或地图 |

## 战场工坊

在大厅选好地图和电脑难度，再打开左下角的「战场工坊」。试玩时点右上角「对局 → 战场工坊」可以回到原草稿。Esc 退出工坊，Enter 在当前草稿上开始一局新游戏。未保存的草稿只在本次运行中保留。

| 操作 | 效果 |
| --- | --- |
| 选择 / 移动 | 点击查看对象编号和坐标，拖动部队、哨塔、据点、营地或资源。西岸与东岸自动旋转 180° 同步。 |
| 种植树林 | 点击放置一棵树，拖动绘制一排树。整笔作为一步撤销。树木影响采集、遮挡和通行。 |
| 放置金矿、补给宝箱 | 每次放置一对。英雄可用 G 拾取宝箱中的治疗药剂。 |
| 营地升降级 | 点击营地在一至三级间循环。等级会改变守卫、技能和掉落。 |
| 擦除资源 | 左键使用橡皮，或任意工具下右键点击或拖动。保留主堡附近必要的金矿和林木。 |
| 路径检查 | 点击目的地从守望者出发，或拖动指定起点、终点。青色为可达路线，橙色为最接近目标的路线。 |
| Z、Y、S | 撤销、重做、保存。保留最近 64 步操作。 |

默认文件为 `~/.xrack/ironwood.tmj`。若该文件已经存在，请先「读取地图」再修改。读取前会提示确认是否替换未保存的草稿。文件被外部程序修改后保存会被拒绝，旧文件和当前草稿均保留。可以指定不同路径管理多张地图。

```sh
bazel run //examples/ironwood:play -- --edit-map "$HOME/forest.tmj" --map forest
bazel run //examples/ironwood:play -- --map-file "$HOME/forest.tmj" --bot hard
bazel run //examples/ironwood:play -- --map-file "$HOME/forest.tmj" --record "$HOME/forest.iw"
```

`--edit-map` 打开已有文件，路径不存在时从选定模板开始。已有地图优先。主堡位置固定。可在地形页修改高低、河道和桥面。路径检查以英雄半径和静态障碍为准，实际移动还会避让其他单位。录像、主机和观战期间不能从工坊替换战场。

### 地形绘制

进入「地形绘制」，选笔刷后点击或拖动画布。两侧的圆环显示作用范围。用加减键调整半径，最小 1 格，最大 5 格。右键沿笔迹逐渐恢复初始高度和原有地表。

- 「抬高」「降低」每笔最多改变 0.3 格高度。「整平」以起笔高度为准。「平滑」按周围顶点的平均高度修整坡面。
- 「河道」会阻止移动。用「桥面」连通两岸，确保桥宽足够容纳单位。桥上不能建造。水面和桥面沿用当前地形高度，建议先整平。
- 「道路」使单位速度提高 18%，「岩石」降低 22%。「草地」和「赤土」以正常速度通行。
- 每笔都会检查出生点、营地、资源和据点。阻断必要通路、淹没现有对象、坡度过陡或高度超出 −1 到 4 格的操作会整笔撤销。可以先挪走树木、留出过河口，再分段绘制。

第一次有效地形编辑会把当前场地转换成 120 × 72 的高度和地表网格。编辑后的三维地形、坡度、遮挡、地图和点击选点共用这些数据。未绘制地形的地图仍使用原有场景模型。

### 场景层级与预制资源

1. 打开「预制资源」，将松林、矿场或补给站拖进画布。也可以选中资源，再点击地图连续放置。
2. 创建自己的预制体时，先在「地图布置」放好树木、矿场、宝箱。点击「框选地图对象创建预制体」，拖框圈选未关联的资源。原对象成为第一个实例。每次放置会生成有独立对象 ID 的副本。
3. 在「场景层级」点组名或成员，拖动调整位置，或用 X、Z 按钮每次微调 0.1 格。坐标按西岸显示。选中组名时整组移动，单个成员的局部修改以星号标记。
4. 选中实例的成员后切回「预制资源」。点「应用到共享」更新共享定义，其他实例只跟随未覆盖的属性。「还原实例」会重置该组全部局部覆盖。「解除关联」保留原对象并解除该组关联。擦除关联成员也会拆散该组。

当前层级包含实例和成员两层。主堡和双方编队仍受遭遇战规则约束。地图保存在一个文件内，游戏资产路径不会由外部地图指定。

### 使用 Tiled

使用有限正交地图，尺寸 60 × 36，每格 100 × 100 像素。单个对象图层从左上角开始，无偏移。用点对象的类指定玩法，位置以像素为单位。只需要编辑西半场，地图中心为 (3000, 1800)。点 ID 需要保持唯一，位置载入时取整。

- 保留一个 `keep`、一个 `tower`、两个 `guard`、一个 `mystic`、两个 `worker` 和一个 `hero`。主堡坐标固定为 (1400, 1840)。
- 四组营地可分别使用 `camp1`、`camp2` 或 `camp3`。四类据点 `beacon`、`spring`、`outpost` 和 `caravan` 各一个。
- `wood`、`mine` 和 `chest` 可自由增减。单岸共计最多 256 个点。地图校验检查单位和野怪编队占地、双方资源、河道、边缘和通路。


带有地形或预制体的地图含有 Tiled 字符串属性 `xrack.scene.v1`。用 Tiled 调整普通点时请保留该属性和点 ID。直接删除已关联的点会导致校验失败，请先在工坊解除关联。

## 录像、回放和续玩

```sh
bazel run //examples/ironwood:play -- --seed 614 --record "$HOME/ironwood-614.iw"
bazel run //examples/ironwood:play -- --replay "$HOME/ironwood-614.iw"
bazel run //examples/ironwood:play -- --resume "$HOME/ironwood-614.iw"
```

录制只创建新文件，指定的文件已存在时会报错。回放按 20 Hz 重放种子和指令，暂停期间没有模拟步，停留时间会被跳过。续玩从开局顺序执行到末尾再交给玩家，长局的载入时间会增加。续玩不会继续写入原文件。新录像使用 IW13 规则头，随后使用 IW07、IW08 或 IW09 区分内置地图、点布局和扩展场景。IW07–IW12 录像与续玩按各自版本保留集结、采集、寻路和战斗规则。两种自定义模式都在开局指令前写入经校验的地图，回放、续玩和观战不依赖原始地图文件。旧版 IW06 的按键语义和对局规则不同，加载时会拒绝旧文件。

## 本机观战

在同一台电脑的两个终端分别运行下面的命令。主机会等待一个观战端接入再开局。

```sh
bazel run //examples/ironwood:play -- --host 43170
bazel run //examples/ironwood:play -- --watch 43170
```

本机 TCP 支持 IW07、IW08 和 IW09。可在主机命令上追加 `--map-file "$HOME/forest.tmj"`，观战端自动收到自定义布局。观战端只读，两端需使用同一版本。主机在观战端断开后继续运行。目前不支持中途加入、重连和联网对战。

## 无界面模拟

只改战斗、寻路、电脑或掉落时，可以直接运行同一套 Rust 模拟。这两个目标跳过界面生成、模型编译和窗口初始化。

```sh
bazel test //examples/ironwood:simulation_test
bazel run //examples/ironwood:simulate -- --seed 514 --ticks 1200
bazel run //examples/ironwood:simulate -- --map ford --export-map "$HOME/valley.tmj"
bazel run //examples/ironwood:simulate -- --map-file "$HOME/valley.tmj" --ticks 0
bazel run //examples/ironwood:simulate -- --map-file "$HOME/valley.tmj" --bot hard --ticks 2400
bazel run //examples/ironwood:simulate -- --replay /绝对路径/match.iw
```

`--replay` 默认停在录像末尾，追加 `--ticks 100` 可以再推进 5 秒。暂停、设置对局和比赛结束时，模拟停止推进。

[自研 ECS](../../docs/ecs.md) 分开存储单位、位置、状态、寻路和动画。所有单位都带位置，只有可移动单位才有路径和动画。行动按生成顺序执行，后行动的单位能看到前面单位的新位置。场景只投影可见单位，迷雾遮住的敌人继续参与模拟。

`--export-map` 仅新建文件。`--ticks 0` 校验文件并完成初始布局。地图校验失败会输出错误并返回非零状态。

### 用开局脚本检查节奏

```sh
bazel run //examples/ironwood:simulate -- --seed 42 --map ford --bot easy --opening march --ticks 620 --record "$HOME/company.iw"
bazel run //examples/ironwood:play -- --resume "$HOME/company.iw"
```

`idle` 不下达玩家指令。`garrison` 和 `march` 都在第 0、175、350 步分配工匠、建造和采集，从第 360 步开始训练。第 1080 步选择守家或进攻。这些脚本针对内置地图，全部指令经过正常输入分发。输出中的首次出征、到家、伤害均以 20 Hz 的模拟步表示，0 表示尚未发生。仅用于固定条件下的对照。

双端自动验证会用两个进程操作不同阵营，训练工匠、升级、采矿、行军并比较每步摘要。两端使用相同的步数。

```sh
bazel run //examples/ironwood:simulate -- --duel-host 127.0.0.1:43171 --house gale --ticks 520
bazel run //examples/ironwood:simulate -- --join 127.0.0.1:43171 --house ember --ticks 520
```

## Implementation and tests

- [maps.rs](maps.rs) converts Tiled points to mirrored gameplay objects. [workshop.rs](workshop.rs) owns the draft and preview ECS world. [atlas.rs](atlas.rs) draws the map, markers and route overlay.

- [ironwood.xr](ironwood.xr) contains the camera, illustrated selection portraits, tactical map, HUD and input surface. [lib.rs](lib.rs) projects the simulation into those views and streams scenery cells.
- [battle.rs](battle.rs) resolves the economy, projectiles, spells, raids and victory conditions at 20 Hz. [orders.rs](orders.rs) handles targeting, formation spacing and control groups.
- [frontier.rs](frontier.rs) defines the 60 × 36 terrain, playable limits, three river crossings and eight capturable sites. The camera uses a 15:8 elevation ratio and a default zoom of 0.86. The tactical map covers the full terrain and its frame excludes the top and bottom HUD.
- [terrain.rs](terrain.rs) defines the eight hills. Keep the terrain meshes and the inverse camera projection aligned when changing hill profiles. [wilds.rs](wilds.rs) controls camp pursuit, loot rolls and the persistent hero inventory.
- [director.rs](director.rs) manages red-side income and scout reports. [quartermaster.rs](quartermaster.rs) resolves hero trades. [heroes.rs](heroes.rs) stores per-hero progression. [commands.rs](commands.rs) derives the command card and handles its shortcuts. [doctrine.rs](doctrine.rs) defines the technology tree and unit matchups.
- [Grid](../../crates/xrack-runtime/src/world/grid.rs) shares A* with tile maps and tests elevation along a sight line. Ironwood chooses the cell size, bridge clearance, observer height and canopy policy. [routing.rs](routing.rs) reserves slots on the destination bank and feeds squared travel distances into the runtime's formation assignment.
- [vision.rs](vision.rs) keeps current sight and explored cells separate. [routing.rs](routing.rs) combines grid A* around fixed footprints with short-range steering around mobile units. Crowded passages can still require intermediate orders.
- [link.rs](link.rs) transports local spectator events. The skirmish includes two layouts with mirrored forces and a configurable opponent.

```sh
bazel test --config=fast-ui //examples/ironwood:interaction_test
bazel test --config=fast-ui //examples/ironwood:live_test //examples/ironwood:gpu_test
```

The interaction test compares generated Rust and the interpreter using the same .xr file. GPU checks cover local lighting, a 4K frame and an actual attack order from the tactical map followed by an area spell.

## Art and licensing

[素材来源与许可](CREDITS.md) · [File inventory and SHA-256 digests](assets/SOURCES.json) · [CC0 legal code](assets/licenses/CC0-1.0.txt)

Run `bazel test //examples/ironwood:asset_licenses_test` after reviewing any
new asset, updating its source record and preserving the original terms.

Kay Lousberg released the following packs under CC0 1.0. The original license
files are in [assets/licenses](assets/licenses). The [versioned pack](https://github.com/smallsunsun1/xrack-assets/releases/tag/ironwood-v1)
contains a subset of the linked revisions. Bazel fetches the archive automatically.
Run `bazel run //examples/ironwood:prepare_assets` before opening the standalone
UI in an editor. See the [pack guide](../../tools/example_assets/README.md).

| Source | Files used and changes |
| --- | --- |
| [KayKit Adventurers](https://github.com/KayKit-Game-Assets/KayKit-Character-Pack-Adventures-1.0/tree/672074b73ba276876a19e8816ecdc5241817ab47) | Knight, Barbarian and Mage from Characters/gltf. Unused accessory nodes were disabled. |
| [KayKit Skeletons](https://github.com/KayKit-Game-Assets/KayKit-Character-Pack-Skeletons-1.0/tree/15b62b9bad122f72926c10fb14d622c73819fa54) | Skeleton_Warrior and Skeleton_Mage from Characters/gltf. |
| [KayKit Medieval Hexagon](https://github.com/KayKit-Game-Assets/KayKit-Medieval-Hexagon-Pack-1.0/tree/84fa4e91af6a88989be7c99e0891cede11f2ca38) | Two castles, two towers, barracks, home, blacksmith, two trees, mountain and rock from Assets/gltf. Mesh buffers were packed into GLB files with the shared hexagons_medieval.png atlas. |

Character files retain the skinning, embedded textures and four clips
named Idle, Running_A, Interact and 1H_Melee_Attack_Chop. Unused animation
buffers were stripped. The head, hands, hips and legs were retargeted for
the darker art direction. The castle walls, towers, flags and braziers extend
the buildings with procedural geometry. The two original tree models and
orders.svg remain available for import and caching tests.

The battlefield uses procedural fir and pine meshes, ground cover and relief.
The illustrated command sheet, portrait sheet, engraved iron and road texture
were made for this example with ImageGen. See [art sources and
prompts](ART.md). The new vector trim and the spell effect are original
artwork. Refer to [CREDITS.md](CREDITS.md) for scope and attribution.
