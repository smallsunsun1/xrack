# 将多个手写颜色特效融合成一次 GPU 绘制

本文介绍 `XRACK_XRG_EFFECTS=fuse` 的同像素规则。需要融合模糊、共享输入分支或根据 GPU 反馈选择深度时，见[邻域采样和共享内存分块](Neighborhood.md)。

## 规划、编译和执行

假设开发者分别写了[增益](../examples/effects/gain.wgsl)、[色调曲线](../examples/effects/curve.wgsl)、[着色](../examples/effects/tint.wgsl)三个 WGSL 文件，后一层只读取前一层的同一个像素。

| 步骤 | 输入 | 输出 |
|---|---|---|
| 规划 | 三层声明、纹理规格和读写依赖 | 决定保留哪些绘制、按什么顺序执行、哪些结果要写入纹理 |
| 编译 | 保留下来的阶段、手写 Shader 和设备能力 | 将三层组合成一个片元入口，验证 Naga 模块并创建 wgpu 管线 |
| 执行 | 已就绪的管线、输入纹理和当帧参数 | 在 GPU 上绘制一次，写入最终附件 |

只做[图像规划](ImageGraph.md)时，三项计算不同，仍需 3 次绘制，临时纹理可交替复用。启用融合后，三项计算保留，中间颜色留在片元调用内，省去两次写入和后续采样。当前链只需要 1 张输出纹理。夹在两个三层分组之间的模糊需要读取周围像素，此时保留模糊前后的图像，整条链由 7 次绘制变成 3 次。

## 如何启用

在依赖 `//crates/xrack-renderer-wgpu:xrg_renderer` 的目标上使用 `--define=xrg_live=true`。启动应用前可设置

```sh
export XRACK_XRG_EFFECTS=fuse
export XRACK_XRG_COMPILE=async
export XRACK_XRG_DUMP=1
```

第一项启用融合。第二项可选，启用 Tokio 后台编译。第三项可选，输出 XRG 规划和 XRS 变换前后的 IR。使用 `XRACK_XRG_EFFECTS=mlir` 只做图像规划，`rust` 使用 Rust 参考规划器。默认渲染器保留原来的绘制路径。

[编译槽](../../crates/xrack-renderer-wgpu/src/scene3d/xrs_compile.rs)使用 Tokio 的 `spawn_blocking`，由原生阻塞工作线程处理耗时的同步任务。每份计划只提交一次。工作线程在自己的 MLIR 上下文中分析依赖、构造融合的 Naga IR 并创建设备管线。渲染线程不等待结果，在缓存缺失时仍按原声明绘制。普通路径首次创建设备资源仍可能有成本。后台任务完成后，后续请求读取完整计划和管线，绑定当帧参数并录制 GPU 命令。只在测试代码中显式等待 GPU。

缓存按拓扑、等价分组和参与分析的 Shader 源码区分，上限 16 份。每帧的参数与混合强度仍通过 uniform 上传，保持同一等价分组的动画无需重编译。改写源码会使对应缓存失效。缓存只在当前 Effects 实例中复用，不保存驱动二进制。

## 编译器怎样判断可以融合

1. [Naga 导入器](../bindings/rust/graph/naga_ir/effects.rs)解析完整的宿主特效模块。识别 `scene_effect(uv: vec2f) -> vec4f`，要求 `scene_color` 直接接收当前 UV。允许不可变局部值、标量与向量运算、构造与类型转换、局部条件分支、`scene_size()` 和 `scene_effect_parameters()`。未知调用、偏移或重排 UV、导数、直接纹理访问、可变状态和 discard 均不参与融合。
2. [XRG 的 xrg-fuse-images](../lib/Dialect/XRG/Transforms/Images.cc) 在去重后、调度和纹理分配前运行。只合并相邻、同规格、上游仅有一个使用者的可融合节点。参与的绘制最多读取一个图像输入。导出、共享读取和外部写入构成边界。每组 2 至 8 层，较长的链分组执行。Rust 参考实现独立复核融合链接和槽位。
3. [XRS](../include/xrack/Dialect/XRS/IR/XRS.td) 使用 `xrs.apply_effect` 表达函数调用，`xrs.materialize` 表达图像边界，`xrs.half_color` 保留 RGBA16Float 存储转换。[像素融合 Pass](../lib/Dialect/XRS/Transforms/PixelFusion.cc)消除不再需要的图像边界。各层通过 Naga 句柄与独立作用域连接。中间层仍按原有顺序处理 alpha 限幅、预乘、强度混合、半精度舍入和下一层读取时的反预乘。
4. [实际执行器](../../crates/xrack-renderer-wgpu/src/scene3d/custom_effect/graph.rs)使用首层的输入路由与末层的输出目标。融合入口沿用原有绑定。第 2 号 uniform 保留 48 字节宿主前缀，之后按阶段顺序追加 `vec4f(parameters.xyz, strength)`，每层 16 字节，包含首层。宿主前缀的 strength 使用首层强度。

