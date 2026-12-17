# XRS 到 Naga IR

普通渲染器由 Rust 直接组织绘制和手写 WGSL。实验渲染器的 XRS 着色器统一生成结构化 Naga IR，通过 `wgpu::ShaderSource::Naga` 提交。[手写 WGSL 与离线导出](Authoring.md)使用 Naga 前端和 Writer。运行时直接使用 Naga 模块。分块融合详见[工作组编译与调优](Workgroup.md)。

[窗口优化](Window.md)支持从 Naga 导入有界双层循环，借助 MLIR 展开、处理边缘和局部更新，再将优化区域写回原始 Naga 模块。

[跨 Shader 融合](EffectFusion.md)支持将多个独立的手写 `scene_effect` 函数合成一个片元入口，并通过 `xrs-shader --kind effects` 导出源码。

## 选择路径

| 构建与运行方式 | 执行内容 |
| --- | --- |
| `//crates/xrack-renderer-wgpu:xrack_renderer_wgpu` | 默认直接渲染，保留手写 Shader 与原有设备缓存 |
| `xrg_renderer` 和 `XRACK_XRG=mlir-auto` 或 `mlir-aligned` | 构建时运行 MLIR，程序加载结构化指令，分别使用 12 字节和 16 字节 RGB 存储 |
| `xrg_renderer` 和 `XRACK_XRG=live-rust` | Rust 在运行时调度渲染图，GI 使用构建时优化的 XRS 指令 |
| 额外指定 `--define=xrg_live=true` 与 `XRACK_XRG=live-mlir` | 进程内构图、优化、生成 GI 的 Naga 模块 |
| 额外指定 `--define=xrg_live=true` 与以下特效开关 | 分别启用材质、逐像素后处理和 Bloom，可独立组合 |

```sh
export XRACK_XRG_MATERIAL=mlir
export XRACK_XRG_POST=mlir
export XRACK_XRG_BLOOM=profile
```

Bloom 可用 `split` 或 `tile` 固定计算路径，`auto` 和 `profile` 按[运行时选择策略](AdaptiveRendering.md)选择手写片元或 Naga 计算实现。未启用特效、设备不满足要求或出现可恢复的编译错误时保留手写路径。显式请求运行时 GI 编译但缺少编译器时会报错。

## 编译边界

1. [TableGen 定义](../include/xrack/Dialect/XRS/IR/XRS.td)生成有类型的操作构造器。Rust 声明构图，MLIR 校验和运行[优化管线](../lib/Pass/RenderPipelines.cc)。
2. [指令定义](../include/xrack-c/ShaderIR.h)和[操作编码](../lib/Target/Naga/Instructions.cc)描述 SSA 值的依赖和立即数。[实时接口](../lib/Target/Naga/Lower.cc)在上下文有效期内导出记录，Rust 立即复制。离线 GI 在 `plans.rs` 内生成入口表和同一格式的记录，最终应用无需链接原生 MLIR。离线和实时模式用测试逐条比较操作码和操作数。
3. [Naga 构造器](../bindings/rust/graph/naga_ir/builder.rs)处理表达式求值位置、局部值、函数调用和结构化控制流。模块验证后从入口实际使用的全局变量反射资源绑定。手写 Shader 由 WGSL 前端解析，可以将选定的标量函数导入 MLIR。运行时的动态部分直接构造 Naga IR。最终设备验证由 wgpu 完成。

| 子图 | 实现 |
| --- | --- |
| [PBR](../bindings/rust/graph/naga_ir.rs) | Fresnel 和 GGX 降低为 `func.func`、`arith`、`math` 和 `func.return`。在已解析的网格模块中按名称与签名更换函数体，保留原句柄和调用关系。 |
| [色调映射](../bindings/rust/graph/naga_ir/pixel.rs) | 从每个保留的图像边界反向计算所需的操作，构造片元入口，保留宿主顶点入口。偏移采样有显式边缘钳制。 |
| [Bloom](../bindings/rust/graph/naga_ir/tile.rs) | 根据工作组、共享窗口和采样偏移构建分阶段入口。[工作组 Pass](Workgroup.md)生成融合入口的标准 MLIR 循环、访存和同步，再由 Rust 访问结构化指令生成 Naga。 |
| [GI](../bindings/rust/graph/naga_ir/probe.rs) | 15 个计算入口共用光照与材质查询函数。六邻域扩散保留循环累加顺序，共享内存同步覆盖边界无效线程，历史写入按提交范围裁剪。 |

## 验证

```sh
export CARGO_BAZEL_ISOLATED=false
bazel test --config=fast-ui --define=xrg_live=true \
  --test_env=XRACK_XRG_MATERIAL=mlir --test_env=XRACK_XRG_POST=mlir \
  --test_env=XRACK_XRG_BLOOM=profile \
  //mlir/xrg:plan_test //mlir/xrg:builder_types_test \
  //crates/xrack-renderer-wgpu:xrg_renderer_test \
  //crates/xrack-renderer-wgpu:xrs_shader_test \
  //crates/xrack-renderer-wgpu:xrs_gpu_test \
  //crates/xrack-renderer-wgpu:xrs_pixels_test
bazel test --config=fast-ui //tests:scene3d_test \
  //crates/xrack-renderer-wgpu:xrs_shader_test \
  //crates/xrack-renderer-wgpu:xrs_gpu_test
```

用 `xrg-opt --shader-ir-raw` 和 `xrg-opt --shader-ir` 对照 GI 优化前后的 MLIR。`xrg-opt --emit` 输出构建期的 Rust 数据表。设置 `XRACK_XRG_DUMP=1` 可检查实时 GI 的 IR。若需查看材质、色调映射和分块的生成物，把 `XRACK_MATERIAL_DUMP`、`XRACK_PIXEL_DUMP`、`XRACK_TILE_DUMP` 指向已有目录，并按需运行相应的 GPU 测试或基准。macOS 的 `dump_naga_msl` 可配合 `XRACK_NAGA_DUMP` 导出 Naga 的 Metal 诊断源码。

数值对照以直接渲染为基准。硬件测试覆盖 Fresnel 与 GGX 各 65,536 组输入、8 种显示组合、50 种分块图的资源反射和两种 GI 存储布局。不同硬件上的半精度纹理过滤与浮点收缩可能有末位差异。
