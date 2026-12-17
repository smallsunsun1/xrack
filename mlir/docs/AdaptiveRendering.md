# XRG 与 XRS 的运行时选择

实验渲染器支持 [SSAO 工作组动态调优](DynamicWindows.md)与 Bloom 路径选择。Bloom 把金字塔前两级作为选择单元。三条路径分别是原有片元绘制、两次 Compute 调度和使用工作组共享内存的一次融合调度。普通渲染器不链接这段逻辑。

## 开关

构建 `//crates/xrack-renderer-wgpu:xrg_renderer` 的应用时指定 `--define=xrg_live=true`，启动前设置环境变量。所有开关默认关闭。

| 环境变量 | 行为 |
| --- | --- |
| `XRACK_XRG_VIEW=prepared`、`tune`、`auto` | 打开预热与跨阶段复用，选择[固定策略、整帧校准或按设备恢复](FrameProfile.md) |
| `XRACK_XRG_FRAME_BUDGET` | 可选的多视口、UI 图层与临时纹理总软预算，单位为字节 |
| `XRACK_XRG_CULL=auto` 或 `hybrid` | 对常规视口按工作量选择[混合实例与间接绘制](MixedVisibility.md)，或强制尝试支持的批次 |
| `XRACK_XRG_VIEW=joint` | 联合规划[前向视图](ForwardView.md)，按跨设备成本模型调度独立分支，特化阴影与灯光采样 |
| `XRACK_XRG_EFFECTS=tune` 或 `auto` | 为[邻域特效](Neighborhood.md)在线选择融合深度或只使用静态初选 |
| `XRACK_XRG_EFFECTS=raster` 或 `tile` | 尝试整组片元重算或协作式 Compute，供对照测量 |
| `XRACK_XRG_EFFECT_BUDGET` | 可选的特效图临时纹理软预算，单位为字节 |
| `XRACK_XRG_EFFECTS=fuse` | 增加[跨 Shader 融合](EffectFusion.md)，对受支持的逐像素特效省去中间写回 |
| `XRACK_XRG_EFFECTS=mlir` 或 `rust` | 为帧内颜色特效启用[图像依赖和纹理生命周期规划](ImageGraph.md) |
| `XRACK_XRG_AO=tune` | 为 SSAO 柔化选择 8×8、16×4 或 32×4 工作组 |
| `XRACK_XRG_BLOOM=auto` | 只用静态成本估算，不申请额外查询 |
| `XRACK_XRG_BLOOM=profile` | 以同一估算为初值，用在线 GPU 时间戳调整 |
| `XRACK_XRG_BLOOM=tune` | 融合路径胜出后，再复核工作组尺寸 |
| `XRACK_XRG_PROFILE_CACHE` | 可选的缓存目录，供 profile 与 tune 持久化测量结果 |
| `XRACK_XRG_BLOOM=split` 或 `tile` | 强制选用对应的可行方案，便于复测 |
| `XRACK_XRG_TRACE=1` | 输出采样编号、工作负载、初选、执行路径、时间和最终决定 |
| `XRACK_XRG_MATERIAL=mlir` | 用 XRS 构造 Fresnel 和 GGX 标量计算，独立于 Bloom 开关 |
| `XRACK_XRG_COMPILE=async` | 将自定义特效、Bloom 前缀与 SSAO 柔化的编译工作放到[后台编译](Workgroup.md#可选的后台编译) |
| `XRACK_XRG_MATERIAL=import` | 从现有 WGSL 导入支持的标量函数到 XRS |
| `XRACK_XRG_GRADE` 和 `XRACK_XRG_FUNCTIONS` | 后处理的[手写调色库与可选函数列表](Authoring.md) |
| `XRACK_XRG_POST=mlir` | 使用[逐像素融合](RenderGraph.md#xrs-逐像素算子融合)的色调映射与输出编码 |

不支持 GPU 时间戳时，`profile` 和 `tune` 直接沿用静态方案。Bloom 的尺寸、格式、设备能力或调度不满足[分块前提](TileFusion.md)时，继续使用原来的片元绘制。相邻路径可能有半精度末位差异，要求输出固定时应固定路径。

## 图和着色器共享决策

[图计划](../bindings/rust/graph/bloom.rs)把提取、各级缩小和重建显式建成 SSA 依赖。重建合并需要读取目标的旧内容，覆盖写不需要。XRG 根据输出根调度后，[识别连续的滤波链](Workgroup.md#从-render-graph-选择融合范围)并检查中间结果是否仍有外部使用者。结果传给 [XRS 滤波器](../bindings/rust/graph/tiles.rs)，决定是否生成首层写回。后续混合与覆盖也按这张计划执行。分阶段路径仍要写首层，供第二阶段读取。

[分块 Pass](../lib/Dialect/XRS/Transforms/TileFilters.cc)在 CSE 后统计两个阶段各自的采样点，输出 `xrs.taps`、工作组大小和每组共享内存字节数。成本估算器按向上取整的工作组数计算包含边缘的第一级总工作量，同时计入第二级采样和首层写回。权重基于 [M1 Max 对照实验](TileFusion.md)设置，是比较不同方案的初值，不能当作实测纳秒。估算不再按显卡名称或指定的分辨率选择。

## Bloom 的运行时反馈

[选择器](../bindings/rust/graph/adaptive.rs)为每个设备内的 Bloom 实例维护最多 16 个工作负载，最近使用的条目优先保留。键包括输入尺寸、高质量开关、首层写回和逐通道提取模式。亮度等连续参数保持为 uniform，变动时不会产生新的着色器。默认只保存在当前进程内。设置缓存目录后可以[跨进程复用](Workgroup.md#工作组搜索与跨进程缓存)。

1. 每条路径预热一次，接着使用三种方案的六种排列收集六轮配对样本。每次实际渲染只执行一个方案，不在同一帧重复绘制当前任务。等待数据期间继续使用当前方案。
2. 候选方案的中位耗时须比当前方案低超过 5%，且至少赢得六轮中的四轮，才会进入复核。随后只比较这两个方案，另取四轮新样本，交替采用 AB 和 BA 顺序。候选须再赢至少三轮并保持超过 5% 的中位耗时优势，才会切换。首轮观察可能受缓存、频率变化或其他任务影响，所以复核不复用初选样本。
3. 进入稳定期后，每约 60 次可采样调用检查当前方案。连续两次比基准慢超过 25% 就重新比较。即使没有明显变慢，约 600 次调用后也会重新检查其他方案。
4. [计时器](../../crates/xrack-renderer-wgpu/src/frame/viewport_gpu_timing/profile.rs)从首个 Pass 开始计至最后一个 Pass 结束。相邻 Pass 在 GPU 上可能重叠，因此分别验证每一对起止时间。不比较 CPU 提交耗时。视口统计开启时读取同一批时间戳，其他情况下使用最多三个异步回读槽。GPU 忙时跳过采样，渲染代码不额外提交命令，也不等待 GPU 完成。
5. 迟到或已淘汰的采样编号会被忽略。读回在 120 次轮询后仍未就绪时丢弃该槽的旧缓冲。区间为零、失败或超过一秒都按无效样本处理。连续三次无效后暂停采样 60 次调用。

[设备缓存](../../crates/xrack-renderer-wgpu/src/scene3d/bloom/tiles.rs)分别保存 XRG 调度、XRS 程序、Compute 管线和纹理绑定。首次探索某个方案仍可能需要驱动建管线。测量排除建管线的 CPU 时间，追求首次绘制延迟时可以先用静态方案。

## PBR 计算

[材质图](../bindings/rust/graph/material.rs)通过 TableGen 生成的参数、FP32 位常量、加减乘除、最大值和平方根操作构造两个函数，运行标准 CSE。[Naga 链接器](../bindings/rust/graph/naga_ir.rs)检查函数签名，拒绝越界参数和非有限常量。[网格管线](../../crates/xrack-renderer-wgpu/src/scene3d/pipeline.rs)在标准与紧凑网格着色器中链接这两个函数。其余材质采样、光照循环和特效仍由原 WGSL 负责。

## 复测

```sh
export CARGO_BAZEL_ISOLATED=false
bazel test --config=fast-ui --define=xrg_live=true --test_output=errors \
  --test_env=XRACK_XRG_BLOOM=profile --test_env=XRACK_XRG_MATERIAL=mlir \
  //mlir/xrg:plan_test //mlir/xrg:builder_types_test \
  //crates/xrack-renderer-wgpu:xrg_renderer_test \
  //crates/xrack-renderer-wgpu:xrs_pixels_test

bazel build --config=fast-ui --define=xrg_live=true \
  //crates/xrack-renderer-wgpu:xrg_renderer_test //crates/xrack-renderer-wgpu:xrs_pixels_test
bin="$(bazel info --config=fast-ui bazel-bin)/crates/xrack-renderer-wgpu"
XRACK_XRG_TRACE=1 XRACK_XRG_PROFILE_BENCH=1 "$bin/xrg_renderer_test" \
  --nocapture --test-threads=1 adaptive_bloom
"$bin/xrs_pixels_test" --nocapture material_fp32_matches_scene_library
```

扩展对照覆盖五组输入，每组校准后先检查四次稳定调用，再交替执行 12 轮静态和在线方案。`holdout` 行依次记录宽、高、高质量开关、轮次、静态路径、在线路径和两者的 GPU 纳秒。独立对照只在基准测试内运行。材质测试使用 65,536 组输入，设置 `XRACK_MATERIAL_DUMP` 为已有目录可保存优化前后的 MLIR 和 Naga 函数。

## Metal 校准和独立复测

2026-12-16 在 Apple M1 Max 上用 5 个新进程，各自运行 5 组离屏 HDR 输入。来自真实 Bloom 金字塔调用的计时只覆盖高亮提取和首次降采样。每次决策后额外采集 12 对独立样本，共 300 对。以下变化是同轮在线耗时除以静态耗时再减一的中位数。负数表示在线方案更快。

| 输入 | 静态路径 | 完成切换 | 全部 60 对 | 只看切换后的样本 |
| --- | --- | ---: | ---: | ---: |
| 256 × 128 普通 | Split | 5/5 改为 Tile | −27.44% | −27.44% |
| 1920 × 1080 普通 | Split | 0/5 | −0.78% | 无 |
| 1920 × 1080 高质量 | Tile | 3/5 改为 Split | −2.96% | −3.40% |
| 3840 × 2160 普通 | Raster | 4/5 改为 Split | −1.99% | −2.08% |
| 3840 × 2160 高质量 | Raster | 0/5 | +0.13% | 无 |

25 次校准里，13 次进入二次复核，12 次切换，1 次保留原方案。12 组切换各自的独立复测中位数均下降，但其中的 144 对单次样本只有 119 对变快。5% 是做决定时的门槛，不能保证未来提升幅度。相同路径的两轮测量也有抖动。测试期间机器有其他构建负载，结果体现当时的设备状态，不能直接推算其他平台或完整游戏帧收益。

测试每三次提交显式等待一次模拟多帧在途，首次决定通常出现在从 0 开始的第 56 或 80 次调用。实际需要的时间取决于异步反馈延迟。以上复测未扣除初期探索和创建 GPU 管线的开销，短场景需单独评估。材质对照中，Fresnel 与 GGX 各 65,536 组 FP32 结果与原函数逐位一致。没有据此推断完整材质管线的性能。
