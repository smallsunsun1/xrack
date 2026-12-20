# XRack 游戏引擎能力与验收边界

从[场景制作面板](../examples/game-editor/README.md)开始，可以使用同一份工程查看材质、粒子、关键帧、程序化布局和从磁盘挂载的分区。平台宿主继续使用原有的 `GameRuntime`，XRG 的 MLIR 编译仍然可选。

[项目交付与运行时接入](game-readiness.md)说明了如何在临时目录中验证打包、安装、关卡运行和存档恢复，以及独立游戏宿主的验证范围。

## P0 公共能力

| 方向 | 执行入口 | 目前的边界 |
| --- | --- | --- |
| 1. 世界和 ECS | [CompiledWorld](../crates/xrack/src/engine/content.rs) 将 `PersistentId` 映射到分区与本地序号。`Regions` 挂载 `Authored`、姿态、模型和可选固定碰撞体。`resolve_placement` 返回当前实体和可见时的绘制槽位。 | 静态对象和可移动的持久化实体分开管理，避免分区切换时混淆身份。调用方仍需接入游戏自己的动态状态。 |
| 2. 资产编译与缓存 | [Cache](../crates/xrack-game/src/content/cache.rs) 对带长度的有序输入、配方版本和目标计算 SHA-256。对象内容单独散列。可生成线性 RGBA8/BGRA8 Mip 链以及刚性几何页。`RenderAsset::cooked_texture` 读取正方形二次幂纹理并按需转换 sRGB 页。 | 这里的页面缓存使用本地文件，调用方提供配方依赖。独立的 [glTF 纹理导入](../crates/xrack-scene-import/src/mesh_materials.rs)与[材质上传](../crates/xrack-renderer-wgpu/src/scene3d/material.rs)已支持按设备转换 Basis KTX2。仍需跨机器共享配方缓存与更多 DCC 导入验证。 |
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
| 5. 动画 | [PoseDatabase、IK 与重定向](../crates/xrack-game/src/motion/solver.rs) 提供加权精确近邻、接触约束、两骨 IK、FABRIK 和局部旋转基变换。 | Studio 已支持[动作库与混合空间](../examples/game-editor/README.md#locomotion-blend-space)、多目标 IK 和[角色重定向](../examples/game-editor/README.md#character-retargeting)。仍需准备动作特征和骨骼映射，受角色层级、通道与数量限制。 |
| 6. AI 与导航 | [NavMesh](../crates/xrack-game/src/navigation/mesh.rs) 从三角形排除陡坡，按毫米精度及高度匹配边，支持动态阻断、单向跨层链接、视锥与遮挡回调、地面群体预测转向。 | 三角形拓扑在分区、障碍或链接变化后重建。原 `route` 保留门户中点，`route_smoothed` 复用 XRack 的漏斗算法，保留高度与单向跨区通道。门户半径过滤不能替代完整碰撞检测。仍需体素烘焙和大群体调度。 |
| 7. 物理 | [Tires](../crates/xrack-game/src/physics/motors.rs) 可选用内外轮转角、随速转向和前后制动力。`damage_bond` 用累积冲量解除预制碎片关节。`Fabric::collide_sphere` 处理布料球碰撞。 | 需要宿主上报冲量。尚无运行时几何切割、布料自碰撞和完整形变车身。 |
| 8. GPU 特效 | [ParticleProgram](../crates/xrack-renderer-wgpu/src/scene3d/world/forces.rs) 可组合 16 个有序风场、吸引、旋涡、空气阻力及限速操作，更新现有粒子模拟无需重建位置。 | 有界操作序列，尚无通用事件图、任意发射器间通信和带断点的节点调试。 |
| 9. 实时网络 | [Outbox、Inbox](../crates/xrack-game/src/network/snapshots.rs) 补充有界 UDP 运动快照。支持优先级、等待加权、过期包丢弃、可见对象过滤、插值和有限预测。 | 需通过可靠通道同步实体和时间线，过滤新基线之前的 tick。裸 UDP 适用于本地测试或可信链路，公网需要受保护的数据报传输、拥塞控制和广域压测。 |

### GPU 接入约定

`xrack::renderer::gpu_world::resolve::View` 按相机创建，源和目标独立分配。生产者写入 `input()`，每个像素 64 字节，含世界位置、线性深度、法线、粗糙度、线性反照率、响应掩码、运动 UV 和视线斜率。通过 `set_scale` 改变源尺寸后按新尺寸紧密排列。`encode` 记录需求、页映射、更新阴影页、着色和重建命令，输出 RGB 与线性深度的四通道浮点缓冲。在两帧内消费该缓冲。切镜头用 `cut`，放弃录好的命令时调用 `reset`。宿主负责纹理转换和最终合成。运行时不依靠像素回读作决策。

## P2 制作与交付

| 方向 | 已验证的能力 | 边界 |
| --- | --- | --- |
| 1. 材质与粒子 | [面板](../crates/xrack-game-editor/ui/studio.xr) 调用共享材质图和粒子程序，GPU 可截图比较。 | 参数面板与图案模板，未提供完整特效节点编辑器。 |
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

### 逐帧复用模型与屏幕空间结果

在固定视角的战场中，单位持续移动，界面图标和场景里大部分物件保持不变。运行时和默认 GPU 渲染器分别检查以下几类输入。它们无需启用实验性的 XRG 编译器。

| 数据 | 复用前提与失效方式 |
| --- | --- |
| [Model3D 投影](../crates/xrack-runtime/src/scene3d/spatial.rs) | 对重复访问、已冻结的简单叶子节点保存构建好的场景节点。校验存储身份、父级路径和节点名，每次重新解析资源，热替换时回到常规收集。动画绑定、子节点、姿态观察和嵌套场景不走这条捷径。 |
| [实例表](../crates/xrack-renderer-wgpu/src/scene3d/instances.rs) | 可映射的表从 128 行开始按 64 行对齐，最多预留 63 行。绘制只读有效前缀。缩短后重新增长的尾部重新写入。共享内存映射繁忙时，本次提交后续写入使用有序的暂存拷贝。 |
| [界面图集](../crates/xrack-renderer-wgpu/src/image/mod.rs) | 小型内嵌图集的非平铺彩色裁片，两边均不超过 512 像素时最多留存 240 帧，与其他近期纹理合用 32 MiB 预算。透明界面仍按正常绘制顺序合成。 |
| [不透明着色](../crates/xrack-renderer-wgpu/src/scene3d/pipeline.rs) | 管线键区分是否允许省略片元丢弃。无剖切、无渐变退出、无透明覆盖的普通不透明三角形可以使用独立入口，方便 GPU 提前排除被遮挡的片元。自定义着色、透明、蒙版、粒子等继续走原有入口。 |
| [阴影图集](../crates/xrack-renderer-wgpu/src/scene3d/shadow.rs) | 整体几何不一致时，同一路径和着色常量下按各光源视图校验实际投影物体。投影矩阵、绘制范围、材质输入、裁切和相关粒子或世界版本都必须仍然匹配。 |

[增量环境光遮蔽](../crates/xrack-renderer-wgpu/src/scene3d/occlusion/incremental.rs)在 GPU 端保留一份半分辨率的上一帧深度。3840 × 2160 视口对应 1920 × 1080 深度，额外的历史深度约 7.91 MiB，另有一个小型变化位图。先比较每个深度样本的位表示，标记发生变化的 16 × 16 分块。由于采样半径上限为 64 像素，向四周各扩展四块。检测覆盖裁剪范围之外的深度，以处理物体离开视野后露出的区域。受影响的样本再次执行原有 AO 计算，没有跨帧混色或 GPU 到 CPU 的掩码回读。

投影参数、采样设置、裁剪区域、输出缓冲或尺寸变化时，首次更新覆盖整个有效区域。启用柔化、深度图过小或过大、设备存储绑定能力不足时，仍使用原先的计算路径。若镜头快速移动导致大部分深度改变，额外的深度比较可能抵消复用收益。设置 `XRACK_INCREMENTAL_AO=0` 可保留同一画质并单独停用增量计算。评估时分开看 4K 离屏吞吐、窗口提交和 Metal 实际呈现，具体命令见 [Ironwood](../examples/ironwood/README.md)。

### 游戏窗口的并行取帧与混合剔除

**Metal 调度**。双帧在途的 macOS 游戏窗口通过[原生绘制入口](../crates/xrack-platform-winit/src/application/redraw.rs)先检查队列余量。窗口尺寸有效且与表面配置一致时，可在 [Tokio 阻塞线程池](../crates/xrack-platform-winit/src/metal_presentation.rs)上取得本帧的 Metal drawable，让 UI 线程同时准备场景、处理动画和布局。每个正在绘制的窗口只请求一个 drawable。提交和呈现仍由 UI 线程完成，帧队列上限不变。窗口重建时检查表面身份，缩放时丢弃旧尺寸结果，再重新配置。单帧模式保持同步获取。

开启预取时，分析器的 `acquire_us` 记录 UI 线程在准备完成后仍需等待的时间。Metal 标记里的 `event=acquire` 单独测量 `nextDrawable` 调用时间，二者可能重叠。实际呈现只使用 drawable 的呈现回执。默认同步取帧。启动前设置 `XRACK_METAL_PREFETCH=1` 可在同一程序内试用并行取帧。

**部分更新间接绘制**。[混合可见性](../crates/xrack-renderer-wgpu/src/scene3d/instances/indirect.rs)为每个 GPU 批次分配独立的顶点区间及间接绘制参数。主视图保留上次的相机矩阵、批次描述、间接命令模板和实例行。当矩阵位模式、实例总数、批次和命令布局都匹配时，只把包含改动行的批次交给计算着色器。颜色、变换、选择标志等都属于实例输入。全部未变时直接复用可见实例和间接绘制参数。其余由 CPU 处理的批次仍使用本帧的可见性。

每次记录的首个混合视图可保留历史，额外视图使用独立的临时输出。取消录制会清除复用资格。实例流超过 4 MiB 时不额外复制历史顶点。默认策略仍要求至少 3,072 个 GPU 候选实例。可用 `XRACK_XRG_CULL=hybrid` 强制在符合渲染条件的小场景上测试，用 `XRACK_XRG_CULL=off` 对照直接绘制。这两种设置均可在默认 Rust 渲染器上使用。

### 原生渲染器的管线缓存与后台编译

同一 `RenderDevice` 上的画布、2D 图层、`ShaderEffect`、Scene3D、GpuWorld 和可选 XRG 都通过 [DevicePrograms](../crates/xrack-painter/src/renderer/programs.rs) 创建 GPU 程序。已经选好的管线由各绘制模块直接使用。新的创建请求才经过[设备缓存](../crates/xrack-painter/src/renderer/programs/native.rs)。扩展通过原始 wgpu API 自行创建的对象不受管理。

- 以真实设备隔离缓存。两个独立的 wgpu Instance 可以分配相同的数字 ID。原生 Metal、Vulkan、DX12 后端额外检查设备身份。无法确认身份或运行在浏览器中时沿用直接创建。
- WGSL 按完整源码匹配，固定的 Naga 阴影变体按版本和生成参数匹配。其他动态 IR 仍交给 wgpu 创建。图形和计算管线按模块句柄、布局、入口、常量位模式、顶点输入、渲染目标、采样等完整状态匹配。调试名称不影响命中。并发请求共享一次创建，验证失败允许重试。
- 每设备最多保留 192 份 WGSL（源码共 32 MiB）、64 个内建生成变体、两类布局各 256 个、512 条图形管线和 256 条计算管线。LRU 上限只约束共享缓存的引用。驱动对象的实际显存由后端管理。应用可以用 `program_cache_stats()` 读取累计命中、创建耗时和占用，用 `trim_program_cache()` 释放缓存持有的引用。已在使用的管线继续有效。
- 缓存留在进程内。`program_requests()` 的快照持有原设备的模块和布局句柄，只适合在同一设备上重放。更换设备后应重新提交源码或内建程序族。描述符中的驱动缓存继续透传。

加载关卡时可以调用[原生调度器](../crates/xrack-renderer-wgpu/src/compilation.rs)。以下函数在 UI 线程发起工作，绘制会自动收取结果。

```rust
use xrack_renderer_wgpu::{Renderer, compilation::{GameProgram, PipelineRequest, Priority}};

fn prepare_level(renderer: &mut Renderer) -> Result<(), String> {
    renderer.set_gpu_budget(std::time::Duration::from_micros(11_111))?;
    renderer.prepare_game_programs(
        &[GameProgram::Mesh, GameProgram::SunShadowPcf16, GameProgram::AmbientOcclusion],
        Priority::Soon,
    )?;
    renderer.prepare_shader_effect(
        "fn shade(uv: vec2f, frame: vec4f) -> vec4f { return sample_source(uv); }",
        1,
        Priority::Background,
    )?;
    renderer.prepare_program(
        PipelineRequest::compute_wgsl("clear", "@compute @workgroup_size(1) fn main() {}", "main"),
        Priority::Background,
    )?;
    Ok(())
}
```

`PipelineRequest::shader` 可单独准备 WGSL。`render` 和 `compute` 接受已具备模块句柄的完整 wgpu 描述符。后续使用相同描述符调用 `DevicePrograms` 才能命中。2D 效果使用同一份 `shade` 和纹理数量，渲染线程仍负责输入纹理和采样器。Scene3D 根据场景属性提前准备 AO、显示转换、Bloom、景深和网格的常用变体。其他变体可在切场景前显式提交。首次使用时若仍在编译，绘制可能等待该任务，遗漏的管线仍按需创建。

每个渲染器的队列最多容纳 128 个任务和 16 MiB 待处理源码，最多派发两个 Tokio 阻塞任务。`Soon` 可以提升相同的待处理请求。`poll_programs()` 非阻塞地收取结果并推进队列，`compilation_stats()` 读取快照，`take_compilation_error()` 取走最近一次错误。离开交互渲染后，加载循环可定期调用 `drain_preparation()`，直到 `running + queued == 0`，再检查 `failed`。释放渲染器时取消未启动的工作，已经进入驱动的创建调用可能继续完成。

GPU 时间戳覆盖首个到末个受测 3D 视口。几何校准和可选 XRG 实验优先占用查询。有效样本按最新值 25% 做平滑。连续两次达到预算时暂停派发新的后台任务，连续三次低于 80% 时允许两个任务，中间区间允许一个。`Soon` 至少保留一个执行位置。16 帧没有有效反馈时恢复单任务。显式指定预算后，GpuWorld 的纹理上传额度随压力调整为硬上限的四分之一、一半或全部，允许首个符合硬上限的页面继续推进。调度不修改分辨率、着色质量或物理帧率。整帧表现仍需单独检查 UI、窗口等待和实际显示回执。

| 进程开关 | 作用 |
| --- | --- |
| `XRACK_PROGRAM_CACHE=0` | 绕过设备缓存并关闭依赖它的预热，保留各模块原有的局部缓存 |
| `XRACK_ASYNC_PROGRAMS=0` | 关闭新后台队列，继续复用同步创建的对象 |
| `XRACK_GPU_BUDGET_US=11111` | 启用持续采样和纹理上传调节。默认仅在有编译工作时采样，参考预算 11,111 微秒 |
| `XRACK_OVERLAY_PREWARM=0` | 独立关闭画布原有的图集和蒙版预热 |

用以下命令复现 GPU 压力测试。去掉末行的三个选项可以单独测场景成本。将预算换为 `4000` 可检查调度器在持续超预算时能否优先处理即将使用的程序。运行结束分别报告最后一帧和加载队列排空后的状态，后者不计入 FPS。

```sh
bazel run //tests:world_gpu_bench -- --actors 100000 --frames 60 --completion \
  --unique-poses --uhd --lod --mixed-lod --distant --materials --pbr --particles 16384 \
  --warm-programs --compile-variants 32 --gpu-budget-us 11111
```

### 跨进程预热与 Vulkan 管线归档

应用可以把 `XRACK_PIPELINE_CACHE_DIR` 指向专用可写目录。渲染器记录本次运行中真正请求的内建程序族及其首次请求次序，退出时原子更新 JSON。也可在关卡切换时调用 `renderer.save_program_profile()?`。下一次启动在构造画布之前开始预热，后台工作仍遵守 GPU 预算，实际需求可提升排队优先级。`compilation_stats().restored` 记录从上次运行安排的任务数，成功、失败和缓存命中另行统计。应用名、适配器、驱动信息和版本共同划分记录。格式版本不符、未知或重复程序、文件超出 2 KiB 时从空记录开始。只允许重建已知的内建程序，文件不含用户着色器、设备句柄或可执行代码。仅由预热触发的请求不会进入下一轮记录。

Metal 使用上述预热记录和系统驱动缓存。wgpu 30 在支持 `PIPELINE_CACHE` 的 Vulkan 设备上还可以导出驱动二进制。宿主在构造渲染器之前调用 [`RenderDevice::attach_vulkan_archive`](../crates/xrack-renderer-wgpu/src/compilation/archive.rs)，保留返回的归档对象。之后未显式指定其他驱动缓存的图形和计算管线共享该缓存。加载结束或退出时在帧循环外调用 `archive.save()`。其他后端返回 `Ok(None)`。

该接口为 `unsafe`。宿主必须保证目录私有，已有二进制只能来自该接口保存的 wgpu 数据。不能使用可下载资源、模组目录或不受信任的共享目录。文件按适配器分开，采用临时文件原子替换，限制为 64 MiB。版本头和 CRC 用于检测损坏，来源保证由宿主负责。普通预热目录不会触发驱动二进制导入。

### 视线和地形高度

共享 `Grid::height_line` 沿主轴每次前进一步，并保留次轴的整数余数。起始位置包含两端的留白。坐标取整、障碍物检查顺序和高度插值与直接计算每个采样点一致。坐标越界、末行缺失或采样高度无效时按受阻处理。

### 场景的增量更新

`SceneRows::update_changed` 在实体列表和顺序稳定时接受按索引递增的稀疏更新。先完成所有采样，再写入对应行，因此采样函数读取到的是上一份完整快照。行键不变，各行继续按字段通知依赖者。整份模型的编辑版本在一批中最多增加一次。没有实际变化时不通知。实体增删或排序变化仍由 `update` 对账。

`Node::set_properties` 按源顺序处理属性。对共享快照，首个实际变化之前的标量、字符串和三维变换不会触发复制。三维变换按浮点位比较。模型、纹理、资源句柄等仍替换底层数据。直接写入属性表仍走保守的失效路径。

挂载的视口只保留上轮使用过的局部姿态采样，最多 256 组，共 4,096 个网格放置项。每次仍解析实时资源。骨架对象、片段对象、采样时间的精确位、实例范围和姿态需求必须相同。世界变换、拾取与父子关系仍按当前帧计算。骨骼覆盖、分层动画、附加摄像机或光源、形变权重等沿用各自的完整求值。资源重新加载或视口卸载时不会把旧姿态应用到新资产。

共享的双字光源遍历先选取包含下一盏灯的 32 位掩码，再查找最低有效位。不会重排光源或更改阴影采样。HDR 合成在输入纹理视图、管线和设置完全相同时复用绑定。输入纹理内容仍由 GPU 每帧读取。无色调映射的路径可以保留两组同尺寸的交替视图绑定，尺寸改变时释放旧绑定。

### 混合可见性与间接绘制

批量实例可以同时包含 GPU 剔除和普通绘制。每个视口分别维护长短两类可见性描述表。主视口复用已有 GPU 存储，只上传发生变化的首尾描述之间的区间。派发数量由本次有效描述数决定，旧表末尾不会参与本次绘制。裁剪矩阵改变时重新检查所有实例，额外视口使用独立资源。

通过 `SceneDrawStats` 中的 `visibility_run_allocations`、`visibility_run_updates` 和 `gpu_visibility_binding_hits` 分别查看分配、局部更新和绑定复用次数。少量实例的场景仍可直接绘制。间接绘制路径与可选的 MLIR 优化相互独立。

### 基于呈现反馈的游戏窗口调度

macOS 上的双帧、未限帧游戏窗口在启用 Metal 呈现反馈且窗口尺寸稳定时，可以提前准备一帧。两个 GPU 提交都未完成时，UI 线程先更新动画和场景，取 drawable 之前再次检查容量。仍无空位时，返回事件循环等待完成通知，恢复时复用帧回调结果并检查场景更新。不会保留第三张 drawable。可通过 `XRACK_GAME_PREPARE_AHEAD=0` 恢复先等待再准备的行为。

双帧、未限帧游戏窗口默认按取帧压力预取。连续两次等待至少 0.7 ms 或单次等待达到 4 ms 后，后续有提交空位的帧可以在准备期间异步取得 drawable。单次长等待后，连续 12 次小于 0.25 ms 的取帧即可退出预取。等待至少 100 ms 时重置。若有取帧压力且两个 GPU 槽位都被占用，先登记一个请求。下一次 GPU 完成通知释放槽位时，就能把这项工作投递到 Tokio 阻塞线程池，与本帧剩余 CPU 准备并行。登记和完成通知交错时会复查容量，同一个请求最多启动一次。窗口退出或队列超时重置时取消旧代尚未派发的工作。

预取完成且 UI 已准备好时，直接非阻塞地取出结果。如果 UI 先准备好，窗口会返回事件循环。Tokio 工作线程通知对应的窗口，窗口在下一次绘制请求中检查任务身份、表面和尺寸，复用之前的帧回调结果。迟到的通知不会唤醒下一次取帧请求。预取未激活、首次遇到压力或不支持原生 Metal 呈现的窗口仍可能同步等待。

默认调度以实际呈现回执估计周期，只有持续出现较深的显示队列时才按截止时间唤醒。固定帧率和单帧队列沿用已有调度。`XRACK_GAME_PIPELINE=auto` 关闭唤醒偏差补偿但保留反馈。`XRACK_GAME_PIPELINE=off` 关闭自动预取和反馈调度，仍可提前准备。

- 实际显示回执连续稳定后，只有提交到显示的延迟持续偏高才推迟下一次动画唤醒。小幅唤醒偏差沿用上一次期限，避免定时器抖动累积。漏刷后暂停延迟，连续变频后重新估计。等待过程保留原生事件处理和用户输入。
- 直接测量 `nextDrawable`，持续出现取帧等待时通过 Tokio 预取，让 UI 同时准备动画与布局。短等待累积后回到同步取帧。单个窗口同时只有一个预取请求。窗口尺寸改变时先释放旧结果。多个时钟有重叠，避免把 UI 剩余等待与驱动取帧时间相加。

显式设置 `XRACK_ADAPTIVE_PACING=0` 或 `XRACK_METAL_PREFETCH=0` 可分别关闭反馈限速与预取。后者设置为 `1` 则强制对符合条件的窗口预取。采样字段和 GPU 时间戳见[帧性能分析](testing.md#frame-profiling)。

### 视口输出、时间域重建和分块渲染

默认路径遵循场景指定的栅格尺寸、采样和 HDR 管线。下列原生实验在进程启动前选择，均保留已有的显示输出尺寸和 UI 逻辑坐标。不同模式的性能需要搭配图像误差一起比较。

| 开关 | 用途 |
| --- | --- |
| `XRACK_TILE_RESOLVE=1` | 符合条件的不透明视口直接写入 sRGB 颜色附件，使用硬件多重采样解析，避免中间 HDR 图像和独立显示转换 |
| `XRACK_RENDER_SCALE=75` | 以每轴 75% 的输入尺寸绘制 3D，GPU 重建回原尺寸。固定值支持 50 到 99 的整数百分比 |
| `XRACK_RENDER_SCALE=auto` | 从 100% 开始，依据 GPU 绘制时间和可用的显示反馈在 65% 至 100% 之间调节。缺少时间戳支持时保持原尺寸 |
| `XRACK_SCALE_TARGET_US=10000` | 自动模式的 GPU 绘制时间预算，默认 10 ms，范围为 1,000 至 100,000 微秒。与后台编译预算和帧率上限独立 |
| `XRACK_WIDE_CULL=0` | 将混合剔除的长批次恢复为 32 线程工作组，便于和 128 线程实现对照 |

**画质配置**　宿主可以用 [`RenderQuality`](../crates/xrack-renderer-wgpu/src/quality.rs) 为每个渲染器单独选档。原生游戏窗口提供 `run_game_window_with_quality(component, options, profile, Some(RenderQuality::Balanced))`。离屏宿主可以在绘制前调用 `renderer.set_render_quality(RenderQuality::Quality)`。切换档位会重置低分辨率图像、运动历史和动态预算反馈。重复设置同一档不会重置。没有宿主覆盖时，启动配置按 `XRACK_RENDER_QUALITY`、`XRACK_RENDER_SCALE`、原生的顺序选择。

| 档位 | 3D 每轴比例 | 3840×2160 下的场景输入 | 历史取样 |
| --- | ---: | --- | --- |
| `native` | 100% | 3840×2160 | 保留场景原有设置 |
| `quality` | 85% | 3264×1836 | 物体运动、表面 ID 和深度 |
| `balanced` | 75% | 2880×1620 | 物体运动、表面 ID 和深度 |
| `performance` | 60% | 2304×1296 | 相机重投影和颜色限幅 |
| `auto` | 65%–100% | 2496×1404 到 3840×2160 | 降档时使用相机重投影 |
| 数字，例如 `75` | 50%–99% | 2880×1620 | 保留原有相机重投影 |

降低每轴比例后，像素数按比例的平方变化。75% 的场景需要处理原来约 56.25% 的栅格像素，独立阴影贴图、动画、合成和 UI 仍有自身的开销。自动模式不会改变游戏模拟步长、跳过绘制帧或主动删减场景对象。应用原有的可见性剔除和细节层级规则仍然生效。

**片上附件和显示转换**　[视口渲染](../crates/xrack-renderer-wgpu/src/scene3d/mod.rs)复用已有的临时 MSAA 附件和丢弃策略。直接 sRGB 优化只允许无需后续 HDR 读取、额外调色、透明混合及自定义后处理的中性显示变换。普通 HDR 先在高精度空间平均再编码，直接模式可能先限制每个样本的亮度，尤其影响高亮轮廓。硬件是否使用片上存储由后端决定。该选项不保证画面逐字节一致。

**时间域重建**　[重建管线](../crates/xrack-renderer-wgpu/src/scene3d/reconstruct.rs)只处理每帧首个符合条件且至少为 1280×720 的不透明视口，排除已有时间采样、缓存输出、捕获依赖和额外效果等路径。两张交替使用的低分辨率线性纹理保存当前和上一帧。一个片元着色器执行 Catmull-Rom 重建、邻域限幅、历史拒绝以及中性显示变换或全画幅 Reinhard 映射。原生 UI 和文字在重建之后绘制。多重采样继续按设备支持情况选择。

两相位抖动配合历史重投影。视图身份、历史版本、尺寸和裁剪必须一致。相机切换、投影变化及提交失败会使历史失效。相机模式只在相同投影或较小的正交平移时复用历史。物体模式复用 [运动矢量通道](../crates/xrack-renderer-wgpu/src/scene3d/motion.rs)，在输入分辨率记录当前和上一帧的表面身份与对数眼空间深度。重投影后按四个相邻样本分别检查物体对应关系和深度，按有效覆盖权重混合，最后用当前邻域限制历史颜色。无有效 ID、透明覆盖、深度不符或历史缺失时，直接使用当前画面。额外的运动通道增加显存和 GPU 开销。

自动模式按首个合格视口的整帧绘制时间调节。GPU 反馈取同一帧已计时的 3D 和 UI Pass 从最早开始到最后结束的跨度，独立于几何校准和 XRG 时间反馈。只接受单个已计时 3D 视口且查询完整的样本。系统呈现与 CPU 逻辑不在 GPU 计时范围内。真实上屏回执可用时，按帧号去重，连续出现超预算间隔且 GPU 时间达到目标的 85% 时也可触发降档。显示器刷新慢而 GPU 负载低时不会单独触发降档。平滑后的 GPU 时间连续三次超预算时降档，连续十六次低于预算的 70% 且显示压力低时升档，步长为五个百分点，调节后忽略八个有效 GPU 样本。支持时间戳但无上屏反馈的离屏场景只使用 GPU 计时。

**常驻可见性数据**　相机移动时，原生间接绘制复用相同实例流的批次描述、参数缓冲和三个计算通道的绑定。相机变化只需按命令编码顺序更新 80 字节的查询参数。其他视口使用独立工作区，避免尚未提交的绘制互相覆盖。模型或绑定缓冲变化时重新匹配，取消上传时失效缓存。混合剔除复用同一套相机参数更新方式。

**混合剔除**　长批次的[计算着色器](../crates/xrack-renderer-wgpu/src/scene3d/instances/visibility.wgsl)用四个 32 位掩码生成有序压缩偏移，保留反向排列的离屏投影者。设备上限不足时沿用 32 线程实现。仅首个视口可复用驻留的参数和绑定，额外视口使用独立输出。缓存键覆盖来源、输出、相机、间接参数和批次表缓冲区。投射阴影策略变化也会使可见性缓存失效。保留原有场景规模门槛，小场景可以用 `XRACK_XRG_CULL=hybrid` 强制比较。

### 原生画质下的光照、合成与提交调度

以下选项不调整场景输入尺寸。比较时显式使用 Ironwood 的 `--quality native`，不打开 `XRACK_TILE_RESOLVE`。控制变量时分别检查真实像素、队列排空后的整帧开销和实际显示回执。

| 进程选项 | 行为 |
| --- | --- |
| `XRACK_LIGHT_GRID=dense` | 默认。第 33 盏灯出现且前 32 盏中有方向光时，继续使用 960 格单字掩码。其他数量沿用原布局 |
| `XRACK_LIGHT_GRID=legacy` | 原有的世界空间 Forward+ 分区，17–32 盏灯使用 960 格，33–64 盏灯使用 480 格 |
| `XRACK_LIGHT_TAIL=0` | 在单投影阴影的 Naga 变体中关闭第 33 盏灯的遍历优化。保留原采样位置和 PCF 数量 |
| `XRACK_LIGHT_PAIR=0` | 关闭单投影阴影变体在 33–64 盏光源时的双字掩码遍历。第 33 盏灯已有的专用路径优先，光源顺序、采样和阴影质量均不变 |
| `XRACK_LIGHT_FALLOFF=generic` | 强制使用完整的光照衰减公式，便于对照。默认情况下，全视口的局部光源均采用标准平方反比衰减时，直接以距离平方作为分母，省去额外平方根。自定义系数和非有限距离使用完整公式 |
| `XRACK_UI_BIND_CACHE=0` | 关闭跨帧复用 UI 绑定组，仍在帧内共享 |
| `XRACK_VIEW_IMAGE=0` | 对大幅预乘图像重新使用通用 UI 片元程序 |
| `XRACK_WINDOW_RESOLVE=0` | 在 Metal 的 OffscreenQueue 中关闭直接写入最终附件的优化。窗口交换链不读取该开关 |
| `XRACK_LIGHT_GRID=packed` | CPU 计算保守球体相交，按实际光源数量打包高位掩码 |
| `XRACK_LIGHT_GRID=gpu` | 在支持计算的实时光照路径中，GPU 生成掩码并有序复制回同一份光照 uniform。静态、设备不支持或关闭紧密剔除时沿用 CPU 路径 |
| `XRACK_PAINT_PREWARM=0` | 关闭新增的常规画笔与凹多边形模板状态预热，保留原来的图集与蒙版预热 |
| `XRACK_ATLAS_QUADS=0` | 关闭新的四顶点条带，恢复每个图集实例使用六个顶点 |
| `XRACK_HDR_AREA_FUSION=1` | 在符合条件的 Metal 视口中合并超采样面积滤波和中性 HDR 到 sRGB 的转换 |
| `XRACK_GAME_PIPELINE=deadline` | 未限帧双帧窗口的默认策略，按近期定时唤醒偏差略微提前请求唤醒 |
| `XRACK_XRG_SUBMISSION=live-rust` 或 `live-mlir` | 仅实验 XRG 渲染器读取，为同次提交选择 Rust 或可用的 MLIR 调度 |

**第 33 盏灯**　[光照上传](../crates/xrack-renderer-wgpu/src/scene3d/lighting.rs)会先确认方向光一定在每格的空间候选中。原掩码里它的位可以存第 33 盏灯的覆盖状态。用负的二次幂记录借用的位，解码时先恢复方向光，再单独还原高位。光源编号、作用域检查、迭代顺序与阴影槽均不重排。没有可借用位或关闭紧凑分区时使用原有布局。使用 `packed` 或 `gpu` 时仍由原先的高位打包逻辑负责。单投影光照程序在 33 盏灯时直接检查唯一的高位，不遍历空字。

**画布与输出**　绘制绑定组最多保留上一轮的 256 组，复用时核对主图、字形图、裁剪蒙版的纹理身份和采样参数。释放或重新分配图像时清理对应绑定，uniform 缓冲区扩容时全部重建。图像变换、混合、裁剪和采样规则保持不变。对于符合条件的大图，片元程序省略不相关的画笔分支。

只有引擎创建并声明了兼容 sRGB 视图的 Metal 离屏队列，才允许大尺寸、不透明且与输出逐像素对齐的首个 3D 视口直接写入最终颜色附件。保持 HDR 中间精度和 4× MSAA 的解析顺序，画布随后载入同一附件，省去一次完整的场景纹理合成。其他目标、缩放、先前已有绘制、半透明、非整屏裁剪、反馈或需要保留的视口继续使用独立纹理。用 `direct_underlays` 确认是否命中，不能将离屏节省的纹理读写计入缩放窗口。

**光照分区**　[布局与计算着色器](../crates/xrack-renderer-wgpu/src/scene3d/lighting/bins.rs)保留原来的 uniform 大小。前 32 盏灯使用每格一个字的索引掩码，其余光源的有效位按格连续排列。33–34、35–36、37–40 和 41–48 盏灯分别使用 900、810、768、624 格。更大的光源集合沿用原有布局。不同格共享一个溢出字时，GPU 只对互不重叠的位做原子或。表面、雾和粒子使用同一解码规则，按原始光源编号遍历。该方法没有限制场景光源数量。可以通过 `XRACK_VIEWPORT_TRACE=1` 检查分区数量，通过 `XRACK_DRAW_TRACE=1` 检查实际派发次数。GPU 模式增加一次计算与缓冲复制，小场景或光照变化很少时需要单独评估。

**管线与合成**　常规画笔的预热复用实际的绕数、边缘和覆盖状态构造函数。为窗口格式和 RGBA8 辅助附件分别准备画布与图像两种目标的顶点入口，避免首次绘制辅助图层时临时编译整组管线。预热由既有 Tokio 工作任务执行，首次使用仍可按需创建。计数器按调用线程区分渲染线程和后台任务，创建计时包含在请求时间内。透明图集仍按原绘制顺序实例化。顶点着色器保守收紧软裁剪边界外的四边形，着色器按像素中心计算真实覆盖率。HDR 融合只在超采样且中间纹理没有其他读者时使用。保留历史、后续调色、显式特效、普通 MSAA 以及其他后端继续使用原路径。不能将提前限制高亮的直接 sRGB 选项当作无损替代。

**调度与性能反馈**　[帧级 XRG 提交计划](../crates/xrack-renderer-wgpu/src/frame/submission.rs)复用正式渲染器的阶段依赖，包含上传、圆角、透明图集来源和合成、场景、覆盖率、画布、传输及回读。空阶段继续传递依赖。执行前验证每个阶段恰好出现一次且位于全部前驱之后。编译失败或后端缺失时采用原顺序。计划只在同一次提交内调整相互独立的工作，不能跨越已经提交的编码器。按实际存在的阶段集合缓存最多 32 个计划。普通渲染器不链接 MLIR。

开启 `XRACK_XRG_VIEW=tune` 时，实验调度器把提交阶段集合纳入帧签名，按已打点的 3D 和 UI 区间整体跨度评估候选，不能直接把有重叠的时长相加。诊断回读不会生成新的表现类型。使用相同的 `XRACK_XRG_PROFILE_CACHE` 和 `XRACK_XRG_SUBMISSION`，再用 `XRACK_XRG_VIEW=auto` 恢复已稳定的选择。缓存只包含策略编号与计时，不保存可执行代码。不同的分区模式、图集实现和调度后端使用独立的缓存键。日常默认路径保持原生，启用或关闭上述候选都需要像素和性能回归。

### 画布绘制与图层依赖

[画布调度器](../crates/xrack-painter/src/renderer/wgpu/layers.rs)检查至少 1,048,576 像素、未启用提交切片的 wgpu 画布。在一个安全区间内，先录制离屏图层，再按原顺序合成屏幕内容。每个目标内部的绘制顺序保持不变。该步骤在生成顶点扇索引、模板状态和动态偏移前执行，普通 Rust 路径也会使用。

- 依赖按底层纹理检查。不同的图片 ID 可能指向同一块纹理。屏幕命令对颜色图、字形或裁剪蒙版的读取，会阻止后续对同一资源的写入提前。
- 屏幕自身的别名、外部纹理、无法解析的纹理、滤镜、背景模糊和目标没有切回屏幕的命令流保持原顺序。没有可省的切换时也保留原命令。
- `XRACK_LAYER_SCHEDULE=0` 可用于单独回退。用 `XRACK_VIEWPORT_TRACE=1` 查看调度分段，另一次用 GPU 时间戳确认 `UI canvas` 和 `UI offscreen layer` 的实际次数。RGBA8 的整屏保存和恢复在 4K 共涉及 63.3 MiB 的逻辑颜色数据，物理带宽还受缓存、压缩和后端行为影响。

### 分级深度归约与 GPU 调度

**绘制命令。** [间接绘制表](../crates/xrack-renderer-wgpu/src/scene3d/render_world/draws.rs)负责模型部件、LOD、网格簇和阴影的命令寻址。普通刚体和混合场景共用表的分配与复用逻辑。单部件把顶点或索引数和起始位置存进包围盒描述的两个空位。两个剔除内核共用 `write_parts`，直接生成五个命令字，单部件流无需额外的参数模板上传。多部件保留静态几何范围表，由 GPU 更新各部件的实例数。连续且无填充的多条世界绘制命令可一次提交，带对齐填充的记录按实际步长逐条提交。其他视图使用独立表，避免后录制的视图改写先前命令。

**跨帧重放。** 普通不透明材质在满足管线和资源约束时，可以把直接与间接绘制记录到同一 Render Bundle。相机改变时仍要重新计算可见性，但相同的参数缓冲、偏移、实例流、材质、深度格式和绑定组可以复用绘制命令。高开销命令观察、带动画变形的绘制、额外纹理捕获、阴影和环境光遮蔽等路径仍保留原来的条件。间接绘制的真实实例数留在 GPU 端，分析器不为补全计数同步回读。

**Hi-Z。** 当 GPU 世界启用深度遮挡时，[深度归约内核](../crates/xrack-renderer-wgpu/src/scene3d/world/hiz.wgsl)使用 8 × 8 工作组。每条线程从 2 × 2 输入生成一对最近和最远深度，后续在工作组共享内存里逐级合并。最多四级后需要跨组通信，此时结束本次调度。在每一级写出完整结果，保留奇数边缘和清屏像素。仍用本帧深度判定遮挡。该优化不自动开启遮挡剔除，也不把普通 SceneView3D 变成网格簇场景。

可选的 [XRG 滤镜链优化](../mlir/lib/Dialect/XRG/Transforms/FilterChains.cc)识别深度区间归约。Rust 通过类型化操作构建器提交依赖关系，把所有中间层声明为输出。普通图像滤镜仍要求中间版本私有。深度内核保留所有中间结果，因此允许它们被其他阶段读取。编译时按相邻依赖、内核类型和四级上限分组，Rust 校验返回的计划并为其生成参数表。运行时使用同一组 GPU 内核。启用 `--define=xrg_live=true` 的实验目标可设置 `XRACK_XRG=live-mlir` 并通过 `XRACK_XRG_DUMP=1` 核对计划。默认目标不链接 MLIR。

| 配置 | 行为 |
| --- | --- |
| `XRACK_HIZ_REDUCTION=split` | 逐级归约，作为正确性和耗时对照 |
| `XRACK_HIZ_REDUCTION=tiled` | 默认分块归约，4K 下将 12 级合并为 3 次调度 |
| `XRACK_HIZ_REDUCTION=auto` | 采集当前金字塔分块与逐级归约的 GPU 耗时，尺寸或深度方向变化后重新选择 |
| `XRACK_INCREMENTAL_AO=auto` | 在满足增量条件的视图中比较增量和全量 AO。全量计算后重新进入增量模式的第一帧重建历史，不计入增量样本 |

两种自动模式共用[时间戳采样](../crates/xrack-renderer-wgpu/src/frame/viewport_gpu_timing/profile.rs)。每条路径先预热一次，再交替顺序测六对真实绘制。只有至少五对更快且中位耗时下降至少 5% 才切换，之后间隔 240 次调用再评估。优先复用现有的视口时间戳，否则异步读取专用查询缓冲。没有时间戳支持时使用默认路径。缺失、无效或者超时的样本不计为成功。决策仅针对当前阶段，整帧收益仍需用无插桩回放验证。

#### 4K 深度金字塔对照

首轮在 Apple M1 Max、Metal 上运行 `world_gpu_bench`，包含 4,096 个角色和一个前景遮挡物。开启网格簇和 Hi-Z，固定 3840 × 2160，预热 16 帧后统计 80 帧，每帧等待 GPU 完成。四种策略在 5 个回读帧上的 RGBA 摘要全部相同，最后一帧都拒绝了 5,956 个网格簇。

| 归约策略 | 每帧调度 | 关闭时间戳的整帧 FPS | 启用时间戳的整帧 FPS | 归约 GPU 时间 |
| --- | ---: | ---: | ---: | ---: |
| 逐级 | 12 | 161.65 | 153.83 | 0.230 ms |
| Rust 分块 | 3 | 169.27 | 154.10 | 0.282 ms |
| 自动选择 | 试探后 3 | 未测 | 159.43 | 0.250 ms |
| MLIR 分块 | 3 | 未测 | 167.64 | 0.217 ms |

无时间戳组每种策略两轮，顺序为逐级、分块、分块、逐级。四轮分策略诊断使用各轮 FPS 均值和归约耗时中位数的均值。MLIR 实际导出 `[4, 4, 4]`，与 Rust 分块使用同一内核和调度形状。两者有明显的运行波动，不能把计时差异归因于编译器。分块减少了 CPU 录制的调度次数，无时间戳的完成吞吐提高约 4.7%，GPU 时间未稳定下降。该负载与 Ironwood 的普通场景分开统计。

加入单部件命令生成后，在最终程序上按相同顺序复测。无时间戳时逐级和分块分别为 161.38 和 167.57 FPS，完成吞吐提高 3.8%。启用时间戳后，逐级、Rust 分块、自动、MLIR 分块分别为 157.48、162.98、159.94、159.57 FPS。四者的归约 GPU 中位耗时均值依次为 0.224、0.217、0.234、0.235 ms。自动组每轮都完成一次时间戳决策。两次测量中 Rust 和 MLIR 的排序发生反转，说明这组数据无法证明其中一个编译后端更快。

```sh
bazel build //tests:world_gpu_bench
bin="$(bazel info bazel-bin)/tests/world_gpu_bench"
XRACK_HIZ_REDUCTION=split "$bin" --actors 4096 --cover --meshlets --hiz --uhd --frames 80 --completion --no-timing
XRACK_HIZ_REDUCTION=tiled "$bin" --actors 4096 --cover --meshlets --hiz --uhd --frames 80 --completion --no-timing
XRACK_HIZ_REDUCTION=auto "$bin" --actors 4096 --cover --meshlets --hiz --uhd --frames 80 --completion
bazel build --define=xrg_live=true //tests:xrg_world_gpu_bench
XRACK_XRG=live-mlir XRACK_XRG_DUMP=1 "$(bazel info bazel-bin)/tests/xrg_world_gpu_bench" --actors 4096 --cover --meshlets --hiz --uhd --frames 80 --completion
```

### 带动画、阴影及 AO 的命令重放

[普通场景的主颜色通道](../crates/xrack-renderer-wgpu/src/scene3d/mod.rs)可对带蒙皮、形变、动态灯光、阴影和环境光遮蔽的不透明绘制创建 Render Bundle。关节矩阵、形变权重、灯光和阴影投影按本帧命令顺序写入有界的常量缓冲池。一个视图内共享同一套关节姿态的模型部件共用上传槽。动画内容变化仍更新 GPU 数据。AO 深度有效性额外检查关节姿态和形变权重，避免同一个绑定组已经指向新姿态时复用旧的深度结果。

每个签名包含视口裁剪区域、附件格式与采样数、接收阴影的着色路径、材质和网格、变形绑定、实例流和间接绘制参数等。阴影图集可能在两张纹理之间轮换，分别保留对应的绑定和命令。签名改变、资源替换或命令录制失败会重录或回到逐条绘制。带程序化材质、实时捕获、局部反射探针、额外附件或特殊管线状态的场景仍受原有条件限制。半透明排序仍独立处理。设备不支持所需的缓冲更新路径时继续直接绘制。

| 能力 | 直接影响 | 适用边界 |
| --- | --- | --- |
| 普通场景的 Hi-Z | 从全分辨率场景深度预绘制中构建金字塔，沿用 GPU 世界的归约内核和调度计划。多采样时归约所有样本，包括轮廓处的背景。 | 用于符合条件的大型驻留三角网格。不会把半分辨率的 AO 深度当作全分辨率遮挡依据。临时预绘制只供遮挡判定，颜色通道仍按原始深度加载策略执行。 |
| 跨通道可见性 | 颜色与兼容的相机深度绘制共用可见前缀和间接参数。启用阴影时，GPU 将摄像机外的行反向写入同一实例区间的尾部。 | 对光源需要整个原始批次的情形，深度阴影读取前缀和尾部。若投影范围只覆盖部分批次或有额外数据，回到原始行。相机不可见的投影物体不能直接删除。 |
| 材质合批 | 相邻且使用同一材质槽、体积变换、可见性、光照和深度规则的连续不透明三角形范围合并到首条间接命令。 | CPU 在导入时判断范围是否兼容，GPU 更新可见实例数。保留后续命令偏移，不重排材质，不跨网格合并，拾取继续使用原始部件。 |

设置 `XRACK_SHADED_BUNDLES=0` 可关闭新增的复杂场景重放和配套的动态常量槽。普通视口默认复用已有的 `depth-prepass`，设置 `XRACK_SCENE_HIZ=1` 可为符合条件的场景额外请求深度预绘制，`XRACK_SCENE_HIZ=0` 禁用普通场景的这条归约路径。强制预绘制会增加绘制、带宽与深度归约开销，应按负载对照。MLIR 保持可选。

原生窗口设置 `XRACK_FRAME_PROFILE_DIR` 时，`*.render.csv` 追加每帧的 `shaded_candidates`、`shaded_hits`、`animated_hits`、`bundled_draws`、`shared_depth_draws`、`shared_shadow_ranges`、`merged_ranges` 和 `depth_pyramids`。前三项统计同时使用阴影和 AO 的不透明主通道。一个窗口帧可能包含多个视口，所以通用的动画重放占比应以候选次数为分母。记录这些计数无需从 GPU 读回实例列表，也不会打开逐条绘制观察。
