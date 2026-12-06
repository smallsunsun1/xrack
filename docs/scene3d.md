# 3D 场景

`SceneView3D` 把 wgpu 绘制的场景放进普通 XRack 窗口。视口和按钮、表格、工具栏一样参与 2D 布局。用 `.xr` 绑定模型、相机和材质，应用逻辑可以通过属性和回调更新场景。

## 跑起第一个场景

在仓库根目录运行下方命令。示例同时展示矩形、圆柱和圆锥，以及可以切换材质和相机的 2D 控件。

```sh
bazel run //examples/puzzle3d:play_primitive_meshes
```

在 VS Code 中也可以打开 [示例源码](../examples/puzzle3d/primitive_meshes.xr)，运行 **XRack: Open Live Preview**。预览工具栏的 **3D Stats** 显示视口尺寸、网格、阴影、粒子和通道耗时。GPU 耗时依赖设备支持时间戳查询。 [VS Code 与预览](editor.md)

## 用 .xr 搭建视口

下面这个组件把一个立方体和一个旋转按钮放进同一列。按钮改变角度时，`model <- …` 会重新计算场景记录。记录名 `Actor` 可以替换，编译器按字段及其类型检查场景接口。

```xr
struct Actor {
    id: string, mesh: string,
    x: float, y: float, z: float,
    scale-x: float, scale-y: float, scale-z: float,
    yaw: float, pitch: float, roll: float, color: color,
}

export component BoxDemo inherits Window {
    width: 440px;
    height: 320px;
    private property <float> angle: 20;

    VerticalLayout {
        view := SceneView3D {
            vertical-stretch: 1;
            camera-yaw: 24;
            camera-pitch: 15;
            camera-distance: 4;
            scene-background: #202634;
            model <- [Actor {
                id: "box", mesh: "primitive:box",
                x: 0, y: 0, z: 0, scale-x: 1, scale-y: 1, scale-z: 1,
                yaw: root.angle, pitch: 0, roll: 0, color: #79c4ad,
            }];
        }
        turn := Button {
            text: "旋转";
            clicked => { root.angle += 15; }
        }
    }
}
```

- **模型与资源**。用 `@mesh-url("models/example.glb")` 引用随应用构建的本地模型。在 Bazel 里通过 `xr_ui_library(assets = [...])` 声明资源。需要打开用户选择的本地文件时，可用 `MeshLoader3D` 读取 `asset: meshasset3d`，再在记录字面量中写 `mesh-asset: loader.asset`。
- **相机与交互**。`view.project(world)` 返回投影结果，`view.pick(point)` 返回物体 ID，`view.hit(point)` 返回命中详情。拾取点相对于视口左上角，单位为逻辑像素。从世界坐标发起的物理查询使用 `Physics3D`，根据可见几何查询可以用视口上的 `ray-hit`。
- **灯光与材质**。视口接收灯光列表、环境与阴影设置。模型记录接收 PBR 材质和材质槽覆盖，贴图通过 `@texture-url` 引用。可用 `@material-shader-url` 加载可编程材质，用 `@shader-url` 加载视口后处理。
- **2D 与 3D 合成**。窗口直属的视口可以用 `render-mode: "underlay"` 或 `"overlay"` 选择相对普通内容的绘制层。也能把视口输出作为其他元素的纹理。
- **物理与粒子**。`Physics3D` 提供刚体世界、关节和空间查询。`particle-emitters` 和 `particle-affectors` 分别描述发射器与影响器，可以给粒子设置拖尾、模型和光照。

## 按功能找示例

