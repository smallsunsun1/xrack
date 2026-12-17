# XRG 渲染图编译实验

[多 Pass 图像规划](ImageGraph.md)说明如何从当前帧的特效链构造 XRG 图，消除无用结果、合并等价绘制，并按最后一次读取复用同规格附件。


`mlir/bindings/rust` 下的 `xrg_plans` 模块放 Rust 图、编译器接口、着色器声明和缓存。原生 MLIR 通过 `mlir/lib/CAPI/` 接入。`xrack-renderer-wgpu` 只负责把具体的 `WorldPass` 映射到图节点、解析设备资源和编码命令。游戏 crate 保持原有依赖方向。

## TableGen 生成的 Rust Operation Builder

[XRG.td](../include/xrack/Dialect/XRG/IR/XRG.td) 和 [XRS.td](../include/xrack/Dialect/XRS/IR/XRS.td) 是构造方法的签名来源。[rust-op-tblgen](../tools/rust-op-tblgen/main.cc) 是 LLVM TableGen 后端，读取展开后的 ODS 记录。每个方言生成 Rust 类型化方法、C 声明和直接调用 `Op::create` 的 C++ 适配器。Bazel 再用 bindgen 生成底层 FFI 声明。支持具名标量、定长向量、可变长 SSA 操作数、整数、布尔和字符串属性，以及零或一个结果。遇到未知约束或多结果会在生成阶段报错。

`xrack_mlir::builder` 与 UI 前端复用 MLIR Context 的创建和释放、诊断与字符串封装。渲染实验使用独立的线程本地 Session，注册 XRG 和 XRS，材质路径还会加载标准算术、数学和函数方言。Session 持有上下文和常用类型，构图闭包通过 `Block` 生成 `Value<'ir, T>`。每个嵌套内核都有独立的作用域。只有构图闭包结束后，原生优化器才能取得模块的可变借用。Rust 侧始终负责释放模块。

```rust
let p = b.cell()?;
let light = b.illumination(p)?;
let color = b.rgb(light)?;
b.store_bounce(p, color)?;
```

上例的 `p` 是 `Value<'ir, [i32; 3]>`，`light` 是 `Value<'ir, [f32; 4]>`，`color` 是 `Value<'ir, [f32; 3]>`。把 `light` 直接传给 `store_bounce` 会在 Rust 编译时失败。向量宽度、跨块引用和图令牌的负例见 `builder_types_test`。

```sh
bazel build //mlir/xrg:xrg_rust //mlir/xrg:xrs_rust
bin="$(bazel info bazel-bin)"
cat "$bin/mlir/bindings/rust/xrg_ops.rs" "$bin/mlir/bindings/rust/xrs_ops.rs"
bazel test --config=fast-ui --define=xrg_live=true //mlir/xrg:builder_types_test
```

[graph/native.rs](../bindings/rust/graph/native.rs) 调用 `task` 和 `outputs`，[graph/shader.rs](../bindings/rust/graph/shader.rs) 调用 `cell`、`gather6`、`mul` 等 ODS 方法。图和着色器进入原生 Pipeline 的参数都是内存里的 MLIR 模块句柄。只有请求 `XRACK_XRG_DUMP` 时才打印 IR，正常执行不需要把着色器转换成文本再解析。原有离线参考模板、UI 方言和默认渲染器的选择逻辑保持独立。

## Rust 定义的图如何执行

1. `world/graph.rs` 的 `Work::describe` 为原有和实验路径提供同一份任务与依赖声明。`world/graph/live.rs` 在编译前展开当前要更新的网格层，为每次注入、反弹和历史写入分配独立节点 ID。动画、可见性、遮挡、体素、反馈、粒子与光栅阶段也作为图节点传入。
2. `RenderGraph::compile(Backend::Rust, false)` 直接调度并生成执行计划。`Backend::Mlir` 使用生成的 Rust Builder 将节点、依赖边、阶段、名称和输出根构造成 SSA 操作。原生入口没有层掩码或反弹次数参数。
3. `xrg-schedule` 从输出根反向查找实际需要的 SSA 生产者，裁剪未使用的分支，并按阶段和稳定的依赖顺序调度。光照区按实际节点序列降低为 XRG 操作，运行覆盖写消除、Compute Pass 合并、反照率外提、历史写入融合和临时槽位分配。
4. Rust 检查返回的任务顺序、光照字节码和缓冲槽位，两个后端都产出 `ExecutionPlan`。`GpuWorld` 用原有的每设备 `Work` 缓存避免每帧重建图。其他动态调用方可以使用 `graph::Cache`，键包含后端、任务、参数、依赖和输出根。完整结构查询的成本随图增大，不等于 `Work` 命中的成本。
5. `live-mlir` 通过 [graph/shader.rs](../bindings/rust/graph/shader.rs) 构造 15 个内核并优化。实时和离线都把指令交给[同一个 Naga 后端](Naga.md)。`live-rust` 运行 Rust 调度器，使用构建期优化的内核指令。

