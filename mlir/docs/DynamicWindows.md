# 在负载变化时选择 SSAO 工作组

同一份 [SSAO Shader](../../crates/xrack-renderer-wgpu/src/scene3d/occlusion.wgsl) 在空白区域会提前结束。即使分辨率、滤波半径和渲染图都没变，有效像素的分布也可能改变最快的工作组形状。实验渲染器可以直接测量 GPU 耗时并调整选择。

## 开启实验

用 `--define=xrg_live=true` 构建依赖 `//crates/xrack-renderer-wgpu:xrg_renderer` 的目标。运行前可设置

```sh
export XRACK_XRG_AO=tune
export XRACK_XRG_COMPILE=async
export XRACK_XRG_PROFILE_CACHE="$HOME/.cache/xrack/profiles"
export XRACK_XRG_TRACE=1
```

仅第一项用于开启调优。其余三项依次开启后台编译、磁盘决策缓存和诊断。原来的 `predicate` 等[固定策略](Window.md)不参与调优。未启用时沿用手写路径。

## 哪些变化需要重编译

| 变化 | 处理 |
|---|---|
| 柔化参数变化，半径不变 | 只更新 uniform |
| 首次进入新半径 | 用 MLIR 编译一次窗口循环，之后缓存 Naga 模块 |
| 工作组变化 | 复用同一模块，修改计算入口的工作组尺寸，按需创建设备管线 |
| 分辨率变化 | 单独记录测量结果，复用现有的程序和管线 |
| 同一尺寸下内容变化 | 用 GPU 时间戳检测成本变化，必要时复测 |

[窗口模块](../bindings/rust/graph/naga_ir/window.rs)提供 `workgroup_variant`。仅调整已特化的入口，拒绝依赖局部线程编号、共享内存、同步或未分析函数调用的改组请求。调用方仍须保证不同输出像素相互独立，边缘线程受尺寸保护。SSAO 的原始入口符合这两个条件。绑定和原先的半径、边缘回退都保留。实际调度对两个方向按所选工作组分别向上取整。

[调优逻辑](../../crates/xrack-renderer-wgpu/src/scene3d/occlusion/windows.rs)按设备实例管理半径 1 和 2 两个程序，每个最多建立 8×8、16×4、32×4 三条 Compute 管线。三种候选共用相同的 MLIR 优化组合。分辨率和内容变化不会导致每帧编译。没有可用 GPU 时间戳或设备限制不允许比较时使用固定 8×8。后台编译尚未完成时，优先用已就绪的管线，回退调用不作为未就绪候选的计时。

## 什么时候切换

- [选择器](../bindings/rust/graph/adaptive.rs)按实际 AO 缓冲尺寸和半径保存最多 16 组记录。每次真实柔化只执行一个方案。复用视口统计时间戳，未开启统计时使用独立的异步回读槽。
- 三个候选各预热一次，六轮平衡轮换。若候选耗时中位数比当前方案低超过 5%，且赢得至少四轮，则再测四对新样本，至少赢三对且仍快超过 5% 才切换。若优势在 2% 至 5% 之间，则初测六轮和复核四对均须全胜，复核的优势仍须超过 2%。
- 稳定后每 12 次可采样调用抽查。若耗时连续两次朝同一方向改变超过 25%，重新比较。更快也会触发复测，因为空白区域增加可能改变不同工作组的相对表现。即使稳定，约 240 次可采样调用后也会再次校准。Bloom 沿用原有的 60/600 次节奏及 5% 门槛。
- [共享缓存](../../crates/xrack-renderer-wgpu/src/scene3d/xrs_profile.rs)按设备、驱动、后端、限制、版本、源码、调优策略和候选尺寸区分。AO 与 Bloom 使用不同文件。命中时只恢复工作组和耗时基线，约 24 次可采样调用后重新比较。缓存不包含 GPU 可执行文件。异步读写不阻塞渲染，读取失败、超时、校验失败或候选无效时重新校准。并发写入以最后一次原子替换为准。

## Apple M1 Max 实测

