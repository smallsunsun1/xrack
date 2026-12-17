# 跨 Pass 邻域采样和共享内存分块

实验入口是 Scene3D 的帧内颜色特效。在使用 `//crates/xrack-renderer-wgpu:xrg_renderer` 的目标中启用 `--define=xrg_live=true`，再设置 `XRACK_XRG_EFFECTS`。普通渲染器和原始手写 WGSL 保持原状。已有的 `rust`、`mlir` 和 [`fuse`](EffectFusion.md) 可以继续用作对照。

## 从手写 WGSL 到 GPU

以[增益](../examples/effects/gain.wgsl)、两次 [Puzzle3D 模糊](../../examples/puzzle3d/effects/blur.wgsl)、[着色](../examples/effects/tint.wgsl)为例。将两层模糊的 XY 参数分别设为 `(1,0)` 和 `(0,1)`。每层模糊读取中心和轴向的 ±1、±2 四个邻居。

1. [图入口](../../crates/xrack-renderer-wgpu/src/scene3d/custom_effect/graph.rs)核对尺寸、格式、绑定与依赖。[Naga 分析](../bindings/rust/graph/naga_ir/effects/sampling.rs)沿着表达式句柄追踪坐标，识别 `uv ± pixels / scene_size()` 和同尺寸的 `scene_input_size()`。像素偏移可以取自常量或当前 `scene_effect_parameters().xy`。采样位置按整数坐标去重。每层最多 25 个位置，包含中心，单轴偏移绝对值不超过 8。只内联简单的纯函数，按作用域复用相同的表达式，保留受支持的条件分支。
2. [XRG 图优化](../lib/Dialect/XRG/Transforms/Images.cc)在不可变图像版本上去重、合并相邻单消费者、调度和分配临时纹理。每组最多 8 层。宿主还可对一个便宜的源图像变换尝试重算。要求它只有 2 或 3 个同规格的逐像素消费者，无额外输入，内联后的表达式数乘以额外副本数不超过 32。模糊等昂贵的共享结果仍写回纹理。合并一个分支的上游可以少执行一次 Pass，实际纹理槽位数取决于所有分支的存活区间。
3. [XRS](../include/xrack/Dialect/XRS/IR/XRS.td)通过 TableGen 生成的 Rust Builder 建立 `xrs.neighbor` 和 `xrs.effect_window`。逐像素尾部跟随前一个邻域阶段。[分块 Pass](../lib/Dialect/XRS/Transforms/TileFilters.cc)从最终输出反推前驱的长宽和左上留边，在设备的线程及共享内存限制内比较 8 种工作组。每输出像素需要重复执行的工作越少越好，同时考虑连续访问和共享内存用量。
4. [Naga 后端](../bindings/rust/graph/naga_ir/effects/neighborhood.rs)复核每一维和总字节数，使用手写特效的函数体构造 Naga IR。Compute 为每层分配 `var<workgroup>` 数组，线程按自己的线性编号开始，每次前进整个组的线程数。越界的生产者按图像边界钳制。全组都参加同步，最后只让有效线程写回。片元路径在需要时递归重算上游，单个输出最多展开 64 次阶段计算和 128 次源读取。两种路径均保留各层预乘、强度混合和 RGBA16Float 的存储精度。下一层强度为 1 时可提前共享反预乘结果。
5. [执行器](../../crates/xrack-renderer-wgpu/src/scene3d/custom_effect/graph/spatial.rs)用验证后的 `ShaderSource::Naga` 创建管线。Compute 的绑定 0 是输入，2 是带阶段参数的 uniform，3 是可写 RGBA16Float 目标。只有需要 Compute 写入的槽增加存储用途。运行时不导出、拼接或重新解析生成的 WGSL。

在 256 线程、16 KiB 共享内存限制下，上例选出 16×16 个输出。纵向模糊需要横向结果覆盖 16×20，横向模糊又需要增益结果覆盖 20×20。两个数组共 `(320 + 400) × 16 = 11,520` 字节，两次同步。着色直接使用最后一次模糊的结果。仅有逐像素尾部时无需额外的共享数组或同步。