普通任务通过显式依赖指定顺序。`Resource` 也可以追踪共享缓冲的读写依赖。构图按生产者在前的顺序，一个 ID 只在它所属的图内有效。读回、反馈及外部副作用必须可从输出根到达。当前仅支持一个连续的 GI 区域，最多四层，每层 1–12 次反弹。其他任务按节点调度，具体绘制和着色器仍由各自原有的 Rust / wgpu 实现负责。这个实验未接管整个 2D / Canvas 渲染器。

```rust
use xrg_plans::graph::{Backend, Op, RenderGraph, Resource};

fn compile_frame() -> Result<(), String> {
    let mut graph = RenderGraph::default();
    let mut visible = Resource::default();
    graph.access("classify", Op::Task, &mut [], &mut [&mut visible])?;
    let draw = graph.access("opaque", Op::Raster, &mut [&mut visible], &mut [])?;
    graph.output(draw)?;
    let rust = graph.compile(Backend::Rust, false)?.0;
    let (mlir, timings) = graph.compile(Backend::Mlir, true)?;
    assert_eq!(mlir, rust);
    println!("{}", timings.dump);
    Ok(())
}
```

## 运行进程内对照

```sh
export CARGO_BAZEL_ISOLATED=false
bazel test --config=fast-ui --define=xrg_live=true //mlir/xrg:plan_test
bazel test --config=fast-ui --define=xrg_live=true //crates/xrack-renderer-wgpu:xrg_renderer_test --test_arg=schedule_matches_existing_pass_order
bazel build --config=fast-ui --define=xrg_live=true //mlir/xrg:xrg-opt //mlir/xrg:plan_bench \
    //tests:world_gpu_bench //tests:xrg_world_gpu_bench
bin="$(bazel info bazel-bin)"
XRACK_XRG=live-mlir XRACK_XRG_DUMP=1 XRACK_XRG_TRACE=1 \
    "$bin/tests/xrg_world_gpu_bench" --relight --levels 4 --frames 12
"$bin/mlir/xrg/plan_bench" --graphs
python3 mlir/benchmarks/render_graph.py --live --bin-dir "$bin" /tmp/xrg-live
```

`--define=xrg_live=true` 只控制实验库是否链接原生编译器。未启用时请求 `live-mlir` 会报错，不会悄悄使用旧的预生成表。默认渲染器的依赖图中没有 `mlir/xrg`。编译器在缓存未命中时同步执行，首帧开销、不同图形状的编译耗时和内存占用需要独立评估。

`--live` 对照 `live-rust`、`live-mlir` 和 `mlir-auto`（旧 AOT），关闭时间戳时还加上正式渲染器。`graphs.csv` 分列 Rust 构图、Operation 构造、校验、优化、导出和解码。`shader-start.csv` 单列首次着色器生成时间，`target_lowering_ns` 包含结构化指令导出、宿主函数解析和 Naga 模块构造与验证，不含 wgpu 驱动编译。`lookup-live.csv` 记录每设备计划缓存命中和未命中。`scaling.csv` 对照 32–10,000 节点的分支图，只测调度和裁剪，不含实际绘制。`XRACK_XRG_DUMP` 适合检查 IR，正式计时会移除它。

### 复测类型化接口

保存旧版含 `tests/xrg_world_gpu_bench` 与 `mlir/xrg/plan_bench` 的 Bazel 输出目录，使用与新版相同的构建配置。使用 `--previous-bin-dir` 时，旧版 `live-mlir` 作为基线，与新版 `live-mlir` 和 `live-rust` 在同一轮交替执行。旧版的两个前端阶段分别包含图描述打包、C++ 导入和验证，或着色器文本生成、解析和验证。新版的两个阶段分别包含直接构造操作和验证。两版的共享初始化时间归属不同，应使用同一进程的着色器生成时间和首次图编译时间之和比较冷启动。

