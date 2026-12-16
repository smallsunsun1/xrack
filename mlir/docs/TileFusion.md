# XRS 二维滤波与工作组分块

[逐像素融合](RenderGraph.md#xrs-逐像素算子融合)消除相同坐标的中间读写。邻域滤波需要读取相邻像素，跨分辨率还需要映射采样中心。XRS 的分块路径让一组线程先计算覆盖整个邻域的第一级图像，在工作组内同步，再从共享内存读取第二级需要的值。原始渲染器不依赖这个实验。

[工作组编译与调优](Workgroup.md)介绍标准 MLIR 操作、最多七阶段的融合、自动搜索与跨进程缓存。

## 从 Rust 到 Naga IR

[tiles.rs](../bindings/rust/graph/tiles.rs) 借助 [XRS.td](../include/xrack/Dialect/XRS/IR/XRS.td) 生成的 Rust Builder 描述相邻滤波器。可以组合高亮提取、逐像素高亮、普通或高质量降采样、横向或纵向五点二项式模糊。BlurX 和 BlurY 是独立的验证用例，现有镜头光晕效果仍采用原来的滤波权重。

```rust
use xrg_plans::graph::{naga_ir, tiles::{Chain, Filter}};

let chain = Chain { first: Filter::Extract, second: Filter::ReduceHigh, keep: true };
// library 是已解析的 Bloom 宿主模块。
let program = naga_ir::tiles(chain, 128, 16_384, &library, true)?;
assert_eq!(chain.extents([1920, 1080]), Some([[960, 540], [480, 270]]));
assert_eq!(program.group, [16, 8]);
assert_eq!(program.shared_bytes, 9_792);
assert_eq!(program.dispatch([480, 270]), [30, 34]);
```

1. `xrs.image_in` 携带线程数和共享内存上限。`xrs.tap` 指定四分之一纹素为单位的有符号偏移。`xrs.gain` 的权重是整数除以 256。`xrs.filter` 结束一个阶段并给出步长和写回要求。场景高亮提取在每个样本上执行，再求和，保留原有非线性顺序。
2. [管线](../lib/Pass/RenderPipelines.cc)先运行标准 CSE。[TileFilters](../lib/Dialect/XRS/Transforms/TileFilters.cc) 检查阶段间依赖，拒绝跳过纹理精度转换的直接引用。[坐标计算](../include/xrack/Dialect/XRS/IR/Indexing.h)将输出纹素 `q` 映射到 `stride * q + (stride - 1) / 2 + offset / 4`，跨越整数的采样会覆盖左右两个点。负偏移向下取整。
3. Pass 按第二级所有采样点的并集计算共享窗口。当前支持步长 1 或 2，每轴最大偏移 16 个纹素。候选工作组为 16×12、16×8、8×8、8×4 和 4×4，选择满足两个上限的第一项。每个 `vec3f` 在共享数组中占 16 字节。16×8 线程执行两级 Bloom 时窗口为 34×18，执行横纵模糊时只需 16×12。
4. [tile.rs](../bindings/rust/graph/naga_ir/tile.rs) 为同一张图生成 `xrs_first`、`xrs_second`、`xrs_fused` 三个入口和各自的资源掩码。每个线程从自身索引开始，以线程总数为步长填充窗口。所有槽位先被写入，所有线程经过同一个 barrier，再检查输出边界。因此这一管线可以省掉 wgpu 额外的工作组清零。
5. 如果后续上采样要与第一级原图混合，只有每个块的内部线程负责写回，邻块重复算出的边缘只留在共享内存中。若第一级被遮罩关闭，融合内核跳过该写回。金字塔仍需为后续上采样分配输出附件。

## 实验开关

XRS 通过 [Naga IR 后端](Naga.md)构造计算入口、内存屏障和绑定表。

[渲染器接入](../../crates/xrack-renderer-wgpu/src/scene3d/bloom/tiles.rs)只存在于 `xrg_renderer`，需要 `--define=xrg_live=true`。环境变量在创建 Bloom 管线时读取。它与色调映射开关 `XRACK_XRG_POST` 和 GI 开关 `XRACK_XRG` 相互独立。

| `XRACK_XRG_BLOOM` | 前两级执行方式 |
| --- | --- |
| 未设置 | 原有两次片元绘制 |
| `split` | 生成的两次 Compute 调度 |
| `tile` | 一次融合调度。满足稀疏重建条件时可合并前三层。 |
| `auto` | [静态成本模型](AdaptiveRendering.md)按采样点、分块范围和写回开销选择。 |
| `profile` | 静态初选后，用异步 GPU 时间戳校准并周期复测。 |
| `tune` | 按两级工作量比较路径，融合胜出后再搜索工作组尺寸。 |

只有至少两级、单采样、单 mip、尺寸匹配的 RGBA16Float 输入参与。两次减半要求宽高都能整除 4。不能整除时继续用原有归一化 UV 和向上取整的金字塔。设备上限不足或图编译失败时同样回退。核函数和绑定分开缓存，未融合的降采样与所有上采样继续用原管线。

## 复测

```sh
export CARGO_BAZEL_ISOLATED=false
bazel test --config=fast-ui --define=xrg_live=true \
  --test_env=XRACK_XRG_BLOOM=auto //mlir/xrg:plan_test \
  //crates/xrack-renderer-wgpu:xrs_pixels_test \
  //crates/xrack-renderer-wgpu:xrg_renderer_test

bazel build --config=fast-ui --define=xrg_live=true //crates/xrack-renderer-wgpu:xrs_pixels_test
"$(bazel info --config=fast-ui bazel-bin)/crates/xrack-renderer-wgpu/xrs_pixels_test" \
  --ignored --nocapture --test-threads=1 benchmark_tiles
```

基准可用 `XRACK_TILE_DUMP` 指定已有目录保存 MLIR 和 Naga 模块。用 `XRACK_TILE_LANES` 设置线程预算，默认 128。输出的 `tile` 行按宽、高、高质量、保留首层、轮次、执行方式、CPU 编码纳秒、GPU 纳秒排列。

## Apple M1 Max 历史测量（迁移到 Naga 前）

Metal，wgpu 30，128 线程上限。每组预热 6 轮，平衡轮换三种实现的全部 6 种顺序，计时 36 轮，运行 5 个独立进程。每格为 180 个 GPU 样本的中位数，单位为微秒。第一轮 1080p 的部分样本较慢，原始数据全部保留。

| 分辨率 | 模式 | 手写片元 | 分阶段 Compute | 分块融合 |
| --- | --- | ---: | ---: | ---: |
| 1080p | 普通，保留首层 | 129.73 | 83.27 | 96.02 |
| 1080p | 高质量，保留首层 | 135.17 | 103.52 | 98.62 |
| 1080p | 普通，重建首层 | 121.15 | 80.50 | 90.02 |
| 4K | 普通，保留首层 | 355.65 | 355.73 | 435.54 |
| 4K | 高质量，保留首层 | 382.62 | 429.73 | 450.71 |
| 4K | 普通，重建首层 | 354.00 | 349.67 | 396.60 |

按同轮配对，1080p 普通模式下 split 比手写片元节省 31.4%，高质量模式下 tile 节省 24.3%。高质量的 GPU P95 分别为手写 267.5、split 292.1、tile 290.4 微秒，长尾仍有波动。4K 保留首层时 tile 比手写片元慢约 18%–23%。共享窗口需要重复计算边缘，减少一次调度不保证更快。这些数据用作[运行时选择](AdaptiveRendering.md)的静态模型初值。计时范围仅包含高亮提取和首次降采样，排除上采样、后续后处理、读回及呈现。

首次从 Rust 声明到 WGSL 生成的中位耗时为 248 微秒。复用上下文每进程重新编译 100 次，五组中位数的中位数约为 20.75 微秒，其中 Pass 阶段为 8.42 微秒。以上不包含驱动编译。

[硬件回归](../../crates/xrack-renderer-wgpu/xrs_tiles_test.rs)覆盖非整块边缘、窄图、关闭首层写回和独立模糊。实测设备上 RGBA16Float 写回与过滤采样的舍入行为不同。Metal 实验路径用独立的向零截断和半精度插值舍入模拟，其他后端保留 WGSL 的 `quantizeToF16`。分阶段结果与手写逐字节一致。分块输出在 1080p 普通和高质量下分别有 5 和 4 个通道不同，4K 分别为 166 和 130 个，最大差异为一个半精度刻度。这些数据只适用于本次输入和设备。
