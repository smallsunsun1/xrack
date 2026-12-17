# 用 MLIR 优化手写 WGSL 窗口循环

实验输入是渲染器现有的 [SSAO 柔化函数 soften](../../crates/xrack-renderer-wgpu/src/scene3d/occlusion.wgsl)。它按深度差给邻域采样加权。原始着色器继续负责生成遮蔽值，优化只作用于随后的柔化阶段。可以用[独立方框滤波示例](../examples/window.wgsl)验证导入器对不同函数和局部变量名的处理。

## 接入与回退

使用依赖 `//crates/xrack-renderer-wgpu:xrg_renderer` 的实验应用，加上 `--define=xrg_live=true`。运行前设置

```sh
export XRACK_XRG_AO=predicate
export XRACK_XRG_COMPILE=async
```

`XRACK_XRG_AO` 默认关闭。场景还需要启用环境光遮蔽并设置正的柔化强度。只有实际发生柔化调度时才采样。[渲染器](../../crates/xrack-renderer-wgpu/src/scene3d/occlusion.rs)保留绑定和 Dispatch 次数。固定策略沿用 8×8 工作组。半径 1 和 2 各有一份 MLIR 优化程序，柔化强度是动态 uniform。[Tokio 后台编译](../../crates/xrack-renderer-wgpu/src/scene3d/xrs_compile.rs)与 Bloom 共用编译线程，优先复用已经就绪的变体，否则使用原始着色器。

用 `XRACK_XRG_AO=tune` 在 `predicate` 基础上启用[工作组动态调优](DynamicWindows.md)。支持独立的实时校准和跨进程决策缓存。

## 编译过程

1. [Naga 导入器](../bindings/rust/graph/naga_ir/window.rs)识别一个 Compute 入口的两层有符号整数循环。两个计数器必须独立，范围都是 `-r..=r`，步长为 1。按 Naga 表达式和语句结构匹配。半径提示允许 1 至 3，实际值不符时执行原始循环。
2. [TableGen 定义](../include/xrack/Dialect/XRS/IR/XRS.td)区分捕获值、算术表达式、内存读取、写入及控制流。普通向量、类型转换和数学表达式仍以原始 Naga 表达式为模板，XRS 的 i32 令牌表示它们的 SSA 依赖。导出数据须和原模块一起使用。控制流、归纳变量和选择在 MLIR 内有显式语义。
3. [窗口 Pass](../lib/Dialect/XRS/Transforms/Window.cc)构造 `scf.for` 和 `scf.if`。用 LLVM MLIR 的 `loopUnrollFull` 从内到外展开，保持原始累加顺序。规范化和 CSE 折叠常量及重复计算。
4. 边界优化要求识别 `pixel.xy + (x, y)` 的精确坐标和短路上下界测试。MLIR 检查偏移确为两个归纳变量，取值范围对称，且步长为 1。只在整个窗口都有效并能用有符号整数安全表示时使用快速路径。周边像素、尺寸小于窗口的图像、半径变化仍使用原始逻辑。
5. 条件选择变换只处理可安全提前计算的局部 f32 更新。跳过采样时选择旧值，保留存储缓冲读取和写入的条件保护。程序中的全局写入、受条件保护的缓冲访问、未知表达式不会被这个变换提前执行。
6. [导出器](../lib/Target/Naga/Schedule.cc)和 [TableGen 指令](../include/xrack/Target/Naga/Schedule.td)重建 Naga 作用域。运行时直接使用验证过的 Naga 模块。离线 Writer 可以输出 WGSL 供检查。

| 选项 | 启用的优化 |
|---|---|
| `fixed` | 固定循环上下界，保留循环与单点检查 |
| `unroll` | 再展开两层循环，并折叠常量偏移 |
| `interior` | 增加整窗有效性证明，内部省去逐点边界检查 |
| `predicate` | 再将符合条件的局部累加改写为 `arith.select` |

按 5×5 的例子，展开后单点条件产生 75 个 `scf.if`，边界优化后剩 25 个，条件选择后内部不再有 `scf.if`，原始两个累加器对应 50 个 `arith.select`。这些是快速路径中的 IR 计数。最终 Shader 仍含入口保护和动态回退。

该导入器仅覆盖这里的结构化计算循环。内层函数调用、任意控制流、屏障、纹理采样及原子操作不在当前可导入范围。额外存储读取会阻止相应的条件选择。离线工具遇到不支持的循环会报错。编译后仍可能因 GPU 的浮点收缩与重排产生末位差异。

## 固定工作组实测

Apple M1 Max，Metal。用生产 WGSL 作对照，输入为确定性合成的 AO 值、斜坡深度、深度断层和空洞。稀疏场景额外清空约四分之三的 32×32 区块。尺寸为实际 AO 缓冲尺寸。每一格有 8 个独立进程，每进程预热 14 轮，平衡顺序测 42 轮。七条路径共 14,112 条 GPU 时间戳。表中为各路径中位数，单位为微秒。

