# XRG 多 Pass 图像规划

实验渲染器可以把 Scene3D 的一条帧内颜色特效链交给 XRG，联合处理图像依赖、重复计算、绘制顺序和临时纹理。只启用图规划时，每个保留的节点仍单独绘制。可额外启用[跨 Shader 融合](EffectFusion.md)，进一步消除符合条件的中间纹理。

## 开关

使用依赖 `//crates/xrack-renderer-wgpu:xrg_renderer` 的目标，加上 `--define=xrg_live=true` 构建。以下开关互相独立，默认关闭。

| 设置 | 行为 |
|---|---|
| `XRACK_XRG_EFFECTS=mlir` | 通过 TableGen 构造图像操作，执行图优化，核对计划后执行 |
| `XRACK_XRG_EFFECTS=fuse` | 在图像去重后、纹理分配前尝试融合连续逐像素特效 |
| `XRACK_XRG_EFFECTS=rust` | 使用独立 Rust 参考规划器，复用相同的绘制和纹理分配逻辑 |
| `XRACK_XRG_COMPILE=async` | 在 Tokio 后台计算缺失的计划，首次等待期间沿用原有绘制顺序 |
| `XRACK_XRG_DUMP=1` | 输出新计划的图、调度、纹理槽和规划耗时 |

常规 Rust 渲染器不依赖 XRG。两种实验规划器都在实时实验目标中启用，可以直接对照。

## 从特效声明到原生管线

[特效链路由](../../crates/xrack-runtime/src/scene3d/effect.rs)已经把名称解析为具体的生产者。未指定输入时读取声明中的上一个结果，未解析的主输入回到原图。同名输出会有不同的版本 ID。优化后仍通过原始版本号查找输入。

[渲染器适配层](../../crates/xrack-renderer-wgpu/src/scene3d/custom_effect/graph.rs)把这些信息转换为 [RenderGraph::plan_images](../bindings/rust/graph/images.rs) 的输入。每个 `Op::Raster` 对应一个不可变图像版本。输入顺序与重复操作数均保留。主输入来源、Shader 源码、强度、参数的浮点位模式、缓冲有无与采样状态通过完整相等比较划分组别。尺寸和设备实际支持的格式形成另一组等价类。这里的纹理都是单采样、单 mip、同一使用标志的二维附件。

```rust
use xrg_plans::graph::{Backend, Op, RenderGraph, images::ImageDesc};

let mut graph = RenderGraph::default();
let a = graph.add("left", Op::Raster, &[])?;
let b = graph.add("right", Op::Raster, &[])?;
let out = graph.add("join", Op::Raster, &[a, b])?;
graph.output(out)?;
let filter = ImageDesc { kernel: 1, storage: 1 };
let join = ImageDesc { kernel: 2, storage: 1 };
let (plan, timing) = graph.plan_images(&[filter, filter, join], Backend::Mlir, true)?;
assert_eq!(plan.bindings[0], plan.bindings[1]);
assert_eq!(plan.tasks, 2);
assert_eq!(plan.slots, 2);
```

图级 API 要求调用者保证相同非零 kernel、相同 storage 和相同有序输入能产生等价的纯结果。外部输入和采样状态的差异必须反映在 kernel 中。kernel 为 0 禁止合并，仍需声明相应的输出根。storage 为 0 表示由调用方提供的写入目标，强制保留且不参与槽复用。其他用途不同的资源必须使用不同的 storage。带可变别名的访问不适合这个接口。

## 规划 Pass

[Images.cc](../lib/Dialect/XRG/Transforms/Images.cc) 实现变换，[RenderPipelines.cc](../lib/Pass/RenderPipelines.cc) 负责组合。

1. `xrg-fold-images` 从末尾反向删除没有消费者的私有结果，再按执行方向合并等价绘制。后续节点立即获得规范化的生产者，因此整个相同分支都可以合并。`xrg.producers` 按原始 ID 给出实际生产者，−1 表示无用结果。
2. `xrg-fuse-images` 只对已证明逐像素访问的阶段生效。组内的前驱通过 `xrg.previous` 记录，只有末层需要目标纹理。普通规划模式不标记可融合阶段。
3. `xrg-schedule-images` 比较声明顺序和按依赖后序遍历的顺序。只有所有纹理规格的峰值都不增加、且至少一种规格减少时才重排。有外部写入或不允许共享的节点时保留顺序。当前比较两个候选，没有穷举所有拓扑序。
4. `xrg-assign-images` 按最终执行顺序计算最后一次读取。同一个 Pass 内输入和输出不能复用同一张纹理。只有消费者执行结束后，槽才可供后面的同规格结果使用。导出的结果保留至图结束。`xrg.last` 使用从零开始的执行位置，导出值使用原图节点数。`xrg.slot` 是可复用的物理纹理编号。

