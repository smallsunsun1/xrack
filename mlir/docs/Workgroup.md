# XRS 工作组编译与调优

## 从滤波链到 Naga

原有 [Rust 滤波器声明](../bindings/rust/graph/tiles.rs)和 XRS 的采样语义继续使用。新的步骤把融合入口的控制流和中间图像访问放进 MLIR。独立调度、第一次外部纹理采样和高亮函数仍由 Naga 后端与宿主库提供。

1. [TileFilters](../lib/Dialect/XRS/Transforms/TileFilters.cc) 从输出向前传播每一层的采样范围，计算每一级窗口、需要额外读取的边缘以及所有共享数组的总大小。最多支持七个连续滤波器。对只有中心采样且步长为 1 的尾部阶段，直接把生产者的值交给同一线程，保留 RGBA16Float 舍入，省去中间存储和屏障。
2. [Workgroup](../lib/Dialect/XRS/Transforms/Workgroup.cc) 构造 `func.func @xrs_fused`。线程、工作组与输出坐标来自 `gpu.thread_id`、`gpu.block_id`、`gpu.global_id`。通过 `scf.for` 分工填充窗口，用 `memref.alloca`、`memref.store`、`memref.load` 和 GPU 工作组地址空间表示共享内存。同步使用 `gpu.barrier`，输出边界由 `scf.if` 保护。滤波权重使用 `vector.broadcast` 和 `arith` 浮点运算。每轴分别检查边缘采样范围，避免线性地址仍在分配内却跨行。只在同一只读阶段复用相同位置的加载。
3. [导出器](../lib/Target/Naga/Schedule.cc) 在标准 CSE 后检查分配和读写顺序。要求每个共享数组由一个循环覆盖，使用对应的归纳变量写入，所有线程经过同一个工作组屏障后才允许读取。拒绝条件屏障、重复写入、未知操作或共享内存总量不一致。适用范围为本项目的结构化滤波子集。
4. [Schedule.td](../include/xrack/Target/Naga/Schedule.td) 描述操作编号、SSA 引用和立即数。[TableGen 后端](../tools/rust-op-tblgen/main.cc)生成 C++ 枚举和 Rust 的 `Step<V>` 读取器。[Rust 后端](../bindings/rust/graph/naga_ir/schedule.rs) 访问指令并建立 Naga 作用域，离开区域后清除局部值和循环变量。Naga 验证模块后再反射绑定。

## 使用多阶段融合

`naga_ir::tiles` 提供已有的两级分阶段与融合入口。`naga_ir::cascade` 生成一个只写最终图像的融合入口。传入已解析的 Bloom 库、线程预算和共享内存预算。输入纹理必须按累计步长整除，输出纹理尺寸需与累计降采样倍率匹配。

```rust
use xrg_plans::graph::{naga_ir, tiles::Filter::*};

let filters = [Extract, BlurX, BlurY, ReduceHigh];
let program = naga_ir::cascade(&filters, 128, 16_384, &library, true)?;
assert_eq!(program.group, [8, 4]);
assert_eq!(program.shared_bytes, 11_840);
assert_eq!(program.dispatch([68, 36]), Some([3, 3]));
assert_eq!(program.dispatch([67, 35]), None);
```

### 从 Render Graph 选择融合范围

在 Rust 中用 `Op::Filter` 标记一个纯滤波任务。输入是导入图像或一个不可变的图像版本。[FilterChains](../lib/Dialect/XRG/Transforms/FilterChains.cc) 在 XRG 调度和死任务消除后扫描相邻任务。函数名、任务标签和图像名称不参与判定。每个起点最多检查七个算子。在下一项读取其他图像、存在非滤波任务或需要导出内部结果时停止。首层允许额外写回一次，最后一层总是写回。图的输出与活跃读取者都计入使用次数。候选可能重叠，执行器只能选择不相交的区间。

导出的 `ExecutionPlan.filters` 中每项记录起始位置、最大深度和首层写回。Rust 用一份独立的活跃消费者统计核对计划。只有明确声明为纯操作的图像版本才允许融合。含可变别名或读写顺序约束的 `access` 拒绝 `Op::Filter`。

