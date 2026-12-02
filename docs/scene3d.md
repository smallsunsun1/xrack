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
| 按需加载完整 3D 子场景并查看单个挂载实例 | [loader3d.xr](../examples/puzzle3d/loader3d.xr) | `play_loader3d` |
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
| 每个材质独立的 HDR 环境探针 | [material_probe.xr](../examples/puzzle3d/material_probe.xr) | `play_material_probe` |
| 自定义 WGSL 材质 | [material_shader.xr](../examples/puzzle3d/material_shader.xr) | `play_material_shader` |
| 声明式 3D 层级与交互式 Item2D | [spatial_items.xr](../examples/puzzle3d/spatial_items.xr) | `play_spatial_items` |
| 同一捕获中的有序绘制阶段 | [capture_subpasses.xr](../examples/puzzle3d/capture_subpasses.xr) | `play_capture_subpasses` |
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
| 光照贴图 | [lightmaps.xr](../examples/puzzle3d/lightmaps.xr) | `play_lightmaps` |
| 刚体关节 | [physics_joints.xr](../examples/puzzle3d/physics_joints.xr) | `play_physics_joints` |
| 随场景节点变化的立体声音效 | [sound_effect.xr](../examples/sound_effect/sound_effect.xr) | `bazel run --config=media //examples/sound_effect -- --spatial` |
| 粒子拖尾 | [particle_trails.xr](../examples/puzzle3d/particle_trails.xr) | `play_particle_trails` |

在 VS Code 打开 [Model3D 与共享环境示例](../examples/puzzle3d/model3d_features.xr)，可观察两组视口共用 HDR 环境，以及直接声明的自定义几何、GPU 实例、动画片段和形变权重。视口仍可独立覆盖背景与曝光。

[完整视口属性与材质参考](controls.md#sceneview3d) · [视口查询方法用法](controls.md#直接查询-sceneview3d) · [全部 3D 示例](../examples/puzzle3d/)
