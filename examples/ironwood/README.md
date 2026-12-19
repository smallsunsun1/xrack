# 铁木 · 暮岭围城 | Ironwood

[Project workflow and publishing](WORKFLOW.md) · [Melee tuning and references](BALANCE.md)

## Independent player

Build `//examples/ironwood:game_host` and connect it to the unmodified generic
`//examples/game-editor:editor` executable. Try the
[linked project](samples/linked-project/game.json). The
[process protocol](../../crates/xrack-game-editor/IPC.md) describes the command
line, feature negotiation and read-only behavior. A scene session starts
paused. Pick an object in **Scene**, choose **Center**, then drag a selected
point or paint terrain. The west bank determines the mirrored east bank.
The game checks fixed anchors, required actors, footprints and navigation
before accepting a draft. Switch to **Live** for entity debugging.
Pause the simulation,
select a unit and press **Inspect pick**. Try `Status.stun` at 50 ticks,
then step once to see 49. Inspect `Actor` on the keep to observe the
`recruited` signal when training finishes. The scene and `IronwoodRules` edits
affect exported copies. Live changes are temporary. For in-process development
with dual views and game-specific tools, use the static target below.

**Workbench** opens the full Studio authoring surface for a
single draft. It uses the mirrored placement layout and the game palette.
Studio's Play and debugger preview standard XRack components. The standalone
battle still uses Ironwood's Rust simulation and embedded art. Apply validates
the game layout and preserves the keep rules. **Save a copy** then includes a
portable asset project in `Studio/`. Choose **Local duel** to test the map
with two separate game processes running Ironwood's lockstep socket protocol.
The original player stays paused during the session.

### Run the current Studio draft

Open **Workbench**, select the hero, click **Blueprint**
and attach a script. Choose **Run in game** to test before saving. A
breakpoint reports the real actor ID, source location, arguments and
locals. Use **Edit trial** to patch an existing script while
paused. **Stop** restores the previous battle and returns to Studio.

The [shared simulation runtime](../../crates/xrack-game-editor/README.md)
advances at 50 Hz alongside Ironwood's 20 Hz battle. It maps authored
movement, collision radius, scale, orientation, mesh, material and
animation to units by their original placement IDs. The simulator reads
western unit health. The mirrored unit receives the same authored output.
Terrain landmarks without a corresponding unit have no unit binding.
Native orders, combat and the dedicated multiplayer seats remain under
Ironwood's own simulation. To launch a connected draft directly, add
`--surface trial` to the editor command.

### Live changes and paired simulation