实际 Bloom 金字塔中，`XRACK_XRG_BLOOM=tile` 在图允许、输入宽高可被 8 整除且设备预算充足时合并高亮提取和两次降采样。三层的 `mask=4` 只写最后一层，`mask=5` 通过 `naga_ir::cascade_with_output` 同时写回第一层和最后一层。若第二层也要参与重建，就只融合前两级。三层融合仍需创建供后续重建使用的附件。通用七阶段链路由独立 API 提供。在线比较固定覆盖金字塔前两级。

### 可选的后台编译

在实时实验渲染器上设置 `XRACK_XRG_COMPILE=async`。[编译槽](../../crates/xrack-renderer-wgpu/src/scene3d/xrs_compile.rs)分别缓存图计划、Naga 程序和设备 Compute 管线。同一槽只提交一次。Tokio 阻塞线程在工作线程自己的 MLIR 上下文中编译。结果发布前继续走既有片元绘制，发布后在下次请求读取。已经释放的设备缓存不会重新接收结果。失败也会被记住，避免每帧尝试同一份错误输入。

后台模式覆盖[逐像素特效链](EffectFusion.md)、[邻域采样和共享内存分块](Neighborhood.md)、原生 Bloom 前缀和 [SSAO 柔化](Window.md)。材质和调色库首次加载仍同步执行。编译产物只在当前实例内复用。下节的跨进程缓存只保存性能决策。管线未准备好的调用会退回采样请求，不计作一次有效预热或 GPU 读回失败。

## 工作组搜索与跨进程缓存

实验渲染器需使用 `--define=xrg_live=true`。默认 Rust 渲染器不包含工作组搜索或磁盘缓存。运行程序前可设置以下环境变量。

```sh
export XRACK_XRG_BLOOM=tune
export XRACK_XRG_TRACE=1
export XRACK_XRG_PROFILE_CACHE="$HOME/.cache/xrack/profiles"
```

- `profile` 使用[原有三路径比较](AdaptiveRendering.md)。`tune` 在融合路径胜出后，再比较 16×8、8×8、16×12 三种工作组。两次比较分别使用独立的时间戳和决策状态，不在同一帧重复执行滤波。尺寸比较同样需要配对中位数超过 5% 的优势及二次复核。设备资源不足以覆盖三个候选时只做路径比较。缺少时间戳支持时使用静态初选。
- 仅在设置缓存目录并能取得 GPU 时间戳时启用[磁盘缓存](../../crates/xrack-renderer-wgpu/src/scene3d/xrs_profile.rs)。每份文件按设备、驱动、后端、资源上限、版本、宿主代码和调优模式隔离，条目再按尺寸、特效参数类别与优化后指令指纹区分。只记录选择和测量基线，不存储 GPU 二进制。每份文件最多 16 条，超过 8 KiB、校验失败、非法耗时和未知策略都忽略。
- 读写在 Tokio 阻塞任务中执行，以临时文件原子替换。渲染线程不会等待磁盘。首次读取未及时完成时先使用初选，超过三次查看仍不可用就重新校准。异步写入为尽力保存，进程立即退出时最后一次更新可能丢失。多个进程同时写入同一缓存文件时，可能仅保留最后一次更新。
- 命中时复用已选策略和耗时基线，仍需为新设备创建管线。已恢复的选择约 60 次可采样调用后先做检查，约 120 次后重新比较，随后恢复普通周期。

### CPU 首次调用实测

在 M1 Max 上用 8 个新进程分别测一次同步和一次后台模式，每个进程交换先后次序。输入 256×128，三级 Bloom，普通质量，`mask=5`，强制 `tile`。测试先创建通用管线、附件并预热片元绘制。每次提交后等待 GPU，首次成功使用融合管线后再采集 12 次热调用。表中为跨进程中位数。