```sh
python3 mlir/benchmarks/render_graph.py --live --bin-dir "$(bazel info bazel-bin)" \
    --previous-bin-dir "$OLD_BIN" /tmp/xrg-typed
```

## 类型化 Builder 配对结果

2026-12-16，Apple M1 Max、Metal、960 × 800 离屏。新旧程序使用相同的 `--config=fast-ui --define=xrg_live=true`，五个场景各六轮，交替顺序。下表是 30 组进程启动的中位数，变化率用同轮耗时比计算。

| 编译工作 | 旧版 | 类型化 Builder | 配对变化 |
| --- | ---: | ---: | ---: |
| 15 个着色器的生成 | 695.1 µs | 317.4 µs | −54.5% |
| 首次图编译 | 161.5 µs | 106.4 µs | −33.8% |
| 着色器和首次图编译合计 | 861.5 µs | 429.3 µs | −51.2% |
| 上一行再加 Rust 构图 | 883.3 µs | 449.5 µs | −50.0% |
| 第二种图结构的编译 | 113.5 µs | 112.3 µs | −1.1% |

两版分别在 1,800 个带统计的预热后采样帧中全部命中计划缓存，中位查找耗时均为 125 ns。首次成本不含程序启动、wgpu 管线创建和窗口呈现。万人场景的 GI 时间约为 596 µs，配对变化 −0.2%，关闭统计的离屏耗时变化 +0.8%。主要收益在首次生成阶段。

在 10,000 节点合成图上，通过通用 OperationState 逐个创建操作的早期原型约为 12.6 ms。改成由同一个 TableGen 后端生成类型化方法和直接的 ODS 调用后，三批次中位耗时约为 6.5 ms，接近旧版的 6.6 ms。该原型已移除。

## 类型化 Builder 之前的进程内编译实测

2026-12-16，Apple M1 Max，`--config=fast-ui`，每组 16 帧预热、60 帧测量，按相反顺序交替 6 轮。下面取五个场景共 30 次进程启动的中位数。图编译时间包含输入打包、MLIR 导入、优化和导出、Rust 计划校验，不含独立列出的 Rust 构图与着色器生成。

| 工作 | Rust 直编 | MLIR 直编 |
| --- | ---: | ---: |
| 首次 Rust 构图 | 21.3 µs | 21.6 µs |
| 首次编译 47 节点的图 | 2.71 µs | 164.33 µs |
| 第二种图形状 | 2.98 µs | 117.10 µs |
| 已有 Work 缓存命中 | 209 ns | 167 ns |

`live-mlir` 首次从 Rust 声明生成当前进程的 15 个内核约 0.71 ms，未计入 wgpu 驱动管线创建时间。`live-rust` 使用预生成的着色器。两个后端分别在预热期产生 60 次图编译，随后各自 1,800 个带统计的测量帧没有新编译。此结果只适用于这里的五种负载，频繁改变图结构的应用需要单独采样。命中时间包含计时器成本。

1 万角色、四层光照、体素与粒子的 GI 阶段分别约为 595 和 597 µs，关闭统计后的离屏总耗时配对变化约 −0.6%。两种编译器执行相同计划，没有显示稳定的额外 GPU 提速。独立的 10,000 节点合成图在 MLIR 上需要约 6.9 ms，适合预编译或缓存。原生开关保留为实验选项。

## 原有 AOT 参考路径

旧的 `xrg-opt --emit` 保留预定义 GI 图及 C++ 着色器模板，供回归与不链接 MLIR 的安装使用。`compile.csv` 和 `lookup.csv` 是该参考路径的微基准。实际运行时的 Rust 图编译应查看 `graphs.csv`。

## 运行

在仓库根目录使用 Bazel，GPU 测试需要支持时间戳查询的适配器。
结果目录需要是一个新路径。

