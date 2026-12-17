# 一个视口里的模型、ECS 资产和渲染图

游戏只需选择数据来源和相机。`SceneView3D` 提供视口、相机和已有的场景语义。`RenderWorld` 持有 ECS 的渲染投影。设备上的实例流、着色器和批次资源由渲染器维护。XRG 描述任务依赖，使用 MLIR 优化仍需显式启用。

## 游戏接入

- 在 `.xr` 中直接使用 `SceneView3D`、`Model3D` 和现有材质。默认渲染器根据设备和本帧数据选择直接绘制、批量实例化或 GPU 间接绘制。模型由游戏 ECS 提供时，可以像 [Ironwood](../../examples/ironwood/lib.rs) 一样用 [SceneRows](../../crates/xrack-game/src/presentation.rs) 更新绑定。传入同序的完整实体 ID 和行，保留存活对象的行键。重复 ID 和行数不符会在写入前报错。解释器宿主可继续发布值快照。
- 使用 [GameRuntime](../../docs/open-world.md#unified-native-game-runtime) 时，先用 `render.add_mesh(key, mesh)` 或 `render.add_asset(key, asset)` 登记内容。在 ECS 里给实体添加 `Model { prefab: key, transform }` 和可选的 `RenderStyle`。游戏循环调用 `render_frame`，可把原有绘制函数作为最后一个参数。只有一个视口时传 `None`。多个视口时用 `Some("view")` 指定唯一的视口 ID。不同相机需要独立的驻留批次。
- [提取器](../../crates/xrack/src/engine/render.rs)按 ECS 修订号检查变更，成员变化时重新核对资产、实体代次和位置。首个可见实例触发分配，超过容量自动分批，最后一个实例离开后回收。动画时间可独立推进。`render_frame` 在[临时场景快照](../../crates/xrack/src/engine/viewport.rs)上合并挂载名，保留原模型、HUD 和自定义扩展。`GameRuntime::frame` 和手动批次 API 仍可用。
- 两种来源能在同一视口共存。对同一物体只提交一次。普通模型保留原有的材质、拾取、变形和透明路径。常驻资产有自己的几何、材质和剔除限制，当前没有把任意自定义模型重写成常驻批次。

### 资源从哪里来

[RenderAsset](../../crates/xrack/src/engine/native.rs) 提供以下入口。

| 内容 | 输入和约束 |
| --- | --- |
| 静态几何 | `mesh` 支持三角网格和可表示的材质，包括统一透明度。实例要求正的均匀缩放。复杂自定义材质留在原生模型中。 |
| LOD、Meshlet 和 Hi-Z | `lods` 以投影像素半径选择几何，包围球覆盖所有层级。超过 64 个三角形的网格自动分簇。`occluder(true)` 声明适合生成遮挡深度的不透明几何。 |
| 虚拟纹理 | `texture` 接受根页和按需取页函数。可以用 `TileDirectory` 准备数据。未提供纹理时默认使用白色常量页。 |
| GPU 骨骼动画 | `animated` 读取 glTF 蒙皮节点和片段，需要动画半径和单独的纹理来源。`RenderStyle.clip.fps = 1.` 以原始速度播放。显式 ECS 动画时钟优先。 |
| 动态光照 | `lighting` 配置照度体积、层级和跟随策略。`set_lighting` 接受 `SceneLighting`。有跨批次占用需求时使用 `set_light_group`。 |
| GPU 粒子 | `particles` 提供初始粒子和动力学参数。每个不透明资产只在第一个分片维护一份发射器，随该资产驻留。 |

## 默认执行与可选编译

1. [设备场景](../../crates/xrack-renderer-wgpu/src/scene3d/render_world.rs)持有实例缓冲和有界的视图计划缓存。正常前向视图和[驻留子图](../../crates/xrack-renderer-wgpu/src/scene3d/world/graph.rs)使用相同的 Rust `PassGraph` 依赖排序器。常驻子图的完成点在前向图里表示为 `world.pre_color`。窗口级提交保持原有边界。
2. 视图根据脏标记省略已缓存的 AO 生产阶段，根据设备能力和采样成本决定先生成 AO 还是阴影。17 至 32 盏灯的通用图集可以做固定 PCF 特化。单个方向光投影通过实际图集检查后，适用范围可扩展至 128 盏灯。两者都使用 [Naga IR](../../crates/xrack-renderer-wgpu/src/scene3d/render_world/receiver.rs) 特化接收端。覆盖绘制的自定义扩展、捕获和不兼容材质受到各自的限制。
3. [混合实例剔除](MixedVisibility.md)保留原有绘制顺序，只压紧符合条件的范围。默认自动模式要求足够的实例数据和计算能力，小场景可直接走原有批处理。`XRACK_XRG_CULL=off` 可关闭混合剔除，`XRACK_XRG_VIEW=off` 可关闭前向图优化。
4. 仅在链接 `xrg_renderer`、使用 `--define=xrg_live=true` 且启用 `XRACK_XRG_VIEW=mlir` 时，才为这个模式调用 [XRG 编译器](../bindings/rust/graph/view.rs)。兼容已有的实验模式。运行时会核对前向图顺序、任务数、接收端特化和可见性派发顺序。编译失败或结果不一致时沿用 Rust 计划。`XRACK_XRG_DUMP=1` 可查看实际选中的计划。两条链路共享 GPU 执行代码。

### 跨阶段光照与间接绘制

- `SceneGpu` 同时持有原生实例流、网格、灯光、遮挡、阴影和规划器。`Receiver` 统一表达采样次数、光源作用域和投影布局，实际绑定、管线缓存键和预热使用相同的值。
- [DrawTable](../../crates/xrack-renderer-wgpu/src/scene3d/render_world/draws.rs) 集中描述间接命令的字节地址。常规模型的剔除和混合剔除统一使用 20 字节命令。驻留实例、Meshlet 和阴影投射体也使用该表计算各自的首地址和步幅，并共用最终的间接绘制调用。原有着色器的存储布局保持不变。
- [灯光上传](../../crates/xrack-renderer-wgpu/src/scene3d/lighting.rs)与[表面、体积雾共用的光照读取](../../crates/xrack-renderer-wgpu/src/scene3d/light_eval.wgsl)使用同一份 3840 字节掩码。17 到 32 盏灯使用 20 × 3 × 16 个单字格子，33 到 128 盏灯使用 10 × 3 × 8 个四字格子。格子只决定候选集合，逐灯衰减和累加顺序保持不变。
- [MLIR 跨阶段特化](../lib/Dialect/XRG/Transforms/SpecializeReceiver.cc)沿前向渲染的真实生产者检查依赖。一个方向光投影候选和一个灯光掩码共同供给同一接收端，且各自只有一个使用者时，可导出 `xrg.single_shadow`。多个使用者或外部输出会阻止专用布局假设。Rust 接口重新验证该结论。分配图集后还要检查实际投影参数、图层、尺寸和槽位。子矩形、打包深度、点光源阴影和级联保留通用路径。
- [Naga IR 降低](../../crates/xrack-renderer-wgpu/src/scene3d/render_world/receiver.rs)直接生成比较采样，复用原坐标函数、偏置、偏移表和运算次序。单投影变体运行时识别多字掩码，动态灯光数量跨过 32 时无需切换为普通阴影材质。阴影图本身仍会生成，优化针对采样方的通用分支。

## Ironwood 三组复测

先在改动前用相同配置构建 `//examples/ironwood:frame_bench`，将可执行文件复制到 `$BASELINE`。然后在更新后的仓库执行以下命令，`$OUT` 是尚不存在的报告目录。

```sh
export CARGO_BAZEL_ISOLATED=false
bazel build --config=fast-ui //examples/ironwood:frame_bench
bin=$(bazel info bazel-bin)
tmp=$(mktemp -d)
cp "$bin/examples/ironwood/frame_bench" "$tmp/native"
bazel build --config=fast-ui --define=xrg_live=true //examples/ironwood:xrg_frame_bench
cp "$(bazel info bazel-bin)/examples/ironwood/xrg_frame_bench" "$tmp/mlir"
python3 -B mlir/benchmarks/ironwood.py --plain "$BASELINE" --native "$tmp/native" \
  --experimental "$tmp/mlir" --output "$OUT" --quiet --require-receiver \
  --check 16 --frames 48 --database "$OUT/frames.sqlite3"
```

三种模式按六种排列运行。每个进程跳过 110 个模拟步，再预热 16 帧，统计 48 帧。每帧从处理输入前开始，包含模拟、布局、命令录制、提交和等待 GPU 完成，离屏执行，不含显示器合成或垂直同步。独立进程核对 127 至 142 步的 RGBA 字节和执行计划。脚本检查每帧单位数、敌人数、绘制、实例、AO 和阴影工作量。`--quiet` 遇到并发编译或重度搜索时丢弃整组并重测。

`summary.csv` 中 `saving` 比较各组 48 帧总耗时的中位数，`p50_ms` 与 `p95_ms` 来自预热后的全部单帧。`first_ms` 单独报告第一个绘制帧。该回放覆盖普通视口和 ECS 行更新。常驻批次的 GPU 动画、虚拟纹理、粒子、照明和遮挡由 [engine_test](../../tests/engine_test.rs) 等专项用例验证。

### 2026-12-17 首轮统一入口的历史回放

Apple M1 Max、Metal、`--config=fast-ui`。共计 1,728 个正式帧。预热后每个配置和分辨率各 288 帧。两种分辨率各有 16 个抽查帧，三组的 RGBA 逐字节相同。12 个有效的三组对照均通过负载检查，另有 3 组因后台任务重测。

| 分辨率 | 配置 | 48 帧总耗时中位数 | 单帧 P50 | 单帧 P95 | 第 134 步中位数 |
| --- | --- | ---: | ---: | ---: | ---: |
| 720p | 改动前 | 1024.69 ms | 19.94 ms | 30.26 ms | 48.65 ms |
| 720p | 默认 Rust | 946.38 ms | 19.25 ms | 28.94 ms | 36.16 ms |
| 720p | 可选 MLIR | 960.24 ms | 19.14 ms | 27.97 ms | 35.24 ms |
| 4K | 改动前 | 2254.94 ms | 46.08 ms | 55.14 ms | 74.78 ms |
| 4K | 默认 Rust | 1828.90 ms | 36.98 ms | 45.57 ms | 51.79 ms |
| 4K | 可选 MLIR | 1823.08 ms | 37.14 ms | 46.69 ms | 52.08 ms |

默认路径相对改动前在两个分辨率都赢了六轮，48 帧总耗时中位数分别降低 7.64% 和 18.89%。新旧差异包含视图规划、接收端特化、缓存复用和模型增量更新，无法从这三组实验分别推断每项收益。4K 的 GPU 完成等待中位数从 32.27 ms 降到 24.03 ms。等待同时受 CPU 录制与排队影响，不能将它直接当成 GPU 着色时间。

两条新路径均选择六个任务、先执行 AO、使用 16 次阴影采样的接收端。相对新版 Rust，MLIR 在 720p 的总耗时中位数增加 1.46%，4K 减少 0.32%，两个分辨率的 P95 变化方向也不同。本场景没有表现出稳定的 MLIR 额外收益。首绘受着色器和驱动缓存状态影响，实验没有清空驱动缓存。数据仅代表本机的离屏回放。

### 4K 队列吞吐复测

保留改动前的快速构建 `$BASELINE` 和上文生成的 `$tmp/native`。正式构建省略 `--config=fast-ui`。该配置会将生成 UI 的优化等级设为 0。两个正式版本只更换渲染器目标，普通渲染器的链接依赖仍不含 XRG 编译器。

```sh
bazel build --define=xrg_live=true //examples/ironwood:frame_bench //examples/ironwood:xrg_frame_bench
bin=$(bazel info bazel-bin)
cp "$bin/examples/ironwood/frame_bench" "$tmp/prod"
cp "$bin/examples/ironwood/xrg_frame_bench" "$tmp/optprod"
python3 -B mlir/benchmarks/ironwood_queue.py --reference "$BASELINE" --fast "$tmp/native" \
  --native "$tmp/prod" --experimental "$tmp/optprod" --output "$OUT/queue" \
  --quiet --check 16 --frames 144
```

[帧回放](../../examples/ironwood/frame_bench.rs)的 `--queue-depth 2` 或 `--queue-depth 3` 使用 [OffscreenQueue::submit_with_layout](../../crates/xrack-renderer-wgpu/src/frame/offscreen.rs)，沿用游戏已有布局，每个在途帧都有独立的目标和提交完成标记。先排空预热队列，计时覆盖第 127 到 270 步，包括最后一次排空。画面验证在独立进程进行。`--queue-depth 0` 保留原有的串行计时方法。

[队列实验](../benchmarks/ironwood_queue.py)先比较 127–142 和 205–220 步的 RGBA8 哈希，再以平衡顺序运行四种排队配置及独立串行对照。每轮 144 帧。每步仍推进 50 ms 模拟时间，回放按设备处理速度提交。吞吐量可用于判断设备是否有持续渲染能力。它不能证明窗口实际以该速率呈现，也不能保证每一帧的输入延迟低于 16.67 ms。

### 2026-12-17 跨阶段优化后的实测

同一台 Apple M1 Max，使用 Metal、相同画质、采样数、4K 输出和游戏回放。以下数据来自三个独立实验。

**上一版的开关对照**使用上一版保留的快速构建二进制。每种配置六轮，每轮 48 帧。关闭前向规划和行增量更新时，总耗时中位数为 2295.24 ms。仅调整 AO 和阴影顺序为 2292.11 ms。仅开启接收端特化为 1931.18 ms，节省 15.86%。两项一起启用为 1943.60 ms。打开预热、复用和全局光源简化后为 1839.74 ms，英雄镜头切换从 66.23 ms 降至 51.66 ms。再开启行增量更新为 1848.84 ms。行增量更新对行身份的正确性有明确价值，这段回放没有证明它单独降低了耗时。各项收益不能相加。

**本次逐帧完成时间**在同一快速构建配置下重新测量改动前后。每项六轮，每轮 48 帧。该实验与首轮历史回放分开统计。

| 分辨率 | 上一版默认 | 本版默认 Rust | 本版 MLIR | 默认路径总耗时降幅 |
| --- | ---: | ---: | ---: | ---: |
| 720p | 856.44 ms | 791.44 ms | 801.49 ms | 7.59% |
| 4K | 1755.65 ms | 1290.89 ms | 1284.15 ms | 26.47% |

4K 默认路径六轮均比上一版快。等待 GPU 完成的中位数从 23.57 ms 降到 14.02 ms。整帧 P95 从 42.86 ms 降到 33.63 ms。可选 MLIR 相对本版默认路径在 4K 快 0.52%，720p 慢 1.27%。两条路径共用最终的 Naga 特化和绘制代码。

**本次 4K 连续回放**的每种配置各跑四轮，每轮 144 帧。正式版串行等待每帧完成，单帧中位数 23.03 ms，P95 为 28.43 ms。正式版允许两个在途帧时测得 61.85 FPS，四轮范围为 61.81 至 61.90 FPS。三个在途帧时默认版 61.62 FPS，MLIR 版 61.63 FPS。两段各 16 帧的独立画面检查包含第 134 步的镜头切换和第 210 步首次出现的第 33 盏灯，六种配置的每帧哈希均与对照一致。

用正式版的 `--uhd --skip 110 --warmup 16 --queue-depth 2` 分别追加三轮 `--frames 288` 和 `--frames 600`。前 288 帧均有敌方单位并逐帧计算 AO，吞吐中位数为 62.54 FPS。600 帧实验为 68.89 FPS，其后 300 帧每帧只剩 15 次绘制，不能用此值估算交战场景。基准没有改动实际窗口的排队策略。