如果数据是柱状、散点或高度网格，可以使用 [3D 图表](controls.md#3d-图表)。`charts3d.xr` 基于相同的 `SceneView3D`，提供坐标轴、数据系列和点击拾取。运行 `bazel run //examples/charts:charts3d` 体验三个组件。

下表中的 `play_*` 目标可用 `bazel run //examples/puzzle3d:<目标>` 启动。在 VS Code 中也可以直接打开对应的 `.xr` 学习声明和绑定。

| 功能 | 示例源码 | Bazel 目标 |
| --- | --- | --- |
| 基础图元与拾取 | [primitive_meshes.xr](../examples/puzzle3d/primitive_meshes.xr) | `play_primitive_meshes` |
| 随场景节点移动的坐标轴与三面网格 | [axis_grid.xr](../examples/puzzle3d/axis_grid.xr) | `play_axis_grid` |
| 本地模型加载与点击拾取 | [declarative_mesh.xr](../examples/puzzle3d/declarative_mesh.xr) | `play_declarative_mesh` |
| 按网格源列表分帧预加载，在视口创建前准备 GPU 缓冲 | [resource_preload.xr](../examples/puzzle3d/resource_preload.xr) | VS Code 预览中的 `DirectMeshPreloadDemo` |
| 按需加载完整 3D 子场景并查看单个挂载实例 | [loader3d.xr](../examples/puzzle3d/loader3d.xr) | `play_loader3d` |
| 两个独立的 3D 物理子场景，移动和卸载其中一个 | [loader_physics.xr](../examples/puzzle3d/loader_physics.xr) | VS Code 预览 |
| 装载场景中的局部旋转枢轴、运动接管和释放 | [loader_physics.xr](../examples/puzzle3d/loader_physics.xr) | VS Code 预览中的 `KinematicPivotDemo` |
| 声明式角色、移动平台、着地状态与 `shape-hit` | [character_controller.xr](../examples/puzzle3d/character_controller.xr) | VS Code 预览，点 **Step** 查看命中计数 |
| 动态刚体的重力、阻尼和轴锁绑定 | [spatial_physics.xr](../examples/puzzle3d/spatial_physics.xr) | VS Code 预览中的 `RigidBodyDynamicsDemo` |
| 复合碰撞体的质量模式、世界密度与显式惯量 | [spatial_physics.xr](../examples/puzzle3d/spatial_physics.xr) | VS Code 预览中的 `RigidBodyMassModesDemo` |
| 共享物理材质、碰撞过滤和暂停模拟 | [spatial_physics.xr](../examples/puzzle3d/spatial_physics.xr) | VS Code 预览中的 `PhysicsBodySettingsDemo` |
| 双感应区的进入、离开与实体接触回调 | [physics_transitions.xr](../examples/puzzle3d/physics_transitions.xr) | VS Code 预览 |
| 定向感应报告与按刚体分组的接触点回调 | [spatial_physics.xr](../examples/puzzle3d/spatial_physics.xr) | VS Code 预览中的 `PhysicsReportsDemo` |
| 从 GPU 实例表派生可独立交互的 3D 委托 | [instance_repeater.xr](../examples/puzzle3d/instance_repeater.xr) | `play_instance_repeater` |
| 实例化、重排和按稳定节点引用选取 3D 委托 | [repeater3d.xr](../examples/puzzle3d/repeater3d.xr) | `play_repeater3d` |
| 按相机距离切换整棵子树 | [subtree_lod.xr](../examples/puzzle3d/subtree_lod.xr) | `play_subtree_lod` |
| 给子树 LOD 指定参考相机和淡变宽度 | [subtree_lod_camera.xr](../examples/puzzle3d/subtree_lod_camera.xr) | `play_subtree_lod_camera` |
| 子树 LOD 的声明式和导入灯光 | [subtree_lod_lights.xr](../examples/puzzle3d/subtree_lod_lights.xr) | `play_subtree_lod_lights` |
| 子树 LOD 的粒子、跟随发射与力场 | [subtree_lod_particles.xr](../examples/puzzle3d/subtree_lod_particles.xr) | `play_subtree_lod_particles` |
| 跟随节点和视口 LOD 的体积雾 | [subtree_lod_fog.xr](../examples/puzzle3d/subtree_lod_fog.xr) | `play_subtree_lod_fog` |
| 跟随节点和视口 LOD 的反射探针 | [subtree_lod_probes.xr](../examples/puzzle3d/subtree_lod_probes.xr) | `play_subtree_lod_probes` |
| 独立设置反射探针的清屏色与天空盒 | [probe_background.xr](../examples/puzzle3d/probe_background.xr) | `play_probe_background` |
| 原尺寸 KTX2 天空盒与独立 IBL | [skybox.xr](../examples/puzzle3d/skybox.xr) | `play_skybox` |
| KTX2 与六张独立面图驱动的反射探针 | [reflection_cubemap.xr](../examples/puzzle3d/reflection_cubemap.xr) | `play_reflection_cubemap` |
| 2D / 3D 叠层 | [window_layers.xr](../examples/puzzle3d/window_layers.xr) | `play_window_layers` |
| 视口输出作为纹理 | [viewport_texture.xr](../examples/puzzle3d/viewport_texture.xr) | `play_viewport_texture` |
| 世界平面与任意轴拖拽、行程限制、网格吸附和取消 | [plane_drag.xr](../examples/puzzle3d/plane_drag.xr) | `play_plane_drag` |
| 绕世界轴旋转、多圈累计、角度吸附和取消 | [rotation_drag.xr](../examples/puzzle3d/rotation_drag.xr) | `play_rotation_drag` |
| 等比缩放、沿模型局部轴缩放、倍率吸附和限位 | [scale_drag.xr](../examples/puzzle3d/scale_drag.xr) | `play_scale_drag` |
| 通过轴、平面和圆环手柄平移、旋转和缩放，支持固定像素尺寸 | [gizmo3d.xr](../examples/puzzle3d/gizmo3d.xr) | `play_gizmo3d` |
| 3D 点选、穿透与可见框选、多对象高亮和重排后的稳定选择 | [scene_selection.xr](../examples/puzzle3d/scene_selection.xr) | `play_scene_selection` |
| 用稳定引用拾取被遮挡的同名模型，并跟踪模型重排 | [scene_selection.xr 的 StableNodePickingDemo](../examples/puzzle3d/scene_selection.xr) | VS Code 预览 |
| 点选多个表面，测量分段距离、累计距离和三点空间夹角 | [measure_scene.xr](../examples/puzzle3d/measure_scene.xr) | `play_measure_scene` |
| 给移动的 GPU 实例绑定表面标记，并按稳定引用读取实例索引和变换 | [surface_anchor.xr](../examples/puzzle3d/surface_anchor.xr) | `play_surface_anchor` |
| 框选后的组变换、取消、撤销与重做 | [group_gizmo3d.xr](../examples/puzzle3d/group_gizmo3d.xr) | `play_group_gizmo3d` |
| 用具名、自动和自定义镜头对准目标，或在预览场景树用 **View through camera** 检查镜头 | [named_camera_fit.xr](../examples/puzzle3d/named_camera_fit.xr) | `play_named_camera_fit` |
| 用视角立方体平滑切换朝向，在正交和透视镜头下构图与光标定点缩放 | [view_cube.xr](../examples/puzzle3d/view_cube.xr) | `play_view_cube` |
| 第三人称相机避障、相机相对移动和物理感应终点 | [Relay Outpost](../examples/relay-outpost/outpost.xr) | `bazel run //examples/relay-outpost:play` |
| 查询指定子树的世界包围盒并自动构图 | [subtree_bounds.xr](../examples/puzzle3d/subtree_bounds.xr) | `play_subtree_bounds` |
| 读取和保存节点世界位姿并转换局部坐标 | [node_world_pose.xr](../examples/puzzle3d/node_world_pose.xr) | VS Code 预览 |
| 两个装载实例独立散开、聚合和转移模型三角面 | [spatial_model_blend.xr](../examples/puzzle3d/spatial_model_blend.xr) | `play_model_blend -- --spatial` |
| 按视锥、视口和剖切面裁剪 3D 包围盒，再绘制 2D 选框 | [project_bounds.xr](../examples/puzzle3d/project_bounds.xr) | `play_project_bounds` |
| 共享主场景的正交小地图、图层取景和联动拾取 | [minimap.xr](../examples/puzzle3d/minimap.xr) | `play_minimap` |
| 随主相机、模型遮挡和剖切变化的 3D 锚点标注 | [scene_point_visibility.xr](../examples/puzzle3d/scene_point_visibility.xr) | `play_scene_point_visibility` |
| 每个材质独立的 HDR 环境探针 | [material_probe.xr](../examples/puzzle3d/material_probe.xr) | `play_material_probe` |
| 将同一 SVG 路径绘制为 2D 图形和可拾取的 3D 网格 | [path_geometry.xr](../examples/puzzle3d/path_geometry.xr) | `play_path_geometry` |
| 自定义 WGSL 材质 | [material_shader.xr](../examples/puzzle3d/material_shader.xr) | `play_material_shader` |
| 声明式 3D 层级与交互式 Item2D | [spatial_items.xr](../examples/puzzle3d/spatial_items.xr) | `play_spatial_items` |
| 朝向相机的 Item2D、中心锚点和副相机捕获 | [item2d_billboards.xr](../examples/puzzle3d/item2d_billboards.xr) | VS Code 预览 |
| 跟随世界挂点、保持逻辑像素大小并在画面边缘避让的交互式 Item2D | [item2d_screen_pixels.xr](../examples/puzzle3d/item2d_screen_pixels.xr) | `play_item2d_screen_pixels` |
| 用世界射线向挂载的 Item2D 发送控制器触点 | [spatial_controller.xr](../examples/puzzle3d/spatial_controller.xr) | VS Code 预览 |
| 世界坐标剖切与捕获深度、面板拾取 | [scene_section.xr](../examples/puzzle3d/scene_section.xr) | `play_scene_section` |
| 给闭合剖切轮廓封口，并保留孔洞与实例拾取 | [section_caps.xr](../examples/puzzle3d/section_caps.xr) | `play_section_caps` |
| 多平面剖切、相交封口和动态编辑剖切行 | [section_volume.xr](../examples/puzzle3d/section_volume.xr) | `play_section_volume` |
| 给各切面独立上色并检查拾取编号 | [section_styles.xr](../examples/puzzle3d/section_styles.xr) | `play_section_styles` |
| 装载、移动和旋转声明式剖切面 | [declared_section.xr](../examples/puzzle3d/declared_section.xr) | `play_declared_section` |
| 在两个装载实例中独立裁切模型、挂载分支和 Item2D | [scoped_sections.xr](../examples/puzzle3d/scoped_sections.xr) | `play_scoped_sections` |
| 检查局部切面、封口与阴影深度 | [section_shadows.xr](../examples/puzzle3d/section_shadows.xr) | `play_section_shadows` |
| 独立裁切精灵、拖尾和模型粒子 | [particle_sections.xr](../examples/puzzle3d/particle_sections.xr) | `play_particle_sections` |
| 控制 glTF 动画片段的播放、定位、倒放和淡入淡出 | [animation_player.xr](../examples/puzzle3d/animation_player.xr) | `play_animation_player` |
| 沿直线或样条路径移动和转向，支持闭合循环及调试辅助线 | [path_followers.xr](../examples/puzzle3d/path_followers.xr) | `play_path_followers` |
| 在多层路点图上行进、关闸改道和等待通行 | [Switchyard](../examples/switchyard/switchyard.xr) | `bazel run //examples/switchyard:play` |
| 用物理角色跟随路点、被实体箱子挡住，并根据门的实际位置改道 | [Depot Patrol](../examples/depot-patrol/patrol.xr) | `bazel run //examples/depot-patrol:play` |
| 沿 3D 路径扫掠带状和管状网格并拾取表面 | [path_sweep.xr](../examples/puzzle3d/path_sweep.xr) | `play_path_sweep` |
| 用反射相机和镜面裁剪呈现平面反射 | [planar_reflections.xr](../examples/puzzle3d/planar_reflections.xr) | `play_planar_reflections` |
| 将有透明区域的贴图投到平面与斜面并验证具名捕获 | [decals.xr](../examples/puzzle3d/decals.xr) | `play_decals` |
| 在镜像和非均匀缩放的父节点下编辑 3D 枢轴、旋转和缩放 | [transform_handles.xr](../examples/puzzle3d/transform_handles.xr) | VS Code 预览 |
| 给反射探针独立启用剖切与封口 | [section_reflections.xr](../examples/puzzle3d/section_reflections.xr) | `play_section_reflections` |
| 在具名副相机画面中操作 Item2D 与交互贴图 | [capture_input.xr](../examples/puzzle3d/capture_input.xr) | VS Code 预览 |
| 筛选前景模型后点击 Item2D 与交互贴图 | [filtered_viewport_input.xr](../examples/puzzle3d/filtered_viewport_input.xr) | VS Code 预览 |
| 按深度在装载面板和实例化交互贴图之间分配输入，支持穿透装饰面板 | [viewport_ui_depth.xr](../examples/puzzle3d/viewport_ui_depth.xr) | VS Code 预览 |
| 从近到远选择模型、嵌入面板与交互贴图，并将选中的 2D 命中用于触点 | [viewport_ui_depth.xr 的 UnifiedSceneHitDemo](../examples/puzzle3d/viewport_ui_depth.xr) | VS Code 预览 |
| 同一捕获中的有序绘制阶段 | [capture_subpasses.xr](../examples/puzzle3d/capture_subpasses.xr) | `play_capture_subpasses` |
| 多采样颜色、深度、法线与材质附件合并 | [capture_sampled_depth.xr](../examples/puzzle3d/capture_sampled_depth.xr) | VS Code 预览 |
| 递归选取场景分支并复用几何绘制模板描边 | [capture_model_outline.xr](../examples/puzzle3d/capture_model_outline.xr) | `play_capture_model_outline` |
| 按稳定引用分流主视口模型并共享捕获深度 | [capture_model_outline.xr](../examples/puzzle3d/capture_model_outline.xr) | `play_capture_model_outline -- --route` |
| 在原生扩展中接管模型并合成捕获附件 | [play_capture_model_outline.rs](../examples/puzzle3d/play_capture_model_outline.rs) | `play_capture_model_outline -- --native-route` |
| 复用主通道的网格、实例和形变进行原生重绘 | [play_capture_model_outline.rs](../examples/puzzle3d/play_capture_model_outline.rs) | `play_capture_model_outline -- --native-redraw` |
| 给原生网格重绘指定替换材质 | [play_capture_model_outline.rs](../examples/puzzle3d/play_capture_model_outline.rs) | `play_capture_model_outline -- --native-material` |
| 原生扩展用副相机重绘并合并颜色和几何附件 | [native_capture_replay.xr](../examples/puzzle3d/native_capture_replay.xr) | `play_capture_model_outline -- --native-capture` |
| 命名数据附件的混合与通道写入 | [capture_attachment_blends.xr](../examples/puzzle3d/capture_attachment_blends.xr) | `play_capture_attachment_blends` |
| 命名渲染捕获 | [scene_capture.xr](../examples/puzzle3d/scene_capture.xr) | `play_scene_capture` |
| 屏幕空间间接光和第二次漫反射 | [screen_indirect.xr](../examples/puzzle3d/screen_indirect.xr) | `play_screen_indirect` |
| 环境遮蔽、采样档位和深度引导柔化 | [occlusion.xr](../examples/puzzle3d/occlusion.xr) | `play_occlusion` |
| 对照点光和聚光灯的常量、线性及平方衰减 | [light_falloff.xr](../examples/puzzle3d/light_falloff.xr) | VS Code 预览 |
| 光照贴图 | [lightmaps.xr](../examples/puzzle3d/lightmaps.xr) | `play_lightmaps` |
| 刚体关节 | [physics_joints.xr](../examples/puzzle3d/physics_joints.xr) | `play_physics_joints` |
| 随场景节点变化的立体声音效 | [sound_effect.xr](../examples/sound_effect/sound_effect.xr) | `bazel run --config=media //examples/sound_effect -- --spatial` |
| 粒子拖尾 | [particle_trails.xr](../examples/puzzle3d/particle_trails.xr) | `play_particle_trails` |
| 独立粒子时钟、局部影响器与 Loader3D 装载 | [particle_systems.xr](../examples/puzzle3d/particle_systems.xr) | VS Code 预览 |

在 VS Code 打开 [Model3D 与共享环境示例](../examples/puzzle3d/model3d_features.xr)，可观察两组视口共用 HDR 环境，以及直接声明的自定义几何、GPU 实例、动画片段和形变权重。视口仍可独立覆盖背景与曝光。

在 VS Code 打开 [Model3D 动画与蒙皮示例](../examples/puzzle3d/model3d_deformation.xr)，可分别推进 glTF 动画层、覆盖导入的关节姿态，以及转动由 `Loader3D` 加载的自定义网格骨架。

[声明式动画挂点示例](../examples/puzzle3d/model3d_attachments.xr) 把一个可点击的面板、一个标记和一个备用相机挂到 glTF 关节。在 VS Code 预览中点击 **Advance clip** 移动挂点，再点击移动后的面板。**Use model origin** 把同一组节点切回模型坐标系。

[声明式朝向跟踪示例](../examples/puzzle3d/spatial_look_at.xr) 用相机、聚光灯和带子节点的指示器跟踪同一个 glTF 动画挂点。**Tracking camera** 切到跟踪镜头，**Hide beacon** 隐藏目标并恢复各节点的声明姿态。

同一文件的 `SpatialPointAimDemo` 展示了坐标跟踪。选中该组件后，点击 **Hide beacon** 从具名目标切换到绑定的坐标，再用 **Move point** 改变坐标。

[声明式镜头示例](../examples/puzzle3d/spatial_camera_lenses.xr) 在同一场景切换水平视场角、固定宽高的正交镜头、偏轴视锥和 OpenGL 投影矩阵。**Tilt clip** 倾斜透视镜头的裁剪平面，**Reverse Z** 切换深度方向。

同一文件的 `CameraCullingDemo` 可分别切换主镜头、视口和具名捕获的视锥裁剪。**Use inherited** 切到继承视口设置的镜头，预览的 **3D Stats** 可用来观察实例提交量。

`CameraViewportMappingDemo` 用当前镜头的归一化坐标将描边叠到世界标记上。**Resize viewport** 调整视口宽度。切换镜头或反向深度时，描边继续使用当前镜头的投影。

[声明式灯光示例](../examples/puzzle3d/spatial_lights.xr) 在 `Loader3D` 装载的场景中配置方向光和独立阴影。**Soften shadow** 修改接收端采样，**Toggle scope** 把灯限制到地面组，**Load right rig** 装载另一个使用相同节点名的灯光实例。

[装载反射探针示例](../examples/puzzle3d/spatial_reflections.xr) 在嵌套装载的场景里使用同名探针，两个镜面各自采样反射。**Unload left** 卸载左侧场景，**Refresh right** 单独刷新右侧贴图，**Move right** 同时移动右侧模型和探针。

[声明式雾体示例](../examples/puzzle3d/spatial_fog.xr) 在两个加载实例中分别放置暖色盒状雾和冷色椭球雾。左侧主视口和右侧具名捕获读取同一场景，右侧捕获使用图层 2。下方按钮可以卸载暖色雾、移动和旋转冷色雾，以及单独切换主视口图层。

[声明式资产控制示例](../examples/puzzle3d/model3d_asset_controls.xr) 在同一个 `Loader3D` 子场景里切换 glTF 涂装和镂空变体，选择导入相机并调暗导入灯。

[声明式 LOD 示例](../examples/puzzle3d/spatial_lod.xr) 在同一个 `Loader3D` 子场景里切换整组网格与局部雾体，并用 `lod-of` 替换独立模型的网格。左侧是可移动的主相机，右侧是固定相机的具名捕获。两侧可以同时显示不同级别，也可以用同一个参考相机统一选择。

[声明式实例示例](../examples/puzzle3d/spatial_instancing.xr) 在同一个加载场景里共享隐藏原型，并用实例数据控制两份模型的 Shader 颜色。下方还有一组绑定到同一坐标根的 GPU 实例表。可移动坐标根、改变实例通道，或用距离范围隐藏左侧实例。

[声明式随机实例示例](../examples/puzzle3d/spatial_random_instances.xr) 在 `Loader3D` 内直接给 `Model3D` 绑定生成参数。**Instances** 切换实例数量，**Toggle slice** 只显示中间两个实例，**Swap instance source** 切换到业务提供的实例表。

[实例窗口示例](../examples/puzzle3d/spatial_instance_windows.xr) 共享一张种子实例表，分别用 `Repeater3D` 和 `Model3D` 绘制同一窗口。点 **Pulse second** 修改第二个委托的内部状态，再用 **Count** 或 **Start** 改变范围，可以看到窗口重叠部分如何保留状态。

[声明式光照贴图示例](../examples/puzzle3d/spatial_lightmaps.xr) 用两个 `Model3D` 共享一张图集。**Swap atlas tiles** 交换图块，**Use live light** 切回实时光照，**Load rig** 把同一组模型通过 `Loader3D` 挂载。使用 `xrackc --emit lightmaps --bake-viewport direct` 可以从示例的初始场景烘焙新图集。

[声明式碰撞形状示例](../examples/puzzle3d/spatial_colliders.xr) 用 `view.prepared-model()` 查询独立的碰撞几何。右侧路径上的碰撞体随装载场景移动，左侧还有一个非阻挡感应区。勾选 **Colliders** 显示实际查询使用的线框，再隐藏、旋转碰撞体或移动整个场景，观察下方查询结果。

[声明式渲染控制示例](../examples/puzzle3d/spatial_render_controls.xr) 的左侧可以切换红色透明片的绘制顺序，也可以切换到加权透明。右侧每次 **Step motion** 旋转少量角度，**Bar vectors** 和 **Scale** 调整交叉杆的历史重投影。两组模型都通过 `Loader3D` 挂载。

[动态挂接示例](../examples/puzzle3d/dynamic_scene_attachment.xr) 将 `Loader3D` 的输出挂到 `boom/tip`。**Move boom** 旋转父级，**Detach** 移除挂接，**Spare copy** 把同一个加载场景再挂到支架。**Mark payload** 更新加载组件的状态。可在预览场景树里查看挂接关系。

同一示例里的 **ComposedPlacementDemo** 演示对包含挂接关系的组合场景执行 **Mount**、**Repeat** 和 **Repeat rows**。**Reverse parts** 重排组合部件，**Swap rows** 重排重复实例，可在场景树里核对各份实例的父子关系。运行 `bazel run //examples/puzzle3d:play_dynamic_scene_attachment -- --composed` 可打开原生窗口。

在 **Loader3D** 或 **Attach** 模式点选一块方砖，再点击 **Reverse parts**。重排会改变行号，方砖的选中状态跟随原来的节点引用。在 VS Code 的 **3D Edit** 中选中方砖后，按住 Shift 点击 **Reverse parts**，场景树选中项和包围框也会跟随原来的方砖。

[节点属性挂接示例](../examples/puzzle3d/node_scene_attachment.xr) 用 `scene-model` 将同一加载结果绑定到两个节点。**Advance clip** 移动 glTF 动画挂点，**Drop carrier** 推进右侧刚体，**Unload beacons** 卸载两处挂接。预览场景树会在各自的父节点下显示信标。

[挂接分支的 LOD 与捕获](../examples/puzzle3d/attachment_lod_capture.xr) 左侧按主相机距离切换挂接的近景和远景，右侧的固定相机从同一场景递归捕获 `detail`。切换 **Recursive** 或 **Exclude detail** 可以查看捕获范围，场景树则按各视口的相机标记当前分支。

[完整视口属性与材质参考](controls.md#sceneview3d) · [视口查询方法用法](controls.md#直接查询-sceneview3d) · [全部 3D 示例](../examples/puzzle3d/)
