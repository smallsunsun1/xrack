# SceneView3D、GpuWorld 和 XRG 如何配合

> 当前默认路径和新接口见[统一场景](UnifiedScene.md)。下文中旧版本的测量保留当时的配置。

## 三个概念，两个问题

**场景的数据由谁提供？** `SceneView3D` 是应用里放置三维内容的视口。`scene3d` 是渲染器内部处理相机、网格、材质、灯光、阴影和后处理的 Rust 模块。在同一视口中，可以同时绘制由常规场景模型提供的物体，以及由 `GpuWorld` 扩展提供的批次。

**这些工作用什么次序执行？** Render Graph 描述任务、依赖和资源。XRG 是 XRack 的渲染图表示与优化实验，包含 Rust 图描述、参考规划器和 MLIR 的 `xrg` 方言。图编译的输出是执行计划，最终由 wgpu 录制和提交 GPU 命令。未启用 XRG 时，已有的渲染图和提交机制仍然存在。

```text
应用 / 游戏逻辑 / ECS
    └── SceneView3D 视口
         ├── SceneModel、Model3D、Light3D 等常规场景内容
         └── render-extensions 选中的扩展
              └── GpuWorld 注册的批次
                     ↓
        深度、阴影、剔除、颜色绘制、后处理等工作
                     ↓
        默认调度，或为受支持的子图启用 XRG
                     ↓
                wgpu → GPU
```

`GpuWorld` 的准备和绘制嵌在视口执行中。上图按职责分层，具体渲染阶段会交错。`GpuWorld` 可以有自己的子图，XRG 也可用于未注册 `GpuWorld` 的常规视口。GPU 上下文、游戏 ECS 和渲染图分别拥有自己的生命周期。

- [Ironwood 的视口](../../examples/ironwood/ironwood.xr)通过 `for f in root.figures : Model3D` 等声明构建场景。常规路径已使用 GPU 绘制，还可执行原生 GPU 剔除与间接绘制。当前游戏没有调用 `GpuWorld::register_scene`。
- [GpuWorld 登记和提交示例](../../tests/world_gpu_bench.rs)使用 `register_scene` 创建批次，`app.set_extensions` 将名字传给视口，`submit_scene` 提交帧数据。对应的 [SceneExtensionProbe](../../tests/custom_render.xr) 同时绑定了模型和扩展。
- [注册代码](../../crates/xrack-renderer-wgpu/src/scene3d/world/mod.rs)调用内部的 `register_world`。扩展在 `prepare` 准备数据，在 `render_pre_color` 参与颜色绘制，可以选择接入视口原生阴影。宿主需要管理批次、动画、材质映射、虚拟纹理页面和每个独立相机的注册对象。详见 [GpuWorld](../../docs/gpu-world.md)。
- [世界子图](../../crates/xrack-renderer-wgpu/src/scene3d/world/graph.rs)默认采用自己的计划。启用实验后可将同一份工作描述[投影到 XRG](../../crates/xrack-renderer-wgpu/src/scene3d/world/graph/live.rs)。[常规前向视图](ForwardView.md)和下文的实例子图也可单独使用 XRG。原有的[窗口提交图](../../crates/xrack-painter/src/renderer/graph.rs)仍然负责窗口各阶段的提交次序。

游戏默认使用 GPU 渲染。是否使用 `GpuWorld` 还取决于数据组织。它适合能够长期驻留在设备上的大批同类实例。直接把一个完整视口切换成该扩展，需要处理模型身份、动画、拾取回传、透明排序和资源加载的语义。现有 `GameRuntime::render_frame` 可以按资产自动挂载和回收批次，保留稳定的实体到实例映射。任意 `SceneModel` 仍可保留自己的材质和实例流。

## XRG 可见性子图

实验使用 `//crates/xrack-renderer-wgpu:xrg_renderer`，配合 `--define=xrg_live=true`。没有环境开关时沿用原有策略。

| `XRACK_XRG_CULL` | 行为 |
|---|---|
| 未设置或 `off` | 原有 CPU 与原生 GPU 剔除规则 |
| `auto` | 大型兼容刚性实例列表可复用已有间接绘制结果。混合场景在至少 3,072 个合格实例时尝试拆批，单个短于 8 行的范围留在常规路径 |
| `hybrid` | 强制尝试处理满足约束的批次，用来验证和测量小批次。数据、设备或语义条件不满足时继续常规绘制 |

1. [实例规划](../../crates/xrack-renderer-wgpu/src/scene3d/instances/indirect.rs)使用现有的有序几何分组。选出同一局部包围盒、刚性、无自定义程序、普通不透明三角网格的范围。蒙皮、变形、透明、非零实例扩展数据和不完整层掩码保留 CPU 可见性。已具备旧版大型刚性间接绘制条件的场景优先使用原生路径。
2. 短范围至多 32 行，长范围每 512 行切分。[调度器](../bindings/rust/graph/view.rs)把活跃的短、长计算和消费它们的间接绘制声明为 XRG 任务，编译并缓存调度。计算次序可改变，命令索引和实例排列顺序保持不变。
3. [GPU 程序](../../crates/xrack-renderer-wgpu/src/scene3d/instances/visibility.wgsl)复用现有的包围盒与六个齐次裁剪面判定。每组使用 32 个线程，通过可见位掩码和前缀计数稳定压紧。每个批次独占输出区间，部件命令的实例数由 GPU 更新。混合路径仍为阴影、辅助深度或复杂对象保存 CPU 可见性，不能声称消除了整帧 CPU 剔除。
4. **增量更新**分两级。无过滤掩码和额外数据流时，可以通过已有实例绘制计划的弱引用身份复用混合布局，直接绘制的片段仍按当前相机重新生成。描述和命令表按实际内容比较。大型原生刚性路径在实例流身份、相机裁剪矩阵完全相同且当前帧没有竞争视图时，可直接复用压紧结果和间接参数。失败的帧会丢弃记录。第二个视口使用独立的写入资源。
5. [材质状态](../../crates/xrack-renderer-wgpu/src/scene3d/material.rs)只在同一个绘制状态内跳过重复绑定同一个材质组的操作。切换管线时清空记录。相同着色器但不同纹理或参数仍需要各自的绑定。没有对不相邻的材质进行全局重排。
6. 本次只处理视锥。已有的簇级 Hi-Z 遮挡适用于常驻资产，通过 `RenderAsset::occluder` 或底层注册启用。详见 [UE 5.9 对照](UnrealRendering.md)。