```sh
export CARGO_BAZEL_ISOLATED=false
bazel test --config=fast-ui //mlir/xrg:plan_test //crates/xrack-renderer-wgpu:xrs_shader_test //crates/xrack-renderer-wgpu:xrs_gpu_test
bazel build --config=fast-ui //mlir/xrg:xrg-opt //mlir/xrg:plan_bench \
    //tests:world_gpu_bench //tests:xrg_world_gpu_bench
bin="$(bazel info bazel-bin)"
"$bin/mlir/xrg/xrg-opt" --dump
"$bin/mlir/xrg/xrg-opt" --shader-ir-raw
"$bin/mlir/xrg/xrg-opt" --shader-ir
XRACK_XRG=mlir-both "$bin/tests/xrg_world_gpu_bench" --relight --levels 4
python3 mlir/benchmarks/render_graph.py --bin-dir "$bin" /tmp/xrg-results
python3 mlir/benchmarks/render_graph.py --bin-dir "$bin" --fusion /tmp/xrg-fusion
python3 mlir/benchmarks/render_graph.py --bin-dir "$bin" --ir /tmp/xrs-results
python3 mlir/benchmarks/render_graph.py --bin-dir "$bin" --layout /tmp/xrs-layout
```

`XRACK_XRG` 省略或取 `baseline` 时使用原有循环。
`rust-` 和 `mlir-` 前缀分别选择 Rust 直接生成和 MLIR AOT 预生成的执行计划。
每个进程选择一种配置。`XRACK_XRG_TRACE=1` 打印本帧 World 命令循环的 CPU 编码耗时，单位为纳秒。

| 后缀 | 处理顺序 |
| --- | --- |
| `raw` | 只检查和降低 |
| `copy` | 消除被覆盖且无人读取的参数复制 |
| `merge` | 合并同一参数版本下连续的计算阶段 |
| `both` | copy → merge |
| `reverse` | merge → copy |
| `repeat` | copy → merge → copy → merge |
| `finish` | copy → merge → fuse-history |
| `albedo` | copy → merge → hoist-albedo |
| `fused` | copy → merge → hoist-albedo → fuse-history |
| `fused-reverse` | fuse-history → hoist-albedo → merge → copy |
| `fused-repeat` | 执行两轮 fused |

Rust 直接生成目标计划，`both`、`reverse` 和 `repeat` 的预期结果相同。
MLIR 确实按表中的顺序运行各个 Pass。`plan_test` 将 16 种网格掩码和 12 种反弹次数逐一与 Rust 对照，并检查交换顺序与重复执行的输出。

## 编译与执行边界

[XRG.td](../include/xrack/Dialect/XRG/IR/XRG.td) 中的 `i32` 值标记完整参数版本，`i64` 值标记双缓冲光照数据版本。
参数复制有明确的作用域。`xrg.initial` 表示进入区域前已绑定第 0 层，
`xrg.export` 保证后续绘制或粒子仍读取第 0 层。历史累积写入始终保留。
只允许合并直接相邻、共享同一参数版本、有明确数据依赖的光照 Dispatch。
前两项优化保留着色器、乒乓缓冲次序和 Dispatch 次数。

`xrg-opt --emit` 在构建期按已知 GI 模板枚举形状，用 MLIR PassManager 优化并生成字节码表。
低 5 位中 0–3 选择网格，4 表示注入，5 表示累积，6–17 表示第 0–11 次反弹。
位 5 表示最后一次反弹直接写历史，位 6 表示反照率缓存，位 7 表示延续上一个 Compute Pass。
`Work` 缓存未命中时先核对原始命令链，再解码并校验字节码，缓存命中时直接执行。
实验路径遇到不兼容的链、非法参数切换或未恢复的网格会报错。
该模板没有推导任意着色器的读写集，也没有覆盖多队列、显存别名或外部回调。

## 着色器优化