只在帧内 RGBA16Float 颜色链上尝试融合。图中不满足条件的普通 Pass 可以独立绘制。需要历史、外部输入、时钟、深度、命名 uniform 等能力的链沿用原执行器。生成或设备验证失败时回到保留图像的计划，原 Shader 无效时按原有错误处理路径执行。仅在 Metal 硬件上完成数值对照。其他后端的半精度转换和纹理过滤可能存在末位差异。

## 查看生成代码

每个输入文件都是独立的 `scene_effect`，函数名可以相同。离线模式假设用户选择了同尺寸、单消费者的颜色链，会拒绝无法证明的采样方式。另存到新文件即可编辑。

```sh
export CARGO_BAZEL_ISOLATED=false
bazel build --config=fast-ui --config=xrs-wgsl //mlir/xrg:xrs-shader
tool="$(bazel info --config=fast-ui --config=xrs-wgsl bazel-bin)/mlir/xrg/xrs-shader"
out="$(mktemp -d)"
for emit in before after wgsl; do
  "$tool" --kind effects --metal --emit "$emit" \
    -i mlir/examples/effects/gain.wgsl \
    -i mlir/examples/effects/curve.wgsl \
    -i mlir/examples/effects/tint.wgsl > "$out/chain.$emit"
done
```

`--metal` 选择 Metal 存储舍入模拟，省略时采用 Naga 的半精度量化操作。运行时直接提交 Naga 模块，无需源码导出配置。

## Metal 离屏实测

Apple M1 Max。每个进程执行三条路径，先回读完整输出，再预热 6 轮、平衡轮换 24 轮。6 个进程、4 组链、3 个分辨率，共 5,184 条热路径计时。下表为 GPU 各 Pass 耗时之和的中位数，单位为微秒。降幅按同轮的 `1 − 融合 / 只规划` 取中位数。

| 场景 | 尺寸 | 原顺序 | 只规划 | 开启融合 | 相对只规划 |
|---|---|---:|---:|---:|---:|
| 增益、曲线、着色 | 1920×1080 | 362.50 | 367.06 | 163.92 | 54.83% |
| 增益、曲线、着色 | 3840×2160 | 1489.96 | 1499.13 | 443.10 | 70.30% |
| 六层带强度混合 | 1920×1080 | 799.60 | 813.31 | 272.40 | 66.01% |
| 六层带强度混合 | 3840×2160 | 5263.81 | 5257.65 | 873.48 | 83.37% |
| 七层含模糊 | 1920×1080 | 782.29 | 787.96 | 623.08 | 20.22% |
| 七层含模糊 | 3840×2160 | 6376.27 | 6402.52 | 2195.92 | 65.41% |
| 无可融合阶段的分支图 | 3840×2160 | 6294.19 | 2904.35 | 2917.62 | −0.29% |

六层 4K 案例的附件从两张变成一张，首次逻辑分配减少 63.28 MiB。图片回读覆盖 72 组，原顺序、只规划和融合输出逐通道一致。无可融合阶段时没有稳定的额外加速。基准使用合成输入和真实的 Effects::render，各路径采用同步编译，系统驱动缓存未清空。结果不代表完整游戏帧时间。后台切换、参数变化与无效 Shader 另有回归。

```sh
bazel test --config=fast-ui --define=xrg_live=true \
  --test_env=XRACK_XRG_EFFECTS=fuse --test_env=XRACK_XRG_COMPILE=async \
  //mlir/xrg:plan_test //crates/xrack-renderer-wgpu:xrg_renderer_test
out="$(mktemp -d)"
bin="$(bazel info --config=fast-ui --define=xrg_live=true bazel-bin)/crates/xrack-renderer-wgpu/xrg_renderer_test"
XRACK_XRG_DUMP=1 "$bin" --nocapture --test-threads=1 custom_effect::graph::tests::fusion
for n in 0 1 2 3 4 5; do
  XRACK_EFFECT_ROUND="$n" "$bin" --ignored --nocapture benchmark_point_fusion > "$out/run-$n.log"
done
```

完整夹具和断言见[融合回归与性能对照](../../crates/xrack-renderer-wgpu/src/scene3d/custom_effect/graph/tests/fusion.rs)。
