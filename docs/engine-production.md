# XRack 游戏引擎能力与验收边界

从[场景制作面板](../examples/game-editor/stage/README.md)开始，可以使用同一份工程查看材质、粒子、关键帧、程序化布局和从磁盘挂载的分区。平台宿主继续使用原有的 `GameRuntime`，XRG 的 MLIR 编译仍然可选。

## P0 公共能力

| 方向 | 执行入口 | 目前的边界 |
| --- | --- | --- |
| 1. 世界和 ECS | [CompiledWorld](../crates/xrack/src/engine/content.rs) 将 `PersistentId` 映射到分区与本地序号。`Regions` 挂载 `Authored`、姿态、模型和可选固定碰撞体。`resolve_placement` 返回当前实体和可见时的绘制槽位。 | 静态对象和可移动的持久化实体分开管理，避免分区切换时混淆身份。调用方仍需接入游戏自己的动态状态。 |
| 2. 资产编译与缓存 | [Cache](../crates/xrack-game/src/content/cache.rs) 对带长度的有序输入、配方版本和目标计算 SHA-256。对象内容单独散列。可生成线性 RGBA8/BGRA8 Mip 链以及刚性几何页。`RenderAsset::cooked_texture` 读取正方形二次幂纹理并按需转换 sRGB 页。 | 本地文件缓存，调用方提供配方依赖。尚无跨机器缓存服务、硬件纹理压缩和完整的 DCC 导入矩阵。 |
| 3. 大世界 | [Snapshot 和 Edit](../crates/xrack-game/src/content.rs) 按需打开对象块，按命名空间导入 Tiled 区域，跨区移动保留身份。一个提交可以同时发布多个分区。`set_load_group_size` 控制单个 Tokio 工作任务读取的分区数。 | 整份目录索引驻内存。每分区最多 65,536 个对象，单块与目录各有 64 MiB 上限。原关卡编辑器的单地图模式仍有自己的规模限制。 |
| 4. 反射逻辑 | [rules::Graph](../crates/xrack-game/src/rules.rs) 检查数据流和反射写入。[事件脚本](../examples/game-editor/README.md#event-scripts) 支持事件、分支、等待、调用栈和单节点调试。 | 数据流图最多 256 个节点和一个写入端。事件脚本按对象运行，最多 48 个节点、8 个整数变量，支持非递归函数。编辑器只允许写入指定的外观属性。 |
| 5. 技能 | `AbilityPolicy::cast` 在原有技能与效果链上增加分段层级标签、要求、阻止、免疫、驱散和按 tick 到期的叠层。 | 游戏系统需选择策略并传入权威 tick。阻止激活不会消耗法力，也不会启动冷却。 |
| 6. GPU 驻留 | [设备池](../crates/xrack-renderer-wgpu/src/scene3d/world/budget.rs) 在同设备视口和分片间复用完全相同的打包顶点流，哈希命中后再比较原始字节。最后一个租约释放显存。 | 比对副本每设备上限 16 MiB。超限和哈希冲突使用独立缓冲。实际设备统计去重，游戏层预留仍按逻辑资产保守计费。 |
| 7. 诊断 | [FrameHistory](../crates/xrack/src/engine/diagnostics.rs) 的 `audit`、`export_asset_frames` 与 `GameRuntime::write_residency` 按帧、资产、分片、实例、分区和持久 ID 关联。 | GPU 查询异步返回，按实际 GPU 帧号去重。截断、空缺的查询不计入百分位。多视口 GPU 时间之和不能直接视为显示延迟。 |

### 运行已编译的世界

```rust
use std::time::Duration;
use xrack::{
    ecs::Registry,
    engine::{CompiledWorld, GameRuntime},
    game::{GameApp, content::Snapshot, partition::StreamingSource},
};

let world = CompiledWorld::new(Snapshot::open("installed")?);
let mut regions = world.regions(Registry::default(), 256 << 20, 4);
regions.sources.push(StreamingSource::near([0, 0]));
let mut game = GameRuntime::with_stage(GameApp::new(Duration::from_millis(20))?, regions);
world.register_geometry(&mut game.render, 64 << 20, 1.0)?;
game.set_profiling(true);
let sample = game.step()?;
```

持续更新 `game.stage.sources`，调用 `step` 或 `render_frame`，检查 `game.stage.report()` 的等待和失败详情。首步允许异步请求尚未完成。`register_geometry` 同步加载指定的共享几何预算，适合在关卡准备阶段调用。内容块由后台任务读取。逻辑对象重新进入时应再次查找当前实体，不能长期持有上一次的 ECS 或 GPU 槽位。

## P1 高级能力

| 方向 | 当前实现 | 后续工作 |
| --- | --- | --- |
| 1. 虚拟几何 | [Geometry](../crates/xrack-game/src/content/geometry.rs) 对刚性三角网格做空间排序、逐级顶点聚类和最多 64 个三角形的分页。按位置误差估算及预算选择完整层级，缺页时用更粗的完整层级。把降序阈值交给已有的 GPU LOD 和 Meshlet 路径。 | 目前以完整 LOD 为替换单位。尚无无裂缝层级簇 DAG、GPU 几何缺页请求或通用微三角光栅化。 |
| 2. 虚拟阴影 | [GPU 页表](../crates/xrack-renderer-wgpu/src/scene3d/world/resolve.wgsl) 从实际接收点提出请求，复用驻留页，失效范围包括代理物的新旧位置，超额请求回退到直接查询。 | 只支持沿 +Y 的平行光和轴对齐盒体代理。原生完整网格仍使用原有阴影图集。 |
| 3. GI、反射和距离场 | 同一套 WGSL 对发光盒体计算解析有符号距离，使用有界步进查询一次漫反射和镜面反射，复用 GPU 上的几何缓冲。 | 最多 128 个代理，尚无复杂网格距离场、硬件光追加速结构和表面缓存。 |
| 4. 时域重建 | [resolve::View](../crates/xrack-renderer-wgpu/src/scene3d/world/gpu/resolve.rs) 处理跨分辨率深度引导重建、抖动、运动重投影、反遮挡拒绝、响应掩码和邻域限幅。`LodBudget::adjust_resolution` 可用独立控制器调节源尺寸。 | 原生专项 GPU 通道，需要宿主提供表面数据和运动向量，没有替换普通 SceneView3D 的默认时域处理。 |
| 5. 动画 | [PoseDatabase、IK 与重定向](../crates/xrack-game/src/motion/solver.rs) 提供加权精确近邻、接触约束、两骨 IK、FABRIK 和局部旋转基变换。 | 需要输入动作特征和骨骼映射。全身约束、动作库制作和完整重定向工具仍缺。 |
| 6. AI 与导航 | [NavMesh](../crates/xrack-game/src/navigation/mesh.rs) 从三角形排除陡坡，按毫米精度及高度匹配边，支持动态阻断、单向跨层链接、视锥与遮挡回调、地面群体预测转向。 | 查询时重建可通行图，当前使用门户中点。尚无体素导航烘焙、漏斗平滑和完整大群体调度。 |
| 7. 物理 | [Tires](../crates/xrack-game/src/physics/motors.rs) 可选用内外轮转角、随速转向和前后制动力。`damage_bond` 用累积冲量解除预制碎片关节。`Fabric::collide_sphere` 处理布料球碰撞。 | 需要宿主上报冲量。尚无运行时几何切割、布料自碰撞和完整形变车身。 |
| 8. GPU 特效 | [ParticleProgram](../crates/xrack-renderer-wgpu/src/scene3d/world/forces.rs) 可组合 16 个有序风场、吸引、旋涡、空气阻力及限速操作，更新现有粒子模拟无需重建位置。 | 有界操作序列，尚无通用事件图、任意发射器间通信和带断点的节点调试。 |
| 9. 实时网络 | [Outbox、Inbox](../crates/xrack-game/src/network/snapshots.rs) 补充有界 UDP 运动快照。支持优先级、等待加权、过期包丢弃、可见对象过滤、插值和有限预测。 | 需通过可靠通道同步实体和时间线，过滤新基线之前的 tick。裸 UDP 适用于本地测试或可信链路，公网需要受保护的数据报传输、拥塞控制和广域压测。 |

### GPU 接入约定

`xrack::renderer::gpu_world::resolve::View` 按相机创建，源和目标独立分配。生产者写入 `input()`，每个像素 64 字节，含世界位置、线性深度、法线、粗糙度、线性反照率、响应掩码、运动 UV 和视线斜率。通过 `set_scale` 改变源尺寸后按新尺寸紧密排列。`encode` 记录需求、页映射、更新阴影页、着色和重建命令，输出 RGB 与线性深度的四通道浮点缓冲。在两帧内消费该缓冲。切镜头用 `cut`，放弃录好的命令时调用 `reset`。宿主负责纹理转换和最终合成。运行时不依靠像素回读作决策。

## P2 制作与交付

| 方向 | 已验证的能力 | 边界 |
| --- | --- | --- |
| 1. 材质与粒子 | [面板](../examples/game-editor/stage/stage.xr) 调用共享材质图和粒子程序，GPU 可截图比较。 | 参数面板与图案模板，未提供完整特效节点编辑器。 |
| 2. 时间线 | [Sequence](../crates/xrack-game/src/content/studio.rs) 有多轨采样、插入、删除、平滑插值、循环提示和跳转。面板展示四条轨道。 | 尚无多镜头剪辑、嵌套序列和影视输出。 |
| 3. PCG | 固定种子、跨分区道路留白、独立对象 ID、密度与街区参数，面板可预览并生成分区。 | 规则化示例布局，尚无通用程序化图和复杂道路生成。 |
| 4. 音频 | [Mixer](../crates/xrack-game/src/content/mix.rs) 有双声道声像、衰减、遮挡低通、延迟发送、总线、虚拟声部时钟和 WAV 输出。 | 已接离线混音，设备实时混音线程、HRTF 和房间声学仍需接入。 |
| 5. 协作和审核 | 在现有[共享会话](live-sessions.md)之外，`Edit::rebase` 合并独立对象改动，冲突保留本地草稿。`Review` 检查发布清单。 | 本地文件锁和乐观合并，不提供远端资产审批服务。 |
| 6. 补丁和内容包 | [release](../crates/xrack-game/src/content/release.rs) 按目标和基线发布增量数据，安装验证对象依赖及哈希。 | 内容包与程序分离。平台 SDK 签名、商店分发和 DLC 权益管理需另接。 |
| 7. 插件 | `Session::register` 接受受信任的 Rust 工具，统一校验并记录撤销。配色工具使用该入口。 | 静态插件，未建立动态 ABI、依赖分发及插件市场。 |

## 验证负载

`world_bench --compare` 在临时目录生成 16 × 16 公里的静态布局。一个目录含 15,625 个分区、1,000,000 个对象。对于两个互不重叠的区域，各加载 1,681 个分区、107,584 个静态实体和同样数量的渲染槽。相同数据和 4 个工作任务下，单任务 1 个分区的两次首次加载耗时为 11,423 和 11,509 ms，切换为 11,774 和 11,890 ms。32 个分区一组时分别为 481 和 452 ms，切换为 505 和 503 ms。最慢单步仍有 52.59 ms。稳定步检查未变化的实例数为 0。一次完整目录构建耗时 104.63 秒，重新打开索引约 134 ms。此测试只测存储、挂载及提取，没有提交 GPU 帧，也没有启动十万个动态刚体。

独立的 `//tests:city_gpu_bench` 在 Apple M1 Max 上以 `--in-flight 2 --warmup 16 --frames 64` 运行三轮。3840 × 2160、100,000 个实例、128 盏灯、三层阴影，离屏完成吞吐中位数为 64.40 FPS。该场景没有玩法和联网，也没有调用新增的盒体代理重建通道。不能从两个独立结果推导百万对象同屏性能或窗口实际呈现帧率。

### 百万对象城市的原生窗口测试

[city_window](../tests/city_window.rs) 用同一份磁盘目录测试加载、ECS、固定步模拟、渲染和窗口提交。十个离散城区共 260 个分区，城区中心相隔 14 个分区。每次从磁盘读取 26 个分区，用持久 ID 和分区坐标创建 100,000 个渲染实体，另有一个固定地面碰撞体。每区有 1,024 名骨骼行人、500 辆车、768 栋楼、2,048 棵树和 95,660 株植被。渲染使用 128 盏移动点光源和三层级联阴影。行人以 20 Hz 做避让，8 辆车运行刚体与悬挂模拟，其余按车道运动。可见数量以异步 GPU 反馈为准。

[RenderWorld::schema](../crates/xrack/src/engine/render.rs) 只复制可发送的投影规则。Tokio 工作线程校验分区、构建新区并调用 `prepare`，完成坐标转换、排序、实例数组和默认槽位索引。窗口线程调用 `publish`，核对世界版本、规则、分片容量和内存预算，再复用现有 GPU 批次。过期结果在修改批次前拒绝。同一区域内的普通更新继续增量提取。`GameApp::attach_host` 让物理宿主留在窗口线程。`World::recycle` 丢弃旧组件值、事件、资源和层级，保留空列和槽位容量，并分配全新世界身份。

```sh
export CARGO_BAZEL_ISOLATED=false
bazel build //tests:city_window
bin="$(bazel info bazel-bin)/tests/city_window"
dir="$(mktemp -d)"
"$bin" --world "$dir/map" --cook
"$bin" --world "$dir/map" --4k --interval 3 --cuts 3 --synchronous --report "$dir/sync"
"$bin" --world "$dir/map" --4k --interval 3 --cuts 3 --report "$dir/ahead"
"$bin" --world "$dir/map" --4k --interval 2 --cuts 9 --report "$dir/all"
mkdir "$dir/gpu"
"$bin" --world "$dir/map" --4k --gpu --interval 3 --cuts 2 --report "$dir/gpu" >"$dir/gpu/run.log" 2>&1
python3 tools/profiling/city_window.py "$dir/sync" "$dir/ahead" "$dir/all" "$dir/gpu"
bazel test //tests:city_window_test //tests:engine_test //crates/xrack:streaming_test
```

每轮使用空的报告目录。`--4k` 设定三维视口内部尺寸，窗口表面尺寸单独记录。默认在切换前一秒预取一个城区，未准备好时继续显示旧区。`--synchronous` 在切换时用相同流程同步加载。每次切换都会重置本地模拟，测试覆盖整区跳转，不覆盖连续边界穿越或跨区保存角色状态。原生窗口保留首帧管线创建记录，从第二次帧回调开始计时。

[分析脚本](../tools/profiling/city_window.py) 默认去掉首尾各一秒，拒绝帧号错位、截断和裁掉切区的测量区间。`switch_ms` 是切换占用窗口线程的时间，`submit_gap_ms` 取切区帧和其后两帧中的最大相邻提交间隔。`gpu_completion` 只统计有完整 Metal 标记的完成节奏。`display` 需要所有入选帧都有实际呈现时间，缺失时返回 `null`。默认构建不依赖可选的 XRG 实时 MLIR 优化。

#### Apple M1 Max 窗口样本

同一份目录按同步、预取、预取、同步顺序运行，每轮 12 秒，在第 3、6、9 秒切区。每种方案有 6 次切换。后台编译重叠的整轮丢弃重跑。窗口表面 2560 × 1440，三维视口 3840 × 2160，单采样，128 盏灯。图形驱动已预热。首次进入城区的准备时间为 182–187 ms，首帧绘制为 157–165 ms，均单独统计。

| 指标 | 同步 | 提前一秒预取 |
| --- | ---: | ---: |
| 窗口线程切区耗时中位数 | 85.90 ms | 2.38 ms |
| 切区附近最大提交间隔的中位数 | 101.82 ms | 19.60 ms |
| 两轮最慢提交间隔 | 111.51 ms | 19.92 ms |
| 提交间隔超过 33.33 ms 的次数 | 6 | 0 |
| 每秒提交帧数 | 71.73、71.76 | 73.61、73.40 |

收益集中在消除同步读取、构建和排序造成的停顿。预取轮中，单步模拟 P95 约 1.76 ms，增量提取 P95 约 1.15 ms，每帧最多重新检查 1,524 个移动实体。切区时仍要一次提交整区的实例数据，第一轮预取第 221 帧的绘制提交阶段耗时 8.78 ms，前一帧为 3.29 ms。单独开启 Metal 完成标记的测试测得 73.26 Hz。测试时系统锁屏，没有有效的 Metal 显示回执，不能据此确认屏幕上的 4K 60 FPS。

额外的 20 秒测试遍历十个区，保留 9 次切换，最慢提交间隔 19.97 ms。各次切换复用 7 个批次，退出时剩余批次和物理体计数都为零。每 200 ms 采样一次进程 RSS，复用 ECS 容量前后两次运行的峰值分别为 1,090.6 和 896.2 MiB。RSS 仍随切区增加，20 秒记录无法确认长时间内存上限。

### 连续世界、静态实例换页与长时间测量

[连续行驶基准](../tests/district/route.rs) 生成一条长 5,888 米的道路。46 段道路各覆盖 6 个磁盘分区，每段包含 21,706 个静态对象，另有 1,524 个可移动对象，共 1,000,000 个持久 ID。游戏保留同一个 ECS、固定时钟、物理宿主和 GPU 注册。车辆所在段、后方一段、前方三段常驻，总计 110,054 个渲染实例和一个地面碰撞体。镜头随运动学车辆移动，返回时仍朝原来的方向。行人和车流在镜头附近循环，8 辆独立动力学车辆往返行驶。演示采用明确的行驶轨迹，未实现任意方向的城市路网。

[静态页接口](../crates/xrack/src/engine/render/pages.rs) 适用于同一组预制体且每类数量相同的两页。后台用 `RenderSchema::prepare_page` 构建新页。首次进入场景用 `StaticPage::spawn` 放置实体并执行普通提取。后续在两次提取之间调用 `RenderWorld::exchange_page`，旧实体身份失效，新的静态物件使用原有 GPU 槽位。带有额外组件、父子关系、未提取修改或不同布局的页会被拒绝。一次提交的校验边界是单页。布局不同的区域仍应走正常 ECS 增删和提取。跨页 ID 唯一性由内容目录和加载方保证。模拟角色应持有独立实体。

每段分成八页。加载器提前约 650 ms 预测下一段，最多同时准备一段。实际越界后逐帧发布，更新远离镜头的一端。读取延迟时仍保留原段，记录等待帧数。每个回调检查主车、行人和动力学车辆的实体、持久 ID 和 GPU 槽位，检查每个批次的绘制进度。返回终点后复核全部静态身份。普通场景节点现在允许每轴 ±16,384 的局部位置，实例表偏移和枢轴仍为 ±200。更大世界仍需要移动坐标原点。

```sh
export CARGO_BAZEL_ISOLATED=false
bazel build //tests:city_window
bin="$(bazel info bazel-bin)/tests/city_window"
dir="$(mktemp -d)"
"$bin" --world "$dir/road" --travel --cook
"$bin" --world "$dir/road" --travel --4k --rebuild --report "$dir/full"
"$bin" --world "$dir/road" --travel --4k --pages 8 --report "$dir/burst"
"$bin" --world "$dir/road" --travel --4k --report "$dir/patch"
"$bin" --world "$dir/road" --travel --4k --stress --report "$dir/stress"
"$bin" --world "$dir/road" --travel --4k --span 41 --speed 128 --laps 2 --report "$dir/long"
python3 tools/profiling/city_window.py "$dir/full" "$dir/burst" "$dir/patch" "$dir/stress" "$dir/long"
```

`--rebuild` 对每段执行普通 ECS 删除、创建和全量投影，`--pages 8` 复用 GPU 槽位并一次换完整段，默认每帧发布一页。`--stress` 额外生成 3,072 名运行时行人，并把 128 辆车交给悬挂和刚体模拟，其余沿车道移动。macOS 上可另加 `--activity` 对比进程调度，只有基准进程在本次运行中使用该标记，允许系统闲置休眠。`--gpu` 采样额外的 Metal 完成标记，需要将标准输出和错误重定向到报告目录的 `run.log`。

[分析工具](../tools/profiling/city_window.py) 以本帧回调里读到的累计 GPU 写入差值归属上一帧。`static_bytes` 统计换页相关的静态实例上传，排除初始安装和移动实体。逐帧记录通过有界通道写盘。长测的 `callbacks` 覆盖去掉首尾预热后的整段回调，`submit` 和 `display` 只覆盖窗口记录器保留的帧。`first_profile_frame` 给出统计的首帧。脚本会拒绝帧号错位、丢失车辆、漏画或增量路径上传额外静态槽位的记录。

#### 连续道路实测

Apple M1 Max 的短程对照采用相同的百万对象目录、3840 × 2160 内部渲染、2560 × 1440 窗口表面和单采样，按全量、分帧、分帧、全量的顺序测试。速度 96 m/s，每轮含 8 次跨区，去掉首尾各一秒。表中上传量使用十进制 MB。

| 模式 | 窗口提交频率 | 最慢提交间隔 | 每轮静态上传 | 单帧最大静态上传 |
| --- | ---: | ---: | ---: | ---: |
| 全量重建 | 81.10、81.44 Hz | 58.49 ms | 52.09 MB | 8.68 MB |
| 复用槽位，整段换入 | 82.98 Hz | 28.77 ms | 13.89 MB | 1.74 MB |
| 复用槽位，分八帧换入 | 83.37、83.47 Hz | 17.53 ms | 13.89 MB | 0.22 MB |
| 分帧，4,096 名行人、128 辆动力学车辆 | 71.08 Hz | 21.33 ms | 13.89 MB | 0.22 MB |

首轮全量第 411 帧提取耗时 36.20 ms，前一帧为 0.98 ms。全量重排使后续未移动实例也发生写入。增量版本保留重叠区域的实体和槽位，每段仅上传 21,706 × 80 字节。分帧安排进一步限制了峰值，未减少本段总量。独立标记组测得 GPU 完成频率 82.88 Hz。锁屏下缺少呈现时间戳，不能把这些数值当作实际显示帧率。

长程用 128 m/s 完成两轮往返，经过 164 次边界、3,340 个模拟步。两组都通过了身份、物理和资源退出校验。普通锁屏运行耗时 194.98 秒，累计丢弃模拟时间 27.95 秒。单独标记活动的运行耗时 170.70 秒，累计丢弃 3.70 秒，峰值 RSS 为 805 MiB。两轮都未隔离系统后台负载，活动标记组后半程存在其他编译任务。当前数据说明状态连续性和增量上传有效，不能保证长时间帧率、后台调度效果或进程内存上限。

为单独观察一轮往返，使用 `--travel --4k --activity --span 41 --speed 128 --laps 1` 复测。编译监测只在启动后的 0.1 和 0.4 秒命中。测试运行 85.01 秒，7,020 个窗口回调，1,700 个固定步，跨区 82 次，等待帧和丢弃模拟时间都为零。去掉首尾各一秒后，回调频率 82.46 Hz。原生窗口记录从第 2,925 帧开始，保留区间的提交频率 81.10 Hz，最长提交间隔 22.56 ms，不能外推到之前未保留的提交。峰值 RSS 为 772.63 MiB。

### 二维世界、可变容量和分级驻留

[WorldGrid](../crates/xrack/src/engine/grid.rs) 管理静态场景，移动角色和物理体归同一个 `GameRuntime` 管理。每帧先推进模拟和提取，再调用 `WorldGrid::update`，最后更新视口的扩展列表和外部相机。加载源列表可以改变，距离按二维网格上的切比雪夫距离计算。重叠区域选择所有加载源要求的最高细节，保留半径允许保留较远分区。第一个加载源决定浮动原点。这里的多个加载源是同一进程里的观察者，网络复制仍由游戏宿主负责。

```rust
use std::sync::Arc;
use std::time::Duration;
use xrack::engine::{GameRuntime, GridBudget, RenderStyle, WorldGrid};
use xrack::game::{GameApp, content::{Snapshot, hlod::Hlod}, partition::StreamingSource};
use xrack::scene3d::Mesh3D;

let snapshot = Arc::new(Snapshot::open("installed")?);
let proxies = Hlod::open(&snapshot)?;
let mut grid = WorldGrid::new(
    snapshot, Some(proxies), [0, 0], GridBudget::default(),
    |row, _tier| Ok(RenderStyle {
        tint: row.tint.map(|v| f32::from(v) / 255.),
        ..Default::default()
    }),
)?;
let mut game = GameRuntime::new(GameApp::new(Duration::from_millis(20))?);
// 此最小示例使用只包含网格 1 的目录。正式项目需注册所有近景和代理资源。
game.render.add_mesh(1, Mesh3D::Box)?;
let elapsed = Duration::from_millis(16);
game.advance(elapsed)?;
let sources = [StreamingSource::near([0, 0]), StreamingSource::near([3, 2])];
let report = grid.update(&mut game, &sources, Some(elapsed))?;
let extensions = game.render.extensions();
```

- [离线代理](../crates/xrack-game/src/content/hlod.rs) 通过 `Hlod::bake` 写入两级不可变内容块及 `hlod.json`。按同类资源、图层和空间网格聚合。选取接近质心的实际物件，用平均颜色和有上限的面积缩放近似原有分布。每级可指定独立的代理网格。未配置的建筑保留独立实例。代理不参与拾取和物理。目录绑定源快照版本，版本变化后重新构建。分发时需要带上代理目录和它引用的内容块。此实现没有合并三角形或烘焙材质。
- [可变容量换页](../crates/xrack/src/engine/render/pages/resize.rs) 在提交前检查版本、所有权、资源、容量和内存。保留原有的等容量接口，另提供 `replace_page` 从空页装载、改换资源组合或退出。删除时仅移动末尾必要实例填补空位，其他实体可以保留身份但槽位可能变化。持久 ID 的全局唯一性由内容目录负责，业务代码应重新查询槽位。支持按需增加、释放分片。每页独立提交，整帧没有跨页回滚。
- [稀疏上传](../crates/xrack-renderer-wgpu/src/scene3d/world/scatter.wgsl) 使用不超过 64 个连续区间的直接写入。碎片化后改用位图去重，GPU 按目标行号写回，每条记录由 80 字节实例和 4 字节索引组成。`actor_bytes` 和 `actor_index_bytes` 分开统计。首帧仍上传完整驻留表。
- 原点移动时，ECS 的局部根、全局变换的两个插值端点和独立模型同步平移。整数分区和绝对 `WorldPosition` 不动。外部相机、游戏路径和宿主状态按 `report.shift` 调整，或根据 `grid.origin()` 重算。GPU 对渲染、剔除、阴影、体素和拾取使用同一个位移。累计偏移达到 8,192 米时刷新存储锚点并重传实例。一次平移每轴最多 1,048,576 米，有活动粒子模拟的批次拒绝重定位。宿主应在首次载入时选择靠近玩家的初始原点。
- CPU 解码与投影使用 Tokio 后台任务和有界的 `AssetPool`。`predict` 提供可撤回的预取提示，只准备 CPU 数据，不提前激活。`GridBudget` 限制缓存、工作任务、加载源并集的分区数、启动数、提交数和处理行数。上帧耗时超过目标约 8% 时减半行预算，恢复后逐步增加。`None` 使用固定行预算。单个分区可以超过自适应软目标，不得超过硬行数上限。CPU 时间是软截止时间，重定位和不可分割的单页提交可能超时。通过空的预测和加载源逐帧排空后再卸载资源或切换投影规则。

#### 复现二维窗口测试

```sh
export CARGO_BAZEL_ISOLATED=false
bazel build //tests:city_window
bin="$(bazel info bazel-bin)/tests/city_window"
dir="$(mktemp -d)"
"$bin" --grid --world "$dir/map" --cook
"$bin" --grid --world "$dir/map" --4k --full-detail --report "$dir/full"
"$bin" --grid --world "$dir/map" --4k --report "$dir/grid"
"$bin" --grid --world "$dir/map" --4k --predict --report "$dir/predict"
"$bin" --grid --world "$dir/map" --4k --fixed-budget --report "$dir/fixed"
python3 tools/profiling/city_window.py "$dir/full" "$dir/grid" "$dir/predict" "$dir/fixed"
```

[测试程序](../tests/district/grid.rs) 生成 32 × 32 个密度不同的分区，共 100 万个静态对象。两辆运动学车从接近同一个位置出发，在二维平面沿八字路线分开后汇合。基准使用距整数格零点十亿格的坐标，按首个加载源的位置自动换原点 7 次。每帧上限 5,200 行、8 次提交、6 个读取请求，CPU 软预算 2.4 ms。每轮 16 秒，去掉首尾各一秒，窗口使用 3840 × 2160 内部渲染与 2560 × 1440 表面。macOS 采样使用 `--activity`，筛除监测到与编译任务重叠的轮次。`--predict` 使用已知轨迹中 200 毫秒后的位置。以下是 Apple M1 Max 上两轮均值，上传统计包含移动实例和稀疏索引，排除初始载入。

| 配置 | 峰值静态实例 | 编码读取请求 | 实例上传 | 每秒提交 | 有待办的累计时间 |
| --- | ---: | ---: | ---: | ---: | ---: |
| 全精度 | 158,911 | 94.75 MB | 116.80 MB | 118.36 | 3.18 s |
| 两级代理 | 72,548 | 59.98 MB | 86.59 MB | 119.40 | 4.40 s |
| 两级代理和预测 | 73,564 | 60.61 MB | 86.37 MB | 119.47 | 4.36 s |

代理减少了驻留和上传，层级切换带来更多待处理任务。有待办并不表示窗口阻塞。预取和固定行预算对这一负载的平均提交频率影响很小。相同代理配置使用旧的连续区间合并策略时每轮平均上传 214.88 MB，按索引写入后减少 59.70%。代理组第 189 帧提交间隔为 24.73 ms，其中获取窗口表面耗时 22.66 ms，分区处理为 0.043 ms。相邻的第 188 帧提交间隔为 7.95 ms，获取表面耗时 6.34 ms。独立 Metal 标记测到 GPU 完成频率 119.48 Hz。锁屏期间没有完整的实际显示回执。