- `xrg-fuse-history` 只匹配单一使用者、同一网格、相邻的最后一次反弹和历史写入，生成 `xrg.finish`。历史混合只依赖当前格点，不需要再将反弹结果写入中间缓冲并重新读取。前面的反弹需要读取相邻格点，保留 Dispatch 边界。融合内核用每工作组 1 KiB 共享内存保留 f32 中间舍入。边界工作组的所有线程都要到达屏障，只有有效格点读写图像数据。
- `xrg-hoist-albedo` 沿同一参数版本的反弹链寻找重复的材质计算，将其放在注入阶段。每个更新层都会重新填充同一块临时缓冲，不跨帧保留材质结果。只有一次反弹时跳过。额外存储为每格 16 字节，默认 48 × 40 × 16 网格为 480 KiB。128³ 网格会增加 32 MiB。
- 两项优化选择专用 WGSL 入口，与默认入口共享注入、反照率、扩散和历史混合函数。MLIR 识别图模式并选择内核，无需在运行时编译 MLIR 或改写 WGSL。
- `--fusion` 将 `mlir-both` 作为对照组，另测 `mlir-finish`、`mlir-albedo`、`mlir-fused` 和 `rust-fused`。密集场景使用 `--solids 32`，每帧改变发光强度和一个材质的反照率。压力场景使用 128 个材质盒和 12 次反弹。其他参数沿用相应普通场景。
- 校验单独执行。除逐帧像素外，还通过实验目标的 `XRACK_XRG_PROBES` 在第 17 次绘制前回读所有层的历史缓冲，按原始字节与上一版计划对照。该环境变量指向一个新文件，基准脚本在计时期间会禁用它。校验额外覆盖 47 × 39 × 15 的非整齐网格（`--odd-grid`），可检查工作组在边界处的同步。

## XRS 着色器 IR

[XRS.td](../include/xrack/Dialect/XRS/IR/XRS.td) 定义格点、向量和标量操作。实时与离线共用[结构化指令编码](../lib/Target/Naga/Instructions.cc)。[probe.rs](../bindings/rust/graph/naga_ir/probe.rs) 构造 15 个 Naga 入口并反射绑定。

`--shader-ir-raw` 和 `--shader-ir` 分别显示着色器优化前后的操作。`xrs-contract-stencil` 仅匹配注入颜色、材质系数和邻域求和构成的光照公式。它将系数计算放在材质一侧，再用 `xrs.fma` 融合邻域乘加。`xrs_gpu_test` 在非整齐网格上逐字节核对四个扩散入口、最终写入和历史重放。浮点收缩依赖设备和驱动，新增 GPU 后端需要单独验证。

共享的手写函数来自场景的 `shared.wgsl`、`visibility.wgsl` 和 `radiance.wgsl`。着色器后端和诊断入口见 [Naga IR](Naga.md)。

| `XRACK_XRG` 的值 | 着色器 | 策略 |
| --- | --- | --- |
| `mlir-fused` | 前一轮专用 WGSL | 作为 `--ir` 基准 |
| `mlir-ir` | XRS 生成 | 沿用上一版融合和反照率外提，采用新的临时缓冲布局 |
| `mlir-smart` | XRS 生成 | 加入成本模型，按工作量选择反照率外提 |
| `mlir-auto` | XRS 生成 | 在成本模型上增加跨帧复用 |
| `mlir-aligned` | XRS 生成 | 与 `mlir-auto` 相同的计算和复用策略，RGB 改成每格 16 字节 |

### 临时资源和预算

`xrg-assign-scratch` 根据 MLIR SSA 使用者推导每个反弹结果的最后一次读取。输入和输出在同一次 Dispatch 中重叠，必须占用不同槽位。首次扩散可直接读取注入缓冲，最后一次直接写历史，1、2、3 次及更多反弹分别需要 0、1、2 个临时槽。注入和历史不参与槽位复用。

中间结果只保存 RGB，透明度始终从注入结果读取。每个格点的临时 RGB 用三个 f32 保存，避免 WGSL `array<vec3f>` 的填充。对于 48 × 40 × 16 网格、5 次反弹，上一版注入、双缓冲和反照率合计 1,920 KiB。XRS 开启反照率缓存时为 1,560 KiB，关闭为 1,200 KiB。缓冲按层轮用。数值为申请的缓冲有效字节，不包含通用历史、纹理、驱动堆和设备分配粒度。

`XRACK_XRG_CACHE_BYTES` 为可选缓存的总字节预算，默认 32 MiB，设为 0 可禁用反照率和跨帧缓存。固定的注入和扩散临时缓冲另计。成本模型比较省去的材质盒计算次数 `(反弹次数 - 1) × 材质盒数量` 与读写开销 `反弹次数 + 1 + 8`。8 是实验性余量，尚未做跨设备标定。