| 路径 | 首次 CPU 录制 | 首次录完融合命令的累计时间 | 已缓存 CPU 录制 |
| --- | ---: | ---: | ---: |
| 同步 | 2.617 ms | 2.618 ms | 2.323 µs |
| 后台 | 0.125 ms | 4.214 ms | 2.292 µs |

后台路径先录制原片元绘制。每次调用仅请求当前已具备输入的下一步编译，连续提交测试里经过 6 至 7 次回退才用到融合管线。累计时间包含中间提交和等待，不能等同于编译器自身耗时。未清空 Metal 驱动缓存，首次创建新管线时波动可能很大。另一次单独观察到从首次请求到录完融合命令约 189 ms。这里衡量的是冷路径对录制线程的影响，未测窗口呈现。

## 复测

```sh
export CARGO_BAZEL_ISOLATED=false
bazel test --config=fast-ui --define=xrg_live=true --test_env=XRACK_XRG_BLOOM=tune \
    //mlir/xrg:plan_test //mlir/xrg:builder_types_test \
    //crates/xrack-renderer-wgpu:xrg_renderer_test \
    //crates/xrack-renderer-wgpu:xrs_pixels_test

bin="$(bazel info --config=fast-ui bazel-bin)/crates/xrack-renderer-wgpu"
samples="$(mktemp -d)"
XRACK_TILE_DUMP="$samples" "$bin/xrs_pixels_test" --nocapture cascades_match cascade_preserves
for round in 1 2 3 4; do
    XRACK_TEST_ASYNC_FIRST=1 "$bin/xrg_renderer_test" --nocapture background_bloom
    "$bin/xrg_renderer_test" --nocapture background_bloom
done
XRACK_XRG_COMPILE=async "$bin/xrg_renderer_test" --nocapture adaptive_bloom
for phase in write read; do
    XRACK_TEST_PROFILE_DIR="$samples" XRACK_TEST_PROFILE_PHASE="$phase" \
    XRACK_TEST_TUNE_NATURAL=1 XRACK_XRG_TRACE=1 \
    "$bin/xrg_renderer_test" --nocapture tune_and_restore_workgroups
done
```

跨进程测试使用全新目录，并仅在测试中等待后台任务完成。未设置 `XRACK_TEST_TUNE_NATURAL` 时，测试预设融合路径来单独验证尺寸搜索。设置后，路径和尺寸都由 GPU 采样决定。如果最佳路径无需工作组调优，第二轮直接恢复该路径。

## Apple M1 Max 实测

在 Metal 上对 256×128 高质量 Bloom 进行独立进程验证。第一进程实测片元、分阶段、融合三种路径的中位数为 108.71、71.65、42.15 微秒。继续比较各组尺寸，16×8、8×8、16×12 分别为 42.50、44.92、42.56 微秒，保留 16×8。第 42 次调用完成两轮选择，共创建四个 Compute 管线变体。第二进程首次调用命中，只创建选中变体。此测试为尽快收集样本在提交后等待，实际渲染异步运行。

另用 5 个进程对两级 Bloom 测量 3,240 条离屏 GPU 时间戳。每组先预热 6 轮，再平衡轮换 36 轮。以下为每格 180 次测量的中位数，单位为微秒。

| 输入 | 原片元 | 两次 Compute | 分块融合 |
| --- | ---: | ---: | ---: |
| 1080p 普通 | 125.94 | 82.06 | 98.79 |
| 1080p 高质量 | 129.06 | 101.46 | 101.04 |
| 4K 普通 | 354.46 | 354.29 | 448.29 |
| 4K 高质量 | 382.17 | 428.17 | 463.56 |

首次编译双阶段图的中位数约 1.44 毫秒，复用上下文重复编译的中位数约 307 微秒，其中优化阶段约 168 微秒。增加标准方言和分析有编译成本。测量只覆盖前两级，不包含完整游戏帧或呈现。七种多阶段场景中，融合输出与独立 RGBA16Float 各级执行结果逐字节一致。常规双阶段 Bloom 在部分大尺寸输入上仍有一个半精度刻度的差异。