IPC 2 supports an `actor` class for independent scene objects. **Update trial**
accepts compatible live layout, model, material, animation and physics edits.
Required units, objectives and battle rules remain constrained by the game.
The two local network players also run the same authored simulation and
compare their ticks and pose digests. Recording and selective writeback
are covered in [the IPC 2 protocol](../../crates/xrack-game-editor/IPC.md#live-simulation).

To compare script reload requests on one build, run the following commands
from the repository root.

```sh
bazel build --config=fast-ui //examples/ironwood:game_host
python3 examples/ironwood/bench_reload.py "$(bazel info bazel-bin)/examples/ironwood/game_host"
```

The benchmark edits a bound actor while holding the simulation tick fixed.
It uses the three hero GLBs as declared inputs and verifies the resulting
scale on every request. It measures the IPC request and acknowledged
response, including uploads when required. Process startup, preparing the
editor draft, compiling the Rust host and painting a new frame are outside
the measured interval. Each session discards two warm-ups and reports
median and nearest-rank P95 for full uploads and asset reuse under IPC 2.

## Author a melee match in XRack Studio

Open a project or a single map. A new project folder receives a data-only
`game.json` and two validated maps. A missing `--map-file` creates one map.

```sh
bazel run --config=fast-ui //examples/ironwood:studio -- --project "$HOME/Duskridge.xrgame"
bazel run --config=fast-ui //examples/ironwood:studio -- --project "$HOME/Duskridge.xrgame" --level Forest
bazel run --config=fast-ui //examples/ironwood:studio -- --map-file "$HOME/Duskridge.tmj"
bazel run --config=fast-ui //examples/ironwood:studio_live -- --map-file "$HOME/Duskridge.tmj"
```

The editor selects the keep and opens **IronwoodRules**. The central viewport
uses the same Ironwood component, terrain, meshes and battle renderer as the
standalone player. Editing reveals both banks. Click a unit to select it, drag
to move it, right-drag to pan, and scroll to zoom. The game palette places
resources or moves unique starting actors. **Map** opens the schematic view.
**Terrain**, **Skills** and **Missions** edit the active Studio draft. Changes go
through the document's undo history. Save with Ctrl / Cmd S.

| Control | What happens |
| --- | --- |
| HUD | Show or hide the in-game overlay. The live target watches compatible edits to the game .xr file. |
| Play / F5 | Start a fresh embedded match from the current draft, including unsaved edits. Click a game control to focus the player. |
| Simulate / Inspect | Run the world under editor controls. Click a unit to inspect it. Use Play to take control of the same session. |
| Pause / F6, Step / F10 | Pause or advance one 50 ms tick. Speed changes the number of steps per editor clock event. |
| Runtime inspector | Adjust live health or resources. When paused, apply an authored unit's position or the viewed side's stockpile to the draft. Each apply is undoable. |
| Stop / Shift F5 | Release both players, discard remaining transient changes and restore the editing camera. |
| Standalone | Open the draft in a separate process with an anonymous snapshot handle. |
| Split view | Show both seats in one world, with independent vision and selection. Switch the active seat by clicking the other view. |
| Local duel | Start two real TCP clients on a loopback-only port with the authored map. Close both windows to finish. |
| Profiler | Inspect ECS system time and scene draw calls. GPU time requires a complete hardware sample. Update and peak measure the CPU simulation and UI update batch, excluding presentation. |

Playtests use seed 1 and a normal AI unless a second local player joins the
duel. Editing writes only the western bank. The runtime rotates it for the
east. Save and play validate the fixed keep, mirrored footprints and routes.

```sh
bazel run --config=fast-ui //examples/ironwood:studio -- --project "$HOME/Duskridge.xrgame" --check
bazel run --config=fast-ui //examples/ironwood:studio -- --project "$HOME/Duskridge.xrgame" --local-duel --check
```

The first check mounts the embedded player, steps it, stops and verifies a
standalone launch. The second runs 120 lockstep frames on two processes and
reports their final digests.

| Inspector setting | New map | Effect |
| --- | ---: | --- |
| Starting gold / lumber | 500 / 150 | Both teams receive the same stockpile. |
| Starting XP | 0 | Applies to starting and newly recruited heroes. |
| Experience % | 100 | Scales experience after sharing and creep penalties. |
| Mana cost % / Cooldown % | 100 / 100 | Scales the per-spell settings authored in Studio. Melee costs are capped at the 300-point hero mana pool. |
| First attack (s) | 105 | Earliest normal AI march. Difficulty scales this delay. Scouting and defense remain active. |
| Hero damage taken % | 80 | Scales direct weapon damage to heroes after armor. Spells and soldiers are unaffected. |

A map without this component keeps the legacy economy, progression and combat.
Use the same build for recording and playback. [Project recordings](WORKFLOW.md#record-replay-and-resume)
include the scene, resolved XRack actor sources and declared asset inputs.
The application chooses the native host. Use the Ironwood Studio target
or select the Ironwood host with the standalone editor for these maps.

The [classic hero guide](https://classic.battle.net/war3/basics/heroes.shtml)
informed the ten experience thresholds, skill gates, creep falloff, hero kill
rewards and solo higher-tier bonus. The Ironwood roster, economy, unit tiers,
seven-unit sharing radius, damage modifiers and pacing are game-specific.
An allied hero within range shares the award with other living heroes nearby.
If none is nearby, the award is shared across living heroes on that side.
Creeps stop awarding XP at level five. The ultimate becomes available at six.
This is an original ruleset, without a claim of parity with a live patch.

For a headless check, append `--check` to the Studio command. Use
`bazel test --config=fast-ui //examples/ironwood:studio_test //examples/ironwood:simulation_test`
to verify editor fields, draft isolation, undo/redo, invalid maps, symmetry and replays.
The original [art and provenance](CREDITS.md) cover the portrait and ability
atlas, hero models and combat effects.

## Standard skirmish

这是原创的 1 对 1 即时战略遭遇战。玩家从西堡出发，电脑从东堡出发。摧毁对方主堡获胜。普通启动先进入自定义对局，选择战场、对手后按 Enter。对局中点右上角“对局”可以更改设置，按 Esc 返回原局，开始新对局才会重置战场。

- **三桥河谷**中路开阔。**雾松林道**使用相同的河道和高地，增加阻挡视线和移动的密林，可以砍树开路。
- **静态陪练**保留对方守军但不经营。**简单、普通、困难**改变决策频率、采集者目标和出征条件。双方起始均为 185 赤金、145 木材、6/9 人口，拥有主堡、哨塔、两名工匠、两名铁卫、一名星术师和守望者。双方主堡均有 600 生命，兵营、训练、科技、复苏和人口遵循相同约束。
- 命令行可用 `--map ford|forest`、`--bot passive|easy|normal|hard` 跳过大厅。联机观战、指定种子与录像也会直接开始。未指定时选择三桥河谷和普通电脑。

```sh
bazel run --config=fast-ui //examples/ironwood:play_live
bazel run --config=fast-ui //examples/ironwood:play
bazel run //examples/ironwood:play -- --4k
```

首次构建会从 [Ironwood v1](https://github.com/smallsunsun1/xrack-assets/releases/tag/ironwood-v1) 下载约 17.5 MiB 的模型和贴图压缩包。Bazel 校验 SHA-256 并缓存。AOT 和自动化测试直接使用固定版本，`play_live` 会把缺少的资源放到本地 `assets/`。单独使用编辑器预览或解释器时，先执行 `bazel run //examples/ironwood:prepare_assets`。本地二进制内容有冲突时会停止并提示保留修改。详见[资源更新和离线构建](../../tools/example_assets/README.md)。

- **调界面**。第一条命令启动后保持游戏运行，直接保存 [ironwood.xr](ironwood.xr)。布局、颜色、文案或已引用的 SVG 变动会触发热重载。兼容的修改会保留 Rust 对局、已有资源和动作连接。输入错误或接口不兼容时，上一版界面会继续运行。
- **验证 AOT**。第二条命令使用编译后的界面。模型和共享贴图单独编译到 `ironwood_ui_meshes`。只改标题或布局时，Bazel 可以复用整个模型库。修改 Rust 逻辑或组件对外接口后，重新运行相应命令。
- **测帧率和发布**。第三条命令使用默认优化级别。`--config=fast-ui` 只降低生成的 UI 和模型库的编译优化级别。

普通窗口使用 1280 × 720 逻辑像素，`--4k` 会请求全屏并使用 3840 × 2160 的战场渲染纹理。实际显示取决于屏幕分辨率和缩放。完整对局由 Rust 宿主运行，单独预览 .xr 只会显示界面。

### 窗口帧率与输入

本地对局按 20 Hz 推进模拟，显示帧在上一次与当前模拟姿态间插值。移动和动画因此最多落后一个模拟步。命令、选中状态、冷却及伤害仍使用当前游戏状态。新增实体、瞬移、跨步和模型切换直接采用当前姿态。`--fixed-poses` 可禁用插值。联网、观战和录像播放沿用各自的时钟。

- `--queue-depth 2` 是默认值。GPU 最多并行处理两个在途提交，队列满时原生事件循环继续接收输入。`--queue-depth 1` 可以单独测量缩短队列的效果。
- `--fps 0` 使用显示器允许的节奏，`--fps 60` 为动画设置频率上限。输入仍可请求刷新。在支持的 macOS Metal 层上，60 Hz 及其整数分频还使用最短显示时间约束，降低短帧之后错过刷新时机的概率。GPU 完成与实际呈现分开计时。
- `--window-bench 14` 使用正式窗口启动固定种子对局，静音并从小地图下达移动指令，第 134 步切换英雄镜头，14 秒模拟时间后关闭。默认在窗口中请求 4K 战场，加上 `--4k` 则请求全屏。`--window-bench` 的参数范围为 8 到 120 秒。测试时不要暂停对局。

以下命令在 macOS 上采集真实 Metal 呈现时间。先构建再采集，避免并发构建干扰。重复时请使用新目录。

```sh
bazel build //examples/ironwood:play
recording=$(mktemp -d)
XRACK_FRAME_PROFILE_DIR="$recording" "$(bazel info bazel-bin)/examples/ironwood/play" --window-bench 14 --4k
python3 tools/profiling/window_presentations.py --warmup 3 --seconds 9 "$recording"
```

以报告的 `raster` 确认场景实际像素尺寸和 MSAA 采样数，以 `surface` 确认最终呈现表面。每次均从第一次提交后预热三秒，再取连续九秒。测试输入时，在这九秒内按方向键。事件计时从窗口收到键盘等事件起，到对应 Metal drawable 呈现为止，不能覆盖物理设备延迟。无实际呈现反馈时工具会报告缺失。

### 2026-12-17 原生窗口实测

Apple M1 Max，24 核 GPU，内置屏幕最高 120 Hz。正式构建使用默认 Rust 路径，未链接 XRG 编译器。战场渲染纹理为 3840 × 2160，保留 4× MSAA、环境光遮蔽和 PCF16。窗口呈现表面为 2560 × 1440，全屏为 3456 × 2168。未测试外接 4K 显示器。窗口内的上下不透明面板遮住了战场的一部分，渲染器通过裁剪减少了隐藏区域的颜色绘制及 AO 计算，完整深度仍供邻域采样使用。

| 场景 | 轮数 | 实际呈现 FPS | 间隔 P95 | 间隔 P99 |
| --- | ---: | ---: | ---: | ---: |
| 窗口，默认 | 3 | 78.81 | 20.83 ms | 25.00 ms |
| 全屏，默认 | 3 | 79.37 | 20.83 ms | 25.00 ms |
| 窗口，限 60 FPS | 2 | 59.85 | 16.67 ms | 16.67 ms |
| 全屏，限 60 FPS | 2 | 60.00 | 16.67 ms | 16.67 ms |

FPS 取各轮平均帧率的中位数，间隔百分位合并同组各轮数据计算。限帧的全屏组最长间隔 20.83 ms。未限帧的全屏组三轮范围为 75.55 到 79.41 FPS。另起进程仅向测试程序投递左右方向键的按下与释放事件。全屏默认组共采集 143 个输入样本，事件到呈现耗时 P50、P95、P99 依次为 32.89、40.51、47.27 ms。全屏限帧组 142 个样本为 41.20、45.84、59.20 ms，输入期间帧率中位数为 59.68 FPS，帧间隔 P99 为 25.00 ms。每轮先预热三秒，再取连续九秒。后台构建或测试与测量重叠时重跑整轮。一轮全屏测量的呈现回调提前停止，629 帧只匹配 277 帧，已排除并补测。


## 第一次上手

### 2026-12-17 渲染器分组对照

同一台 Apple M1 Max，使用上述 14 秒固定种子窗口回放。内部纹理 3840 × 2160、4× MSAA、环境光遮蔽、2048 方向光阴影、PCF16 和两帧队列。此次系统锁屏，未取得完整显示时间戳。即使请求全屏，运行记录中的窗口表面仍然是 2560 × 1440。下面统计的是窗口提交节奏，不能和前面解锁时的实际呈现 FPS 直接对比。

| 对照范围 | 基线提交 Hz | 候选提交 Hz | 基线 P99 ms | 候选 P99 ms |
| --- | ---: | ---: | ---: | ---: |
| 237a5c22 渲染器与加入簇流送等改动后的工作区 | 84.41 | 84.54 | 24.83 | 23.94 |
| 同期工作区与精简 HDR 输出路径 | 84.29 | 85.09 | 24.18 | 23.85 |
| 同期工作区与增加共享深度、接收点和蒙皮支持的版本 | 84.31 | 85.14 | 24.47 | 23.89 |
| 237a5c22 渲染器与本轮最终版 | 84.34 | 85.01 | 24.83 | 23.34 |

前三组各版本两轮，末组各版本四轮。采用交替顺序，末组一轮检测到后台编译，单独保留并补测。每轮预热三秒后采样九秒，频率取逐轮算术平均，P99 合并同组同版本的帧间隔计算。基线通过 Bazel 包路径只替换渲染器源码。游戏输入、战场和画质一致。最终版对照的频率增幅约 0.79%，样本不足以证明跨设备或不同地图上的稳定增益。

运行时视图计划的 `world` 为 `false`，本例走普通 `SceneView3D`，未注册虚拟几何批次。发生变化的常规路径是无色调映射的等尺寸不透明 HDR 输出。它保留线性 HDR 中间纹理和 MSAA，在最终 sRGB 写出时省去调色、采样缩放等通用逻辑。存在透明合成、动态调色或后处理时保留对应的通用路径。两次英雄镜头切换附近的 14 帧离屏 4K RGBA 数据在五个构建中逐字节相同。

最终版四轮中有两轮在约 7.34 秒出现 66.89 和 68.47 ms 的提交间隔。第二轮第 636 帧绘制耗时 54.67 ms，前一帧为 3.05 ms，获取表面分别为 0.062 和 0.045 ms。独立的 GPU 标记运行也有一次相近的停顿。离屏回放在第 147 步有资源上传，尚未确定两者的因果关系。

要区分命令提交和 GPU 完成，可在 macOS 单独使用 `--gpu-timing`。它只用于 `--window-bench`，增加 Metal 标记和诊断日志，默认关闭。标记的完成时间间隔表示 GPU 完成节奏，不能视为单帧着色器耗时。下面的离屏回放另行收集阶段计时。

```sh
export CARGO_BAZEL_ISOLATED=false
bazel build //examples/ironwood:play //examples/ironwood:frame_bench
bin="$(bazel info bazel-bin)/examples/ironwood"
recording="$(mktemp -d)"
XRACK_FRAME_PROFILE_DIR="$recording" "$bin/play" --window-bench 14 --gpu-timing 2>"$recording/metal.log"
XRACK_XRG_DUMP=1 "$bin/frame_bench" --uhd --profile --skip 102 --warmup 18 --frames 68 >"$recording/probe.csv" 2>"$recording/probe.log"
```

### 统一几何与交战预加载

战场使用 `preload-meshes` 在开局分帧预热角色、建筑和地图据点。首批十个网格覆盖常规交战，后续七个覆盖泉水、岗哨、信标、商队、铁匠铺、民居和兵营。第 145 和 147 个模拟步原本合计有 10 次网格上传、604,152 字节顶点数据、2 次场景图片上传和 20 层材质纹理上传，预热后这些计数均为零。第 134 和 183 步切换镜头前后的 14 帧离屏回放保留了同样的 4K RGBA 输出。

普通网格沿用原生材质。较大的合格模型自动使用[共享 GPU 三角形筛选](../../docs/engine-production.md#普通模型与流送几何共用主颜色管线)。可用 `frame_bench --triangles auto`、`--triangles hardware` 和 `--triangles hybrid` 分别检查自动选择、原始硬件路径和强制候选。保留现有的 4× MSAA 设置。使用 `--profile` 时，标准错误中 `triangles` 行的列依次为模拟步、新筛选次数、复用次数、经过共享路径的批次数和预加载的网格数。

可选的几何校准比较直接绘制、1,024 组和 128 组两个筛选阈值。手动指定 `hardware`、`hybrid` 或同时开启 XRG 的 `tune` 模式会被拒绝。可用以下命令查看每组校准的 GPU 中位数和最后选择。

```sh
bazel build //examples/ironwood:frame_bench
XRACK_TRIANGLE_TRACE=1 "$(bazel info bazel-bin)/examples/ironwood/frame_bench" --uhd --skip 101 --warmup 24 --frames 200 --calibrate-triangles
```

`threshold=4294967295` 表示该组直接绘制。某候选没有对应模型时会跳过，中位数列记为 0。`saved_source_bytes` 累计统计省去的重复几何源缓冲字节。视口 GPU 时间不含宿主模拟和窗口呈现。

```sh
bazel build //examples/ironwood:frame_bench
bench="$(bazel info bazel-bin)/examples/ironwood/frame_bench"
out="$(mktemp -d)"
for strategy in auto hardware hybrid
do
  "$bench" --uhd --triangles "$strategy" --skip 102 --warmup 18 --frames 68 --profile >"$out/$strategy.csv" 2>"$out/$strategy.log"
  "$bench" --uhd --triangles "$strategy" --skip 101 --warmup 24 --frames 100 --queue-depth 2
done
```

在 86 帧诊断中，自动策略有 86 个批次使用共享路径，其中 83 次直接复用现有索引，只需要三次重新筛选。强制使用时有 3,844 个合格批次，其中 2,666 次需要重新计算。双缓冲离屏对照各两轮，自动、硬件和强制候选的平均吞吐分别为 77.37、77.24 和 67.79 帧/秒。小网格的额外工作会抵消可见性筛选的收益。可选的 [MLIR 校准](../../mlir/docs/FrameProfile.md#在-ironwood-核对-gpu-反馈) 另行运行。

#### 同机原生窗口对照

本组使用本轮修改前保存的 Ironwood 构建为基线。每个版本 4 轮，按两种相反顺序交替运行。每轮 14 秒，预热 3 秒后分析 9 秒。Apple M1 Max、Metal、3840 × 2160 战场、2560 × 1440 的窗口表面，保留 4× MSAA、环境光遮蔽和 PCF16。锁屏期间没有完整屏幕呈现回执，表中只统计提交间隔。

| 版本 | 平均提交 Hz | P95 ms | P99 ms | 全部样本最长 ms | 7.20–7.50 秒内峰值 ms |
| --- | ---: | ---: | ---: | ---: | ---: |
| 同期基线 | 85.24 | 18.16 | 23.61 | 31.72 | 30.18 |
| 自动策略和索引复用 | 85.56 | 17.55 | 22.75 | 30.04 | 29.94 |

平均提交频率变化约 0.37%。独立采集完成标记时，GPU 完成频率为 85.45 Hz。早期基线 A1 在第 636 帧出现 70.73 ms 间隔，前一帧为 11.82 ms。最终版四轮交战采样未复现该尖峰，同期基线也未复现。预加载确实消除了相关模拟步的网格和图像上传，尚不能断言长帧已彻底解决。排除首次绘制后，开局 59 帧中最大绘制时间的逐轮中位数从 4.59 ms 升至 9.11 ms。

最终版 C6 第 567 帧接近英雄镜头切换，间隔 30.04 ms，其中准备 13.51 ms、获取表面 0.07 ms、绘制 10.67 ms。第 566 帧分别为 12.28、3.06、0.07、3.50 ms。后续应分开追踪切换镜头时的 UI 重新布局和首批可见物体准备开销。

#### 复用原生缓冲后的对照

在同一台 M1 Max 上另取上一版已预加载、可复用索引的程序作对照。沿用上面的窗口设置，排除与编译任务重叠的轮次。每版保留两轮，上一版和直接读取顶点及索引的版本平均提交分别为 85.51 和 85.34 Hz，P99 分别为 22.60 和 23.00 ms。新版另开 Metal 标记测得 85.14 Hz 的完成频率。没有有效的显示回执，不能据此断言达到了稳定的到屏帧率。

86 帧诊断中默认策略省去 2,887,680 字节重复源数据，依然只重新筛选 3 次。双缓冲离屏吞吐为上一版 76.99、新版 77.17、在线校准 76.50、直接绘制 77.11、强制筛选 68.20 帧/秒。新版默认取四轮，其余各两轮。当前样本没有显示出可靠的整帧提速，默认保持固定阈值。可选 MLIR 单独校准，下一进程恢复了同一份 Joint 方案。六种配置在两次切换附近的 14 帧 RGBA 摘要一致。

新版一次回放的第 563 到 564 帧，间隔从 11.51 增至 30.14 ms。准备耗时从 2.85 增至 13.41 ms，绘制耗时从 3.26 增至 10.40 ms，获取表面约 0.05 ms。第 565 帧的准备耗时又降到 2.55 ms。进一步定位长帧时应同时检查镜头切换的场景准备和绘制录制。

#### 地块和实例的增量更新

普通玩家窗口用地块坐标、LOD 和格内序号作为场景装饰的稳定行键。载入另一张地形时重置这些键。实时编辑入口保留相同内容的值快照。实例数量变化时，渲染器可以继续使用容量足够且没有被本帧其他绘制引用的缓冲。缩短只读前缀时不必覆盖尾部，重新增长时会显式写入新出现的行。

`frame_bench --profile` 的 `stage` 行中，模拟步后依次为输入和推进耗时（纳秒）、网格上传次数、顶点字节、实例字节、材质 mip 层数、场景图片上传次数、颜色压缩上传次数、视口缓存分配次数及临时池缓存和在途字节。复测切换镜头时同时核对第 133、134、136、183 和 185 步。对原生窗口可用 `--window-bench 8` 让切镜位置保留在短期绑定和布局记录内，较长的 `--window-bench 14` 则用于统计稳态提交间隔。

同机再次比较增量更新和额外资源预热。上一版已包含最初十个网格的预热。M1 Max、Metal、4K 光栅、4× MSAA，窗口表面 2560 × 1440。各两轮，窗口按上一版、本版、本版、上一版运行。窗口每轮统计第 3 到第 12 秒，离屏队列深度为 2，每轮预热 24 帧后连续计时 100 帧。

| 版本 | 窗口提交 Hz | P99 ms | 切镜峰值均值 ms | 离屏完成 Hz |
| --- | ---: | ---: | ---: | ---: |
| 上一版 | 85.32 | 23.38 | 30.51 | 77.34 |
| 增量更新和额外预热 | 85.46 | 22.50 | 29.87 | 76.74 |
| 可选 MLIR 自动调度 | 未测 | 未测 | 未测 | 76.99 |

切镜列取每轮第 6.32 至 6.68 秒的最长提交间隔，再取均值。独立 Metal 标记测得新版 GPU 完成频率 85.34 Hz。系统没有返回可用的呈现时间戳。四种配置（另含固定联合调度）在两次切镜附近各 14 帧的 4K RGBA 摘要一致。独立诊断里第 136 和 185 步的网格上传合计从 504,840 字节降至零，预先准备仍会产生开局开销。吞吐变化较小，不能据此判断哪条路径普遍更快。

8 秒回放中，第 563、564、565 帧间隔分别为 11.46、29.12、6.21 ms，绑定求值次数分别为 517、4,390、517。第 564 帧有两次布局，准备和绘制耗时分别为 12.97 和 10.22 ms。额外预热常用字形的独立对照没有降低切镜峰值，未启用该方案。仍需检查相同模拟步内的输入发布、绑定重新求值和布局复用。

#### 增量更新对照

后续版本为普通记录重复行增加字段级依赖，为带变换的 HUD 重复行复用局部布局。角色插值直接使用固定步的剩余比例，动画回调仍按顺序派发。游戏只在列表内容发生变化时替换相同归属的快照。切换选中对象、英雄、聚焦兵种或编队页时会重新发布交互列表。通用实现与边界见[固定模拟步和 UI 增量更新](../../docs/engine-production.md#固定模拟步和-ui-增量更新)。

在 Apple M1 Max、Metal 上，使用上一节已经包含几何预热的最终版本为基线。窗口与离屏都保持同一组战斗指令。以下正式计时排除了检测到编译或其他测试并发的轮次。

| 指标 | 上一版 | 增量更新版 |
| --- | ---: | ---: |
| 720p 离屏双缓冲完成速率 | 113.80 FPS | 135.35 FPS |
| 4K 离屏双缓冲完成速率 | 77.24 FPS | 78.81 FPS |
| 原生窗口平均提交频率 | 85.52 Hz | 85.74 Hz |
| 每帧平均准备耗时 | 3.47 ms | 2.37 ms |
| 每帧平均绘制耗时 | 3.55 ms | 3.55 ms |
| 提交间隔 P95 | 17.36 ms | 14.31 ms |
| 提交间隔 P99 | 22.13 ms | 19.40 ms |
| 切镜附近的最长提交间隔均值 | 29.72 ms | 27.30 ms |

窗口使用 3840 × 2160 光栅、4× MSAA 和 2560 × 1440 表面，每版三轮。每轮 14 秒，分析第 3 至 12 秒。取每轮第 6.3 至 6.7 秒内最大提交间隔，再对三轮取平均。峰值附近仍有明显的 CPU 准备和绘制开销。另开 Metal 完成标记时新版测得 85.58 Hz。系统没有提供可用的显示回执，以上结果无法证明稳定的到屏帧率。

8 秒短回放每版两轮，核对第 5.50 至 7.55 秒。按布局执行和复用之和分类，多次准备帧的绑定求值中位数从 3,365 降至 251，布局由执行两次变成一次执行和一次复用。单次准备帧的求值中位数从 517 降至 158。新版一个切镜样本的第 564、565、566 帧间隔依次为 11.86、27.15、5.75 ms，绑定求值分别为 158、3,469、159 次。不要用普通模拟帧的中位数代表切镜帧。

离屏使用队列深度 2，预热 24 帧后取 100 帧。每版每个分辨率四轮，按两种相反顺序交替运行。每帧推进一次固定模拟步。两次切镜附近的 14 个 4K RGBA 摘要和绘制负载一致。

```sh
bazel build //examples/ironwood:play //examples/ironwood:frame_bench
bin="$(bazel info bazel-bin)/examples/ironwood"
out="$(mktemp -d)"
XRACK_FRAME_PROFILE_DIR="$out" "$bin/play" --window-bench 14
XRACK_FRAME_PROFILE_DIR="$out" "$bin/play" --window-bench 8
"$bin/frame_bench" --skip 101 --warmup 24 --frames 100 --queue-depth 2
"$bin/frame_bench" --uhd --skip 101 --warmup 24 --frames 100 --queue-depth 2
```

### 4K 战场的实际呈现与增量渲染

在 Apple M1 Max、32 GB、Metal 上，以前一节 UI 增量版的二进制为基线，用同一台机器交替运行两版。均保留 3840 × 2160 光栅、4× MSAA、PCF16 阴影、动态单位插值和两帧在途上限，使用默认 Rust 渲染器。改动和回退条件见[逐帧复用模型与屏幕空间结果](../../docs/engine-production.md#逐帧复用模型与屏幕空间结果)。

| 指标 | 上一版 | 本轮 |
| --- | ---: | ---: |
| 全屏呈现，三轮平均 | 79.93 FPS | 99.87 FPS |
| 全屏呈现间隔中位数 | 12.50 ms | 8.33 ms |
| 全屏呈现间隔 P95 | 16.67 ms | 16.67 ms |
| 全屏呈现间隔 P99 | 20.83 ms | 25.00 ms |
| 全屏超出 90 FPS 帧预算的间隔占比 | 52.7% | 18.1% |
| 普通窗口呈现，两轮平均 | 75.08 FPS | 108.09 FPS |
| 普通窗口呈现间隔 P99 | 25.00 ms | 16.67 ms |
| 4K 离屏双缓冲完成速率，四轮平均 | 73.45 FPS | 91.17 FPS |

全屏的 Metal 表面为 3456 × 2168，普通窗口为 2560 × 1440。每轮运行 14 秒，取第 3 至 12 秒。全屏两版分别取得 2,158 和 2,695 条完整的呈现回执，均无重复时间戳。按轮次平均帧率，汇总轮内相邻呈现间隔计算分位数。没有测试原生 3840 × 2160 外接显示器。

新版三轮全屏为 102.32、87.05、110.26 FPS。前两轮第 10 至 12 秒约为 60 FPS，第三轮同一段约 86 FPS。三轮 CPU 平均准备时间均在 2.03 至 2.05 ms，获取显示表面平均花费分别为 1.71、4.78、0.91 ms。另一次全屏启用 `--gpu-timing`，测得 Metal 完成标记 109.41 Hz、实际呈现 109.49 FPS。该轮独立计时，无法据此确定前两轮降速的原因。平均性能超过 90 FPS，仍有慢帧，尤其要关注全屏 P99。

离屏沿用前一节的 4K 队列命令，按正向和逆向顺序交替运行上一版、本轮默认、本轮设置 `XRACK_INCREMENTAL_AO=0`。关闭增量计算时仍绘制全量 AO，均值为 85.89 FPS。开启后吞吐增加 6.1%。独立的 `--profile` 串行诊断中，3D 视口 GPU 耗时中位数从 10.33 ms 降到 6.84 ms。全量 AO 中位数为 1.18 ms，新版深度比较和分块更新分别为 0.08、0.15 ms。不同阶段可能重叠，其他改动的收益未单独拆分。

逐帧对照第 41–47、131–137、180–186、217–223、261–267 步，两版全部 35 帧的离屏 RGBA 和绘制计数一致。单独的 8 秒窗口诊断中，新版第 702、703、704 帧的绑定求值分别为 158、3,469、159 次，第 703 帧准备和绘制分别耗时 10.78、10.35 ms，提交间隔 27.00 ms，实际呈现间隔 16.67 ms。切换镜头时仍需检查重复行和视图可见性变化触发的工作。

```sh
bazel build //examples/ironwood:play //examples/ironwood:frame_bench
bin="$(bazel info bazel-bin)/examples/ironwood"
fullscreen="$(mktemp -d)"
XRACK_FRAME_PROFILE_DIR="$fullscreen" "$bin/play" --window-bench 14 --4k
python3 -B tools/profiling/window_presentations.py "$fullscreen" --warmup 3 --seconds 9
XRACK_INCREMENTAL_AO=0 "$bin/frame_bench" --uhd --skip 101 --warmup 24 --frames 100 --queue-depth 2
"$bin/frame_bench" --uhd --skip 101 --warmup 24 --frames 100 --profile
```

### 取帧、切镜、可见性与 HUD 缓存

本轮沿用上一节的最终版程序作为基线，在 Apple M1 Max 上用相同的 Ironwood 对局交替回放。窗口运行 14 秒，统计第 3 至 12 秒。只有同编号两版均未检测到并发编译或测试、Metal 呈现回执完整的轮次才计入呈现对照。两版都使用 3840 × 2160 光栅、4× MSAA 和 PCF16 阴影。全屏与窗口的实际呈现表面分别为 3456 × 2168 和 2560 × 1440。测试期间工作区也有生成器改动，跨版本数字衡量整版表现。

| 默认配置 | 上一版 | 本轮 |
| --- | ---: | ---: |
| 全屏实际呈现，2 组配对 | 110.31 FPS | 110.51 FPS |
| 全屏呈现间隔 P95 | 16.67 ms | 16.67 ms |
| 全屏呈现间隔 P99 | 16.67 ms | 16.67 ms |
| 全屏用时超过 11.11 ms 的间隔占比 | 9.1% | 8.8% |
| 普通窗口实际呈现，2 组配对 | 107.98 FPS | 111.21 FPS |
| 普通窗口呈现间隔 P95 | 16.67 ms | 16.67 ms |
| 普通窗口呈现间隔 P99 | 16.67 ms | 16.67 ms |
| 普通窗口用时超过 11.11 ms 的间隔占比 | 11.0% | 7.8% |
| 4K 离屏双缓冲，每轮 100 帧 | 93.60 FPS | 92.93 FPS |

切镜时，隐藏的金矿标记、选择圈和生命条通过条件表达式跳过屏幕坐标计算。地表装饰物的初始分布按地形单元预先索引。换地图后，仍按新地形过滤水域、计算高度，并保持单元内对象的顺序。短回放中切镜附近的最高绑定求值次数从 3,469 降至 3,070。新版第 681、682、683 帧分别求值 146、3,070、138 次。中间一帧 CPU 准备和绘制分别耗时 10.07 和 10.70 ms。

三种单独实验可通过启动环境变量控制，均无需启用 MLIR。详细约束见[游戏窗口的并行取帧与混合剔除](../../docs/engine-production.md#游戏窗口的并行取帧与混合剔除)。

| 开关 | 用途 | 验证结果 |
| --- | --- | --- |
| `XRACK_METAL_PREFETCH=1` | 双帧队列中让 Metal 获取下一张可绘制表面与当前 UI 准备重叠 | 早期预取版与上一版三组全屏配对均值分别为 101.27 和 107.90 FPS，P99 分别为 25.00 和 16.67 ms。最终版默认使用同步取帧。 |
| `XRACK_XRG_CULL=hybrid` | 强制让小场景也尝试 GPU 混合剔除 | 强制混合组离屏平均 93.69 FPS。100 帧诊断累计调度 118 次，实际检查 8,134 行。保留默认门槛。 |
| `XRACK_IRONWOOD_RETAIN_HUD=1` | 缓存资源条与下方面板底板，动态小地图、选中状态和浮层继续单独绘制 | 离屏平均 91.42 FPS。诊断首尾累计复用次数相差 188，14 帧抽检最大通道差 2/255。默认直接绘制。 |

单独用同一个最终版程序启用 `--gpu-timing` 后，同步与并行两轮实际呈现分别为 96.76 和 109.32 FPS。早期实验程序使用同一开关对照时，分别为 88.61 和 85.75 FPS。额外标记轮次和正式计时分开统计。并行取帧的效果随运行条件变化，暂不作为默认设置。

默认两版在上一节的五段共 35 帧 4K 离屏截图中，RGBA 和绘制计数完全一致。强制混合组另外核对两次切镜附近的 14 帧，RGBA 逐字节相同。不同轮次的帧率存在波动，均值超过 90 FPS 仍可能出现较长的单帧间隔。

```sh
bazel build //examples/ironwood:play //examples/ironwood:frame_bench
bin="$(bazel info bazel-bin)/examples/ironwood"
out="$(mktemp -d)"
XRACK_METAL_PREFETCH=1 XRACK_FRAME_PROFILE_DIR="$out" "$bin/play" --window-bench 14 --4k
python3 -B tools/profiling/window_presentations.py "$out" --warmup 3 --seconds 9
XRACK_XRG_CULL=hybrid "$bin/frame_bench" --uhd --skip 101 --warmup 24 --frames 100 --queue-depth 2
XRACK_IRONWOOD_RETAIN_HUD=1 "$bin/frame_bench" --uhd --skip 101 --warmup 24 --frames 100 --profile
```

`--profile` 中的 `hud` 行按顺序记录帧号、累计栅格化、复用和直接绘制次数，包含框架中的其他图层。`cull` 行前三个计数是本帧计算调度次数、实际参与剔除的候选数和间接绘制调用数。离屏计时用 `--queue-depth 2`，诊断轮和截图轮分开运行。

### 间接绘制与 GPU 时间戳选择

Ironwood 的普通 SceneView3D 与单独的 GPU 世界负载有不同的瓶颈，相关实现和独立压力测试见[分级深度归约与 GPU 调度](../../docs/engine-production.md#分级深度归约与-gpu-调度)。本轮复用上一节的最终程序作为基线，均使用 Apple M1 Max、Metal、3840 × 2160 光栅、4× MSAA 和 PCF16。不同轮次的后台负载有波动，跨版计时仅代表整版结果。

| 离屏双缓冲 | 有效轮次 | 平均完成 FPS | 各轮范围 |
| --- | ---: | ---: | ---: |
| 上一版 | 4 | 96.63 | 95.40 – 97.93 |
| 本轮默认 | 4 | 97.27 | 94.73 – 99.49 |
| 自动 AO | 4 | 97.62 | 95.30 – 99.59 |
| 全量 AO | 4 | 92.07 | 90.00 – 94.16 |

每轮跳过 101 步、预热 24 帧并统计 100 帧。自动 AO 启动时会实际试跑两条路径，预热不保证覆盖所有试探帧。独立的 GPU 诊断中，增量与全量 AO 的时间中位数分别为 0.263 和 1.483 ms。默认仍使用增量 AO，开启自动选择可在大面积变化时比较全量方案。默认版与基线的五段共 35 帧 4K RGBA 一致。自动 AO、全量 AO、强制混合剔除分别回读两处切镜附近的 14 帧，均与基线逐字节相同。

恢复显示回执后，使用 `--window-bench 14 --4k`，取第 3 至 12 秒的 2 组有效全屏配对。两版的平均实际呈现分别为 98.27 和 106.12 FPS，呈现间隔 P99 为 25.00 和 16.67 ms。仅统计完整回执，排除并发测试或编译轮次。内部光栅为 4K，系统全屏表面为 3456 × 2168。锁屏标记组缺少实际呈现时间，未计入全屏结果。

全屏超过 11.11 ms 的间隔占比从 20.4% 降至 13.1%，平均取帧等待从 2.64 ms 降至 1.38 ms。两轮新版最后两秒分别约 61 和 86 FPS。离屏完成吞吐只提升约 0.7%，游戏的带阴影、AO 和变形模型的主场景未命中本次扩展的 Bundle 路径。本轮全屏约 8% 的差距不能完全归因于绘制优化。先前不同时间段测得的 110.51 FPS 与本轮复跑存在波动。

```sh
bazel build //examples/ironwood:frame_bench
bin="$(bazel info bazel-bin)/examples/ironwood/frame_bench"
XRACK_DRAW_TRACE=1 XRACK_INCREMENTAL_AO=auto "$bin" --uhd --skip 101 --warmup 24 --frames 100 --queue-depth 2
XRACK_INCREMENTAL_AO=auto "$bin" --uhd --skip 101 --warmup 24 --frames 100 --profile
```

`draw_stats` 的 `bundles` 是不透明命令重放次数，`indirect` 是间接绘制次数，`tables` 是复用的描述表与参数表次数。统计具体绘制命令时会关闭 Bundle 快速路径，检查命中情况请使用首条带 `XRACK_DRAW_TRACE` 的队列命令。

### 动画、阴影和环境光遮蔽共存时的命令复用

本轮固定种子进入同一局战斗，执行技能选择、出兵、地图指令和英雄定位。使用 Apple M1 Max、Metal、3840 × 2160 内部光栅、4× MSAA、PCF16 阴影，实际全屏表面为 3456 × 2168。基线是上一节最终程序在同一台机器上重跑的结果。每轮 14 秒，分析第 3 至 12 秒。按相同编号、完整 Metal 回执和无并发编译或测试配对。每轮帧率取算术平均，间隔分位数由轮内相邻呈现间隔汇总。

| 配置 | 轮次 | 实际 FPS | P95 ms | P99 ms | 超过 11.11 ms | CPU 绘制 ms |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| 上一版 | 3 | 110.52 | 16.67 | 16.67 | 8.8% | 3.95 |
| 本轮默认 | 3 | 110.62 | 16.67 | 16.67 | 8.8% | 3.85 |
| 本轮停用复杂场景重放 | 2 | 110.65 | 16.67 | 16.67 | 9.1% | 3.98 |

默认版记录了 2,986 次阴影和 AO 同时生效的候选绘制，其中 2,578 次命中带动画的 Render Bundle，占 86.3%，合计重放 300,189 次绘制。单次命中可以代替多条 CPU 录制操作，GPU 仍然执行这些绘制。角色姿态、阴影和 AO 继续更新。相机移动和连续定位同一英雄时单独更新视图、命令引导和标记位置，保留已有单位快照。运行条件有波动，个别时段会错过 90 FPS 的帧预算。

| 4K 离屏方案 | 轮次 | 完成 FPS | 轮次范围 |
| --- | ---: | ---: | ---: |
| 上一版 | 4 | 94.11 | 90.31 – 97.08 |
| 本轮默认 | 4 | 94.97 | 93.34 – 97.18 |
| 关闭复杂场景重放 | 4 | 95.98 | 94.11 – 97.23 |
| 强制预绘制和 Hi-Z | 4 | 83.63 | 81.83 – 85.30 |
| 强制小批次 GPU 剔除 | 4 | 94.22 | 93.26 – 96.35 |

离屏双缓冲跳过 101 个模拟步、预热 24 帧，测量 100 帧并排空队列。首轮有效强制 GPU 剔除记录中，含预热共享了 13,523 次相机深度绘制和 11,826 个完整投影范围。该路径只在兼容的批次复用，不剔除屏幕外仍能投影的物体。合批只对相邻且状态完全一致的材质范围生效，本段回放没有可合并的范围。强制 Hi-Z 会额外执行全分辨率深度预绘制，默认只在已有兼容预绘制时复用。

三轮默认版的最后两秒分别约为 86 至 88 FPS。平均帧率超过 90 FPS，但约 8.8% 的呈现间隔超过 11.11 ms。同程序关闭复用时平均帧率几乎一致，CPU 绘制平均耗时从开启时的 3.85 ms 变成 3.98 ms。两者只有两轮共同的无干扰样本，不能据此断言重放提高了整帧吞吐。独立固定步诊断中，第 134、183 步的切镜命令录制平均耗时由上一版的 10.84 ms 变为 10.67 ms。

默认版与基线的 35 帧 4K RGBA 及绘制计数一致。关闭复杂场景重放、强制 Hi-Z、强制混合剔除和可选 MLIR 路径各抽查 14 帧，两处切镜附近均与基线逐字节一致。实现边界见[带动画、阴影及 AO 的命令重放](../../docs/engine-production.md#带动画阴影及-ao-的命令重放)。

```sh
bazel build //examples/ironwood:play //examples/ironwood:frame_bench
bin="$(bazel info bazel-bin)/examples/ironwood"
out="$(mktemp -d)"
XRACK_FRAME_PROFILE_DIR="$out" "$bin/play" --window-bench 14 --4k
python3 -B tools/profiling/window_presentations.py "$out" --warmup 3 --seconds 9
XRACK_DRAW_TRACE=1 "$bin/frame_bench" --uhd --skip 101 --warmup 24 --frames 100 --queue-depth 2
XRACK_DRAW_TRACE=1 XRACK_SHADED_BUNDLES=0 "$bin/frame_bench" --uhd --skip 101 --warmup 24 --frames 100 --queue-depth 2
```

窗口分析器在 `*.render.csv` 中逐帧输出 `shaded_candidates`、`animated_hits` 和 `bundled_draws` 等计数。`XRACK_DRAW_TRACE=1` 在基准程序结束时输出累计值，包含预热帧。逐条命令观察会抑制 Bundle 重放，因此查看命中率时不要加 `--profile`。

### 战斗后段的透明合成和 SVG 预取

`--window-bench` 的第 10 至 13 秒有密集的火花、飘字和技能光圈。这里的每个火花都是带透明度的圆角矩形。全屏时，界面按比例放大并居中。旧版图集要求绘制变换和窗口 DPI 相同，带平移的火花和飘字会逐个切换离屏目标，再切回主画布合成。Render Bundle 在这里复用 3D 不透明物体的绘制命令，这些切换发生在 3D 提交之后。阴影、AO、着色和最终合成仍要逐帧执行。

- WGPU 允许受同一比例缩放且平移落在整像素上的简单填充和文字使用透明图集。每个元素在独立区域内绘制，按原顺序、设备像素坐标和祖先裁剪合成。旋转、非等比缩放、分数像素平移、阴影或图集容量不足时仍走原路径。
- Ironwood 向场景登记技能光圈的尺寸序列。渲染器知道实际缩放比例后，通过已有 Tokio 资源池提前准备最多四个后续尺寸。每个序列使用一个后台任务，栅格缓存预算为 16 MiB。UI 线程只使用同一图片、同一像素尺寸的结果。未就绪时沿用同步绘制，场景释放后不再接收结果。
- `XRACK_SCALED_OPACITY=0` 和 `XRACK_IRONWOOD_PREFETCH=0` 可分别关闭上述优化。`XRACK_VIEWPORT_TRACE=1` 在支持时间戳的设备上额外记录 GPU 首尾跨度、场景提前提交时间、画布提交时间和透明图集累计组数。诊断保留 Bundle，GPU 跨度可能与其他帧重叠。只有 `early=1` 时，`record_us - scene_us` 才能用来估算提前提交之后的 CPU 工作。

```sh
bazel build //examples/ironwood:play //examples/ironwood:frame_bench
bin="$(bazel info bazel-bin)/examples/ironwood"
out="$(mktemp -d)"
mkdir "$out/before" "$out/after"
XRACK_SCALED_OPACITY=0 XRACK_IRONWOOD_PREFETCH=0 XRACK_FRAME_PROFILE_DIR="$out/before" "$bin/play" --window-bench 14 --4k
XRACK_FRAME_PROFILE_DIR="$out/after" "$bin/play" --window-bench 14 --4k
python3 -B tools/profiling/window_presentations.py "$out/before" "$out/after" --warmup 10 --seconds 3 --target-fps 90
"$bin/frame_bench" --uhd --window-replay --surface 3456x2168@2 --skip 193 --warmup 5 --frames 25 --profile
```

离屏的 `--window-replay` 复用窗口开局指令、平滑姿态和第 134 步的切镜，仍按每帧一个 50 ms 模拟步推进。`--surface` 指定输出尺寸与整数 DPI 倍率，可复现窗口缩放。原有默认回放继续在第 134 和 183 步切镜。用 `--capture` 保存回读结果，配合 `--isolate-opacity` 和 `XRACK_IRONWOOD_PREFETCH=0` 对照独立透明层。离屏时长不能代替实际呈现间隔。

Apple M1 Max 上使用正式 Metal 游戏窗口，固定种子 33471，每轮 14 秒，按基线、优化、优化、基线顺序各测两次。基线仅关闭上面的两项优化。窗口表面为 3456 × 2168，3D 光栅为 3840 × 2160，保留 4× MSAA、动画、阴影、AO 和全部特效。按首帧提交时间分段，所有样本均匹配到呈现回执。下表取每轮指标的算术平均值。

| 指标 | 基线 | 优化后 |
| --- | ---: | ---: |
| 第 3–12 秒呈现 FPS | 110.70 | 118.61 |
| 第 10–13 秒呈现 FPS | 86.91 | 117.00 |
| 后段 CPU 绘制均值 | 5.50 ms | 3.65 ms |
| 后段获取窗口纹理均值 | 2.63 ms | 0.15 ms |
| 后段提交到呈现的中位数 | 18.69 ms | 23.87 ms |
| 后段超过 90 FPS 预算 | 38.85% | 2.57% |
| 后段呈现间隔 P99 | 16.67 ms | 16.67 ms |

第 10–12 秒的两组 Bundle 命中率均为 100%。单独关掉复杂场景 Bundle 后，第 10–13 秒仍有 117.00 FPS。关闭 SVG 预取时同段有 10 帧 CPU 绘制超过 8 ms，默认版两轮均为零。独立计时回放的 24 次 SVG 尺寸请求中有 23 次已准备好。场景提前提交至主画布提交的 CPU 均值从 4.13 ms 下降至 2.35 ms。后段仍有 18 个呈现间隔超过 11.11 ms，集中在第 10–11 秒，不能保证每帧都达到 90 FPS。

在 3456 × 2168 和 3840 × 2160 两种输出上，分别回读 25 和 13 帧。对照组关闭预取并逐项绘制独立透明层。两组相比，每帧最多 6 个像素变化，单个 8 位通道的最大差值为 1。

另测一次 `--queue-depth 1`，后段提交至呈现的中位数缩短到 12.07 ms，帧率也降至 59.24 FPS，因此保留默认队列深度 2。提交至呈现只计算提交完成后的时间，不能直接用来估计点击响应延迟。

把 UI 和 3D 都输出到 3840 × 2160 纹理，使用 `--uhd --window-replay --surface 3840x2160@2 --skip 174 --warmup 24 --frames 60 --queue-depth 2` 交替各跑两轮。基线和优化后的离屏吞吐分别为 75.43 和 107.55 FPS，包含模拟、布局和排空 GPU 队列，不经过窗口呈现。

### 多次插值绘制与战斗特效

模拟频率保持 20 Hz。`frame_bench --window-replay --samples-per-tick 6 --queue-depth 2` 在每步之间等分 50 ms，绘制六个插值姿态。跳过、预热和统计区间仍以模拟步计，CSV 中的帧数按实际绘制次数计。跳过的区间只推进模拟。时钟按相邻边界差推进，一个模拟步内的六段时间之和恰好为 50 ms。这个设置描述输入负载，运行时没有锁到 120 FPS。

| 选项 | 作用 |
| --- | --- |
| `XRACK_PARTICLE_BATCH=0` | 关闭透明图集的实例合成。默认路径仅合并相邻、使用同一图集且状态兼容的绘制。GPU 生成四边形，保留每项的纹理位置、透明度和设备像素裁剪。轨迹和伤害继续由模拟计算。 |
| `XRACK_LOCAL_CLUSTERS=0` | 让 33–64 盏灯沿用每格四个 32 位字的掩码。默认改为每格两个字，在同一份 uniform 里容纳 480 个分区。17–32 盏灯仍为 960 个分区，65–128 盏仍为 240 个。雾、粒子和表面共享相同布局。 |
| `XRACK_FX_IMAGES=0` | 关闭单张纯色着色 SVG 的合成优化。独立的片元着色器模拟透明层的 RGBA8 舍入。带子节点、渐变着色、九宫格或阴影的图像保留原有路径。 |
| `XRACK_ADAPTIVE_PACING=1` | 仅在 macOS Metal、队列深度 2 且没有显式帧率上限时，根据真正的呈现时间调整下一次动画请求。连续六个稳定间隔后，如果提交至呈现超过 2.25 个刷新周期，每次最多增加 0.5 ms。出现掉帧、回执中断或延迟降到 1.5 个周期以内时停止主动等待。默认关闭。 |

```sh
bazel build //examples/ironwood:play //examples/ironwood:frame_bench
bin="$(bazel info bazel-bin)/examples/ironwood"
"$bin/frame_bench" --uhd --surface 3840x2160@2 --window-replay --samples-per-tick 6 --skip 188 --warmup 12 --frames 60 --queue-depth 2
"$bin/frame_bench" --uhd --surface 3840x2160@2 --window-replay --samples-per-tick 6 --skip 189 --warmup 10 --frames 16 --queue-depth 2
out="$(mktemp -d)"
XRACK_FRAME_PROFILE_DIR="$out" XRACK_ADAPTIVE_PACING=1 "$bin/play" --4k --window-bench 14
python3 -B tools/profiling/window_presentations.py "$out" --warmup 10 --seconds 3 --target-fps 90
```

离屏对照可在相同命令前同时设置前三项开关。用 `--profile` 观察单个模拟步时，去掉 `--samples-per-tick` 和 `--queue-depth`。光照掩码宽度可以用 `XRACK_VIEWPORT_TRACE=1` 追踪。计数 `instances` 和 `instance_draws` 包含预热，只统计图集的最终合成。

Apple M1 Max 的 Metal 离屏结果如下。每组为四轮有效对照的均值，使用 3840 × 2160 输出、4× MSAA、动画、PCF16 阴影和 AO。离屏计入模拟、布局、绘制及队列排空。一次与 Bazel 项目导出重叠的插值对照测到 54.31 FPS，已排除并补测。

| 回放 | 对照 FPS | 优化后 FPS | 变化 |
| --- | ---: | ---: | ---: |
| 原固定步基准，旧程序与新程序各 60 帧 | 107.91 | 110.08 | +2.01% |
| 战斗后段，第 201–260 步共 360 帧 | 112.15 | 112.95 | +0.71% |
| 技能集中释放，第 200–215 步共 96 帧 | 101.66 | 104.83 | +3.12% |

后两行对照使用同一程序关闭三项优化。后段计入 72 帧预热后，10,069 个透明元素合并为 493 次实例绘制。仅关闭实例绘制时，技能段两轮均值为 104.62 FPS，说明大幅减少绘制指令并不会带来同比例的整帧收益。第 210–214 步有 33 盏灯，双字掩码在这五步起作用。三种输出尺寸共回读 58 对画面，每个 8 位通道最大差值为 2，4K 单帧最多 22 个像素的差值超过 1。

另在正式窗口各做一次 Metal 完成标记诊断，窗口表面为 2560 × 1440，3D 光栅为 3840 × 2160。第 10–13 秒的完成间隔 P99 从 10.88 ms 下降到 10.28 ms。锁屏期间没有收到实际呈现回执，调度器保持原节奏。这组数据不能用于判断到屏帧率或输入延迟。

### 阴影投影、HDR 裁剪和首次施法

在 Apple M1 Max 上用同一场种子 33471 的战斗做 14 秒全屏回放。3D 内部光栅 3840 × 2160，窗口表面 3456 × 2168，保留 4× MSAA、2048 阴影图、PCF16、AO 和全部特效。上一版和默认新版按旧、新、新、旧顺序运行，随后单独跑两轮自适应调度。所有帧都匹配到 Metal 实际呈现回执。下表的 FPS 和提交到呈现的中位数按两轮等权平均，最长间隔列出两轮中的最大值。

| 实际窗口 | 第 3–12 秒 FPS | 此段最长间隔 | 此段提交至呈现 | 第 10–13 秒 FPS | 后段超出 11.11 ms |
| --- | ---: | ---: | ---: | ---: | ---: |
| 上一版 | 115.91 | 154.17 ms | 24.99 ms | 118.00 | 12 / 708 |
| 新版默认 | 119.28 | 16.67 ms | 24.27 ms | 118.17 | 11 / 709 |
| 新版自适应 | 119.11 | 16.67 ms | 12.82 ms | 118.33 | 10 / 709 |

最明显的改善集中在第 7–8 秒。旧版一次回放的第 855、856、857 帧，CPU 绘制分别为 3.45、151.78、15.01 ms。新版两轮的这个时段都达到约 119 FPS，整个测量段内按秒统计的最低帧率为 114 FPS。战斗后段的呈现间隔 P99 仍为 16.67 ms。提交至呈现不等于按键到画面的延迟，自适应调度仍需显式开启。

- 已登记 SVG 尺寸序列的大视口场景在主画布提交后，用已有 Tokio 资源线程后台准备图集与光圈管线。按目标格式、图元和模板状态选择管线，结果只在渲染线程发布。普通按需创建始终可用。冷启动诊断中，图集和光圈管线曾分别花费约 75 和 139 ms。驱动缓存命中时也可能只需不到 1 ms。
- 单方向光的 Naga 特化在实际阴影图确认只有一个完整图层后，直接索引第零层。保留采样位置、顺序和数量。多层、级联、分页或打包阴影仍用兼容路径。分区光照增加球体和分区盒的保守相交测试，保留边界误差余量。
- 对不透明、直接清屏、等尺寸且没有额外显示效果的视口，HDR 转换沿用前向绘制的裁剪区。Ironwood 的转换面积从 3840 × 2160 减到 3840 × 1497。区域外使用原背景清屏。这个比例只描述该阶段的覆盖面积。
- 大型单色 SVG 光圈在上传蒙版时检查真实透明像素。仅在缩放和采样条件匹配时裁掉透明角，保留滤波及抗锯齿余量。三种尺寸共回读 58 对画面，对比上一版的最大通道差值为 2/255。4K 单帧最多 7 个像素的差值超过 1/255。

以下开关可独立对照。`XRACK_OVERLAY_PREWARM=0` 关闭后台预热，`XRACK_SINGLE_PROJECTOR=0` 恢复动态投影索引，`XRACK_TIGHT_LIGHTS=0` 只按光源包围盒分配分区，`XRACK_HDR_SCISSOR=0` 恢复全屏转换，`XRACK_ALPHA_CROP=0` 保留完整光圈矩形。使用 `XRACK_PIPELINE_TRACE=1` 诊断管线创建位置和耗时。普通 Rust 渲染不需要启用 MLIR。

```sh
bazel build //examples/ironwood:play //examples/ironwood:frame_bench
bin="$(bazel info bazel-bin)/examples/ironwood"
out="$(mktemp -d)"
XRACK_FRAME_PROFILE_DIR="$out" "$bin/play" --window-bench 14 --4k
python3 -B tools/profiling/window_presentations.py "$out" --warmup 3 --seconds 9 --target-fps 90
"$bin/frame_bench" --uhd --surface 3840x2160@2 --window-replay --samples-per-tick 6 --skip 188 --warmup 12 --frames 60 --queue-depth 2 --retire-trace 2>"$out/retire.log"
```

`--retire-trace` 只用于有界离屏队列，排空后输出 `retire,frame,simulation_step,subframe,interval_ns`。首帧没有前一帧，360 帧产生 359 个间隔。统计的是 CPU 观察到相邻 GPU 输出可读的间隔，包含线程调度及模拟影响。双缓冲全画幅 4K 插值回放每版四轮，战斗后段平均完成吞吐从 106.32 提升至 115.12 FPS。技能段另测 96 帧，均值从 86.47 提升至 102.78 FPS，轮间波动较大，包含首次使用管线的成本。

### 设备级管线缓存与编译预算

[缓存、预热 API 和 GPU 预算](../../docs/engine-production.md#原生渲染器的管线缓存与后台编译)覆盖原生画布、2D 效果、3D 图形和计算管线。普通游戏沿用 Rust 渲染。构建带 MLIR 优化器的实验版时才需要 `--define=xrg_live=true //examples/ironwood:xrg_frame_bench`。

按上一节构建并设置 `bin`、`out`。固定窗口基准在内部渲染 3840×2160，去掉 `--4k` 只改变窗口模式。用新目录保存每一轮记录。实际显示 FPS 要求所选区间逐帧都有呈现回执。

```sh
XRACK_FRAME_PROFILE_DIR="$out/fixed" "$bin/play" --window-bench 14
python3 -B tools/profiling/window_presentations.py "$out/fixed" --warmup 10 --seconds 3 --target-fps 90
XRACK_DRAW_TRACE=1 XRACK_PIPELINE_TRACE=1 "$bin/frame_bench" --window-replay --uhd \
  --surface 3840x2160@2 --samples-per-tick 6 --queue-depth 2 --retire-trace \
  --skip 188 --warmup 12 --frames 60 2>"$out/programs.log"
```

将最后一行的步数替换为 `--skip 189 --warmup 10 --frames 16` 可单独测 96 帧技能段。进程启动前设置 `XRACK_PROGRAM_CACHE=0` 可绕过新增缓存和预热，设置 `XRACK_ASYNC_PROGRAMS=0` 只关闭新预热队列，设置 `XRACK_GPU_BUDGET_US=11111` 可持续采样。日志中的 `programs` 统计设备创建与复用，`jobs` 统计后台任务。总创建时间跨线程累加，包含预热。

2026 年 12 月 18 日在 Apple M1 Max、Metal、4× MSAA 上对照本轮修改前保留的程序和本版默认配置。每轮使用独立进程。未清除系统驱动缓存。表中 FPS 为各轮平均。离屏 P99 是各轮完成间隔 P99 的均值。

| 测量区间 | 上一版 FPS | 本版 FPS | 本版 P99 | 本版超过 11.11 ms |
| --- | ---: | ---: | ---: | ---: |
| 固定窗口 3–12 秒，上一版两轮，本版一轮 | 116.72 | 116.11 | 16.67 ms | 34 / 1,044 |
| 同一固定窗口 10–13 秒 | 116.66 | 109.27 | 16.67 ms | 32 / 326 |
| 完整 4K 离屏后段，各四轮 × 360 帧 | 115.21 | 112.87 | 11.05 ms | 24 / 1,436 |
| 完整 4K 离屏技能段，各四轮 × 96 帧 | 106.62 | 105.07 | 13.42 ms | 23 / 380 |

固定窗口表面为 2560×1440。另测本版全屏，表面为 3456×2168。3–12 秒内 1,011 帧有完整回执，均值 112.43 FPS，P99 为 16.67 ms。10–12 秒 232 帧的着色通道 Bundle 全部命中，仍有 7 个间隔超过预算。全屏从第 12.7 秒起发生窗口切换，未用于 10–13 秒对照。所有窗口的内部场景均为 3840×2160。数据无法证明原生 4K 显示器稳定 90 FPS。

在 360 帧回放中，画布 `flush=120` 的一次管线获取由上一版的 1,084–1,127 微秒降到 4–5 微秒。这一次命中摊到整段每帧仅约 0.003 ms。默认版四轮中每轮新增后台任务完成 2 个，均无失败。启用持续预算的两轮离屏后段平均 115.17 FPS。轮次较少，未观察到稳定的整帧收益。三种输出尺寸共 58 对 RGBA8 逐字节一致，其中完整 4K 为 25 对。另用可选的 MLIR 实验版启用 `XRACK_XRG_MATERIAL=mlir`、`XRACK_XRG_VIEW=auto` 和 11,111 微秒预算，核对 12 对 4K 画面，全部与基线逐字节一致。

### 实际显示间隔、GPU Pass 与预热重放

使用 `XRACK_GAME_PIPELINE=auto` 在支持 Metal 呈现回执的游戏窗口试用[反馈调度与取帧预取](../../docs/engine-production.md#基于呈现反馈的游戏窗口调度)。以下窗口命令同时记录 GPU 诊断数据。做常规对照时去掉 `XRACK_GPU_PASS_INTERVAL`，保持相同的窗口、战斗脚本、队列深度和显示器。

```sh
bazel build //examples/ironwood:play //examples/ironwood:frame_bench
bin="$(bazel info bazel-bin)/examples/ironwood"
out="$(mktemp -d)"
XRACK_FRAME_PROFILE_DIR="$out/game" XRACK_GAME_PIPELINE=auto XRACK_GPU_PASS_INTERVAL=1 \
  "$bin/play" --window-bench 14
python3 -B tools/profiling/window_presentations.py "$out/game" --warmup 10 --seconds 3 --target-fps 90
XRACK_DRAW_TRACE=1 XRACK_PIPELINE_CACHE_DIR="$out/programs" \
  "$bin/frame_bench" --window-replay --surface 3840x2160@2 --uhd --samples-per-tick 6 \
  --queue-depth 2 --skip 188 --warmup 12 --frames 60 --retire-trace \
  --pass-csv "$out/gpu.csv" --pass-interval 1 2>"$out/retire.log"
```

`--pass-csv` 仅用于排队回放。记录计时区间的帧号，首帧为 1，和同一轮 `retire` 的帧号对齐。`renderer_frame` 还包含预热，不能直接拿它与 `retire` 做关联。时间戳异步回读，结束时仅轮询已经完成的结果。间隔大于 1 时要留意采样与模拟步或队列的周期重合。使用相同预热目录重复最后一条命令，在日志中核对 `restored` 和 `ready`。本机三次进程的恢复数分别为 0、2、2，均完成了 AO 和显示转换。普通渲染和可选 MLIR 分别编译。

2026 年 12 月 18 日，Apple M1 Max、Metal、4× MSAA。正式窗口使用 2560×1440 表面和 3840×2160 场景。每轮 14 秒，使用同一程序按普通、自动、自动、普通的顺序对照。以下均值使用两轮完整的真实呈现回执，排除编译干扰和打开 GPU 查询的诊断轮次。

| 正式窗口 | 普通 | 自动 |
| --- | ---: | ---: |
| 第 3–12 秒 FPS | 116.33 | 115.11 |
| 第 10–13 秒 FPS | 113.98 | 114.14 |
| 后段显示间隔 P99 | 16.67 ms | 16.67 ms |
| 后段超过 11.11 ms | 36 / 682 | 35 / 682 |
| 后段提交至显示延迟 P50 的轮均值 | 28.28 ms | 28.21 ms |

两组后段的差值仅一个超预算间隔。第二组相邻回放都降至约 110 FPS，轮间波动超过策略差异。保持普通调度为默认。单独打开 GPU 逐帧采样的诊断轮次中，后段 353 个有效样本的 3D GPU 跨度 P50 为 7.55 ms，P95 为 8.74 ms，最大为 9.41 ms。第 1215 帧的 3D GPU 跨度为 9.41 ms，超过 120 Hz 的 8.33 ms 刷新周期，显示间隔为 16.67 ms。GPU 视口跨度不含 UI 合成与系统呈现，不能单独解释整帧延迟。

在完整 3840×2160 离屏输出上，上一版与本版各四轮，360 帧后段均值分别为 115.45 与 115.48 FPS，96 帧技能段均为 107.90 FPS。默认路径三种输出尺寸共 58 对画面逐字节一致。这些数据尚不能证明稳定 4K 90 FPS。

### UI 与 3D 时间线、分块渲染和时间域重建

在上述相同回放命令前设置以下环境变量，每次启动只选一组。用独立目录保存每轮数据。[引擎说明](../../docs/engine-production.md#视口输出时间域重建和分块渲染)列出视口条件和失效策略。

| 模式 | 配置 | 场景栅格尺寸 |
| --- | --- | --- |
| 原生 | 默认 | 3840×2160 |
| 直接 sRGB | `XRACK_TILE_RESOLVE=1` | 3840×2160，在符合条件的视口省去独立 HDR 解析 |
| 固定 75% | `XRACK_RENDER_SCALE=75` | 2880×1620，时间域重建至 3840×2160 |
| 动态 | `XRACK_RENDER_SCALE=auto` | 每轴 65% 至 100%，依据 GPU 时间调整 |

```sh
out="$(mktemp -d)"
XRACK_FRAME_PROFILE_DIR="$out/game" XRACK_GPU_PASS_INTERVAL=1 "$bin/play" --window-bench 14
python3 -B tools/profiling/window_presentations.py "$out/game" --warmup 10 --seconds 3 --target-fps 90
XRACK_DRAW_TRACE=1 XRACK_RENDER_SCALE=75 "$bin/frame_bench" --window-replay --uhd \
  --surface 3840x2160@2 --samples-per-tick 6 --skip 188 --warmup 12 --frames 60 \
  --queue-depth 2 --retire-trace --pass-csv "$out/scene.csv" 2>"$out/log"
```

原生窗口同时生成 `window-*.passes.csv` 和 `window-*.gpu.csv`。前者按视口和 Pass 汇总，后者逐条保留相对时间戳与绘制类别。上述离屏命令对应 `scene.csv` 和 `scene.csv.gpu.csv`。GPU 查询加在绘制或计算 Pass 的边界，结果经同次队列提交中的异步回读取得，避免为了测量逐帧等待。未测到的复制和系统呈现时间不能从这些区间推算。查看 `raster`、`samples`、`tile`、`reconstructed`、`history`、`bindings` 等字段可以核对实际走过的路径。累计计数含预热。

在 Apple M1 Max、Metal 的固定窗口诊断回放中，10–13 秒有 355 个 GPU 样本。3D 与 UI 的区间并集中位数分别为 7.12 和 5.89 ms，重叠中位数为 4.88 ms，最早到最晚的跨度中位数为 8.15 ms。第 1224 帧的 GPU 绘制跨度为 9.52 ms，实际显示间隔为 16.67 ms。相邻的第 1223 帧为 9.72 和 8.33 ms。显示节奏还取决于排队和刷新时机。长帧分析应对齐相同帧号，并保留相邻帧。

2026 年 12 月 18 日，正式窗口基准使用 2560×1440 表面与 4× MSAA。以下每组取一轮无并发编译标记且收到完整显示回执的测试。显示表面低于 4K，无法据此验证原生 4K 面板的显示效果。

| 模式 | 3–12 秒实际 FPS | 后段 10–13 秒实际 FPS | 后段超 11.11 ms |
| --- | ---: | ---: | ---: |
| 原生 4K 场景 | 119.11 | 118.66 | 4 / 355 |
| 直接 sRGB | 115.89 | 106.93 | 39 / 319 |
| 75% 时间域重建 | 119.78 | 120.00 | 0 / 359 |
| 动态重建 | 119.33 | 119.33 | 2 / 357 |

固定 75% 的 3–12 秒区间仍有 2 个间隔超出预算。三种尺寸累计 58 对默认输出与前版完全一致。强制混合剔除另测 25 对 4K 画面，也全部一致。各 25 对 4K 对照中，直接 sRGB 每通道平均绝对差约 0.0074，最大 87，75% 重建平均约 0.202，最大 183，范围均以 0–255 计。平均数包含相同的 UI 区域，不能替代对运动边缘和细小物体的目视检查。

在 Ironwood 强制混合剔除时，含预热的后段回放有 443 次可见性调度，复用了 296 次绑定。绘制指令由 46,748 增至 68,107。默认保留规模门槛。独立的 8,192 实例测试中，移动相机时两种工作组的帧完成耗时均约 0.76 ms。大组减少了组内串行处理，现有测试未显示稳定的整帧加速。

另测 3840×2160 全尺寸离屏输出，固定 20 Hz 模拟、每步插值 6 帧、双帧队列，排除检测到编译干扰的轮次。这里的 FPS 包含 UI 和模拟，计时到 GPU 队列排空。P99 为各轮完成间隔 P99 的算术平均，包含主机调度波动。

| 模式 | 后段 FPS | 后段 P99 | 技能段 FPS | 技能段 P99 |
| --- | ---: | ---: | ---: | ---: |
| 上一版 | 106.19 | 12.38 ms | 101.10 | 19.99 ms |
| 本版默认 | 105.74 | 15.87 ms | 97.31 | 17.27 ms |
| 直接 sRGB | 106.99 | 12.18 ms | 97.09 | 12.53 ms |
| 75% 重建 | 129.23 | 10.76 ms | 119.49 | 12.57 ms |
| 动态重建 | 137.41 | 13.99 ms | 125.47 | 14.13 ms |

后段 360 帧，上版两轮、本版默认与直接 sRGB 各四轮、重建各两轮。技能段 96 帧，默认与上版各四轮，其余各两轮。追加的四次交替技能回放中，上版均值 98.22，本版 101.18 FPS，方向与总体均值不同。现有数据不足以判断默认路径有稳定收益。完整输出下，固定 75% 的后段完成间隔有 7 / 718 超过 11.11 ms，动态模式为 27 / 718。重建提高了吞吐，仍需结合画面质量和长帧来选择。

### 选择画质和复核运动边缘

正式游戏和 `frame_bench` 共用渲染器的[画质设置](../../docs/engine-production.md#视口输出时间域重建和分块渲染)。原生是默认值。可用参数包括 `native`、`quality`、`balanced`、`performance`、`auto` 和 50 到 100 的整数。CLI 优先于环境变量。普通游戏使用 `--4k` 时输出目标是 3840×2160，窗口基准的 3D 目标始终是 4K，实际窗口表面尺寸另计。

```sh
bazel run //examples/ironwood:play -- --4k --quality auto
bazel run //examples/ironwood:play -- --4k --quality balanced
bazel run //examples/ironwood:frame_bench -- --quality 75 --window-replay --uhd \
  --surface 3840x2160@2 --samples-per-tick 6 --skip 188 --warmup 12 --frames 60 \
  --queue-depth 2 --retire-trace
```

对照 `--quality 75` 和 `--quality balanced` 可以保持同样的 2880×1620 场景输入和 4K 输出，仅改变历史取样方法。前者采用相机重投影。后者额外绘制物体运动矢量并检查表面 ID 和历史深度。85% 的对应选项为 `--quality 85` 和 `--quality quality`。用 `XRACK_DRAW_TRACE=1` 检查运动绘制次数和具备运动历史的帧数。动态分辨率使用相机重投影，避免额外的运动通道影响 GPU 时间预算。

`XRACK_RENDER_SCALE=auto` 仍然有效。现在预算覆盖已计时的场景和 UI 绘制，默认值为 10 ms。旧版本使用 3D 视口时间和 8 ms 预算，前文的旧记录保留原测量条件。可从 `.render.csv` 中的实际输入尺寸、`scale_feedback_ns`、`scale_presentations` 与 `scale_switches` 复核每次调节。

同一台 Apple M1 Max 上的画质对照使用相同的 4× MSAA、阴影和 AO，采用 3840×2160 离屏输出。后段为 360 帧，技能段为 96 帧，吞吐计入 GPU 队列排空。各项为两轮均值，性能档技能段为一轮。自动档的场景输入会改变，离屏后段的两轮都以 2496×1404 结束。

| 参数 | 后段完成 FPS | 技能段完成 FPS | 后段完成间隔 P99 |
| --- | ---: | ---: | ---: |
| `native` | 112.81 | 105.05 | 11.46 ms |
| `quality` | 103.02 | 97.64 | 11.74 ms |
| `balanced` | 116.86 | 111.05 | 10.51 ms |
| `performance` | 157.08 | 147.29 | 8.19 ms |
| `auto` | 151.92 | 133.20 | 8.94 ms |
| `75` | 138.18 | 129.64 | 9.64 ms |

相同 75% 输入下，运动矢量有额外开销。取模拟步 206–213，参考图相邻两帧任一 RGB 通道变化至少 16 级的像素共计 1,270,361 个。相机模式在这些像素的 RGB 平均绝对误差为 0.802，均衡档为 0.689。相邻帧 RGB 变化量的平均绝对误差分别为 0.977 和 0.857。单位为 8 位通道值。运动区域误差降低，仍需目视复核边缘闪烁和遮挡。

正式窗口另外使用 2560×1440 表面，按收到的 Metal 呈现时间计算。自动档从 3840×2160 降到 3648×2052、3456×1944、3264×1836，共三次。第 10–13 秒实际显示均值为 119.33 FPS，357 个间隔中有 2 个超过 11.11 ms。该结果是单轮短时观察，不能用来保证原生 4K 面板的持续表现。

### 原生画质的长帧归因

原生模式保持场景分辨率。下列回放使用 3840×2160 输出和 4× MSAA。对照时关闭自适应分辨率和直接 sRGB 实验，显式选择原生画质。技能段在第 189 个模拟步后开始预热，预热十步，随后测十六步，每步六帧。

```sh
bazel build //examples/ironwood:frame_bench
bin="$(bazel info bazel-bin)/examples/ironwood"
out="$(mktemp -d)"
XRACK_DRAW_TRACE=1 XRACK_TILE_RESOLVE=0 "$bin/frame_bench" --quality native \
  --window-replay --surface 3840x2160@2 --uhd --samples-per-tick 6 --queue-depth 2 \
  --skip 189 --warmup 10 --frames 16 --retire-trace --pass-csv "$out/pass.csv" \
  >"$out/result.csv" 2>"$out/frames.log"
python3 -B tools/profiling/frame_hotspots.py "$out/frames.log" --depth 2 \
  --target-fps 90 --timeline "$out/pass.csv.gpu.csv"
```

`--pass-csv` 用于独立的诊断回放。测吞吐时去掉该选项和对应的文件名，同时从分析命令中去掉 `--timeline`。把步数换为 `--skip 188 --warmup 12 --frames 60` 可以测后段的 360 个插值帧。首个完成帧没有前驱。

- 日志里 `producer` 的编号对应发起更新与编码的帧，`retire` 对应队列最早的完成帧。双帧队列中，完成间隔 17 可能包含第 18 帧的编码和第 19 帧的更新。第 18 帧位于第 202 步的子帧 5。不要直接把第 17 帧看到的延迟归给第 17 帧绘制。
- 对照组设置 `XRACK_PAINT_PREWARM=0`，仅关闭新增的常规画笔预热。用 `XRACK_PIPELINE_TRACE=1` 查看首次请求的模板状态。创建耗时已经包含在请求和编码耗时中。统计渲染线程的实际创建次数时要排除后台工作。
- 设置 `XRACK_LIGHT_GRID=packed` 或 `XRACK_LIGHT_GRID=gpu` 分别检查 CPU 紧凑分区与 GPU 生成掩码。第 210–214 步有 33 盏灯，可用 `XRACK_VIEWPORT_TRACE=1` 核对 900 格的布局。普通基准不使用 SSAA，因此无法靠它验证超采样的显示转换融合。

以下命令在可选的 XRG 构建中测量并恢复整帧策略。保持设备、目标格式、光照和 UI 变体一致。只有帧签名稳定且完成实际采样的策略才会写入缓存。日志中的 `xrg-submit` 对应提交顺序，`xrg-frame-decision` 对应完成的选择，`xrg-frame-restored` 表示读回记录。

```sh
bazel build --define=xrg_live=true //examples/ironwood:xrg_frame_bench
bin="$(bazel info bazel-bin)/examples/ironwood"
out="$(mktemp -d)"
for mode in tune auto; do
  XRACK_XRG_VIEW="$mode" XRACK_XRG_SUBMISSION=live-mlir XRACK_XRG_TRACE=1 \
    XRACK_XRG_PROFILE_CACHE="$out/profile" "$bin/xrg_frame_bench" --quality native \
    --window-replay --surface 3840x2160@2 --uhd --samples-per-tick 6 --queue-depth 2 \
    --skip 188 --warmup 12 --frames 60 --retire-trace \
    >"$out/$mode.csv" 2>"$out/$mode.log"
done
```

[引擎层实现、开关和适用边界](../../docs/engine-production.md#原生画质下的光照合成与提交调度)。

#### 原生 4K 的对照结果

Apple M1 Max、Metal，3840 × 2160 离屏，4× MSAA，保留 PCF16、AO、动画和 UI。旧版与本版各取四次独立进程回放，排除采样期间观察到并发编译、测试或其他游戏窗口的轮次。单独的 GPU 打点回放不计入下表。FPS 和 P99 分别取各轮均值。技能段每轮只有 95 个完成间隔，最近秩 P99 等于该轮最大值。超预算按间隔大于 1000 / 90 ms 统计。

| 回放 | 旧版 → 本版 FPS | 旧版 → 本版 P99（ms） | 旧版 → 本版超预算间隔 |
| --- | ---: | ---: | ---: |
| 技能段，每轮 96 帧 | 109.54 → 109.31 | 12.65 → 14.30 | 8/380 → 7/380 |
| 后段，每轮 360 帧 | 117.31 → 117.28 | 10.05 → 10.13 | 7/1436 → 7/1436 |

单独开关新增的画笔预热，各测四轮。第 18 帧的渲染线程同步创建从每轮 5 次变为 0 次，平均编码从 9.19 ms 降到 4.40 ms，对应第 17 帧完成间隔从 11.53 ms 降到 8.60 ms。含预热的程序缓存累计构建数从 84 增至 86。整帧均值没有明显改善。后段默认路径的 7 个超预算间隔中，第 201 步出现 3 次，关联的更新用时 7.82–7.93 ms。第 209 步出现 4 次，关联的队列等待为 8.05–9.76 ms。等待时间本身不能确定具体的 GPU 瓶颈。

后段紧凑 CPU 分区和 GPU 分区各测两轮，平均为 117.66 和 117.22 FPS，P99 分别为 9.85 和 17.18 ms。保留原分区作为默认值。本次按同一模拟步对照三种分辨率的 261 对 RGBA8 图像，全部字节相同，其中 213 对为 4K，包含各个候选在相同步骤的重复比较。锁屏时没有真实窗口的显示回执，这些数据不能证明稳定到屏 90 FPS。

### 战斗后段的增量更新与画布合成

回放第 201 步附近，侦察兵会收到一个目标格被占用的命令。[八方向寻路](../../crates/xrack-runtime/src/world/grid.rs)用目标周围最多 9 × 9 格建立距离下界。只有已从优先队列取出的候选达到下界时才能提前结束。附近有更近的空格却不可达时，仍会继续搜索。保留最近可达目标、同分决策、斜向拐角和单向边规则。

- 固定模拟步发布完整实体顺序与外观。中间帧用 [SceneRows::update_changed](../../crates/xrack-game/src/presentation.rs) 更新位置、朝向或动画相位发生变化的行。行顺序改变、模型被替换或使用实时解释器时采用完整快照。飞行单位的附加模型仍使用相同的插值相位。
- [视野投影](vision.rs)对比每行亮度和已探索状态。小地图只重算变化行，战争迷雾按高程投影查找对应行，水平滤波后再扩展上下各两行。切换地形会重建投影。游戏视线算法、贴图尺寸与滤波核都保持不变。发布时仍提交完整的两张图像。
- [画布合成](../../docs/engine-production.md#画布绘制与图层依赖)按真实纹理的读写顺序合并屏幕绘制。对照同一可执行文件时使用 `XRACK_LAYER_SCHEDULE=0` 关闭该项。新增的提前结束和增量投影不受这个开关影响。

复现时沿用上方的原生回放和双帧队列。单独检查第 208–209 步时，先选中完成帧，再关联后面两帧的编码和更新。CPU 更新提前结束也会增加等待时长，因此同时对照完成间隔和实际呈现间隔。GPU 打点与性能计时分轮进行。

#### 这轮回归的测量结果

Apple M1 Max、Metal、固定种子 33471、4× MSAA，保留全部光照、阴影、AO 和 UI。普通版与新版各两次独立窗口运行，顺序为旧、新、新、旧。取第 10–13 秒的 Metal 实际呈现回执。系统表面是 3456 × 2168，内部光栅是 3840 × 2160。这次可以验证原生 4K 场景绘制，无法据此推断物理 4K 显示器上的到屏表现。

| 正式窗口 | FPS 均值 | 每轮 P99 的均值 | 超过 11.11 ms 的呈现间隔 |
| --- | ---: | ---: | ---: |
| 上一版 | 118.00 | 16.67 ms | 12 / 709 |
| 本版默认 | 118.66 | 16.67 ms | 8 / 710 |
| 本版另开紧凑 CPU 分区 | 119.00 | 8.35 ms | 6 / 712 |

单独补测的两轮紧凑分区仍有 16.67 ms 的呈现间隔。离屏后段另测四轮，紧凑分区均值为 109.27 FPS，表现随负载变化，保留为可选。不能将 119 FPS 均值作为每个间隔都满足 90 FPS 预算的保证。

实际 3840 × 2160 离屏目标采用相同的战斗输入，旧版与新版各四轮有效回放。GPU 查询另外测量。表中 P99 是每轮最近秩 P99 的均值，时长单位为毫秒。

| 回放 | 旧版 → 新版 FPS | 旧版 → 新版 P99 | 超预算间隔 |
| --- | ---: | ---: | ---: |
| 技能段 | 106.39 → 105.90 | 15.83 → 11.23 | 14/380 → 11/380 |
| 战斗后段 | 113.41 → 112.47 | 12.22 → 13.80 | 17/1436 → 12/1436 |

- 后段第 201 步子帧 5 的 CPU 更新均值从 8.09 降至 3.87 ms。第 208–209 步对应的等待 P99 从 10.45 降到 3.97 ms。新版单独关闭图层调度后该等待为 8.85 ms，两轮样本。
- 新版后段有一次 50.32 ms 的完成间隔，关联编码用时 43.31 ms，采样时未确认并发编译，保留该轮。该间隔的原因仍待确定。整帧吞吐没有提高。
- 独立的技能段 GPU 时间戳对照中，每轮 96 帧，屏幕画布绘制从 362 次降至 271 次，离屏图层均为 170 次。其余 GPU 时间可能相互重叠，绘制次数变化不等于带宽或帧率的变化。
- 四种尺寸共检查 230 对画面，其中 138 对为 3840 × 2160。包括默认、单项诊断、紧凑分区和可选 MLIR 在内的全部 RGBA8 字节一致，含多个模式下相同的测试时间点。

```sh
bazel build //examples/ironwood:play
bin="$(bazel info bazel-bin)/examples/ironwood"
out="$(mktemp -d)"
XRACK_FRAME_PROFILE_DIR="$out" "$bin/play" --window-bench 14 --4k --quality native
python3 -B tools/profiling/window_presentations.py "$out" --warmup 10 --seconds 3 --target-fps 90
```

### 第 33 盏灯和录制长帧

原生画质的相同战斗回放在 33 盏灯时继续使用 960 个分区。一盏必定覆盖所有空间分区的方向光让出自己的标记位，解码后恢复原顺序与作用域。没有合适方向光时仍使用双字分区。Naga 生成的单投影材质在 33 盏灯时只需判断一个高位。可选 XRG 与普通 Rust 后端共享实现。

| 对照选项 | 仅关闭的优化 |
| --- | --- |
| `XRACK_LIGHT_GRID=legacy` | 方向光借位，回到双字掩码 |
| `XRACK_LIGHT_TAIL=0` | 单个高位的光源遍历 |
| `XRACK_VIEW_IMAGE=0` | 大幅预乘纹理专用片元着色器 |
| `XRACK_UI_BIND_CACHE=0` | UI 纹理绑定组跨帧复用 |
| `XRACK_WINDOW_RESOLVE=0` | 等尺寸 Metal 离屏队列直接写入颜色附件 |

窗口与离屏记录都能区分录制墙钟时间和当前线程的 CPU 时间。两者相差很大时，应检查线程调度、锁和驱动调用。不能把这部分时间都算在 GPU 上。先前 43.31 ms 的单帧样本不含分段计时，因此无法事后确定它在何处暂停。

```sh
bazel build //examples/ironwood:frame_bench //examples/ironwood:play
bin="$(bazel info bazel-bin)/examples/ironwood"
out="$(mktemp -d)"
"$bin/frame_bench" --quality native --window-replay --uhd --surface 3840x2160@2 \
  --samples-per-tick 6 --queue-depth 2 --skip 188 --warmup 12 --frames 60 \
  --retire-trace > "$out/fps.csv" 2> "$out/frames.log"
python3 -B tools/profiling/frame_hotspots.py "$out/frames.log" --depth 2 --target-fps 90
XRACK_FRAME_PROFILE_DIR="$out" "$bin/play" --window-bench 14 --4k --quality native
python3 -B tools/profiling/window_presentations.py "$out" --warmup 10 --seconds 3 --target-fps 90
```

用 `--surface 3456x2168@2 --skip 196 --warmup 10 --frames 12` 替换离屏命令中的对应参数，可重放缩放窗口中的技能段。`forward_lights` 记录最后一个前向视口的实际光源数。离屏记录按生产帧对齐，窗口使用 `.render.csv` 的同名列。详情见[引擎选项](../../docs/engine-production.md#原生画质下的光照合成与提交调度)。

#### 离屏复测

以下结果使用 Apple M1 Max 和 Metal，固定种子 33471，4× MSAA、PCF16、AO、动画与 UI 全部保留。每个版本分别跑四次，每轮重启进程，顺序为旧、新、新、旧，重复两组。画面与目标均为 3840 × 2160。表中为各轮均值，超预算间隔按总数计算，预算为 11.11 ms。GPU 查询另开进程。

| 回放 | 旧版 → 新版 FPS | 旧版 → 新版 P99 | 旧版 → 新版超预算 |
| --- | ---: | ---: | ---: |
| 技能段，每轮 96 帧 | 106.89 → 115.31 | 10.83 → 10.17 ms | 0/380 → 1/380 |
| 后段，每轮 360 帧 | 111.57 → 113.44 | 11.18 → 12.16 ms | 12/1436 → 16/1436 |

新版后段有一轮在第 249 步附近出现连续长帧，保留在统计中。四轮最慢的渲染录制为 15.22 ms，未重现旧的 43.31 ms。渲染器在同一批次的四轮共复用 47,772 个绑定组，新建 448 个。额外两轮关闭复用后共新建 24,110 个。跨帧缓存减轻了绑定创建工作，不能从次数推算整帧提速。

缩放窗口尺寸的离屏对照每种开关独立测两次。每轮共 72 帧，其中 30 帧有 33 盏灯。仅在这些帧统计主机观察到的完成间隔，默认均值为 8.58 ms。恢复旧分区为 9.09 ms，关闭单高位优化为 9.48 ms，关闭大图专用片元程序为 8.85 ms。各项收益有重叠。直接写入颜色附件只在等尺寸 Metal 离屏队列生效，缩放窗口继续使用独立的场景纹理。

默认版核对 159 对 RGBA8 图像，可选 MLIR 另外核对 36 对，全部逐字节相同。包含相同模拟步在不同路径和尺寸的重复对照。每次打开 MLIR 测试都使用独立的 XRG 二进制，普通游戏窗口使用默认 Rust 路径。

#### 管线预热修正与最终窗口验证

在上面的对照中，窗口第 7.5 秒附近还会连续同步创建 8 条和 2 条管线，第一帧仅创建就耗时约 7 ms。绘制到窗口与绘制到单独图像使用不同的顶点入口，辅助图层使用 RGBA8，窗口可能是 BGRA8。后台任务现按目标格式与实际绘制方向预热。修正后的两轮窗口里，这两帧都没有同步创建。第 6.5 和 6.7 秒附近仍各有一次小于 1 ms 的创建。

Apple M1 Max 上用相同的中文界面、素材和种子，抽取没有其他编译或测试进程干扰的旧版、最终版、最终版、旧版四轮正式游戏窗口。另有一次中间版本的窗口验证单列。使用系统 Metal 呈现时间，所有统计区间均匹配到了实际呈现回执。窗口表面 3456 × 2168，3D 光栅 3840 × 2160，保留 4× MSAA。

| 区间 | 旧版 → 最终版 FPS | 旧版 → 最终版最长间隔（ms） | 超出 11.11 ms 的间隔 |
| --- | ---: | ---: | ---: |
| 第 10–13 秒 | 118.50 → 120.00 | 16.67 → 8.344 | 9/711 → 0/718 |
| 第 2–13 秒 | 119.50 → 120.00 | 16.67 → 8.344 | 11/2626 → 0/2636 |

两个区间重叠。最终版两轮有 60 帧记录到 33 盏灯，对应显示间隔均不超过 8.335 ms。第 2–13 秒的最长录制时间分别为 10.51 和 10.26 ms。另一次有并发编译的早期诊断中，录制经过 73.64 ms，当前线程实际运行 4.53 ms。这个样本只说明墙钟与线程时间可能差距很大，不能用于确定旧版那一次停顿的原因。

最终版另外测量两轮全尺寸 3840 × 2160 离屏队列，技能段平均 116.89 FPS，0/190 个间隔超预算，后段平均 119.50 FPS，5/718 个间隔超预算。最终版的独立复测不与前四轮合并。普通和 MLIR 路径又核对了 216 对同相位画面，覆盖首次绘制和第 33 盏灯出现的时段。连同预热修正前的 195 对，总计 411 对逐字节一致。多个路径会重复同一时间点。

短时窗口结果不代表物理 4K 屏幕上的长期稳定性，也不包含首次冷启动。对照期间示例有其他本地化调整，测量固定在本轮开始时的同一份 Ironwood 源码。

### 四席位多人战斗与持续性能测试

`--battle-size` 指定每个阵营的作战单位目标数，取值为 8 到 96。正式游戏窗口显示西方指挥官视角。一个本机服务器与四个独立的 TCP 客户端复用正常房间的指令、战斗、校验和回滚逻辑。四个席位由脚本发出指令，三个后台客户端没有单独的渲染窗口。端口由系统在 IPv4 回环地址上分配，正常房间不启用测试规则。

战斗单位配额不包括工人、资源、建筑和野怪。两军在中路交战，每十个模拟步检查一次阵亡补给。增援会检查地形与现有单位的碰撞范围，受可用位置约束，实际兵力会变化。测试使用已有的技能、攻击、导航、动画和战争迷雾。自动补兵只用于持续制造渲染负载，不能据此衡量正常对局的经济平衡。

```sh
bazel build //examples/ironwood:play
bin="$(bazel info bazel-bin)/examples/ironwood"
out="$(mktemp -d)"
XRACK_FRAME_STREAM=1 XRACK_FRAME_PROFILE_DIR="$out" \
  "$bin/play" --window-bench 120 --battle-size 32 --4k --quality native \
  --queue-depth 2 >"$out/play.log" 2>&1
python3 -B tools/profiling/ironwood_session.py "$out" --target-fps 90 >"$out/summary.json"
```

多人测量时，`--window-bench` 使用第一次游戏回调起算的墙钟秒数。保持游戏窗口在前台可见，结束后再读取文件。工具会检查日志尾标、丢失事件、未匹配的呈现回执和重复时间。查看 `full` 获取全程结果，`selected` 默认从第 3 秒开始，`minutes` 和 `seconds` 给出局部分布。窗口初始化和切入全屏期间可能出现不同表面尺寸。显示时钟与主机提交时钟分开统计，不能直接相减。没有有效 Metal 呈现时间时，FPS 为空。

每秒一条 `match` 记录，依次包括运行毫秒数、主客户端模拟步、在线掩码、另外三个客户端的模拟步、累计校正次数、两边作战单位数、场景投影行数、在途投射物数、伤害文字数、累计增援数、四席位各自的已应用指令数和当前房间摘要。投影行可能包含静态物件。不同客户端的网络送达进度允许短暂不同。该模式能验证同机跨套接字战斗与显示负载，跨机器延迟、丢包、异构设备和多个 GPU 客户端仍需单独测量。

#### 两分钟对照与固定步回放

日常回归每轮运行 120 秒，记录全程结果。对两轮都使用系统采样器的测试，再用 `--warmup 20 --seconds 98` 比较相同的稳定区间。启动阶段、采样期间的停顿和退出阶段仍保留在 `full` 内。

```sh
bazel build //examples/ironwood:frame_bench
bin="$(bazel info bazel-bin)/examples/ironwood"
"$bin/frame_bench" --window-replay --uhd --battle-size 32 --quality native \
  --surface 3840x2160@2 --skip 90 --warmup 8 --frames 24 --samples-per-tick 6 \
  --queue-depth 2 --retire-trace
```

固定步回放与房间共用兵力、增援、指令生成和战斗模拟。回放按固定的模拟步交付指令，去掉网络抖动，便于逐帧比较画面。它不能用来测量真实网络延迟或窗口帧率。需要逐像素检查时使用 `--capture` 并去掉 `--retire-trace`，两次回放的种子、预热和插值采样数保持一致。

[角色打包工具](pack_characters.py)在构建时合并五个指定角色的相邻、不透明、同材质、同蒙皮叶节点，保留原始模型。武器、没有共用蒙皮的装备、独立动画目标不合并。合并后的绘制部件不再有原来的独立网格编号，依赖逐部件拾取的其他资产不能直接套用。原文件和派生文件的哈希见 [SOURCES.json](assets/SOURCES.json)。`bazel run //examples/ironwood:prepare_assets` 可为编辑器准备对应资源。

#### 两分钟窗口结果

在 Apple M1 Max 上用 Metal 和正式窗口测试每方 32 个作战单位的四席位战斗。场景保持 3840 × 2160、4× MSAA、PCF16 阴影、AO 和动画插值，内屏全屏表面为 3456 × 2168。关闭动态分辨率，未启用可选的 MLIR 渲染路径。每轮在启动约 14 秒后用系统 `sample` 采集 4 秒调用栈。除全程 FPS 外，下表均统计第 20–118 秒。

| 版本 | 全程 FPS | 区间 FPS | 呈现间隔 P99 | 超出 11.11 ms | 准备与录制提交中位数 | 3D 绘制中位数 |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| 基线 | 77.48 | 81.98 | 20.83 ms | 55.43% | 11.181 ms | 574 |
| 复用相同姿态、合并角色网格 | 85.90 | 88.45 | 16.67 ms | 39.20% | 9.919 ms | 319 |
| 再优化普通 Model3D 属性读取，复测 | 87.50 | 90.21 | 16.67 ms | 34.25% | 9.166 ms | 309 |

最后一个版本首次运行时曾失去前台，完整 120 秒为 83.16 FPS，主区间缺少 423 个显示回执。表中使用同一程序重新运行的完整结果。基线与复测全程分别有 38 和 39 个提交未匹配到显示时间，主区间均无缺失，四席位复测结束时均在第 2,337 步且无需同步修正。

基线与复测主区间的光源中位数均为 42，同步创建管线次数均为零。准备和录制提交合计耗时超过 11.11 ms 的帧从 52.27% 降至 7.28%。触发队列等待的帧从 7.51% 增至 55.52%，等待 P95 从 1.41 ms 增至 2.64 ms，包含 GPU 完成通知和宿主重新调度时间。呈现间隔仍有超过三分之一超出预算，尚未达到稳定 90 FPS。

固定步离屏测试对三个版本依次进行正序和倒序测量，使用上面的回放命令并把表面改为 `3456x2168@2`。在共同启用精确姿态复用的条件下，原模型、网格合并、再加入普通模型快速路径的平均吞吐分别为 74.85、84.85、85.65 FPS。对原模型与最终版本在普通回放和 32 对 32 战斗中核对 64 对 RGBA8 画面，逐字节一致。该对照未单独隔离姿态复用的像素影响。

#### 四席位五分钟采样

Apple M1 Max，Metal，当前内屏全屏表面 3456 × 2168，3D 使用 3840 × 2160 和 4× MSAA，未启用动态分辨率或重建。每方目标 32 人，实际平均 31.45 和 31.47 人。连续运行 300.034 秒，共 5,802 个经房间校验的模拟步，四个客户端最终步数一致，未触发同步修正。应用 902 条席位指令，补充 1,085 名阵亡单位。

| 区间 | 呈现 FPS | P99 间隔 | 超出 11.11 ms | 提交 / 有显示回执 |
| --- | ---: | ---: | ---: | ---: |
| 全程 | 77.24 | 25.00 ms | 65.21% | 23,246 / 23,170 |
| 第 120–300 秒 | 79.54 | 20.83 ms | 64.42% | 14,317 / 14,317 |

日志队列没有丢失事件。前段有并行构建与未匹配的显示回执，保留了这部分数据。后 180 秒的进程采样没有观察到并行构建，这段中界面准备与命令录制的合计中位数为 11.55 ms，已超过 90 FPS 预算。上述结果仅覆盖单 GPU、同机 TCP 对战，物理 4K 面板仍待验证。

### 查看 ECS 系统耗时

在本地单人对局中按 **F7** 打开系统分析，再按一次 F7 或 Esc 关闭。联网、录制和回放模式关闭此入口。

面板显示阶段、调度波次、直接前置系统、匹配行数、延迟命令数和耗时。横条以本次采样中最慢的系统为基准。计时只覆盖已注册到 ECS 的系统，渲染、AI、网络和调度器外的移动结算另计。暂停时保持上次结果。

### 开局操作

1. 开局已选中守望者。按 **K** 进入技能页，再按 **Q** 学习星落。回到主指令卡后按 **Q**，在目标位置左键施放。每个英雄初始有一个技能点。
2. 按 **2** 选工匠，右键主堡西侧赤金矿。交付一趟后，按 **B → B** 选择兵营，在主堡东南的空地左键落地。施工需要 5 秒，其他工匠可以右键工地协建。
3. 左键选中完工的兵营。按 **Y → L** 研究符文学。6 秒后按 **Esc** 返回兵营主卡，按 **L** 招募霜语者。可以在训练期间右键指定集结点。
4. 按 **F2** 选中霜语者，按 **K → W** 学习星幕，再按 **W** 保护附近部队。按 **1** 选择全军，**Tab** 切换分组，或点击下方兵种头像。选择英雄分组后可以单独施法，移动时仍然整队行动。
5. 按 **C** 找到低级营地，按 **A** 后点击营火。东堡派出已训练的部队，依据实际兵力、经济和侦察情况决定出征。注意留兵守家。

## 巡卫、空地配合与野外补给

- 选中英雄按 **T** 花 45 法力召唤一只巡卫。持续时间为 12 秒加每级 2 秒，冷却 45 秒。它会加入当前选择，按 Tab 切换分组后可用 Q，实际占用的分组顺序以头像为准。召唤物不占人口，不提供击杀奖励。主动技能页仍可用 K → E 学习被动。
- 要塞阶段，兵营 **T** 消耗 85 金、40 木，7 秒训练一只常驻巡卫，使用一个人口。它能越过树木与河道，有自己的空中碰撞范围，不能夺取据点或阻止地面占领。弓手、术师、医师、霜语者、巡林使、哨塔、祭坛和巡卫可以对空。地面近战不能跟随集火空中目标。
- 青藤翼的 Q 给予周围 3.6 格友军 40 护盾，持续 6 秒。疾风翼的 Q 提速 35%，持续 6 秒。赤焰翼的 Q 加快攻击，持续 4.5 秒，自己对建筑额外造成 12 点基础伤害。三者冷却均为 20 秒。
- 每升 3 级，守望者增加 1 点护甲，霜语者每秒额外回复 1 法力，巡林使额外获得 1 格基础视野。霜语者冰缓目标后，破阵者命中可消耗冰缓，增加 18 点伤害并眩晕半秒。同时携带雾纱坠和清泉铃可触发共鸣，护盾提升到 95，群疗提升到 50。
- 占领商队后英雄在 3.5 格内按 V 可以交易和雇佣。铁木盟、逐风庭、熔火誓分别可雇佣医师、弓手、骑士，每次 95 金，按阵营共用 30 秒补货时间。主堡按 J 可以花 90 金让第一位等待复苏的英雄在己方月辉泉立即回归，泉边 3.6 格内不能有敌军或野怪。
- 普攻从转身、前摇进入命中或弹道，前摇期间可用移动指令打断，出手后可以立即移动。骑士与巡卫前摇 3 步，铁卫、守望者、弓手和巡林使 4 步，破阵者 7 步，其余 5 步。每步 50 毫秒。长距离行军优先让近战靠前，过桥队列在拥堵时会缩短步幅。

## 阵营与主堡

在大厅点己方或对方阵营按钮循环切换。对局内双方都沿用相同的建造、招募、视野和支付规则，阵营加成对双方都生效。

| 阵营 | 指令行名称 | 特性 |
| --- | --- | --- |
| 铁木盟 | `grove` | 铁卫减伤 2，二级起建筑额外减伤 2。工匠每次交木多得 3 木。 |
| 逐风庭 | `gale` | 远程移动单位的速度提高 12%，英雄自然回蓝间隔缩短一个模拟步。 |
| 熔火誓 | `ember` | 铁卫、破阵者和熔火骑士攻击 +4。破阵者训练时间由 7 秒缩至 5 秒。 |

按 Home 选主堡，用 U 从据城升到要塞，再升到王城。要塞需要 95 金、55 木和 16 秒，王城需要 155 金、90 木和 24 秒。每次升级增加 3 人口上限和 2 点建筑护甲。升级时仍可训练工匠，再按 U 取消并退款。训练队列最多五个位置。

### 祭坛与英雄

1. 开局分配工匠采集金矿和树木。建祭坛、升要塞和招募第三名英雄合计需要 305 金、155 木。开局的 145 木不够，请至少交付一次木材。
2. 选工匠按 **B → L**，在空地建造星火祭坛。祭坛竣工后自动攻击附近敌军，攻击力 17，射程 4.5 格。敌方可右键集火祭坛，工匠可维修。只要还有一座己方祭坛存活，英雄复苏倒计时就以双倍速度推进。
3. 要塞竣工后选祭坛按 **R** 招募巡林使。按 **F3** 选中，连按定位。Q 藤缚使范围内敌人定身 2 秒，W 顺风使附近友军加速 30%，R 复苏林净化并治疗 110 生命。

英雄承受普通攻击时，在原护甲之后减伤 35%。刚受击后的 0.4 秒内，再次受到普通攻击还会减伤 35%，两次减免相乘。生命降至四分之一时触发护命，提供约四分之一最大生命的护盾并加速 35%，持续 3 秒，冷却 45 秒。护盾不足以抵消的伤害仍会扣血。受伤后脱战 5 秒，每秒恢复 5 点生命。

碰撞按水平面上的圆形占地计算。移动检查整条路径上的接触，近战距离考虑双方半径。若训练出口不足以容纳单位，保留队列并在空位出现后出兵。单人模式按 I 显示占地，选中后用 [ 和 ] 调整半径，0 恢复。联机禁用调试修改。

### 新装备与兵种

- 选英雄按 V，在交易范围内购买雾纱坠（90 金）或清泉铃（105 金）。雾纱坠提供 75 点护盾，持续 7 秒，冷却 30 秒。清泉铃治疗周围 3.5 格内友军 38 生命并解除控制，冷却 24 秒。左键或 Alt 加格号发动，使用后保留，同一英雄的同类装备共享冷却。
- 要塞阶段在兵营按 D 招募逐风弓手，射程 4.4 格，Q 齐射在 6 秒内缩短攻击间隔。王城阶段按 R 招募熔火骑士，Q 疾驰在 5 秒内加速 40%。

### 战役任务

在「Studio → Missions」添加最多六个依次执行的阶段。选中阶段后可更换目标、调整数量、金币奖励或删除。交金和清营从阶段开始重新计数，集结按当前存活部队人数计算，主堡升级看当前等级，驻守要求连续拥有至少一个据点。双方独立推进，率先完成全部阶段或先摧毁对方主堡获胜。阶段奖励各发一次。清空列表即可恢复普通遭遇战。

### 双人对战

双人使用按固定步同步输入的直接 TCP 连接，和只读观战分开。以下命令适合在同一台机器的两个终端测试。主机在另一方接入后打开窗口，两端分别控制西堡和东堡。

```sh
bazel run //examples/ironwood:play -- --duel-host 127.0.0.1:43171 --house gale --map forest
bazel run //examples/ironwood:play -- --join 127.0.0.1:43171 --house ember
```

在可信局域网中，两端将 127.0.0.1 换成主机的局域网 IP。主机可用 `--map-file` 提供自定义地图，客机自动接收。双方各自用 `--house` 选择阵营。单人用 `--opponent` 直接指定电脑阵营。

联机要求相同版本，停用电脑、暂停、重开和录像。每步最多 48 条输入，连接超时或检测到状态摘要不一致会停止推进。没有账号认证、加密、中途加入或重连，只在可信网络中使用。双方都模拟完整世界，适合好友对局，不能防止修改客户端查看隐藏状态。


### 局域网协同指挥和观战

同盟房间中两军各有一位主将和一位副将。同一方共享单位、生产、资源和战场视野。镜头、选区、编队和指令页独立。每侧至少一个席位在线即可开战。先运行第一行，再按需要启动后面的客户端。本机测试可直接使用回环地址，局域网对战改用主机的实际局域网地址。

```sh
bazel run //examples/ironwood:play -- --room-host 127.0.0.1:43172 --map forest --house grove --opponent ember
bazel run //examples/ironwood:play -- --room-join 127.0.0.1:43172 --seat east
bazel run //examples/ironwood:play -- --room-join 127.0.0.1:43172 --seat west-support
bazel run //examples/ironwood:play -- --room-join 127.0.0.1:43172 --seat east-support
bazel run //examples/ironwood:play -- --room-join 127.0.0.1:43172 --seat watch
```

同盟房间使用 `IR02` 协议。主机为每批输入分配生效帧，重复发送仍返回原确认帧。客户端用临时副本预览本地指令，主机帧生效后撤掉预览。预览期间不修改正式对局的资源、队列和摘要。新主机兼容 `IR01` 客户端，新客户端连接旧主机时关闭输入预览。

每隔 32 个模拟步，客户端会保存一份独立的内存检查点。摘要不一致时，客户端从检查点重演已确认的指令并逐步校验。恢复成功后显示纠偏次数。若重演仍无法匹配，房间将停止，以免继续运行错误状态。该机制只修复能由本地重演恢复的偏差。

观众可中途进入，按 F6 在四个席位之间切换，不能下达指令。短暂断线后，保留进程的客户端会自动重连，按序补齐缺失的命令并校验状态摘要。重试窗口约 24 秒，席位预留 30 秒。主机关闭即结束房间。房间使用两张内置地图，暂不支持自定义地图、录像或主机迁移。最多同时连接 12 个客户端，历史命令上限 64 MiB。仅用于可信网络，不提供账号认证、加密和防作弊。原有双人模式仍使用独立协议。

## 部队微操和基地生产

- 双击战场上的友军，或按住 Ctrl / Command 点选，选中同屏同类单位。再按住 Shift 可以把同类单位加入当前选择。多选后底栏按个体显示血条，每页 12 人，超过一页时点页码轮换。点击单兵头像只选这一人，Shift 点击移出，Ctrl / Command 点击保留当前选择中的同类，Alt 点击只定位。需要让残血铁卫撤退时，点击他的头像后右键后方空地，其他人继续原来的指令。
- 点击视野内的敌军、野怪、树木或矿场查看生命、基础攻击或资源余量。失去视野就结束查看。受袭时小地图亮起红圈，点击警报或按 F5 跳到事发地点。警报保留 8 秒，英雄或主堡生命不足三分之一时优先显示。定位不改变选兵和已有指令。
- Home 选中主堡后，右键矿场或林木，再按 W。新工匠从出口出来就会采集。砍完树后自动寻找 5 格内已探索的下一棵树，手动排队的命令优先。矿场枯竭后不自动跨矿。主堡、兵营和祭坛都可右键友军，让新兵跟随。右键空地恢复定点集结。
- 在生产建筑的五格队列里，金框标出正在训练的单位。悬停查看时间和费用，点击任意一格退款并释放人口。取消等待中的单位会保留当前训练进度。按 X 仍可撤销队尾，研究页的 X 撤回研究。

## 边境规则与操作

在「Studio → Skills」修改三名英雄的 Q、W、R。每次调整 5 点法力或 1 秒冷却。法力范围 0–100，冷却范围 1–120 秒。带星号的技能使用地图覆盖值，点击还原可恢复默认。玩家与电脑读取同一份技能配置。

- **编队**　Ctrl 或 Command 加 0–9 保存，Shift 加数字向该队追加当前选择，按数字召回，快速连按定位。未设置 1、2 队时分别选择全军和工匠。左下角两个按钮始终选择全军和工匠。调试时 0 优先恢复碰撞半径。
- **经济**　按 F8 或点击左上角空闲工匠逐个定位。选中工匠后右键受损的己方建筑，每 0.5 秒支付 1 木，最多恢复 8 点生命。木材耗尽时停止。采金收入按在场存活单位计算，训练队列和等待复苏者不计维护费。11 人及以下全额，12–17 人保留 80%，18 人起保留 60%。只影响工匠交金。
- **战令**　F4 显示本方任务。交付四次金矿奖励 30 金，击败两个营地的最后一名守卫奖励 35 木，持续拥有至少一个据点 10 秒奖励 45 金。双方独立计数，各项只结算一次。
- **背包**　Alt 加 1–6 使用物品。商店新增踏风鼓（45 金）和归城行印（70 金）。踏风鼓使附近 4 格内的友军加速 30%，持续 7 秒。归城需要原地引导 2 秒，最多带走身边 2.8 格内的 5 名友军。移动或眩晕会中断，成功后才消耗行印。

### 兵种战技

选中混编部队后，按 Tab 或点击兵种头像切换当前分组。Q 只对该组可行动的单位生效。

| 兵种 | Q 指令 | 规则 |
|---|---|---|
| 铁卫 | 列盾 | 5 秒内普攻减伤 40%，移动速度降低 28%，冷却 15 秒 |
| 星术师 | 净化 | 解除自身周围 3.2 格内友军的减速与眩晕，冷却 14 秒 |
| 破阵者 | 震地 | 6 秒内攻击建筑增加 18 点基础伤害，冷却 18 秒 |
| 林歌医师 | 启疗或停疗 | 默认自动治疗。每 3 秒为 3.6 格内生命比例最低的受伤友军恢复最多 18 点，要求视线畅通 |

建筑受到非破阵者普通攻击时，先减少 20% 伤害，再结算防御。两方破阵者都保留针对建筑的克制。电脑采用守家、侦察和分波出击的优先顺序，开局要先支付费用、实际完成建造与训练，才会有可派出的新兵。


## 英雄与指令卡

选中对象决定右下角四列三行的指令。图标、键帽、悬停说明和键盘共用一份指令表。选中英雄时只显示部队与英雄指令，工匠的建造目录、兵营生产和研究各有独立页面。灰色指令可查看未满足的条件。

| 操作 | 守望者 · F1 | 霜语者 · F2 |
| --- | --- | --- |
| Q，点地面 | 星落，范围伤害与短暂眩晕，30 法力 | 霜环，范围伤害与 4 秒减速，35 法力 |
| W，立即生效 | 春潮，恢复附近友军生命，40 法力 | 星幕，为附近友军提供 6 秒护盾，35 法力 |
| E，被动 | 铁腕，每级普攻 +4 | 铁腕，每级普攻 +4 |
| R，3 级可学 | 战吼，附近友军 10 秒内普攻 +12 | 极夜，附近可见敌军受 85 点伤害并冻结 3 秒 |

每名在击败地点 7 格内的存活英雄独立获得经验。每 90 经验升一级，新对局最高 10 级。每升一级获得 1 点技能点。按 K 再按对应键学习，普通技能的第二级和终极技能需英雄达到 3 级，普通技能第三级需英雄达到 5 级。守望者和霜语者的终极技能需 60 法力，冷却 45 秒。巡林使的终极技能需 70 法力，冷却 40 秒。三名英雄的法力、冷却、背包、等级、技能和 20 秒复苏计时分别保存。阵亡期间保留人口。按一次 F1 或 F2 选中对应英雄，再按一次定位。

## 探索暮岭

开场已选中守望者。按 **N** 或点右上角探索进度，定位一个未控制的据点。右键小地图西北的 **?** 就能派他出发。小地图可以先看地形，移动镜头不会驱散迷雾。发现据点后，靠近中心 2.2 格以内，连续驻留 2 秒即可控制。周围 3.6 格内有敌军时进度会重置。两岸共有八个据点，电脑和玩家都能占领、反夺。商队奖励每处只发放一次。

| 据点 | 收益 |
| --- | --- |
| 西北的北岭烽台 | 永久照亮北桥一带，部队可以离开 |
| 西南的月辉泉 | 3.5 格内友军每秒回复 12 生命，守望者额外回复 8 法力 |
| 东北的矿场前哨 | 指派工匠采集附近金矿，交货时会在前哨和主堡中选择较近的一处 |
| 东南的失落商队 | 一次获得 120 赤金和 80 木材 |

河道只能从三座桥通过。直接右键对岸会自动找桥，也可以按住 Shift 依次指定桥头和终点。已探索的地形、资源和据点会保留在地图上，敌军离开视野后隐藏。

## 登高与清剿营地

按 **C** 或单击右上角的营地计数，镜头会按难度轮看未清剿营地。小地图上绿、橙、红三个颜色分别表示一至三级。开局选中守望者，按 **C** 找到松烟坡，再按 **A** 左键点营火。战斗结束后按 **G**，守望者就会走到最近的已发现宝箱旁拾取物品。先去南风岗或月辉泉补给，再决定何时挑战岩王。

八处高地都可以沿坡面登上去。爬坡会减速，过陡的地面不能建造。高地延伸视野，树冠与山脊遮挡视线。守望者或其他侦察单位靠近坡顶才能看清高处的敌人。哨塔和已控制的烽台可以越过部分树冠。砍掉树木后，穿过林地的视线随之改变。星落和霜环需要施法者亲自看清目标区域。

野怪会攻击进入警戒范围的双方单位。引开野怪超过营地的追击范围，它们会返回出生地并恢复生命。击败最后一只野怪后，营地只结算一次。每次开局的掉落结果由主机种子决定，观战端沿用同一个种子。

| 营地 | 驻守 | 随机装备池 |
| --- | --- | --- |
| 一级 · 松烟坡、白杉坡 | 两只碎岩灵 | 月牙坠、岩纹甲、鹰眼石、踏风靴 |
| 二级 · 南风岗、北风岗、残星顶、月岩台 | 岩卫与两只碎岩灵 | 青藤心、岩纹甲、月牙坠、烬火印 |
| 三级 · 鸦巢岭、赤石峰 | 岩王、岩卫与两只碎岩灵 | 烬火印、青藤心 |

营地按中心旋转配对，同局同一对的掉落内容相同，先后顺序不改变结果。夜间未进入战斗的野怪缩小警戒范围。二级岩卫可治疗附近受伤的同营守卫。三级岩王重踏前会在地面预警 1.2 秒，离开红圈可以躲避。击败首领或打断可取消蓄力。

每处营地必掉一件装备。一、二级有 35% 的机会附带药剂，三级必掉一瓶。宝箱标签可以直接点击，选中守望者后也可以右键宝箱。守望者必须到达物品附近才能拾取。背包满时物品留在原地。离开后，小地图的金色方框会标出已发现的宝箱，可以再按 G 回去取。

### 英雄背包

底栏的六格背包跟随当前英雄分组，随复苏保留。悬停查看说明，左键用药，右键放下物品。装备放入背包后生效，同类效果可叠加。

用左键拖到另一格交换位置。拖到左上角另一位英雄的头像可交接物品。两人必须在场且能直接通行，相距不超过 2.8 格，接收方需要空位。眩晕、归城引导或出售模式会阻止交接。冷却中的主动装备可以换位，暂时无法放下或交接。

| 物品 | 效果 |
| --- | --- |
| 月牙坠 / 岩纹甲 | 普攻 +6 / 每次普通攻击受到的伤害减少 3，至少扣 1 生命 |
| 鹰眼石 / 踏风靴 | 视野 +2 格 / 移速 +15% |
| 青藤心 / 烬火印 | 每秒恢复 6 生命 / 普攻 +10 且 Q 技能伤害 +20 |
| 赤露 / 蓝露 | 使用后恢复 100 生命 / 60 法力，相应数值已满时保留药剂 |

## 出征与补给

- **先夺视野**。英雄可以向友军发现的高地目标靠近。真正出手时仍需自身视线通畅。失去团队视野后只会前往最后看见的位置。
- **切断补给**。东堡与玩家一样由工匠实际运回金木，建兵营、扩人口、排队训练。袭扰矿区、拆毁兵营可以切断生产，野怪和战斗赏金也能带来收入。
- **昼夜轮换**。每 180 秒循环一次。第 60 秒开始入夜，第 80 秒进入黑夜，第 130 秒开始天亮，第 150 秒恢复白昼。深夜移动单位基础视野缩小 27%，主堡、哨塔和北岭烽台仍能照明，野怪主动警戒范围也会缩小。
- **军需交易**。选中英雄按 V。主堡 5 格内或已控制的矿场前哨 3.5 格内可以交易。月牙坠和鹰眼石加 30 金可合成烬火印。点“出售物品”后左键点背包格出售，Esc 取消。
- **排队行军**。选中队伍时，战场上的连点提示领队当前行进方向，数字表示排队目标的顺序。排队指令之间的连线仅显示意图，部队会在执行时按实际地形重新规划。建造和星落模式下，红框会提示当前落点不可用的原因。

## 指令和资源

工匠、铁卫、星术师与霜语者训练耗时 4 秒，弓手 5 秒，医师 6 秒，破阵者和骑士 7 秒，巡林使 9 秒，入队时预占人口。选中生产建筑按 X 取消最后一项训练，返还费用。下表的费用按赤金和木材排列。

| 选中对象 | 按键 | 指令 | 赤金 | 木材 |
| --- | --- | --- | ---: | ---: |
| 主堡 | W | 工匠 | 25 | 0 |
| 工匠 | B → B | 兵营 | 35 | 60 |
| 工匠 | B → F | 民居，提升人口上限 5，最多 30 | 10 | 35 |
| 工匠 | B → T | 哨塔 | 25 | 45 |
| 工匠 | B → L | 星火祭坛 | 70 | 45 |
| 祭坛 | R | 巡林使，需要塞 | 140 | 55 |
| 兵营 | D | 逐风弓手，需要塞 | 50 | 15 |
| 兵营 | R | 熔火骑士，需王城 | 85 | 35 |
| 兵营 | Q | 铁卫 | 40 | 10 |
| 兵营 | W | 星术师 | 60 | 20 |
| 兵营 | E | 林歌医师，需符文学 | 65 | 25 |
| 兵营 | J | 破阵者，需重构 | 75 | 30 |
| 兵营 | L | 霜语者，需符文学，全军限一名 | 120 | 40 |

选中兵营按 **Y** 打开研究页，一次只能研究一项。所有兵营被毁时研究暂停，重建后继续。研究页按 **X** 取消并退款。

| 研究键 | 科技 | 前置 | 效果 | 赤金 / 木材 |
| --- | --- | --- | --- | --- |
| U | 锻造 | 兵营 | 部队普攻 +4，最多三级 | 65 / 35 |
| A | 列阵 | 锻造一级 | 铁卫、破阵者和哨塔减伤 2 | 55 / 35 |
| J | 重构 | 列阵 | 解锁破阵者 | 90 / 50 |
| L | 符文学 | 兵营 | 解锁霜语者 | 50 / 25 |
| W | 灵泉 | 符文学 | 加快三名英雄的自然回蓝 | 80 / 45 |

步兵克制术师，术师克制重装，重装克制步兵。普通攻击顺向造成 125% 伤害，逆向 80%，重装攻击建筑为 150%，伤害取整后再结算防御。英雄和野怪不参与三类兵种之间的克制。东堡研究重构之后也可以训练灰烬巨像。

| 操作 | 效果 |
| --- | --- |
| 左键点选或框选 | 选择友方建筑或部队，按住 Shift 增减选择 |
| 右键 | 移动、跟随未选中的友军、集火、采集、协建或设置集结点 |
| Shift + 右键 | 每个单位可追加 16 条指令，退格撤回最后一条 |
| M / S / H / A / P | 移动 / 停止并清空队列 / 在射程内坚守 / 进攻 / 往返巡逻 |
| 1 / 2 / Home | 全军 / 工匠 / 定位并选中主堡 |
| Ctrl 或 Command + 0 至 9 | 保存编队，单按数字召回，连按两次定位队伍 |
| Shift + 数字 | 追加到指定编队，忽略重复成员 |
| 双击 / Ctrl 或 Command + 左键 | 选择同屏同类友军 |
| F5 / F8 | 定位受袭位置 / 轮换空闲工匠 |
| C / N | 轮看营地 / 未控制据点 |
| G | 英雄拾取最近的已发现宝箱，工匠指定采集点或工地 |
| F | 选中主堡或兵营后设置集结点 |
| 小地图左键点按或拖动 / 右键 | 移动镜头 / 向目标位置下令 |
| 滚轮或触控板纵向滚动 / Z | 围绕指针缩放 / 切换三档视野 |
| 中键拖动、方向键、指针贴近战场边缘 | 平移镜头 |
| I | 显示碰撞范围，用 [ 和 ] 调整所选半径，0 恢复 |
| Esc / 空格 / O | 取消操作或返回主卡 / 暂停或继续 / 音效开关 |
| 右上角“对局” | 暂停并选择对手或地图 |

## Editing and playing maps

Use [XRack Studio](#author-a-melee-match-in-xrack-studio) for authoring. The
player loads a validated Tiled map directly. Use the same file in the
headless simulator for reproducible tests.

```sh
bazel run --config=fast-ui //examples/ironwood:studio -- --map-file "$HOME/forest.tmj"
bazel run --config=fast-ui //examples/ironwood:play -- --map-file "$HOME/forest.tmj"
bazel run --config=fast-ui //examples/ironwood:simulate -- --map-file "$HOME/forest.tmj" --ticks 0
```

## 录像、回放和续玩

```sh
bazel run //examples/ironwood:play -- --seed 614 --record "$HOME/ironwood-614.iw"
bazel run //examples/ironwood:play -- --replay "$HOME/ironwood-614.iw"
bazel run //examples/ironwood:play -- --resume "$HOME/ironwood-614.iw"
```

录制只创建新文件，指定的文件已存在时会报错。回放按 20 Hz 重放种子和指令，暂停期间没有模拟步，停留时间会被跳过。续玩从开局顺序执行到末尾再交给玩家，长局的载入时间会增加。续玩不会继续写入原文件。新录像使用 IW13 规则头，随后使用 IW07、IW08 或 IW09 区分内置地图、点布局和扩展场景。IW07–IW12 录像与续玩按各自版本保留集结、采集、寻路和战斗规则。两种自定义模式都在开局指令前写入经校验的地图，回放、续玩和观战不依赖原始地图文件。旧版 IW06 的按键语义和对局规则不同，加载时会拒绝旧文件。

## 本机观战

在同一台电脑的两个终端分别运行下面的命令。主机会等待一个观战端接入再开局。

```sh
bazel run //examples/ironwood:play -- --host 43170
bazel run //examples/ironwood:play -- --watch 43170
```

本机 TCP 支持 IW07、IW08 和 IW09。可在主机命令上追加 `--map-file "$HOME/forest.tmj"`，观战端自动收到自定义布局。观战端只读，两端需使用同一版本。主机在观战端断开后继续运行。目前不支持中途加入、重连和联网对战。

## 无界面模拟

只改战斗、寻路、电脑或掉落时，可以直接运行同一套 Rust 模拟。这两个目标跳过界面生成、模型编译和窗口初始化。

```sh
bazel test //examples/ironwood:simulation_test
bazel run //examples/ironwood:simulate -- --seed 514 --ticks 1200
bazel run //examples/ironwood:simulate -- --map ford --export-map "$HOME/valley.tmj"
bazel run //examples/ironwood:simulate -- --map-file "$HOME/valley.tmj" --ticks 0
bazel run //examples/ironwood:simulate -- --map-file "$HOME/valley.tmj" --bot hard --ticks 2400
bazel run //examples/ironwood:simulate -- --replay /绝对路径/match.iw
```

`--replay` 默认停在录像末尾，追加 `--ticks 100` 可以再推进 5 秒。暂停、设置对局和比赛结束时，模拟停止推进。

[自研 ECS](../../docs/ecs.md) 分开存储单位、位置、状态、寻路和动画。所有单位都带位置，只有可移动单位才有路径和动画。行动按生成顺序执行，后行动的单位能看到前面单位的新位置。场景只投影可见单位，迷雾遮住的敌人继续参与模拟。

`--export-map` 仅新建文件。`--ticks 0` 校验文件并完成初始布局。地图校验失败会输出错误并返回非零状态。

### 用开局脚本检查节奏

```sh
bazel run //examples/ironwood:simulate -- --seed 42 --map ford --bot easy --opening march --ticks 620 --record "$HOME/company.iw"
bazel run //examples/ironwood:play -- --resume "$HOME/company.iw"
```

`idle` 不下达玩家指令。`garrison` 和 `march` 都在第 0、175、350 步分配工匠、建造和采集，从第 360 步开始训练。第 1080 步选择守家或进攻。这些脚本针对内置地图，全部指令经过正常输入分发。输出中的首次出征、到家、伤害均以 20 Hz 的模拟步表示，0 表示尚未发生。仅用于固定条件下的对照。

双端自动验证会用两个进程操作不同阵营，训练工匠、升级、采矿、行军并比较每步摘要。两端使用相同的步数。

```sh
bazel run //examples/ironwood:simulate -- --duel-host 127.0.0.1:43171 --house gale --ticks 520
bazel run //examples/ironwood:simulate -- --join 127.0.0.1:43171 --house ember --ticks 520
```

## Implementation and tests

- [maps.rs](maps.rs) converts Tiled points to mirrored gameplay objects. [viewport/authoring.rs](viewport/authoring.rs) translates Studio input into map edits. [atlas.rs](atlas.rs) builds the terrain and unit meshes.

- [ironwood.xr](ironwood.xr) contains the camera, illustrated selection portraits, tactical map, HUD and input surface. [lib.rs](lib.rs) projects the simulation into those views and streams scenery cells.
- [battle.rs](battle.rs) resolves the economy, projectiles, spells, raids and victory conditions at 20 Hz. [orders.rs](orders.rs) handles targeting, formation spacing and control groups.
- [frontier.rs](frontier.rs) defines the 60 × 36 terrain, playable limits, three river crossings and eight capturable sites. The camera uses a 15:8 elevation ratio and a default zoom of 0.86. The tactical map covers the full terrain and its frame excludes the top and bottom HUD.
- [terrain.rs](terrain.rs) defines the eight hills. Keep the terrain meshes and the inverse camera projection aligned when changing hill profiles. [wilds.rs](wilds.rs) controls camp pursuit, loot rolls and the persistent hero inventory.
- [director.rs](director.rs) manages red-side income and scout reports. [quartermaster.rs](quartermaster.rs) resolves hero trades. [heroes.rs](heroes.rs) stores per-hero progression. [commands.rs](commands.rs) derives the command card and handles its shortcuts. [doctrine.rs](doctrine.rs) defines the technology tree and unit matchups.
- [Grid](../../crates/xrack-runtime/src/world/grid.rs) shares A* with tile maps and tests elevation along a sight line. Ironwood chooses the cell size, bridge clearance, observer height and canopy policy. [routing.rs](routing.rs) reserves slots on the destination bank and feeds squared travel distances into the runtime's formation assignment.
- [vision.rs](vision.rs) keeps current sight and explored cells separate. [routing.rs](routing.rs) combines grid A* around fixed footprints with short-range steering around mobile units. Crowded passages can still require intermediate orders.
- [link.rs](link.rs) transports local spectator events. The skirmish includes two layouts with mirrored forces and a configurable opponent.

```sh
bazel test --config=fast-ui //examples/ironwood:interaction_test
bazel test --config=fast-ui //examples/ironwood:live_test //examples/ironwood:gpu_test
```

The interaction test compares generated Rust and the interpreter using the same .xr file. GPU checks cover local lighting, a 4K frame and an actual attack order from the tactical map followed by an area spell.

## Art and licensing

[素材来源与许可](CREDITS.md) · [File inventory and SHA-256 digests](assets/SOURCES.json) · [CC0 legal code](assets/licenses/CC0-1.0.txt)

Run `bazel test //examples/ironwood:asset_licenses_test` after reviewing any
new asset, updating its source record and preserving the original terms.

Kay Lousberg released the following packs under CC0 1.0. The original license
files are in [assets/licenses](assets/licenses). The [versioned pack](https://github.com/smallsunsun1/xrack-assets/releases/tag/ironwood-v1)
contains a subset of the linked revisions. Bazel fetches the archive automatically.
Run `bazel run //examples/ironwood:prepare_assets` before opening the standalone
UI in an editor. See the [pack guide](../../tools/example_assets/README.md).

| Source | Files used and changes |
| --- | --- |
| [KayKit Adventurers](https://github.com/KayKit-Game-Assets/KayKit-Character-Pack-Adventures-1.0/tree/672074b73ba276876a19e8816ecdc5241817ab47) | Knight, Barbarian and Mage from Characters/gltf. Unused accessory nodes were disabled. |
| [KayKit Skeletons](https://github.com/KayKit-Game-Assets/KayKit-Character-Pack-Skeletons-1.0/tree/15b62b9bad122f72926c10fb14d622c73819fa54) | Skeleton_Warrior and Skeleton_Mage from Characters/gltf. |
| [KayKit Medieval Hexagon](https://github.com/KayKit-Game-Assets/KayKit-Medieval-Hexagon-Pack-1.0/tree/84fa4e91af6a88989be7c99e0891cede11f2ca38) | Two castles, two towers, barracks, home, blacksmith, two trees, mountain and rock from Assets/gltf. Mesh buffers were packed into GLB files with the shared hexagons_medieval.png atlas. |

Character files retain the skinning, embedded textures and four clips
named Idle, Running_A, Interact and 1H_Melee_Attack_Chop. Unused animation
buffers were stripped. The head, hands, hips and legs were retargeted for
the darker art direction. The castle walls, towers, flags and braziers extend
the buildings with procedural geometry. The two original tree models and
orders.svg remain available for import and caching tests.

The battlefield uses procedural fir and pine meshes, ground cover and relief.
The illustrated command sheet, portrait sheet, engraved iron and road texture
were made for this example with ImageGen. See [art sources and
prompts](ART.md). The new vector trim and the spell effect are original
artwork. Refer to [CREDITS.md](CREDITS.md) for scope and attribution.