[C ABI](../include/xrack-c/Render.h) 返回生产者、执行位置、最后读取位置与物理槽。Rust 独立计算可达性、等价关系和槽计划，比较一致后才交给 wgpu。验证时间计入 MLIR 规划时间。

## 缓存与回退

每个 Effects 实例最多保留 16 份计划。键包含有序依赖与等价分组。一起变化的相同参数、保持相同分组的尺寸变化可以复用计划。只改变一条分支导致等价关系变化时，重新选择或生成计划。每次执行仍用当前 Shader、实际参数和尺寸。

[真实执行入口](../../crates/xrack-renderer-wgpu/src/scene3d/custom_effect.rs)优先从原有附件池取纹理。当前输入纹理、绘制目标和保留画面仍在使用的纹理不参与复用。与输出规格匹配的外部捕获目标始终直接写入，不会进入临时池。启动绘制前检查所有实际需要的设备管线，失败时保留原有的上一结果和无效特效处理逻辑。

首批支持帧内颜色特效、原图、上一结果、命名输入和当帧附加缓冲。历史帧、时钟、相机、深度、表面数据、自定义顶点、外部纹理和命名 uniform 等情况保留原路径。跨 Shader 融合仅适用于受支持的帧内逐像素子集。没有跨帧别名分配。

## 实测结果

Apple M1 Max、Metal、离屏 RGBA16Float。测试使用确定性纹理和手写特效，调用实际 Effects::render。四条路径每组各预热 8 轮，平衡轮换 24 轮，8 个进程。每格 192 次测量，共 4,608 条视口 GPU 计时。统计 GPU 各 Pass 时间之和，未计完整帧和窗口呈现。

| 输入 | 原顺序 µs | Rust 规划 µs | MLIR 规划 µs | 手工整理 µs | MLIR 配对降幅 |
|---|---:|---:|---:|---:|---:|
| 重复分支 960×540 | 443.81 | 355.75 | 355.29 | 354.13 | 20.22% |
| 重复分支 1920×1080 | 826.02 | 612.02 | 610.71 | 615.67 | 26.00% |
| 合并树 960×540 | 716.19 | 710.33 | 709.92 | 712.25 | 0.45% |
| 合并树 1920×1080 | 3119.87 | 2972.98 | 2904.71 | 2909.54 | 6.26% |
| 已整理链 960×540 | 352.67 | 355.33 | 352.94 | 355.94 | −0.41% |
| 已整理链 1920×1080 | 608.94 | 608.58 | 610.90 | 607.85 | 0.43% |

耗时为中位数。配对降幅按同一轮的 `1 − MLIR 耗时 / 原顺序耗时` 取中位数。1080p 重复分支去掉一个无用绘制、合并两个等价绘制，8 次降至 5 次，8 个进程均改善。首帧附件由 4 张降为 3 张，逻辑分配量从 41,472,000 降到 37,324,800 字节。一个分支参数不同时恢复到 7 次绘制。

合并树的 15 次绘制全部保留。1080p 下从 9 张降到 5 张，逻辑分配量从 149,299,200 降到 82,944,000 字节，节省约 63.28 MiB。8 个进程内的配对降幅中位数分布在 −4.82% 至 10.53%，不保证重排总能加速。字节数按纹理描述符计算，未测驱动分配粒度和系统显存驻留量。

1080p 已整理链的 CPU 录制中位数从 67.73 增至 70.96 µs。重复分支的隔离规划耗时为 Rust 约 1.83 µs、MLIR 约 10.92 µs，合并树为 3.35 和 23.31 µs。这部分计时包含构图和计划验证，不含 Shader 编译和设备管线创建。四路均在计时前回读并比较输出的所有 RGBA 浮点分量。两份规划器执行等价计划，性能改善主要来自减少工作量和缩短纹理生命周期。

## 复测

```sh
export CARGO_BAZEL_ISOLATED=false
bazel test --config=fast-ui --define=xrg_live=true --test_output=errors \
  --test_env=XRACK_XRG_EFFECTS=mlir //mlir/xrg:plan_test \
  //crates/xrack-renderer-wgpu:xrg_renderer_test
bin="$(bazel info --config=fast-ui --define=xrg_live=true bazel-bin)/crates/xrack-renderer-wgpu/xrg_renderer_test"
out="$(mktemp -d)"
XRACK_XRG_DUMP=1 "$bin" --nocapture --test-threads=1 custom_effect::graph > "$out/check.log" 2>&1
for n in 0 1 2 3 4 5 6 7; do
  XRACK_EFFECT_ROUND="$n" "$bin" --ignored --nocapture benchmark_effect_graph > "$out/run-$n.log"
done
```

[回归和基准代码](../../crates/xrack-renderer-wgpu/src/scene3d/custom_effect/graph/tests.rs)还覆盖非规则宽高、运行时参数改变、无效 Shader、异步生成计划、外部目标以及上次输出再次作为原图输入。