## 运行

```sh
export CARGO_BAZEL_ISOLATED=false
bazel build --config=fast-ui --define=xrg_live=true \
  //examples/ironwood:xrg_frame_bench \
  //crates/xrack-renderer-wgpu:xrg_renderer_test
bin="$(bazel info --config=fast-ui --define=xrg_live=true bazel-bin)"
out="$(mktemp -d)"
python3 -B mlir/benchmarks/culling.py --quiet \
  --game "$bin/examples/ironwood/xrg_frame_bench" \
  --tests "$bin/crates/xrack-renderer-wgpu/xrg_renderer_test" \
  --output "$out/runs"
```

[脚本](../benchmarks/culling.py)轮换三种策略的全部六种顺序。`--quiet` 用于具备 `ps` 的 POSIX 主机，定期读取进程名，检测到编译器后重跑同一排列内的三组测试。被排除的原始日志保留在 `overlaps`。该检查不能消除系统热状态、其他 GPU 工作或操作系统调度带来的影响。

Ironwood 采用相同实验二进制和 `XRACK_XRG_VIEW=prepared`，只改变剔除开关。统计范围为游戏与布局更新开始到本帧 GPU 完成，关闭主计时过程的读回和时间戳。各进程预热 16 帧，保留 48 帧。单独的画面检查覆盖第 127 至 142 步。各组对照模拟步、单位、敌方数量、AO 和阴影。间接绘制的实际可见数量由 GPU 写入，不以 CPU 提交的命令数代替。

[密集场景](../../crates/xrack-renderer-wgpu/src/scene3d/instances/indirect/tests.rs)使用 640×360 离屏目标，包含交替可见的实例、镜像绕序和多种网格。每个进程预热 16 次，保留 64 次。单独的固定相机场景只改变环境光，检查可见性重用。它测量视口绘制到 GPU 完成，与包含游戏更新和 HUD 的 Ironwood 端点应分别比较。

## 本机验证

Apple M1 Max，Metal。下表为屏蔽编译负载后的结果，18 组排列完成，监测到编译器的 5 组尝试整组重跑。其他系统任务及测试仍可能影响时序。每列为 6 个进程各自总耗时的中位数，单位为毫秒。括号内按同轮配对统计快于关闭新策略的次数。负值表示变慢。

| 负载 | 关闭 | 自动 | 强制 | 自动节省 | 强制节省 |
|---|---:|---:|---:|---:|---:|
| Ironwood 720p | 1009.49 | 989.30 | 976.63 | 2.00% (3/6) | 3.25% (4/6) |
| Ironwood 4K | 1868.43 | 1831.43 | 1916.17 | 1.98% (4/6) | -2.55% (1/6) |
| 512 实例，移动相机 | 32.77 | 34.04 | 61.15 | -3.86% (1/6) | -86.59% (0/6) |
| 2,048 实例，移动相机 | 33.20 | 32.75 | 56.61 | 1.35% (3/6) | -70.50% (1/6) |
| 8,192 实例，移动相机 | 93.60 | 67.49 | 68.50 | 27.90% (4/6) | 26.81% (4/6) |
| 8,192 实例，只改灯光 | 77.85 | 67.73 | 68.45 | 13.00% (5/6) | 12.08% (5/6) |

- Ironwood 的自动策略没有启用混合剔除。强制模式在第 133 步提交 186 个候选、99 个短范围、1 个长范围和 107 个间接命令。布局命中，3 张表全部复用。第 134 步聚焦后表数据变化，上传 5,716 字节。实际游戏没有观察到重复材质绑定被省略。两种分辨率各 16 个完整画面，自动和强制模式对关闭模式共 64 次对照，RGBA8 哈希逐帧一致。
- 512 和 2,048 个实例时强制拆批均有明显额外开销。这是保留门槛的原因。3,072 来自仓库已有的原生路径门槛，尚未在多个 GPU 上验证它是否最优。
- 8,192 个实例的移动相机用例已经命中原生大型刚性路径，仍需重算可见性。该项有较大波动，只有 4 轮更快，首批受编译干扰的数据中甚至出现反方向变化，不宜把 27.90% 归功于新着色器。
- 固定相机只改灯光时，自动组每个正式帧都复用了间接参数和可见实例，避免重复计算。此场景每帧仍发出 6 次间接绘制，省去 4 次相同材质组的重复绑定。独立测试还检查了相机、变换、间隙、两个视口和额外实例数据。
- 目前结果不足以说明将 Ironwood 整体改写为 GpuWorld 能带来加速。此次比较中三个配置均使用相同的常规视口，测量的是剔除和复用策略。
