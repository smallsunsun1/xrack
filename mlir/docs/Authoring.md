# 手写 WGSL、MLIR 优化与源码导出

人或代码助手可以直接提交 WGSL。默认渲染器保持原来的手写路径。实时实验渲染器直接提交 Naga IR，离线工具可以把最终模块导出成可编辑的 WGSL。

[跨 Shader 融合](EffectFusion.md)支持将多个独立的手写 `scene_effect` 函数合成一个片元入口，并通过 `xrs-shader --kind effects` 导出源码。使用 `--engine compute` 或 `--engine raster` 可为[整数邻域采样](Neighborhood.md#导出和复测)导出独立计算或片元入口。

## 写一个后处理函数

[示例](../examples/grade.wgsl)给红色通道加一条曲线，并轻微压低蓝色。调色入口接收 LUT 之后、输出编码之前的颜色。它保留输入 alpha。

```wgsl
fn warm_curve(x: f32) -> f32 {
    let c = max(x, 0.0);
    return min(1.0, c + 0.12 * (c * c) / (1.0 + c * c));
}

fn xrs_grade(color: vec4f) -> vec4f {
    if color.a == 0.0 {
        return color;
    }
    return vec4f(warm_curve(color.r), color.g, color.b * 0.92, color.a);
}
```

构建依赖 `//crates/xrack-renderer-wgpu:xrg_renderer` 的实验应用时传入 `--define=xrg_live=true`。启动前配置路径。

```sh
export XRACK_XRG_POST=mlir
export XRACK_XRG_GRADE="$PWD/mlir/examples/grade.wgsl"
export XRACK_XRG_FUNCTIONS=warm_curve
```

- 省略 `XRACK_XRG_FUNCTIONS` 时直接使用整个手写调色库。指定逗号分隔的函数名时把这些函数导入 XRS 优化。示例中的 `c * c` 由两次乘法合并为一次。包含分支的 `xrs_grade` 继续采用 Naga 前端的函数体。
- [渲染器](../../crates/xrack-renderer-wgpu/src/scene3d/postprocess.rs)首次使用时读取文件，进程内缓存已验证的库和各个特效组合。更改文件或开关后重启程序。当前没有文件热更新。只适用于受信任的本地 Shader。
- 调色文件必须可以独立验证，提供 `fn xrs_grade(color: vec4f) -> vec4f`。允许局部变量、分支、普通函数调用。禁止新增全局变量、入口、override、设备扩展、导数和 discard。手写库与宿主 WGSL 在前端一起解析，名称不得冲突。XRS 用一条 `xrs.grade` 指令表达调用，融合后仍为一次绘制。
- 导入失败时，渲染器记录诊断，改用完整手写调色库。若文件本身无效，就禁用自定义调色。命令行严格检查指定的函数，失败时退出并给出诊断。
- 材质可设置 `XRACK_XRG_MATERIAL=import`，直接从网格 WGSL 导入 Fresnel、GGX 和存在时的 `sheen_scattering`。`mlir` 继续使用 Rust 的类型化声明。两者都保留其他手写函数。

## 导出、修改和再次导入

```sh
export CARGO_BAZEL_ISOLATED=false
bazel build --config=fast-ui --config=xrs-wgsl //mlir/xrg:xrs-shader
tool="$(bazel info --config=fast-ui --config=xrs-wgsl bazel-bin)/mlir/xrg/xrs-shader"
shader=crates/xrack-renderer-wgpu/src/scene3d
out="$(mktemp -d)"

"$tool" -i mlir/examples/grade.wgsl -f warm_curve --emit before > "$out/before.mlir"
"$tool" -i mlir/examples/grade.wgsl -f warm_curve --emit after > "$out/after.mlir"
"$tool" -i mlir/examples/grade.wgsl -f warm_curve > "$out/grade.wgsl"
"$tool" -i "$out/grade.wgsl" -f warm_curve --emit after > "$out/reimport.mlir"

"$tool" --kind display --mode 7 -i "$shader/display_color.wgsl" \
    -i "$shader/tone_map.wgsl" --grade "$out/grade.wgsl" -f warm_curve > "$out/display.wgsl"
"$tool" --kind bloom -i "$shader/bloom.wgsl" --high > "$out/bloom.wgsl"
```

[命令行](../tools/xrs-shader/main.rs)的 `--kind library` 是默认模式。可以输入完整 WGSL 模块，保留其入口，只优化指定函数。只想检查手写源码时使用 `--emit naga`。显示模式的特效位依次为 Bloom、LUT、镜头光晕。组合导出时 `before`、`after` 会分别打印所选标量函数和像素管线的 MLIR 模块。

运行时调色接口接收独立的 `grade.wgsl`。包含设备绑定和入口的完整 `display.wgsl`、`bloom.wgsl` 可用于调试或作为 wgpu Shader 单独加载。Naga Writer 会规范化标识符、排版和常量，注释不会保留。导出时重新解析源码并核对入口阶段、工作组大小及绑定使用情况。名称变化写到标准错误，例如 `xrs_pixel_0` 变为 `xrs_pixel_0_`。使用导出文件创建管线时应采用导出后的名字，并沿用对应的 override 值。

## 导入双层窗口循环

`--kind window` 可以直接从 WGSL 计算入口导入受支持的双层循环、局部状态、缓冲读写和条件分支。用 `--entry` 选入口，`--radius` 给出半径提示，`--strategy` 选择优化组合。详细语义、使用示例、局限和性能对照见 [SSAO 窗口优化](Window.md)。

## 标量函数的导入范围

[WGSL 导入器](../bindings/rust/graph/naga_ir/authored.rs)从已验证的 Naga 模块选择函数，使用 TableGen 生成的 Builder 构造 XRS。每个函数有独立的签名和作用域。[降低与导出](../lib/Target/Naga/Lower.cc)使用标准 `func`、`arith` 和 `math`，运行公共子表达式消除。最后按原句柄与签名替换 Naga 函数体，保留调用者和资源布局。

单次可显式选择 1 至 256 个函数。每个函数最多 32 个 f32 参数，返回 f32。支持有限常量、加减乘除、取负、abs、min、max、pow、sqrt 以及不可变局部表达式。纹理操作、控制流、函数调用、可变状态及向量计算可以留在未选中的 WGSL 函数里。

`--config=xrs-wgsl` 仅给离线构建启用 Naga 30.0.1 的 `wgsl_out` 和导出接口。升级 Naga 或修改外部仓库名时需核对 [.bazelrc](../../.bazelrc) 的 per-crate 匹配路径。实时应用无需此配置。

## 复测

```sh
bazel test --config=fast-ui --config=xrs-wgsl --test_output=errors \
  --test_env=XRACK_XRG_POST=mlir --test_env=XRACK_XRG_MATERIAL=import \
  --test_env=XRACK_XRG_COMPILE=async --test_env=XRACK_XRG_BLOOM=tune \
  //mlir/xrg:plan_test //mlir/xrg:builder_types_test \
  //crates/xrack-renderer-wgpu:xrg_renderer_test \
  //crates/xrack-renderer-wgpu:xrs_pixels_test \
  //crates/xrack-renderer-wgpu:xrs_shader_test \
  //crates/xrack-renderer-wgpu:xrs_gpu_test
```

在 Apple M1 Max 的 Metal 后端上，97×53 的三种输出格式与两种 alpha 设置共 6 组。直接手写调色、导入标量函数、重新导出的 WGSL 分别与独立片元参考比较，18 次 GPU 回读均无通道差异。Fresnel 与 GGX 的各 65,536 组输入也与原函数逐位一致。具体数值适用于这组输入和设备。