| 半径 | 缓冲与覆盖 | 原 WGSL | 写死半径 | fixed | unroll | interior | predicate | 手工专用版 |
|---|---|---:|---:|---:|---:|---:|---:|---:|
| 1 | 960×540 稠密 | 102.54 | 102.46 | 100.94 | 74.67 | 47.88 | 44.25 | 44.21 |
| 1 | 1920×1080 稠密 | 378.42 | 377.96 | 371.29 | 269.17 | 151.27 | 139.08 | 138.12 |
| 1 | 1920×1080 稀疏 | 133.50 | 133.46 | 133.06 | 109.67 | 82.29 | 80.62 | 80.79 |
| 2 | 960×540 稠密 | 232.88 | 232.75 | 226.27 | 166.04 | 119.96 | 85.38 | 89.54 |
| 2 | 1920×1080 稠密 | 892.50 | 892.33 | 866.21 | 632.83 | 419.25 | 284.62 | 300.02 |
| 2 | 1920×1080 稀疏 | 258.06 | 258.42 | 252.69 | 190.21 | 168.17 | 121.08 | 128.52 |

[七路测试](../../crates/xrack-renderer-wgpu/xrs_window_test.rs)包括[独立编写的手工专用版](../../crates/xrack-renderer-wgpu/xrs_window_reference.wgsl)，它同样使用内部快速路径和展开行。写死半径的对照只修改测试输入中的一条声明。对每轮配对计算 `1 - predicate / 原版`，汇总中位数下降 39.60% 至 68.13%。3×3 与手工专用版相差不到 1%，5×5 耗时低 4.64% 至 5.83%。这说明循环变换有实际收益，专门手写也能实现相近效果。测量不含完整 AO 求值、完整帧和窗口呈现。

每种策略先清空输出并回读整个缓冲，与原始实现比较。大图基准的 `fixed` 和 `unroll` 在本机逐位相同。`predicate` 最大绝对误差 2.3842×10⁻⁷，最大 7 ULP。所有路径的深度和头部一致。回归还覆盖小于窗口的图像、非整工作组、半径不匹配和 WGSL 导出回读。断言 AO 绝对误差不超过 10⁻⁶，未宣称跨硬件位级一致。

另用 27 个新进程轮换测试首次建管线，每种 9 次，未清空系统 Metal 缓存。原始 WGSL 的 CPU 中位数 1.004 ms。3×3、5×5 的 `predicate` 分别为 2.890 和 4.140 ms，包含解析、编译、验证和创建管线，不含设备初始化与调度。用额外 CPU 开销除以同轮节省的 GPU 时间再向上取整，估算大图稠密场景分别要复用 8 和 6 次。六组输入范围为 6 到 36 次有效执行。这个估算忽略了 CPU 与 GPU 重叠，以及实际驱动缓存未命中的代价。静态画面若复用已有 AO 结果，不能按呈现帧数计算收益。

## 复测

```sh
export CARGO_BAZEL_ISOLATED=false
bazel test --config=fast-ui --config=xrs-wgsl \
  --test_env=XRACK_XRG_AO=predicate --test_env=XRACK_XRG_COMPILE=async \
  //crates/xrack-renderer-wgpu:xrg_renderer_test \
  //crates/xrack-renderer-wgpu:xrs_pixels_test
bazel build --config=fast-ui --config=xrs-wgsl //mlir/xrg:xrs-shader
bin="$(bazel info --config=fast-ui --config=xrs-wgsl bazel-bin)"
src=crates/xrack-renderer-wgpu/src/scene3d
out="$(mktemp -d)"
"$bin/mlir/xrg/xrs-shader" --kind window --entry soften --radius 2 \
  --strategy predicate -i "$src/screen_depth.wgsl" -i "$src/occlusion.wgsl" \
  --emit after > "$out/soften.mlir"
"$bin/mlir/xrg/xrs-shader" --kind window --entry box_filter --radius 2 \
  --strategy predicate -i mlir/examples/window.wgsl > "$out/box.wgsl"
testbin="$bin/crates/xrack-renderer-wgpu/xrs_pixels_test"
XRACK_WINDOW_DUMP="$out" "$testbin" --nocapture --test-threads=1 xrs_window_test
for n in 1 2 3 4 5 6 7 8; do
  "$testbin" --ignored --nocapture benchmark_window > "$out/run-$n.log"
done
for n in 1 2 3 4 5 6 7 8 9; do
  for offset in 0 1 2; do
    XRACK_WINDOW_RADIUS=$(((n+offset)%3)) "$testbin" --ignored --nocapture window_startup
  done
done
```