## 选择策略

| `XRACK_XRG_EFFECTS` | 执行方式 |
|---|---|
| `fuse` | 既有的逐像素融合，保留邻域之间的中间图像 |
| `raster` | 尝试将整组展开为片元计算，适合诊断重复计算成本 |
| `tile` | 尝试整组 Compute，按需要分配共享内存 |
| `auto` | 按重算量与工作组总写入量静态初选，无需计时 |
| `tune` | 在静态初选基础上，对照逐像素基线、较浅的片元融合和完整 Compute。上例的三个候选分别执行 4、3、1 个 Pass |

`auto` 和 `tune` 的片元候选在一段连续邻域链中只融合末次邻域和后续逐像素运算，避免递归展开前面的邻域。只有一个邻域时可同时合并前置的逐像素层。多消费者候选分别尝试片元重算与 Compute 重算。若拓扑和基线相同且没有额外重算，跳过重复的管线编译。

- 初选优先让 Compute 处理无需共享内存的分支重算或片元预估计算量超过 4 的邻域。光栅 Pass 可能重叠。用每组共享字节数乘以工作组数量，再对所有调度求和。估计总写入超过设备初选分界时，优先保留部分纹理。若较浅的片元方案和 Compute 合并了同样多的 Pass，就从基线开始。64 MiB 是本机所在分块设备档位的启发式初值，实际计算还考虑硬件限额和子组占用。其他设备初值和同类工作反馈见[跨设备成本模型](ForwardView.md#成本模型)。
- `XRACK_XRG_EFFECT_BUDGET` 以字节计，默认不限。按整张当前特效图的临时纹理槽位估算内存，优先选满足预算的计划，并裁剪闲置纹理池。如果所有计划都超限，使用其中占用最小的可行计划。这个软预算不包含外部输入、驱动开销、其他视口或全局显存。共享内存另受设备硬限制。
- [在线选择](../bindings/rust/graph/adaptive.rs)要求三个候选都可执行、每个候选 1 至 8 个实际 Pass 且设备启用时间戳查询。缺少条件时沿用静态选择。一次调用只执行一份计划。按整个区域首尾时间戳异步反馈，先预热，再做最多 6 轮交错测量。若某个候选在前两轮正反顺序测试中均比当前方案慢至少 50%，提前结束初筛。切换仍需 4 对独立样本复核。片元目标和 Compute 可写目标分别复用，避免改变对照组的纹理用途。调优期间临时保留各方案需要的普通和可写目标，仍按字节预算裁剪。做出选择后恢复常规池容量。稳定后定期抽查，连续同向漂移可以提前重测。
- `XRACK_XRG_COMPILE=async` 复用 [Tokio 后台编译](Workgroup.md#可选的后台编译)。编译期间沿用直接绘制，完成后整份发布。`XRACK_XRG_PROFILE_CACHE` 可指定性能决策缓存目录。缓存按设备、图签名、尺寸与格式区分。影响采样坐标的参数和强度是否为 1 会参与编译键。`XRACK_XRG_DUMP=1` 打印图、窗口、资源用量和选择结果。
- 分数偏移、无法证明的坐标、不同的输入输出网格和不受支持的绑定保留图像边界。图涉及历史、深度、时钟、额外 uniform 等依赖时保留原有执行方式。某一候选超出预算或设备验证失败时舍弃该候选。

## 导出和复测

```sh
export CARGO_BAZEL_ISOLATED=false
bazel build --config=fast-ui --config=xrs-wgsl //mlir/xrg:xrs-shader
tool="$(bazel info --config=fast-ui --config=xrs-wgsl bazel-bin)/mlir/xrg/xrs-shader"
out="$(mktemp -d)"
for engine in compute raster; do
  for emit in before after wgsl; do
    "$tool" --kind effects --engine "$engine" --full-strength --metal \
      -i mlir/examples/effects/gain.wgsl \
      -i examples/puzzle3d/effects/blur.wgsl \
      -i examples/puzzle3d/effects/blur.wgsl \
      -i mlir/examples/effects/tint.wgsl \
      --offset 1,0 --offset 1,0 --offset 0,1 --offset 0,0 \
      --lanes 256 --shared-bytes 16384 --emit "$emit" > "$out/$engine.$emit"
  done
done
bazel test --config=fast-ui --config=xrs-wgsl \
  --test_env=XRACK_XRG_EFFECTS=tune --test_env=XRACK_XRG_COMPILE=async \
  //mlir/xrg:plan_test //crates/xrack-renderer-wgpu:xrg_renderer_test
bin="$(bazel info --config=fast-ui --config=xrs-wgsl bazel-bin)/crates/xrack-renderer-wgpu/xrg_renderer_test"
for n in 0 1 2 3 4 5 6 7; do
  XRACK_EFFECT_ROUND="$n" "$bin" --ignored --nocapture benchmark_neighborhood > "$out/paths-$n.log"
done
for n in 0 1 2 3 4 5; do
  XRACK_EFFECT_ROUND="$n" "$bin" --ignored --nocapture benchmark_auto_depth > "$out/tune-$n.log"
  XRACK_EFFECT_FRAMES=360 XRACK_EFFECT_ROUND="$n" "$bin" --ignored --nocapture benchmark_auto_depth > "$out/long-$n.log"
done
```

`--offset` 按输入顺序给出参与坐标分析的 XY 参数。指定时每层都要提供一对。使用导出程序时，影响坐标的参数必须和编译时相同。`--full-strength` 要求所有阶段强度为 1。`--metal` 模拟 Metal 中间存储舍入。`before` 和 `after` 显示的是采样依赖和分块计划，完整颜色运算保留在 Naga IR 中。

## Apple M1 Max 上的 Metal 离屏结果

[测试程序](../../crates/xrack-renderer-wgpu/src/scene3d/custom_effect/graph/tests/fusion/neighborhood.rs)调用实际的 `Effects::render`，输入为固定生成的 RGBA8Unorm 纹理，输出为 RGBA16Float。报告第一条 Pass 开始到最后一条结束的 GPU 时间，包含 Pass 之间的间隔，避免重复计算并行部分。相同的视口硬件时间戳也用于统计各 Pass 之和，后者只作诊断。不计 CPU 编译、读回、窗口呈现和场景其他部分。固定路径每个组合分 8 个进程，进程内轮换顺序，预热 4 轮，保留 24 轮。下表为各 192 次调用的中位数，单位为微秒。

| 工作负载 | 分辨率 | 原始绘制 | 已有 fuse | 整组片元重算 | 整组 Compute |
|---|---:|---:|---:|---:|---:|
| 增益、横向模糊、着色 | 1080p | 261.1 | 264.3 | 288.2 | 245.5 |
| 同上 | 4K | 826.7 | 816.4 | 926.5 | 948.0 |
| 增益、横向模糊、纵向模糊、着色 | 1080p | 341.5 | 343.3 | 1130.9 | 631.7 |
| 同上 | 4K | 1129.4 | 1122.0 | 4261.4 | 2479.4 |
| 增益分给曲线和着色，再合并 | 1080p | 366.9 | 369.6 | 322.8 | 267.5 |
| 同上 | 4K | 1222.6 | 1222.2 | 1044.7 | 1038.0 |

独立的动态测试关闭磁盘决策缓存，每个组合跑 6 个进程，轮换基线、静态初选和在线选择。下表是每进程连续 72 次执行的 GPU 累计时间取中位数，单位为毫秒，包含候选探索。下降比例相对同组 `fuse`。最后一列为最后一次调用的选择次数，依次为基线、较浅片元、Compute。

| 工作负载 | 分辨率 | fuse | auto | tune | 耗时下降 | 最后选择 |
|---|---:|---:|---:|---:|---:|---|
| 单向 | 540p | 17.42 | 7.40 | 8.36 | 52.0% | 0 / 0 / 6 |
| 单向 | 1080p | 20.14 | 18.00 | 18.81 | 6.6% | 0 / 0 / 6 |
| 单向 | 4K | 65.73 | 64.87 | 68.17 | -3.7% | 6 / 0 / 0 |
| 双向 | 540p | 21.37 | 13.13 | 13.09 | 38.7% | 0 / 1 / 5 |
| 双向 | 1080p | 26.28 | 24.53 | 26.25 | 0.1% | 0 / 5 / 1 |
| 双向 | 4K | 87.08 | 78.64 | 85.58 | 1.7% | 0 / 6 / 0 |
| 双分支 | 540p | 20.88 | 13.31 | 15.05 | 27.9% | 0 / 0 / 6 |
| 双分支 | 1080p | 28.54 | 20.48 | 23.32 | 18.3% | 0 / 1 / 5 |
| 双分支 | 4K | 96.01 | 79.34 | 86.03 | 10.4% | 0 / 0 / 6 |

独立的 360 次连续执行对照还覆盖稳定期的定时重测。单位为毫秒，负数表示耗时增加。初选阈值来自同一台机器的前期观察，不能据此推断其他 GPU 的表现。

| 工作负载 | 分辨率 | fuse | auto | tune | auto 节省 | tune 节省 |
|---|---:|---:|---:|---:|---:|---:|
| 单向 | 540p | 83.01 | 30.51 | 29.95 | 63.2% | 63.9% |
| 单向 | 1080p | 99.94 | 91.07 | 92.28 | 8.9% | 7.7% |
| 单向 | 4K | 313.38 | 315.65 | 321.04 | -0.7% | -2.5% |
| 双向 | 540p | 103.25 | 64.01 | 64.30 | 38.0% | 37.7% |
| 双向 | 1080p | 128.35 | 122.85 | 126.34 | 4.3% | 1.6% |
| 双向 | 4K | 419.54 | 379.04 | 390.60 | 9.7% | 6.9% |
| 双分支 | 540p | 102.86 | 65.09 | 68.48 | 36.7% | 33.4% |
| 双分支 | 1080p | 137.09 | 102.69 | 103.05 | 25.1% | 24.8% |
| 双分支 | 4K | 456.54 | 386.19 | 395.83 | 15.4% | 13.3% |

按进程逐一配对，360 次的 4K 双向模糊中，静态和在线两种策略各有 6/6 次比基线快。4K 单向模糊的静态策略选择和基线相同，只有 3/6 次测得更快，宜视为持平。在线策略在这个场景中也最终保留基线，6/6 次总耗时都更长。对固定负载建议优先验证 `auto`，在线选优的探索成本需要另行评估。

强制融合全部阶段不一定有利。4K 双向模糊从 4 个 Pass 变成 1 个 Compute 时，整段耗时从 1122.0 增至 2479.4 微秒。这种情况下，若把基线各个 Pass 的时间相加会得到 2536.3 微秒，容易误判成加速。强制 Compute 的好处在于 4K 所需的临时纹理槽从两个减至一个，逻辑分配从 126.56 MiB 降至 63.28 MiB。双分支的三个槽仍会同时存活。未设预算的双分支测试在探索时最多需要同时保留五个槽，4K 为 316.41 MiB。

正式测试未清空系统驱动缓存，使用同步编译。4K 双向模糊 72 次测试首轮 CPU 录制时间的中位数分别为 `fuse` 的 4.60 ms、`auto` 的 6.80 ms 和 `tune` 的 6.89 ms。后台回退和恢复另有测试。216 组全分辨率浮点通道对照中最大绝对差为 0.00048828125，最差单组平均绝对差约 0.00000252。像素比较阈值为 0.002。结果仅覆盖本机 Metal 的这些输入，其他设备、材质和整帧需独立测量。
