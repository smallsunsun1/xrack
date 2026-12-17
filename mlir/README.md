# XRack 的 MLIR 代码

[统一场景与可选 XRG 优化](docs/UnifiedScene.md)介绍游戏开发入口、默认 Rust 规划器、MLIR 开关和 Ironwood 对照方法。

从 [UI 编译流程](../docs/architecture.md#mlir-pipeline) 或 [渲染图与着色器实验](docs/RenderGraph.md) 进入。
三个方言沿用 LLVM/MLIR 的目录约定。公共声明和 TableGen 定义在 `include/`，C++ 实现在 `lib/`，命令行入口在 `tools/`。

| 方言 | 定义 | 实现 | Pass |
| --- | --- | --- | --- |
| `xr`，UI 组件、属性与表达式 | [Xrack.td](include/xrack/Dialect/XR/IR/Xrack.td) | [XR/IR](lib/Dialect/XR/IR) | [定义](include/xrack/Dialect/XR/Transforms/Passes.td) · [实现](lib/Dialect/XR/Transforms) |
| `xrg`，渲染任务、依赖与光照调度 | [XRG.td](include/xrack/Dialect/XRG/IR/XRG.td) | [XRG/IR](lib/Dialect/XRG/IR) | [XRG/Transforms](lib/Dialect/XRG/Transforms) |
| `xrs`，计算内核与着色器运算 | [XRS.td](include/xrack/Dialect/XRS/IR/XRS.td) | [XRS/IR](lib/Dialect/XRS/IR) | [XRS/Transforms](lib/Dialect/XRS/Transforms) |

[手写 WGSL 窗口循环优化](docs/Window.md)说明 SSAO 的循环展开、边界检查和条件选择，附七条路径的 GPU 测量。[动态工作组选择](docs/DynamicWindows.md)比较同一程序在连续负载变化时的执行成本。

[多 Pass 图像规划](docs/ImageGraph.md)介绍帧内颜色特效的依赖重写、执行顺序选择和临时纹理复用。

[跨 Shader 融合](docs/EffectFusion.md)说明 XRG 如何识别单消费者颜色链，XRS 如何将手写特效编译为一次绘制。

[邻域采样与自动分块](docs/Neighborhood.md)从手写双向模糊出发，比较片元重算、Compute 共享内存和按 GPU 时间选择融合深度的收益。

[跨设备成本模型与前向视图](docs/ForwardView.md)说明如何联合调度环境光遮蔽、阴影与主场景，以及怎样在 Ironwood 中复测整帧。

[整帧性能选择与镜头切换](docs/FrameProfile.md)说明如何用 Ironwood 校准可选渲染器、回收多个视口和 UI 的闲置纹理并记录设备实测数据。

[视口、GpuWorld 与渲染图](docs/MixedVisibility.md)沿实际调用链解释三个层次，包含混合实例剔除与增量缓存的验证方法。另见 [UE 5.9 渲染能力对照](docs/UnrealRendering.md)。

## 从哪里修改

- **操作和验证规则**写在对应方言的 `IR/`。XR 的控件、绑定、回调、几何和物理验证器集中在 [IR/Verify](lib/Dialect/XR/IR/Verify)。[属性分析](lib/Dialect/XR/Analysis/PropertyAnalysis.cc) 供多个变换共享。
- **优化算法**写在所属方言的 `Transforms/`。XR 的[常量折叠](lib/Dialect/XR/Transforms/ConstantFolding.cc)、[几何折叠](lib/Dialect/XR/Transforms/GeometryFolding.cc)、[场景规划](lib/Dialect/XR/Transforms/ScenePlan.cc)和[视觉缓存](lib/Dialect/XR/Transforms/VisualCache.cc)各自独立。
- **Pass 的选择与顺序**集中在 [XrackPipeline.cc](lib/Pass/XrackPipeline.cc) 和 [RenderPipelines.cc](lib/Pass/RenderPipelines.cc)。前者通过 TableGen 生成的工厂函数装配 XR Pass，后者装配 XRG 调度、光照优化和 XRS 着色器优化。
- **输出格式**由 [ExecutionPlan](lib/Target/ExecutionPlan/Bytecode.cc) 和 [Naga IR 后端](docs/Naga.md)负责。XRS 的 [C++ 指令编码](lib/Target/Naga/Instructions.cc)供离线工具和运行时共享，Rust 侧[构造 Naga 模块](bindings/rust/graph/naga_ir.rs)。
- **跨语言接口**由 [include/xrack-c](include/xrack-c) 和 [lib/CAPI](lib/CAPI) 定义和实现。共享 MLIR 上下文及 SSA 生命周期封装位于 [xrack-mlir](../crates/xrack-mlir/src/module/builder.rs)。实验渲染图的 Rust 声明、编译入口和缓存位于 [bindings/rust](bindings/rust)。
- **生成工具**包括 [XR 表生成器](tools/xrack-tblgen) 和 [Rust Operation Builder 生成器](tools/rust-op-tblgen)。[MLIR 语言服务器](tools/xrack-mlir-lsp-server) 目录内包含上游补丁和仓库规则。
- **测试与基准**分别见 [XR 操作目录检查](test/Dialect/XR/operation_schema_test.rs)、[文件级 IR 用例](../tests/pass_cases)、[图计划测试](bindings/rust/graph/tests.rs)和[性能对照脚本](benchmarks/render_graph.py)。

## 构建边界

[build/xr.bzl](build/xr.bzl) 和 [build/render.bzl](build/render.bzl) 分别声明 UI 和渲染相关库。
[BUILD.bazel](BUILD.bazel) 保留 UI 编译器、绑定生成、SDK 发布和 LSP 的 Bazel 入口。
[xrg/BUILD.bazel](xrg/BUILD.bazel) 提供渲染工具和兼容目标。用 [xrs-shader](docs/Authoring.md) 导入手写 WGSL、检查 MLIR 或导出可编辑的 WGSL。`//mlir/xrg:xrg-opt`、`//mlir/xrg:plan_bench` 可继续使用。

构建生成的 C++ 头文件和 TableGen 片段跟随 `include/` 层级。Rust 的 `xrg_ops.rs`、`xrs_ops.rs`、`plans.rs`、离线的 `xrs_ir.rs` 或实时编译用的 `xrg_ffi.rs` 位于 `$(bazel info bazel-bin)/mlir/bindings/rust/`，不要直接修改。

```sh
export CARGO_BAZEL_ISOLATED=false
bazel test //mlir:operation_schema_test //tests:mlir_pass_test \
    //tests:mlir_filecheck_test //tests:mlir_lsp_test
bazel test --define=xrg_live=true //mlir/xrg:plan_test \
    //mlir/xrg:builder_types_test //crates/xrack-renderer-wgpu:xrs_shader_test
bazel build //mlir/xrg:xrg-opt //mlir/xrg:plan_bench
```

查看实际的 GPU 对照方法和编译开关，请参阅[渲染图文档](docs/RenderGraph.md)、[XRS 逐像素算子融合](docs/RenderGraph.md#xrs-逐像素算子融合)、[二维滤波与工作组分块](docs/TileFusion.md)、[运行时选择和材质图](docs/AdaptiveRendering.md)及[工作组编译与调优](docs/Workgroup.md)。