Metal 离屏测试执行真实的 `AmbientOcclusion::evaluate`，输入是合成的 AO 和深度缓冲。依次切换稠密图、块状空洞、纵横比、滤波半径和不对齐的斜线轮廓。调优器看不到场景标签。每个进程连续经历十段负载，每段 120 次，柔化参数随调用变化。10 个进程共 12,000 次动态选择和 60,000 条 GPU 时间戳。每个进程中的动态实例始终只编译两份 MLIR 程序、最多生成六条 GPU 管线。

| 路径 | 全部柔化 GPU 累计 | 单次 GPU 平均 | 单次 CPU 录制平均 |
|---|---:|---:|---:|
| 原始 WGSL | 3354.49 ms | 279.54 µs | 27.38 µs |
| 固定 8×8 | 1389.94 ms | 115.83 µs | 30.52 µs |
| 固定 16×4 | 1359.52 ms | 113.29 µs | 30.55 µs |
| 固定 32×4 | 1412.53 ms | 117.71 µs | 30.56 µs |
| 动态选择 | 1347.93 ms | 112.33 µs | 32.62 µs |

累计结果包含预热、探索、复核和切换。动态选择相对固定 8×8 的 GPU 时间下降 3.02%，相对最佳固定 16×4 下降 0.85%，后者在十次中有两次更快。动态策略的平均 CPU 录制比固定 16×4 多约 2.07 µs。CPU 统计涵盖首次同步建管线及每次调用的绑定、决策和录制，不含测试等待、视口统计收尾和 GPU 执行。CPU 与 GPU 可重叠，不能将两组时间直接相加推算帧率。相对原 WGSL 的大部分收益来自 [MLIR 窗口优化](Window.md)。

以每段最后 40 次调用的配对降幅中位数观察，1920×1080、3×3 的块状空洞阶段比固定 8×8 快 18.33%，切回稠密图后慢 0.09%。5×5 块状空洞阶段快 2.65%。这些尾段数据保留当时的实际选择和复测，不保证所有样本都已稳定。10 组输入的结果无法覆盖任意场景与其他硬件。动态模式保留为可选项。

## 验证

```sh
export CARGO_BAZEL_ISOLATED=false
bazel test --config=fast-ui --config=xrs-wgsl --test_output=errors \
  --test_env=XRACK_XRG_AO=tune --test_env=XRACK_XRG_COMPILE=async \
  //mlir/xrg:plan_test //crates/xrack-renderer-wgpu:xrs_pixels_test \
  //crates/xrack-renderer-wgpu:xrg_renderer_test
bin="$(bazel info --config=fast-ui --config=xrs-wgsl bazel-bin)/crates/xrack-renderer-wgpu"
out="$(mktemp -d)"
"$bin/xrs_pixels_test" --nocapture workgroup_variants_keep_output
"$bin/xrs_pixels_test" --ignored --nocapture benchmark_groups > "$out/groups.log"
for n in 0 1 2 3 4 5 6 7 8 9; do
  XRACK_AO_ROUND="$n" "$bin/xrg_renderer_test" --ignored --nocapture \
    benchmark_dynamic_windows > "$out/sequence-$n.log"
done
for phase in write read; do
  XRACK_TEST_AO_DIR="$out/cache" XRACK_TEST_AO_PHASE="$phase" \
    "$bin/xrg_renderer_test" --nocapture tune_real_windows_and_restore
done
```

[工作组回读测试](../../crates/xrack-renderer-wgpu/xrs_window_test.rs)覆盖两个半径、四组含边缘的输入和八个工作组形状，最大 AO 绝对误差 2.3842×10⁻⁷，深度与头部一致。[动态对照](../../crates/xrack-renderer-wgpu/src/scene3d/occlusion/windows/tests.rs)使用同步编译，五条路径按平衡顺序轮换，每次提交后等待并回读一个真实 Pass 的时间。测试基准刻意不加载磁盘决策，后台编译和跨进程恢复由单独测试覆盖。跨进程测试中等待缓存队列完成，第二进程首次调用恢复了 32×4，仅创建一条管线。实际异步 I/O 调度可能让首次命中推迟。
