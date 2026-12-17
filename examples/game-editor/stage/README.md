# 场景制作面板

此目标复用 XRack 的反射、材质图、ECS、GPU 粒子和世界加载器。它有独立的窗口和工程目录，可以与原来的关卡编辑器分别运行。操作只在点击保存、导出或生成资源包后写入工程。

## 打开工程

```sh
export CARGO_BAZEL_ISOLATED=false
project=$(mktemp -d)
bazel run --config=fast-ui //examples/game-editor/stage:stage -- --project "$project"
```

- **材质与粒子**展示动态图案和 GPU 力场。切换图案、调整粗糙度、金属度与发光，或选择下一组配色。配色工具是通过 `Tool` 注册的静态 Rust 插件。
- **时间线**包含镜头旋转、角色位置、灯光和音量。点击轨道左侧选择，点击或拖动轨道定位。右侧的加减按钮在当前位置写入平滑插值关键帧。播放、定位和回到开头都不会修改工程。播放使用显示帧时间，音量轨道作用于离线混音。
- **程序化街区**按种子重新生成。降低密度会留出空地。相同种子、分区和参数产生稳定的对象 ID。
- **保存工程**写出 `scene.json`。撤销和重做只覆盖编辑操作。保存前重新读取磁盘版本，发现冲突会停止本次写入。
- **生成资源包**生成 `world/` 与 `package/`，包含场景文档、两类静态网格、几何页、表面着色器和 PCM 音轨。**已构建分区**通过 `CompiledWorld`、`Regions` 和 `GameRuntime` 加载原点分区并绘制其 ECS 实例。源工程存在时优先读取 `world/`，只有安装内容时读取 `installed/`。
- **导出音频**将音量关键帧和 pulse 提示音写成 48 kHz 双声道 `mix.wav`，单次最多 60 秒。

## 从命令行发布

默认目标名为 `desktop`。它参与缓存寻址和包兼容性检查。命令发布内容数据，平台程序由 Bazel 另行构建。

```sh
producer=$(mktemp -d)
player=$(mktemp -d)
bazel build --config=fast-ui //examples/game-editor/stage:stage
stage="$(bazel info bazel-bin)/examples/game-editor/stage/stage"
"$stage" --project "$producer" --init
"$stage" --project "$producer" --cook
"$stage" --project "$player" --inspect "$producer/package"
"$stage" --project "$player" --install "$producer/package"
"$stage" --project "$player"
```

修改并保存生产工程后，可以只传输变动的数据。`--base` 指向先前安装版本的副本。安装前可用 `--digest` 指定已经核对的清单摘要。

```sh
"$stage" --project "$producer" --cook --base "$player/installed"
"$stage" --project "$player" --inspect "$producer/patch"
"$stage" --project "$player" --install "$producer/patch"
```

安装会检查目标、父版本和所有引用对象的 SHA-256，先写入独立内容块，最后切换目录清单。摘要不能证明发布者身份，远程分发需要宿主管理签名和传输。保留旧内容块以允许旧快照继续读取，暂未提供自动垃圾回收。

## 验证与测量

```sh
bazel test --config=fast-ui //examples/game-editor/stage:stage_test //examples/game-editor/stage:stage_gpu_test
bazel run --config=fast-ui //examples/game-editor/stage:world_bench -- --side 8 --radius 1 --compare
bazel run --config=fast-ui //examples/game-editor/stage:world_bench -- --side 125 --radius 20 --compare
```

最后一个命令在临时目录构建 125 × 125 个 128 米分区。每个分区含 64 个确定性对象。通过 4 个 Tokio 阻塞任务分别载入两个不重叠的 41 × 41 分区区域。各轮的每步启动和挂载上限均为 128 个分区。按 1、32、32、1 的顺序比较每个任务批量读取的分区数。等待统计包括主线程挂载、ECS 提取、每次轮询之间的 1 ms 休眠和最后一次稳定性检查。峰值单步时间不包括轮询休眠。冷启动构建与索引打开单列。此负载不提交 GPU 帧。

更详细的 API、适用范围和剩余工作见[引擎能力说明](../../../docs/engine-production.md)。