`--layout` 对照每格 12 和 16 字节两种存储布局。两者使用同一份着色器 IR，仅在生成目标存储类型和分配缓冲时选择不同的步幅。设置相同字节预算时，两者能够容纳的缓存数量可能不同。

### 跨帧复用

完整网格再次更新且光照输入没有变化时，记录历史混合前的辐照度。接下来每次更新只需重放历史混合，避免重复注入、阴影求值和传播。首帧、光源或材质变化、体素更新会使相应数据失效。跨层阴影依赖使体素更新需要保守地废弃所有层。部分提交沿用半径扩展的计算区和精确的写入区，不会把局部结果发布为整层缓存。重建设备资源会丢弃旧缓存。

`--steady` 反复提交相同输入以推进历史权重。`--pulse` 交替修改灯光、材质盒数量和历史权重。`--local-light` 移动半径较小的灯并关闭历史权重以验证局部更新。`--ir` 额外验证零预算、奇数尺寸、一至十二次反弹的代表性形状以及带体素、粒子和动画的场景。`buffers.csv` 记录临时缓冲、跨帧缓存、实际 Dispatch 数和重放层数。

## 读取数据

- `compile.csv` 记录复用 MLIR Context 和 PassManager 后，构图、验证、执行 Pass 和降低的耗时。`aot.csv` 记录独立启动工具并生成整张表的时间，不含 LLVM 本身的编译。
- `lookup.csv` 分别测量查表、Rust 构造计划、MLIR 计划解码。三者都不含外围 Rust 图编译。查表微基准不代表每帧的实际渲染成本。
- `pixels.csv` 对照正式目标的 RGBA 原始字节流，单独覆盖奇偶反弹、动态更新、静态复用与完整场景。每轮性能测试额外校验末帧 PNG。
- `runs.csv` 和 `summary.csv` 分别记录每轮分位数和各轮分位数的中位数。变化率按同轮对照组（普通模式为 `baseline`，融合模式为 `mlir-both`）配对后取中位数。负数表示耗时下降。
- 每轮预热 16 帧，默认采样 60 帧，按相反顺序交替运行 6 轮。`gi` 使用 1,000 个角色，`world` 使用 10,000 个角色、Meshlet、Hi-Z、体素化、LOD 和 4,096 个粒子。
- `lighting_ns` 为 GI 阶段时间戳之和，`all_tracked_ns` 为已跟踪 GPU 阶段之和。合并改变查询次数，需同时参考 `unprofiled` 数据。`host_snapshot_us` 覆盖宿主更新、提交、GPU 等待和离屏读回，不能推算窗口呈现延迟。


## XRS 逐像素算子融合

跨分辨率和邻域采样的分块执行、共享内存预算及 Bloom 对照见[二维滤波与工作组分块](TileFusion.md)。静态成本、真实 GPU 反馈和 PBR 材质子图见[运行时选择](AdaptiveRendering.md)。

[像素图声明](../bindings/rust/graph/pixels.rs)与 GI 复用同一个 TableGen Builder、MLIR 上下文和 XRS 方言。可以用 `pixels::compile` 传入自己的有类型 SSA 构图闭包。第一个应用是场景 HDR 输出。场景采样、Bloom 采样、Flare 采样、色调映射与合成、LUT、输出编码在同一张图中声明。三个布尔开关通过 `xrs.choose` 表达，曝光、亮度、锐化和 LUT 强度等动态参数保留为 uniform。

[Pass 流程](../lib/Pass/RenderPipelines.cc)区分两种运行方式。

1. 两条路径都先执行 [`xrs-specialize-pixels`](../lib/Dialect/XRS/Transforms/PixelFusion.cc)。折叠静态选择和零偏移，删除失去用途的采样及其上游操作。`Pipeline::Separate` 在此停止。
2. `Pipeline::Fuse` 继续执行 `xrs-fuse-pixels`。若 `xrs.materialize` 的唯一使用者在相同输出坐标读取，且没有强制保留要求，就用生产者的 SSA 值替换纹理读写。多处直接读取、非零偏移和强制边界仍需中间图像。
3. MLIR 标准 `cse` 合并标记为 `Pure` 的相同操作，如融合后重复的场景采样、RGB 提取和向量运算。采样输入与 uniform 在整张图执行期间必须保持不变。

