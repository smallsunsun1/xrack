# XRack 游戏引擎能力与验收边界

从[场景制作面板](../examples/game-editor/stage/README.md)开始，可以使用同一份工程查看材质、粒子、关键帧、程序化布局和从磁盘挂载的分区。平台宿主继续使用原有的 `GameRuntime`，XRG 的 MLIR 编译仍然可选。

## P0 公共能力

| 方向 | 执行入口 | 目前的边界 |
| --- | --- | --- |
| 1. 世界和 ECS | [CompiledWorld](../crates/xrack/src/engine/content.rs) 将 `PersistentId` 映射到分区与本地序号。`Regions` 挂载 `Authored`、姿态、模型和可选固定碰撞体。`resolve_placement` 返回当前实体和可见时的绘制槽位。 | 静态对象和可移动的持久化实体分开管理，避免分区切换时混淆身份。调用方仍需接入游戏自己的动态状态。 |
| 2. 资产编译与缓存 | [Cache](../crates/xrack-game/src/content/cache.rs) 对带长度的有序输入、配方版本和目标计算 SHA-256。对象内容单独散列。可生成线性 RGBA8/BGRA8 Mip 链以及刚性几何页。`RenderAsset::cooked_texture` 读取正方形二次幂纹理并按需转换 sRGB 页。 | 本地文件缓存，调用方提供配方依赖。尚无跨机器缓存服务、硬件纹理压缩和完整的 DCC 导入矩阵。 |
| 3. 大世界 | [Snapshot 和 Edit](../crates/xrack-game/src/content.rs) 按需打开对象块，按命名空间导入 Tiled 区域，跨区移动保留身份。一个提交可以同时发布多个分区。`set_load_group_size` 控制单个 Tokio 工作任务读取的分区数。 | 整份目录索引驻内存。每分区最多 65,536 个对象，单块与目录各有 64 MiB 上限。原关卡编辑器的单地图模式仍有自己的规模限制。 |
| 4. 反射逻辑 | [rules::Graph](../crates/xrack-game/src/rules.rs) 检查数值、布尔和文本类型，按需求值并通过反射接口写入组件字段。 | 数据流图按拓扑序声明，最多 256 个节点和一个写入端。[可视化逻辑编辑器](../examples/game-editor/README.md#xrack-visual-logic) 直接编辑独立的 XRack Object 源码，支持每帧函数、局部变量、条件分支与发给 Rust 宿主的姿态和移动信号。[组件字段](../examples/game-editor/README.md#reflected-component-fields) 由 ECS 注册表生成，支持当前对象的整数、浮点数和布尔值，通过一层 EntityRef 可读取关联对象的标量，写入仅限本对象并按帧批量校验。[方法和事件](../examples/game-editor/README.md#reflected-rust-methods-and-events) 由 Rust 主动注册，支持最多两个标量参数，事件按实体代次投递。 |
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
| 1. 虚拟几何 | [Geometry](../crates/xrack-game/src/content/geometry.rs) 对刚性三角网格做空间排序、逐级顶点聚类和最多 64 个三角形的分页。按位置误差估算及预算选择完整层级，缺页时用更粗的完整层级。GPU 依据视锥和投影尺寸生成需求。按需路径可选择整级替换或独立簇细化，静态批次可共享物理页。 | 支持二叉森林、双父分组、双页联合切换和视口内共享 Hi-Z。主颜色通道已支持有条件的微三角形覆盖。任意多父重分组和全材质计算光栅化仍有限制。 |
| 2. 虚拟阴影 | [GPU 页表](../crates/xrack-renderer-wgpu/src/scene3d/world/resolve.wgsl) 从实际接收点提出请求，复用驻留页，失效范围包括代理物的新旧位置，超额请求回退到直接查询。 | 该路径支持沿 +Y 的平行光、盒体和可选的静态三角网格。原生图集另有方向光细节页，可使用 GPU 接收点请求。 |
| 3. GI、反射和距离场 | 同一套 WGSL 对发光盒体计算解析有符号距离，使用有界步进查询一次漫反射和镜面反射，复用 GPU 上的几何缓冲。 | 最多 128 个盒体。辅助路径可另建有界的网格无符号距离场和发光缓存，尚无硬件光追加速结构。 |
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

- [离线代理](../crates/xrack-game/src/content/hlod.rs) 通过 `Hlod::bake` 写入两级不可变内容块及 `hlod.json`。按同类资源、图层和空间网格聚合。选取接近质心的实际物件，用平均颜色和有上限的面积缩放近似原有分布。每级可指定独立的代理网格。未配置的建筑保留独立实例。代理不参与拾取和物理。目录绑定源快照版本，版本变化后重新构建。这条实例路径不合并三角形。需要合并建筑并烘焙基础颜色时使用下文的 `Hlod::bake_merged`，通过 `publish_with_hlod` 一并分发。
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

### GPU 请求几何页与合并建筑代理

[GeometryStream](../crates/xrack-renderer-wgpu/src/scene3d/world/paging.rs) 为不透明刚性网格提供可选的按需路径。原有 `RenderAsset::geometry` 与 `CompiledWorld::register_geometry` 保持预加载行为。流送使用相同的 SceneView3D、GPU 相机、可见性、间接绘制和拾取。只在选择该路径后创建几何请求缓冲和独立的可写顶点池。

1. 把每个网格最粗的完整 LOD 放入常驻区。各个可变细节层级以 64 个三角形为一页，最后一页可以更短。顶点在源文件中占 32 字节，上传到场景顶点缓冲时为 112 字节。
2. [分类着色器](../crates/xrack-renderer-wgpu/src/scene3d/world/pose.wgsl) 在同一次计算中剔除不可见实例、选出目标 LOD 并累计需求。缺页时沿同一网格的层级链使用可用的更粗网格。拾取和颜色使用同一份已解析的可见范围。阴影和体素光照使用常驻粗模，轮廓精度有别于近景颜色。
3. [驻留管理](../crates/xrack-renderer-wgpu/src/scene3d/world/gpu/paging.rs) 异步读取需求计数。按可见实例数分配连续页区间，优先复用现有位置。闲置空间可以容纳一个较小的中间层，碎片阻塞分配时才重新紧凑排布。后台任务分组读取内容哈希对应的页。渲染端按预算上传，完成后才发布层级。读取失败保留粗模，可在文件修复后调用 `GpuWorld::reset_stream`。释放 GPU 资源会同时丢弃暂存状态。
4. 页池和单帧上传限额按渲染批次计算。多个实例可以共用一个批次。多个批次的总量仍受设备内存准入限制。统计中的 `geometry_upload_bytes` 是额外几何页的累计传输，`geometry_pool_bytes` 是可变页池容量。两者均未包含常驻根。只读几何共享、骨骼动画和按三角形分配材质的路径仍使用原有资源方式。

```rust
use xrack::engine::{GeometryBudget, RenderWorld};

let mut render = RenderWorld::default();
let budget = GeometryBudget { pages: 160, uploads_per_frame: 16 };
// world 是已安装的 CompiledWorld。每个源网格最多 128 个实例一批。
world.register_paged_geometry(&mut render, budget, 2.0, 128)?;
let proxy = xrack::game::content::hlod::Hlod::open(world.snapshot())?;
world.register_hlod(&mut render, &proxy, Some(budget), 2.0)?;
```

[MergeSettings](../crates/xrack-game/src/content/hlod/merge.rs) 指定中景、远景的空间分组数和源几何层级，以及每个资源的线性基础色与可选 XRT1 纹理。`Hlod::bake_merged` 将每组建筑变换到共同的局部枢轴，烘焙实例色与基础色，按资源和颜色复用图块，添加一像素边框并重映射 UV。不同图层掩码不会混合。只支持不透明纹理和归一化 UV，不包含法线、粗糙度、金属度、透明和自定义材质图的烘焙。图集上限为 1024 × 1024，过大时应增加分组数量。未指定合并材质的对象继续采用实例层级规则。源对象的身份、交互和碰撞仍由近景场景管理。

`Snapshot::publish_with_hlod` 把代理索引、各级放置记录、网格索引、所有几何页与图集写入同一个发布包。`Snapshot::install` 按已审核的摘要复制并验证全部依赖，缺失或损坏时不切换世界目录。已安装的代理索引按世界版本命名。原始 `publish` 仍可用于没有代理的项目。

#### 在原生窗口复现

```sh
export CARGO_BAZEL_ISOLATED=false
bazel build //tests:city_window
bin="$(bazel info bazel-bin)/tests/city_window"
dir="$(mktemp -d)"
"$bin" --world "$dir/map" --geometry --cook
"$bin" --world "$dir/map" --geometry --4k --resident-geometry --report "$dir/eager"
"$bin" --world "$dir/map" --geometry --4k --report "$dir/pages"
"$bin" --world "$dir/map" --geometry --4k --geometry-pages 32 --report "$dir/small"
"$bin" --world "$dir/map" --geometry --4k --geometry-uploads 32 --report "$dir/faster"
python3 tools/profiling/city_window.py "$dir/eager" "$dir/pages" "$dir/small" "$dir/faster"
```

[测试程序](../tests/district/buildings.rs) 从城市基准的高细节楼体烘焙 96 栋建筑，生成 12 个中景和 12 个远景代理。窗口对照只绘制中景代理，同一相机沿 620 米的街道往返，比较全驻留与按需加载。另有回归测试验证 `WorldGrid` 在原始物件、中景、远景和退出之间的切换。macOS 可加 `--activity`，并用 `--gpu` 加独立的完成标记。测量提交间隔时去掉首尾各一秒，首帧和准备时间单列，累计传输则包含启动时按需载入的页。回退比例按异步反馈所观察到的可见实例计数，不能视为逐像素误差。

#### 几何流送对照结果

Apple M1 Max 上使用 3840 × 2160 内部渲染、2560 × 1440 窗口表面和单采样。两种模式都使用常驻的粗级阴影和体素轮廓。以下是静态场景中的测量，每轮只移动镜头和动态点光源。内存列是引擎的批次缓冲预留，未计入窗口附件及纹理。准备时间从打开内容目录起，包含代理注册和首次 ECS 投影，排除首帧管线创建和之后补入细节页的时间。

| 模式 | 每批页数 | 每批每帧最多上传 | 缓冲预留 | 稳态回退采样比例 | 每帧平均颜色三角形 |
| --- | ---: | ---: | ---: | ---: | ---: |
| 全驻留 | 完整几何 | 启动时载入 | 181.98 MB | 无需回退 | 约 31,500 |
| 默认分页 | 160 | 16 | 48.42 MB | 3.21% | 约 30,500 |
| 低预算 | 32 | 16 | 15.39 MB | 100% | 约 5,600 |
| 提高上传上限 | 160 | 32 | 48.42 MB | 2.12% | 约 30,900 |

从全驻留切到默认页池，预留量下降 73.39%。默认分页的两轮资源准备时间为 8.61 和 7.92 ms。全驻留准备在这台设备上超过 400 ms。默认组首次观察到完整目标细节是在计时开始后的约 139–154 ms。默认组每轮额外上传约 139 MB 的细节数据。默认组和全驻留组的窗口提交均约为 116 Hz。默认分页第一轮最慢提交帧为第 413 帧，间隔 11.45 ms，获取表面和绘制阶段分别约为 2.57 和 7.96 ms。前一帧对应值为 10.19、0.04 和 5.98 ms，两帧均没有新增几何上传。锁屏期间没有完整的 Metal 实际显示回执。

32 页测试中可见的目标层级始终放不下，渲染持续使用更粗层级。即使提交频率相近，像素和三角形数量也并不相同。对需要即时最高细节的小型场景可以继续用全驻留。对预算受限的静态场景，应同时评估细节回退、首帧、上传带宽和准备成本，再决定每批的页池和传输上限。

### 独立簇与跨批次物理页池

[离线构建](../crates/xrack-game/src/content/geometry/clusters.rs) 的入口是 `Geometry::with_clusters`。合并建筑可用 `Hlod::bake_clustered`。二叉森林的几何索引使用版本 2，保留原来的所有 LOD 和页引用。版本 1 和不启用簇的加载路径继续可用。通过 `Geometry::pages` 枚举的依赖也包含所有常驻根和细化页，纳入发布包的哈希校验。

- 三角形按空间顺序组织，尽量让独立连通分量位于同一片区。每个节点最多 32 个三角形。两个子簇合占一页，GPU 只在整页就绪时执行替换。相邻区域可使用不同深度。无法满足约束时保留多个常驻根。
- 简化时保留跨片区共享的顶点、开放边、非流形边和属性缝，检查边折叠的邻接与面朝向。独立的小装饰可以整组消失。具有长边的结构会保留，代价是常驻网格可能变大。共享位置按精确浮点坐标匹配，原始模型中的缝隙和 T 形接缝需要单独处理。
- [着色器](../crates/xrack-renderer-wgpu/src/scene3d/world/clusters.wgsl) 根据每个节点的保守包围球、投影误差和祖先状态，分别选取可用的几何。即使祖先暂缺，GPU 也可根据已有元数据预先请求后代页。显存紧张时优先保证高误差区域和根到子节点的路径。颜色和射线拾取共用同一份可见簇描述符，拾取的三角形编号为 `节点索引 × 32 + 簇内编号`。基础阴影与体素使用常驻根。方向光细节页可使用已驻留子簇。
- [页池](../crates/xrack-renderer-wgpu/src/scene3d/world/paging/arena.rs) 的容量是成员原有的页数之和。各批次拥有独立根区间，细节页按上一帧的全组需求分配。帧内固定所有权，复用物理槽位时用分配代数拒绝旧映射。空闲槽位尽量保留最近使用的页。总上传上限与各成员的局部上限同时生效。每个设备独立记账，最后一个使用者退出后释放共享缓冲。
- 原生宿主可以通过 `RenderAsset::clustered_geometry` 注册单个网格，或用 `CompiledWorld::register_clustered_hlod` 注册已烘焙的代理。对已挂载、尚未绘制的固定批次组调用 `GpuWorld::share_cluster_pool`。该组不能在运行时直接增加成员。单个簇批次限一个网格。默认使用刚性几何，手动提供权重时可使用骨骼变形。不支持每三角形独立材质表。簇级深度遮挡可在分配 GPU 资源前单独开启。

以下命令用于 macOS。其他桌面平台需要去掉 `--activity`，并跳过仅用于 Metal 的 `--gpu` 对照与汇总中的 `"$dir/markers"`。

```sh
export CARGO_BAZEL_ISOLATED=false
bazel build //tests:city_window
bin="$(bazel info bazel-bin)/tests/city_window"
dir="$(mktemp -d)"
"$bin" --world "$dir/map" --geometry --clusters --cook
"$bin" --world "$dir/map" --geometry --4k --activity --report "$dir/whole"
"$bin" --world "$dir/map" --geometry --4k --activity --clusters --report "$dir/private"
"$bin" --world "$dir/map" --geometry --4k --activity --clusters --shared-pages --report "$dir/shared"
"$bin" --world "$dir/map" --geometry --4k --activity --clusters --shared-pages --pool-uploads 32 --report "$dir/capped"
"$bin" --world "$dir/map" --geometry --4k --activity --clusters --shared-pages --geometry-pages 138 --report "$dir/equal"
"$bin" --world "$dir/map" --geometry --4k --activity --clusters --shared-pages --gpu --report "$dir/markers"
python3 tools/profiling/city_window.py "$dir/whole" "$dir/private" "$dir/shared" "$dir/capped" "$dir/equal" "$dir/markers"
```

原生窗口分别记录可见簇总量、混合深度的实例数、缺少子页而暂用父簇的数量、单个批次的实际驻留峰值和每帧细节上传量。`unresolved_selected_pct` 统计还需要继续细化的已选父簇占比。`fallback_sample_pct` 则以整个可见实例为单位，一个实例内任意一个缺页都计为回退。两项均来自异步反馈，无法直接代表显示时刻的像素误差。

#### 共享页池实测

Apple M1 Max 的城市窗口共 12 个街区、96 栋楼，烘焙 24 个代理耗时 75.14 秒。单次往返 16 秒，三维视口 3840 × 2160，窗口表面 2560 × 1440，单采样。下表各取一轮未检测到并行编译的记录。提交和可见性统计去掉首尾各一秒，累计上传包含全程的细节页，排除初始常驻根和材质。缓冲预留为批次缓冲总量，每 MB 按十进制计算。

| 方式 | 缓冲预留 MB | 累计上传 MB | 换出页数 | 平均颜色三角形 | 待细化簇占比 | 提交 Hz | 提交间隔 P99 ms |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| 整级加载 | 48.42 | 139.07 | 4,795 | 30,487 | 不适用 | 115.52 | 10.52 |
| 各自 160 页 | 54.12 | 91.86 | 2,520 | 23,218 | 19.67% | 117.74 | 10.48 |
| 共享 1,920 页 | 54.12 | 78.12 | 1,872 | 27,255 | 0.60% | 118.15 | 10.53 |
| 共享 1,656 页 | 48.44 | 83.41 | 2,395 | 27,237 | 0.65% | 117.91 | 10.49 |
| 共享 1,920 页，每帧最多上传 32 页 | 54.12 | 78.16 | 1,874 | 27,240 | 0.60% | 117.34 | 10.46 |

同一套簇数据使用相同总容量时，近处街区峰值从 160 页增至 260 页。共享后上传量下降 14.97%，平均绘制三角形增加 17.39%。可见实例中 74.39% 同时使用多个深度，19.30% 仍有至少一处缺页。增加每帧 32 页的组上限后，实测单帧上传峰值从 110 页降至 32 页。整级加载与簇树的常驻根和细化规则有差异，比较时需要另做画面误差评估。

共享组第 573 帧提交间隔 11.28 ms，获取表面和绘制分别耗时 0.03 和 6.75 ms，新增上传 602,784 字节。第 572 帧对应为 8.37、0.03 和 5.44 ms，未上传。另开 Metal 完成标记的共享组记录到 GPU 完成频率 117.76 Hz。锁屏期间没有完整的实际显示回执，这些结果只能说明提交和完成节奏。单轮 P99 差距不足以证明稳定提速。

### 共享子簇、同帧遮挡与方向光细节页

这三项都可独立选择，不要求链接实时 MLIR。原有整级加载、二叉簇树和基础阴影图继续可用。

#### 双父簇 DAG

用 `Geometry::with_cluster_dag` 或 `Hlod::bake_cluster_dag` 烘焙。保留外边、属性缝等约束后，如果一对子簇确实能减少三角形、但仍然超过 32 个三角形，烘焙器把剩下的几何分给两个常驻父簇。它们共用包围球、误差和子页。第一个父簇是页所有者，第二个只引用同一对子簇。两个父簇同时消失，两个子簇同时出现。共享页仅入包一次。

包含单页双父组的索引使用版本 3，带双页联动的索引使用版本 4，普通二叉树仍写版本 2。解码会拒绝不同来源、不同包围球、不一致的误差、不相邻的重复父节点，以及替换后没有增加几何细节的索引。手动构建时使用 `GeometryStream::cluster_dag`。原来的 `GeometryStream::clustered` 保持单父约束。当前烘焙器仅生成位于根层的双父分组，运行时还接受同一来源页内的配对。暂不支持跨多个父页的任意拓扑重分组。

启用 DAG 烘焙后，如果一对兄弟节点共享一条几何边，并且各自都有一页子簇，烘焙器把两个细化动作关联起来。运行时取两者较高的投影误差，按两页一起申请物理槽位。每帧上传量仍可只有一页。两页都可用之前，颜色、拾取和细节阴影都保留父簇。同一对子簇只有一个物理所有者，双页联动保留原来的两个数据页。手动构建时用 `GeometryStream::with_refinement_pairs` 传入每对相邻节点中的第一个索引。重复分组、无子页或来自不同源页的兄弟关系会在安装前被拒绝。

`GeometryStream::with_skinning()` 使用宿主提供的根和细节顶点权重、骨骼索引以及原有姿势调色板。网格烘焙器仍生成刚性资产。使用变形时调用者提供的 `Actor::radius` 必须覆盖整个动画，簇级粗筛暂时使用这个保守球。深度、颜色、射线和细节阴影使用 GPU 计算的骨骼姿势。

#### 何时构建深度金字塔

在配置簇流之后、分配设备资源之前调用 `GpuWorld::set_cluster_occlusion`。此路径要求不透明双面几何。多重采样视口跳过簇级 Hi-Z。

| 模式 | 行为 |
| --- | --- |
| `ClusterOcclusion::Disabled` | 默认值。执行常规视锥测试、投影误差细化和间接绘制。 |
| `ClusterOcclusion::Always` | 可见性改变时，在批次内以已选三角形预绘制深度，归约后剔除完全被遮挡的簇。适合检查剔除效果和测量代价。 |
| `ClusterOcclusion::Adaptive` | 每台设备每帧最多允许一个尚未持续启用的批次试测。低收益批次至少间隔 96 次绘制再试。已启用批次独立运行。 |
| `ClusterOcclusion::Viewport` | 所有主动加入的批次在视口内共用一次深度预绘制和金字塔归约。每个批次各自压紧剩余的绘制命令。 |

自适应策略只读取实际做过预绘制的反馈。候选数等于保留簇和 Hi-Z 剔除簇之和。至少 32 个候选且剔除率达到 25% 时持续启用，候选不足或剔除率低于 12.5% 时退出。阈值是初始经验值，未按设备标定。历史数据只影响是否执行额外工作。每次剔除都使用当前帧真实可见几何的深度，近裁剪面不确定时保留。重新压紧后的描述符同时供颜色绘制和拾取使用。几何加载需求在遮挡测试之前计算，遮挡剔除不直接节省页传输。

各批次依次使用同一设备上同等容量的深度区间缓冲，按实际分配量计入 `DeviceUsage::cluster_depth_bytes`。批次模式每次使用前重建。视口模式在所有批次准备成功后才写深度，颜色和拾取都在最终剔除后读取描述符。静态批次也会恢复未遮挡的几何选择，防止移走前方物体后仍被旧深度挡住。`depth_builds` 只记一次物理构建，`viewport_depth_tests` 分批次累计。最后一个批次释放或切到多重采样后释放这块缓冲。固定路线的 `selected` 是剔除前的簇反馈，`hidden_clusters` 来自绘制反馈，两类回读异步完成。

#### 方向光阴影

开启原生投影后，在设备分配前调用 `GpuWorld::set_virtual_shadows(true)`。同一视口用第一个启用该功能的投影批次的 `focus_lighting` 作为关注点，未指定时使用该批次的包围盒中心。多个批次应设定相同关注点。

- [图集规划](../crates/xrack-renderer-wgpu/src/scene3d/shadow.rs) 保留完整基础层。每个符合条件的方向光投影视图最多在 4 × 4 个逻辑区域中选取一块。物理页边长为基础层的一半，边缘留一个纹素用于过滤。逻辑页映射复用原有投影参数的两个空闲分量。采样器为每个滤波采样点单独寻址，跨页时回到基础层。
- [光源空间剔除](../crates/xrack-renderer-wgpu/src/scene3d/world/caster.wgsl) 沿同一簇页表选择可用的最细几何，检查祖先可用性，保留视口外仍能投影的实例。缺页使用可用祖先。几何细节变化会使细节阴影失效，基础层仍可复用。体素沿用原来的常驻几何。
- 使用原生深度图集的 64 MiB 预算。没有空闲逻辑面、混合深度精度、尺寸不合适、关注点在投影外或预算不足时继续使用基础阴影。现有点光源和聚光灯不分配细节页。有视口共享深度时优先使用接收点反馈。其余情况按关注点选页。它与 `resolve` 模块的独立阴影查询是不同的路径。
- [GPU 请求](../crates/xrack-renderer-wgpu/src/scene3d/shadow/receivers.wgsl) 在视口裁剪范围内每 4 × 4 个像素取一个深度样本，从裁剪空间还原世界坐标，投影到各方向光视图的 4 × 4 逻辑页。工作组局部直方图汇总后在设备上选出覆盖最多的页。每个视图只返回一个 32 位结果，整次读回固定 96 字节。CPU 异步消费结果，首帧、空白页、方向变化或位置差异过大时使用关注点回退。历史反馈只决定新页位置，阴影深度仍来自当前几何。每个投影视图最多细化一页。统计中的 `receiver_shadow_pages` 按投影批次累计选择次数，不能直接当成物理页数。

以下脚本在 macOS 使用同一窗口对照。其他桌面平台去掉 `--activity`。按需加 `--gpu` 单独采集 Metal 完成标记。

```sh
export CARGO_BAZEL_ISOLATED=false
bazel build //tests:city_window
bin="$(bazel info bazel-bin)/tests/city_window"
out="$(mktemp -d)"
"$bin" --world "$out/tree" --geometry --clusters --cook
"$bin" --world "$out/dag" --geometry --clusters --cluster-dag --cook
city_capture() {
    map="$1"
    run="$2"
    shift 2
    "$bin" --world "$out/$map" --report "$out/$run" --4k --activity --geometry --clusters --shared-pages "$@"
}
city_capture tree forest
city_capture dag baseline
city_capture dag forced --cluster-hiz
city_capture dag viewport --viewport-hiz
city_capture dag receivers --viewport-hiz --virtual-shadows
city_capture dag adaptive --adaptive-hiz
city_capture dag shadow --virtual-shadows
city_capture dag combined --virtual-shadows --adaptive-hiz
python3 tools/profiling/city_window.py "$out/forest" "$out/baseline" "$out/forced" "$out/adaptive" "$out/shadow" "$out/combined" "$out/viewport" "$out/receivers"
```

#### 城市路线的整帧取舍

同一台 Apple M1 Max，Bazel 默认优化配置。96 栋楼、12 个街区，沿同一条 620 米的街道往返。单采样，内部 3840 × 2160，原生窗口表面 2560 × 1440。每轮 16 秒，首尾各去掉一秒统计帧间隔和可见性。动态页上传量和深度构建次数覆盖全程。共记录 29 轮，13 轮检测到后台编译、测试或高负载索引，单独的 Metal 完成标记也不计入主表。下表汇总其余 15 轮，取各轮算术平均。前 11 轮使用增加自适应调度前的构建，两次构建的强制开启与关闭对照使用同样的深度算法。

| 配置 | 有效轮次 | 提交 Hz | 提交间隔 P99 ms | 每帧深度构建 | 每帧剔除簇 | 每帧颜色三角形 | 累计上传 MB |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| 二叉树 | 2 | 117.88 | 10.51 | 0.00 | 0.00 | 27,248 | 78.18 |
| 双父簇 DAG | 3 | 117.38 | 10.52 | 0.00 | 0.00 | 27,218 | 84.66 |
| DAG + 强制 Hi-Z | 2 | 34.58 | 35.03 | 11.96 | 22.37 | 26,092 | 84.16 |
| DAG + 自适应 Hi-Z | 2 | 115.94 | 11.12 | 0.13 | 0.20 | 27,221 | 84.66 |
| DAG + 细节阴影 | 2 | 110.37 | 11.13 | 0.00 | 0.00 | 27,171 | 84.63 |
| 强制 Hi-Z + 细节阴影 | 2 | 34.41 | 34.59 | 11.96 | 22.75 | 26,077 | 84.23 |
| 自适应 Hi-Z + 细节阴影 | 2 | 108.74 | 11.92 | 0.13 | 0.21 | 27,178 | 84.76 |

- 24 个烘焙代理共生成 231 个双父组。路线使用的 12 个中景代理中有 159 组。常驻根从 15,858 降至 12,368 个三角形，减少 22.01%。中景几何页逻辑大小从 18.79 增至 19.41 MB，累计上传约增加 8.3%。批次缓冲预留从 54.12 降至 52.97 MB，此项不含深度纹理和临时缓冲。
- 强制模式每个街区都要做一次全分辨率预绘制和深度归约。本场景每帧总计仅剔除约 22 个簇。按各层尺寸计算，复用的深度区间缓冲约 22.12 MB，独立存储 12 份需要 265.43 MB。自适应模式能减少低收益构建，仍存在抽测开销。该路线优先关闭遮挡，遮挡密集且随镜头变化的批次可以试用自适应模式。
- 第 26 轮打开自适应和细节阴影。第 585 帧提交间隔 13.16 ms，准备、获取表面和绘制分别为 0.10、0.04 和 10.69 ms。第 584 帧对应为 12.73、0.10、0.04 和 8.33 ms。两帧的间隔变化与绘制时间变化不能逐项相加。第 24 轮另开 Metal 完成标记，GPU 完成频率 108.06 Hz。锁屏期间缺少完整的实际显示回执。三角形数量、阴影细节和每轮相机采样点不同，这里没有测量等画质的提速比例。

#### 视口共享深度的代价

同一台 Apple M1 Max，同一套 4K 单采样簇资产，比较强制开启的两种方式。批次独立测试平均每帧剔除约 22 个簇，单轮提交 35.15 Hz。视口模式只做一次物理预绘制和深度归约，跨批次剔除约 77 个簇，两轮平均提交 92.44 Hz。关闭 Hi-Z 时单轮 117.33 Hz。保留视口模式适合评估有强遮挡关系的场景。开启方向光细节页并使用接收点反馈后，视口模式在第 9 轮为 85.15 Hz。各模式实际绘制三角形不同。

这条路线的建筑由独立几何部件组成，重新烘焙未产生需要双页联动的共边兄弟。双页行为由连通网格和限速加载回归覆盖。切换前同时检查两侧的拾取，避免用整帧像素相等掩盖半边替换。

#### 可选三角网格表面缓存

[resolve::View](../crates/xrack-renderer-wgpu/src/scene3d/world/gpu/resolve.rs) 接受独立的表面输入。使用 [set_surface_mesh](../crates/xrack-renderer-wgpu/src/scene3d/world/gpu/resolve/surface.rs) 提供世界坐标三角形及线性发光颜色。XZ 范围沿用视图设置，Y 范围从传入的底面延伸一个场景跨度。网格更改使方向光页表和时域历史失效。相同数据不重复构建。传空切片可恢复只使用盒体代理的路径。如果录制的命令被放弃，需要调用 `reset()`。

[GPU 构建](../crates/xrack-renderer-wgpu/src/scene3d/world/surface.wgsl) 使用每个体素中心到最近三角形的无符号距离和该面的发光颜色。查询时减去采样点到体素中心的距离，以保守步长追踪一次漫反射和镜面反射。体素分辨率会影响薄表面和接触区域的近似结果。固定拓扑的更新可复用 GPU 缓冲和体素归属。

沿 +Y 查询的方向光将投影包围盒不超过 8 × 8 纹素的三角形交给计算着色器，其他三角形走硬件深度光栅化。两路取较高的遮挡位置，再和盒体遮挡合并。这套辅助光照独立于下面的主颜色三角形筛选，需要显式提供三角形和表面输入。

当前支持 4 至 128 的立方网格边长、最多 65,535 个三角形和最大 2,048 边长的投影，仍受设备存储和分派上限约束。上限表示输入范围，最大组合未做实时帧率验证。

- [空间索引](../crates/xrack-renderer-wgpu/src/scene3d/world/gpu/resolve/tree.rs) 按三角形重心中位数构建包围盒树。CPU 更新拓扑和边界，GPU 按前序索引跳过不可能更近的子树。等距时保留原始面序。超过四分之一的面移动时重建树。
- 位置或发光属性变化后，继续调用 `View::set_surface_mesh`。同一域、相同面数和分辨率下复用已有管线和缓冲。每个体素记录上次最近的面。一次最多 32 个面改变时，原归属未变的体素只比较原归属与更新集合，结果不变就跳过写入。原归属变化时重新查询空间索引。更多编辑走完整索引查询。计算调度仍覆盖整个体素域。输入面数、域或分辨率改变时重建缓存。
- 几何变化会重画辅助方向光的网格深度，并用新旧范围标记受影响的物理阴影页。只修改自发光时保留深度和页表。表面变化会拒绝旧光照历史。`View::surface_counters()` 的前两个 32 位整数为本帧重写的体素数和完整树查询次数。测试比较移动、发光更新与全量重建的原始 GPU 缓冲，并覆盖 5,000 个三角形的输入。

### 普通模型与流送几何共用主颜色管线

[GPU 三角形筛选](../crates/xrack-renderer-wgpu/src/scene3d/render_world/triangles.wgsl) 接收普通模型的常驻顶点，或虚拟几何当前已经选好的叶簇。每组 32 个三角形，先投影并生成可见掩码，再计算稳定前缀，最后写出有序索引和间接绘制参数。它保留源三角形顺序和原有材质、拾取及光照，未要求普通应用注册额外的 `GpuWorld`。普通模型仍从常驻资源读取，后台按页读取继续使用带有层级元数据的 `GeometryStream`。

- `TrianglePath::Auto` 为默认策略。按 32 个三角形一组，达到 1,024 组时进入候选。普通模型按实际顶点数估计，流送几何按簇节点数乘批容量估计。每次提交至多 32,768 组。普通模型额外缓存上限为 64 MiB。每个设备还要满足存储、间接绘制和计算工作组限制。
- 可以在创建场景后第一次绘制前调用 `Renderer::set_triangle_path` 比较普通模型的策略。流送网格用 `GeometryStream::with_triangle_path`。选择 `Hardware` 使用原有绘制。选择 `Hybrid` 跳过规模阈值，仍保留兼容性检查。
- 普通导入网格当前仅处理单材质分区、单实例、刚性三角形，带有自定义着色器、蒙皮、变形、光照贴图或特殊捕获的对象使用原有路径。普通模型在计算阶段移除明确没有覆盖的微三角形，保留样本仍用原来的材质顶点入口。
- 采用单采样、双面、不透明和常驻纹理的流送几何，可由计算着色器直接确定完全落在一个像素内的三角形覆盖，计算透视校正的重心权重和深度，再通过单像素图元复用原片元着色和硬件深度测试。跨像素边界、靠近裁剪面或覆盖判定不确定的图元保留硬件光栅化。MSAA 不使用单样本覆盖判断。
- 同一渲染器里，普通模型可以使用 `ClusterOcclusion::Viewport` 的流送批次生成的共享深度。只在光栅尺寸和深度方向完全匹配、单采样且位于同一视口时参与测试。深度从流送批次流向普通模型，普通模型当前未反向写入这份深度。没有共享深度时，相同网格、实例槽、变换、投影、裁剪范围和采样设置可复用上一份 GPU 索引。录制失败会清空缓存。
- 普通模型用 `SceneDrawStats::gpu_triangle_batches` 确认实际使用次数。`gpu_triangle_tests`、`gpu_triangle_reuses` 和 `gpu_triangle_depth_tests` 分别统计重新计算、复用和使用视口深度的批次。流送批次用 `Statistics::ordered_triangles` 和 `micro_samples` 分别检查新的索引数量对应的三角形数和计算光栅化的样本数。计数是异步反馈。
- 普通模型直接读取已有的顶点缓冲及其 16 位、32 位或无索引映射。需要设备允许把这些缓冲同时用作只读存储。`gpu_triangle_source_bytes_saved` 按创建筛选缓存时省下的重复源数据累计，不能直接当成整帧的显存降幅。
- 默认阈值固定。需要在线校准时，在第一次绘制前调用 `Renderer::set_triangle_calibration(true)` 并检查返回值。仅在 `Auto` 和支持 GPU 时间戳时生效。按视口、采样、运动、光照和几何规模分别保留最近 16 种负载的结果。先预热每种有效候选，再轮换六轮，至少胜出五轮且中位数降低 4% 才切换。240 次同类绘制后可重测。测量范围为单视口的 GPU 工作，无效时间戳、录制失败和多视口帧均不计入。策略只保留在该渲染器内。
- [MLIR 校准](../mlir/docs/FrameProfile.md)独立选择前向通道顺序和阴影接收着色器。启用其 `tune` 模式时普通几何校准会返回 `false`，避免两组变量干扰。

### 统一几何导入与预算

[GeometryPolicy](../crates/xrack/src/engine/native/automatic.rs) 的 `vertex_bytes` 限制每个 GPU 批次的展开顶点缓冲，包含常驻根和细节页，默认 8 MiB。每个顶点 112 字节，每个细节页可装 192 个顶点。独立批次分别计费，纹理、索引、临时缓冲与其他批次还需受设备总预算约束。

1. 原始网格可以在工作线程调用 `PreparedMesh::import`。小网格直接保留。大网格通过 `Geometry::compile_streamable` 缓存整级 LOD 和簇层级。流送支持单一表面或已烘焙图集，不支持的多表面输入会返回错误。
2. 已烘焙的数据可以先用 `GeometryPolicy::select` 只读元数据，再用 `PreparedMesh::load` 加载常驻部分。优先选择完整精度常驻，其次选择至少可细化一次的簇层级、可装下完整细节级的分页流，最后选择能容纳的最高精度常驻级。最粗级也放不下时返回错误。
3. 在渲染器所属线程用 `RenderWorld::add_prepared_mesh` 注册。整包使用 `CompiledWorld::register_adaptive_geometry` 或 `register_adaptive_hlod`，返回按资源区分的实际选择和容量。批量注册失败时撤销这次已安装的资源。预算在注册时选择，后续由 GPU 反馈确定请求哪些页。

```sh
bazel build //tests:city_window
tour="$(bazel info bazel-bin)/tests/city_window"
dir="$(mktemp -d)"
"$tour" --world "$dir/map" --geometry --cook --clusters --cluster-dag
"$tour" --world "$dir/map" --geometry --geometry-kib 1536 --4k --report "$dir/paged"
"$tour" --world "$dir/map" --geometry --geometry-kib 4096 --4k --report "$dir/resident"
```

对照 `automatic_kib`、`vertex_storage`、`reserved_buffers`、细节上传和实际绘制的三角形数。降低预算可能改变细节覆盖和阴影几何，跨预算的速度差不能直接作为同画质加速。

### 几何工作集与运动预测

`CompiledWorld::register_budgeted_hlod` 接收本轮需要的 HLOD 资源键。同一资源只计一次，按最粗完整层级预留回退空间，再把小网格用不完的份额分给其他网格。此入口的 `GeometryPolicy::vertex_bytes` 限制传入集合的顶点总量。调用者可以选择当前层级，或传入 `hlod.merged().keys().copied()` 覆盖全部层级。集合大小或层级发生变化时，需要重新评估预算。

在第一次提取后、首次绘制前调用 `RenderWorld::pool_geometry(&plans, uploads_per_frame)`。按簇流送的批次在同一设备上共享物理页和每帧上传上限，整级流送和常驻对象保留各自的配置。每个资源限一个分片。页面分配在整个渲染帧内保持不变，多个观察者在这一帧对同一页的请求取最大值。下一帧根据优先级和依赖关系分配，成对细化的两个页一起获批。当前单池受单个存储绑定和 150 万顶点的限制。

`GeometryMotion::sample` 使用同一世界原点下的相机位置和单调时间，输出经过平滑、距离限制的预测位移。停止、跳变、超过 250 ms 的间隔和倒退的时间会清空运动趋势。切换世界原点时调用 `reset()`。可将结果传给 `GpuWorld::set_geometry_lookahead`，传入零向量关闭。预测仅考虑平移，不能预测角度变化和突然转向。GPU 将实际视锥的细化请求排在预测请求之前。预读会使用有界资源缓存和现有 Tokio 工作线程，不会提前绘制未来视野里的物体。

```sh
# 复用上节生成的地图，比较同一批 12 个街区的 18 MiB 顶点预算
"$tour" --world "$dir/map" --geometry --geometry-kib 1536 --4k --report "$dir/private"
"$tour" --world "$dir/map" --geometry --geometry-total-kib 18432 --4k --report "$dir/shared"
"$tour" --world "$dir/map" --geometry --geometry-total-kib 18432 --lookahead-ms 180 --4k --report "$dir/predict"
python3 -B tools/profiling/city_window.py "$dir/private" "$dir/shared" "$dir/predict"
```

`predicted_reads` 统计先读入 CPU 缓存的页，`predicted_read_hits` 统计这类页后来用于上传的次数。`predicted_uploads` 统计预先写入 GPU 的页，`predicted_hits` 统计在驻留期间转为实际请求的次数。两种命中可能对应同一页。判断收益还要对比 `fine_upload_bytes`、`evicted`、`unresolved_selected_pct` 和 `sampled_triangles_mean`。

在 Apple M1 Max 上，用 Metal 跑同一条 16 秒路线，12 个中景街区共 96 座建筑。光栅为 3840 × 2160 单采样，窗口表面为 2560 × 1440。下表每个配置一轮，首尾各去掉 1 秒统计 GPU 异步可见几何，上传量覆盖完整路线。独立池与共享池使用相同数量的常驻根和物理页。

| 顶点预算 | 细节页 | 策略 | 平均三角形 | 待细化簇占比 | 细节上传 MiB | 预读用于上传 / 发起 |
| --- | ---: | --- | ---: | ---: | ---: | ---: |
| 9 MiB | 241 | 独立 | 6,293 | 91.52% | 28.82 | 关闭 |
| 9 MiB | 241 | 共享 | 9,679 | 84.58% | 54.95 | 关闭 |
| 9 MiB | 241 | 共享并预测 180 ms | 9,677 | 84.63% | 54.78 | 1,093 / 3,089 |
| 18 MiB | 678 | 独立 | 11,150 | 79.57% | 62.86 | 关闭 |
| 18 MiB | 678 | 共享 | 21,030 | 34.79% | 98.69 | 关闭 |
| 18 MiB | 678 | 共享并预测 180 ms | 21,029 | 34.75% | 99.91 | 2,168 / 2,973 |

18 MiB 档的实际展开顶点缓冲为 17.87 MiB。共享后零散空位可以给更近的街区，但全程的页换出次数也从 2,545 增至 4,344。开启预测后，只有 75 页提前装入 GPU，其中 30 页在驻留期间转为实际需求。9 MiB 档没有空余 GPU 槽用于预测。预读命中不能证明减少了总等待，当前默认关闭。


### 固定模拟步和 UI 增量更新

在固定步回调中，Rust 宿主可以通过 `xrack_runtime::current_step_interpolation()` 读取当前显示帧积累到下一步的比例。只有本批最后一个固定步返回 `Some(alpha)`，取值在 0 到 1 之间且小于 1。补帧中的前几个固定步、普通定时器和动画回调都返回 `None`。嵌套派发结束后恢复外层采样值。模拟仍使用原有步长，比例只用于计算显示姿态。不要把它当成一次额外的模拟更新。

Ironwood 在最后一个固定步先插值一次。随后的 `FrameAnimation` 正常派发，发现采样比例相同时跳过重复发布。输入和选中状态变化即使发生在同一个模拟步里，也会更新显示数据。历史姿态仍然按实体身份匹配，瞬移、重生或更换模型会重置插值。

对于由记录组成的普通重复行，直接读取数字、长度、布尔、颜色或字符串会订阅该字段。读取整行时仍跟踪整条记录。已缓存的内联行组可以在无关数据更新时共享场景。布局复用会检查行键、子树测量输入、文字设置和尺寸，应用当前父级变换与裁剪。带局部变换、滚动视口或需要专门布局的内容仍按原路径处理。

列表发布时要区分内容和身份。Ironwood 在选择对象、当前英雄、聚焦兵种和编队页都保持一致时，才允许同值的交互列表沿用原模型。列表的通用赋值与事件路由规则保持不变。
