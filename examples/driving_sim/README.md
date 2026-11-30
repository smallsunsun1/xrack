# Pilot 驾驶模拟

这个车机示例用 `SceneView3D` 渲染道路、车辆和规划轨迹。`assets/` 包含曲面车身、全景玻璃、轮毂和灯组等 glTF 网格，以及用于车漆反光的 HDR 环境贴图。规划轨迹用网格形变沿目标车道弯曲，变道时保留走廊宽度。

```sh
bazel run --repo_env=CARGO_BAZEL_ISOLATED=false //examples/driving_sim:driving_sim
```

- 点击 **跟车**、**俯视** 或 **自由** 变换视角。自由视角下拖动绕看，用滚轮缩放，点 **复位视角** 恢复默认镜头。
- 点选任意一辆 3D 车辆，查看跟踪面板和场景标注。
- 点 **开始演示** 或 **暂停演示** 控制交通与导航进度。领航辅助模式下可模拟向左变道，再回到中间车道。

在 VS Code 打开 [driving_sim.xr](driving_sim.xr)，用 **XRack: Open Live Preview** 启动解释器预览。**3D Stats** 可查看视口的绘制和采样统计。所有驾驶状态和车辆数据都由示例模拟。

```sh
bazel test --repo_env=CARGO_BAZEL_ISOLATED=false //examples/driving_sim:driving_sim_test
```