[片元构造器](../bindings/rust/graph/naga_ir/pixel.rs)从每个保留的中间图像和最终 `xrs.present` 反向找依赖，每个阶段生成一个 `xrs_pixel_N` 入口及绑定掩码。同一阶段内的共享值只生成一次。绑定 0–8 沿用[现有 WGSL 库](../../crates/xrack-renderer-wgpu/src/scene3d/tone_map.wgsl)，9 起是中间纹理，最多 23 张，还受设备每阶段资源数限制。仅允许与输出等大的 RGBA32Float 中间图像，逐像素读取使用 `textureLoad`。跨分辨率的外部纹理由共享函数采样。缩放、格式量化、模糊、跨帧历史和有写入副作用的运算不能视为可消除的边界。

### 选择与验证

仅 `//crates/xrack-renderer-wgpu:xrg_renderer` 在构建时设置 `--define=xrg_live=true` 且运行时设置 `XRACK_XRG_POST=mlir` 时使用生成入口。这个开关独立于 GI 的 `XRACK_XRG`。每个特效组合首次使用时编译一次并缓存 Naga 模块。进入现有渲染器前校验单次绘制和绑定布局，生成失败或布局不匹配会记录警告并退回手写入口。设备管线仍由原缓存管理。普通渲染器和专用 Reinhard 快速路径沿用原实现。多阶段执行器仅用于实验测试。

```sh
export CARGO_BAZEL_ISOLATED=false
bazel test --config=fast-ui --define=xrg_live=true --test_env=XRACK_XRG_POST=mlir \
  //mlir/xrg:plan_test //mlir/xrg:builder_types_test \
  //crates/xrack-renderer-wgpu:xrg_renderer_test \
  //crates/xrack-renderer-wgpu:xrs_pixels_test

# 单独运行带时间戳的离屏基准。可设置 XRACK_PIXEL_DUMP 指向已有目录保存 MLIR 和 Naga 模块。
bazel build --config=fast-ui --define=xrg_live=true //crates/xrack-renderer-wgpu:xrs_pixels_test
"$(bazel info --config=fast-ui bazel-bin)/crates/xrack-renderer-wgpu/xrs_pixels_test" \
  --ignored --nocapture --test-threads=1 benchmark_pixels
```

[GPU 对照测试](../../crates/xrack-renderer-wgpu/xrs_pixels_test.rs)用 Naga 反射校验绑定，对比 8 种组合的手写入口、自动分阶段及自动融合结果。另有一套独立手写六阶段基线，采用与生成器一致的全精度中间格式。像素允许最多一个输出编码单位的差异。偏移采样用 CPU 按坐标重排原图做逐像素精确对照。

基准只计三种实现的 HDR 输出阶段。每种分辨率先预热 6 轮，再平衡轮换所有 6 种运行顺序，记录 36 轮。每行 `sample` 依次给出宽、高、轮次、实现、绘制次数、CPU 编码纳秒和 GPU 纳秒。GPU 时间由第一遍开始至最后一遍结束的时间戳计算，排除像素读回。CPU 编码覆盖创建编码器和记录绘制命令。编译时间覆盖 Rust 构图、验证、Pass 和 Naga IR 构造，不含 wgpu 驱动编译。结果不能直接推算完整帧率或呈现延迟。

### Metal 离屏对照（迁移到 Naga 前的历史测量）

Apple M1 Max，wgpu 30，Bazel `--config=fast-ui`。同时启用 Bloom、镜头光晕和 LUT，场景输入采用 RGBA16Float，包含透明区域、HDR 高亮和缩放采样。每种分辨率、每种实现共 5 个进程 × 36 个有效样本。表中 GPU 时间单位为毫秒，CPU 编码时间单位为微秒。

| 输出 | 实现 | 绘制次数 | GPU 中位数 | GPU P95 | CPU 编码中位数 |
| --- | --- | ---: | ---: | ---: | ---: |
| 1920 × 1080 | 手写分阶段 | 6 | 0.874 | 1.296 | 4.083 |
| 1920 × 1080 | 手写融合 | 1 | 0.448 | 0.697 | 1.375 |
| 1920 × 1080 | 自动融合 | 1 | 0.438 | 0.698 | 1.375 |
| 3840 × 2160 | 手写分阶段 | 6 | 3.365 | 4.009 | 4.208 |
| 3840 × 2160 | 手写融合 | 1 | 1.670 | 2.311 | 1.375 |
| 3840 × 2160 | 自动融合 | 1 | 1.672 | 2.200 | 1.375 |

