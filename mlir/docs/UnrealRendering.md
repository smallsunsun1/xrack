# Unreal Engine 5.9 渲染能力与 XRack 的对应关系

> 当前默认路径和新接口见[统一场景](UnifiedScene.md)。下文中旧版本的测量保留当时的配置。

核对日期为 2026 年 12 月 16 日。Epic 于 12 月 10 日发布 [Unreal Engine 5.9](https://www.unrealengine.com/news/unreal-engine-5-9-is-now-available?lang=en)。本页按 [5.9 发布说明](https://dev.epicgames.com/documentation/en-us/unreal-engine/unreal-engine-5-9-release-notes?application_version=5.9)和仓库中的实际执行入口比较。两套引擎没有做同内容、同硬件的直接性能对比。

## 先区分三条 XRack 路径

- **普通 Scene3D** 负责现有游戏的材质、灯光、阴影、动画与视口合成。[实例路径](../../crates/xrack-renderer-wgpu/src/scene3d/instances.rs)已支持部分大型刚性实例列表的 GPU 剔除及间接绘制。
- **GpuWorld** 由应用显式注册并提交场景，使用专用几何、动画、光照和纹理数据。见[功能与约束](../../docs/gpu-world.md)。普通场景中使用了同名或类似效果，并不能证明该场景走了 GpuWorld。
- **XRG / XRS** 是独立渲染器目标，使用 MLIR 构建调度与特化计划，Naga 构造或验证 Shader。普通目标不链接实验图编译库。本文的实测对象是 [Ironwood](../../examples/ironwood/ironwood.xr) 的普通游戏视图加可选实验路径。

## 为什么不让所有游戏显式创建 GpuWorld

Epic 的 [GPU Scene 与动态实例化说明](https://dev.epicgames.com/documentation/en-us/unreal-engine/mesh-drawing-pipeline-in-unreal-engine#gpu-scene) 描述了渲染器把场景图元参数上传到全局缓冲区并按图元 ID 索引的做法。这里的 GPU Scene 属于渲染器内部的数据组织。XRack 的 GpuWorld 是面向调用者的专用扩展，要求提供显式的批次、实例和驻留数据。两个名字容易混淆。

建议游戏继续用统一的视口和场景语义。由渲染器维护可增量更新的 GPU 场景数据，按批次选择合适的算法。已有的 GpuWorld 可以继续承载需要专用数据布局的工作，也可以逐步把成熟能力下沉到常规视口。是否选择 MLIR 规划器是另一个独立决策。

## 按执行机制对照

| Epic 的机制 | XRack 已有实现 | 仍缺少的部分 |
|---|---|---|
| [Nanite](https://dev.epicgames.com/documentation/en-us/unreal-engine/nanite-virtualized-geometry-in-unreal-engine) 在导入时构建三角簇层级，细粒度流送并按屏幕需求选择几何 | GpuWorld 有[簇级剔除](../../crates/xrack-renderer-wgpu/src/scene3d/world/meshlet.wgsl)、[Hi-Z](../../crates/xrack-renderer-wgpu/src/scene3d/world/hiz.wgsl)、预设几何 LOD 和间接工作队列。普通视图新增[混合实例剔除](MixedVisibility.md) | 缺少通用的层级簇构建、按屏幕误差连续选择、几何页驻留和配套光栅化流程。普通视图的工作单位是实例 |
| [Mesh Drawing Pipeline](https://dev.epicgames.com/documentation/en-us/unreal-engine/mesh-drawing-pipeline-in-unreal-engine) 缓存可复用的绘制描述并合并兼容命令 | [实例绘制计划](../../crates/xrack-renderer-wgpu/src/scene3d/instances.rs)保留顺序和材质边界，部分路径有渲染包与间接参数缓存 | 跨所有阶段的统一命令缓存、跨几何页的材质分组和可编程材质的安全合批 |
| [RDG](https://dev.epicgames.com/documentation/en-us/unreal-engine/render-dependency-graph-in-unreal-engine) 分析资源生存期、内存别名和异步计算依赖 | [XRG](../bindings/rust/graph.rs) 有依赖与活跃性分析、[图像复用](ImageGraph.md)、[前向视图调度](ForwardView.md)和[缓存预算](FrameProfile.md) | 还未将全部 UI、世界、视口及交换链提交纳入一个可跨队列调度的图。wgpu 的单队列录制顺序不能直接等同于独立异步计算队列 |
| [Lumen](https://dev.epicgames.com/documentation/en-us/unreal-engine/lumen-global-illumination-and-reflections-in-unreal-engine) 统一动态漫反射间接光和反射，支持软件与硬件追踪 | 普通路径有[屏幕空间间接光和反射](../../crates/xrack-renderer-wgpu/src/scene3d/screen_lighting.rs)、反射探针。GpuWorld 有[体素辐照度传播](../../crates/xrack-renderer-wgpu/src/scene3d/world/radiance.wgsl) | 尚未找到通用表面缓存、距离场追踪、硬件光追场景及多种追踪结果的一致组合 |
| [MegaLights](https://dev.epicgames.com/documentation/en-us/unreal-engine/megalights-in-unreal-engine) 对重要光源做随机采样，限制每像素追踪量 | 普通视图有[空间光源掩码](../../crates/xrack-renderer-wgpu/src/scene3d/lighting.rs)，GpuWorld 有[计算着色器光网格](../../crates/xrack-renderer-wgpu/src/scene3d/world/light_grid.wgsl)，实验路径可针对灯光作用域和 PCF 采样数特化 | 缺少统一的随机直接光采样、可见性追踪和相应的时空降噪 |
| [Virtual Shadow Maps](https://dev.epicgames.com/documentation/en-us/unreal-engine/virtual-shadow-maps-in-unreal-engine) 根据屏幕深度分配虚拟阴影页，跨帧缓存并局部失效 | [阴影图集](../../crates/xrack-renderer-wgpu/src/scene3d/shadow.rs)有级联、分块打包、缓存与 PCF 过滤 | 现有的 ShadowPage 是图集放置结构。缺少虚拟地址映射、接收端按需请求和脏页重绘 |
| [Streaming Virtual Texturing](https://dev.epicgames.com/documentation/unreal-engine/streaming-virtual-texturing-in-unreal-engine) 根据实际可见纹理块流送 | GpuWorld 有[页表与反馈](../../crates/xrack-renderer-wgpu/src/scene3d/world/pages.wgsl)、[驻留祖先采样](../../crates/xrack-renderer-wgpu/src/scene3d/world/virtual.wgsl) | 缺少对普通材质、地形和编辑器导入的统一透明接入。虚拟纹理页不等于虚拟几何页或虚拟阴影页 |
| [TSR](https://dev.epicgames.com/documentation/en-us/unreal-engine/temporal-super-resolution-in-unreal-engine) 从较低内部渲染分辨率重建较高分辨率结果 | [时域着色器](../../crates/xrack-renderer-wgpu/src/scene3d/temporal.wgsl)支持运动向量、重投影、深度拒绝和邻域限幅 | 尚未找到同级的跨分辨率时域重建和反遮挡细节恢复。当前游戏 4K 回放是原生分辨率 |
| [Substrate](https://dev.epicgames.com/documentation/en-us/unreal-engine/substrate-materials-in-unreal-engine) 支持组合与分层的材质闭包 | [场景材质](../../crates/xrack-renderer-wgpu/src/scene3d/scene.wgsl)有 PBR、清漆、透射、法线、材质钩子和 Naga 特化 | 缺少可组合 BSDF 闭包图及按材质复杂度分类着色的完整实现 |
| [PSO Precaching](https://dev.epicgames.com/documentation/en-us/unreal-engine/pso-precaching-for-unreal-engine) 收集并异步编译可能使用的管线 | [预热](../../crates/xrack-renderer-wgpu/src/scene3d/render_world.rs)复用已驻留材质，部分特效支持 Tokio 后台编译 | 目前主视图预热有明确上限，首次绘制仍有同步成本，缺少跨场景、跨资源包的完整覆盖 |
| [Gaussian Splats](https://dev.epicgames.com/documentation/en-us/unreal-engine/gaussian-splats-in-unreal-engine) 属于 5.9 的实验能力 | 仓库有普通粒子和网格渲染 | 未发现等价的 PLY/SPZ 高斯资产导入、簇级选择和高斯投影合成 |

## 对 XRack 更有价值的切入点

5.9 优化了 Nanite 的简单与复杂工作拆分、候选簇范围表示和场景相关遍历。它还将光能筛选移入可供多种光照路径使用的公共逻辑，并提供了避免无消费者阶段的优化。详见 [Epic 5.9 渲染变更](https://dev.epicgames.com/documentation/en-us/unreal-engine/unreal-engine-5-9-release-notes?application_version=5.9)。

本次优先落地普通前向视图的刚性实例分离、短长批次调度和增量缓存。动态蒙皮、透明顺序和捕获副作用仍需要各自的执行契约。后续更值得先测试原生视口上的保守 Hi-Z，覆盖遮挡体移动、相机切换、深度反转和多视口。再评估几何层级和页流送，避免过早承担完整虚拟几何资产管线的开发成本。