同轮逐对计算，自动融合相对手写融合的 GPU 耗时差异中位数为 1080p −0.64%、4K +0.10%。第一轮 1080p 的三个实现均偏慢，保留了全部样本。结果支持自动生成可达到手写融合的水平。约 50% 的节省以实验六阶段为基线，默认渲染器本来就只绘制一次。两种融合方式都省去五张全尺寸 RGBA32Float 图像，4K 对照程序按逻辑纹理大小计算约 633 MiB。这个数字不代表生产路径新增的显存节省。

每个进程首次编译全特效组合的中位数为 0.214 毫秒。复用上下文连续重新编译 100 次，取五组中位数的中位数为 9.08 微秒，其中优化阶段为 4.25 微秒。命中渲染器源码缓存后无需重复运行 MLIR。

## XRS 实机对照

2026-12-16，Apple M1 Max、Metal、960 × 800 离屏，四层网格、每层五次反弹。每组预热 16 帧，采样 60 帧，交替 6 轮。`--ir` 基准为上一轮 `mlir-fused`，下表比较 `mlir-auto`。耗时为六轮 P50 的中位数，百分比为六组配对变化率的中位数。

| 场景 | 上一版 GI | XRS GI | GI 变化 | 关闭统计后离屏总耗时变化 |
| --- | ---: | ---: | ---: | ---: |
| 1,000 角色、单个动态材质盒 | 271 µs | 270 µs | −0.5% | −1.2% |
| 1,000 角色、32 个动态材质盒 | 484 µs | 510 µs | +5.4% | +0.2% |
| 1,000 角色、稳定光照、持续历史混合 | 484 µs | 36 µs | −92.6% | −9.8% |
| 交替修改灯光、材质与历史权重 | 275 µs | 37 µs | −86.6% | −1.0% |
| 10,000 角色、32 个材质盒、体素和粒子 | 574 µs | 597 µs | +4.2% | +1.3% |

稳定光照时四层共 24 次 Dispatch 降至 4 次，额外占用 1,920 KiB 的预混合结果缓存。交替编辑时 1,440 次层更新中有 1,008 次重放，离屏总耗时只有三轮下降。动态光照没有相同的复用机会。上述结果仅适用于当前设备和负载。

单独切换布局后，16 字节版本在 1,000 和 10,000 角色的动态密集场景中，比 12 字节版本的 GI 耗时分别低 2.6% 和 2.1%，但比上一版仍高 2.7% 和 2.1%。对齐只能解释部分回退。四层稳定输入时，两种布局的 GI 都约为 36 µs，16 字节版本的临时缓冲多 360 KiB。以上数据来自单独运行的 `--layout` 套件。

## 上一版融合内核实测

2026-12-15 在 Apple M1 Max、Metal、960 × 800 离屏、四层每帧更新条件下执行 `--fusion`。
表内为各轮 GI 时间 P50 的中位数。最后一列关闭统计并以同轮 `mlir-both` 为基准，取六轮离屏耗时变化率的中位数。

| 角色 | 材质盒 | 反弹 | 上一版 GI | 融合并缓存后的 GI | 离屏耗时变化 |
| ---: | ---: | ---: | ---: | ---: | ---: |
| 1,000 | 1 | 5 | 0.281 ms | 0.268 ms | +1.9% |
| 1,000 | 32 | 5 | 0.711 ms | 0.485 ms | −7.8% |
| 10,000 | 1 | 5 | 0.371 ms | 0.356 ms | +3.1% |
| 10,000 | 32 | 5 | 0.798 ms | 0.572 ms | −3.4% |
| 1,000 | 128 | 12 | 4.029 ms | 1.445 ms | −23.9% |

压力场景中单独融合、单独缓存、组合的 GI 配对降幅分别为 2.2%、63.9%、64.2%。
相同场景由 Rust 生成相同计划时 GI 降幅为 64.1%。收益主要来自减少反复的材质计算。
测试期间有并行编译活动。10,000 角色、32 个材质盒时，GI 六轮都更快，离屏总耗时仅三轮更快。
小场景应单独评估额外存储及带宽成本，暂不据此设置跨设备通用阈值。
