# 铁木 · 暮岭围城 | Ironwood

这是一场原创的即时战略遭遇战。西侧的蓝色主堡属于你。东侧的灰烬堡垒由两座尖塔守护，每摧毁一座都会削弱敌堡的减伤。摧毁敌堡获胜，自己的主堡被攻破则失败。

```sh
bazel run --config=fast-ui //examples/ironwood:play_live
bazel run --config=fast-ui //examples/ironwood:play
bazel run //examples/ironwood:play -- --4k
```

- **调界面**。第一条命令启动后保持游戏运行，直接保存 [ironwood.xr](ironwood.xr)。布局、颜色、文案或已引用的 SVG 变动会触发热重载。兼容的修改会保留 Rust 对局、已有资源和动作连接。输入错误或接口不兼容时，上一版界面会继续运行。
- **验证 AOT**。第二条命令使用编译后的界面。模型和共享贴图单独编译到 `ironwood_ui_meshes`。只改标题或布局时，Bazel 可以复用整个模型库。修改 Rust 逻辑或组件对外接口后，重新运行相应命令。
- **测帧率和发布**。第三条命令使用默认优化级别。`--config=fast-ui` 只降低生成的 UI 和模型库的编译优化级别。

普通窗口使用 1280 × 720 逻辑像素，`--4k` 会请求全屏并使用 3840 × 2160 的战场渲染纹理。实际显示取决于屏幕分辨率和缩放。完整对局由 Rust 宿主运行，单独预览 .xr 只会显示界面。

## 第一次上手

1. 点选一名工匠，右键主堡南面的树木。选另一名工匠，右键西侧赤金矿场。工匠会把资源运回主堡，每趟最多带 15 木材或 20 赤金。
2. 按 **B**，在部队南面的空地上左键放置兵营。工匠需要先走到工地，抵达后单人施工 5 秒。选中其他工匠并右键工地可以加快建造。完工后重新分派工匠。
3. 按 **F** 建造民居。初始人口上限为 9，每座民居完工后增加 5，最高 24。用 **Q** 和 **M** 训练铁卫与星术师，选中兵营并右键地面指定集结点。
4. 按 **1** 选择全军，按 **A** 后右键小地图东侧。部队会在途中迎敌。地图上红色空框标记敌堡方向，敌军单位只在己方视野内显示。部队离开时已探索的地形仍然可见。
5. 按 **F1** 定位守望者，按 **E** 再左键指定区域，或按 **D** 就地治疗友军。每 35 秒一波的敌军会轮换中路和北坡，留意主堡附近的防御。

## 指令和资源

指令卡的双资源数字按 **赤金 / 木材** 排列。训练耗时 4 秒，入队时预占人口。选中生产建筑后按 **X** 取消最后一项训练，返还其资源。

| 快捷键 | 指令 | 赤金 | 木材 |
| --- | --- | ---: | ---: |
| W | 主堡招募工匠 | 25 | 0 |
| B | 建造兵营 | 35 | 60 |
| F | 建造民居 | 10 | 35 |
| T | 建造防御哨塔 | 25 | 45 |
| Q | 兵营训练铁卫 | 40 | 10 |
| M | 兵营训练星术师 | 60 | 20 |
| U | 研究锻造，每级提升 4 点部队攻击力，最多 3 级 | 65 | 35 |

| 操作 | 效果 |
| --- | --- |
| 左键点选或框选 | 选择友方建筑或部队，按住 Shift 可增减选择 |
| 右键 | 移动、集火、采集、协助施工或设置集结点 |
| Shift + 右键 | 将后续指令加入队列，每个单位最多保留 16 条 |
| A 后点击 / S | 进攻移动 / 停止自动攻击并清空指令，命中前可以取消前摇 |
| 1 / 2 | 选择全军 / 所有工匠 |
| Ctrl 或 Command + 3 至 9 | 保存当前编队，单按对应数字召回 |
| 小地图左键 / 右键 | 移动镜头 / 向目标位置下令 |
| Z / 方向键 | 切换三档缩放 / 平移镜头 |
| I 或 F3 | 显示碰撞范围，用 [ 和 ] 调整所选半径，0 恢复 |
| Esc / P / R | 取消指令模式 / 暂停或继续 / 立即重开 |

守望者在附近敌军被击败时获得经验，每 90 点升一级，最高 5 级。升级增强普通攻击和技能，阵亡后 20 秒在主堡复苏并保留等级。星落消耗 30 法力，冷却 9 秒，作用于 6 格内可见的敌方部队。春潮消耗 40 法力，冷却 15 秒，治疗英雄周围的友军。技能可在指挥其他部队时施放。

## 本机观战

在同一台电脑的两个终端分别运行下面的命令。主机会等待一个观战端接入再开局。

```sh
bazel run //examples/ironwood:play -- --host 43170
bazel run //examples/ironwood:play -- --watch 43170
```

本机 TCP 使用 IW02 版本传输玩家指令和固定步事件。观战端只读，两端需使用同一版本。主机在观战端断开后继续运行。目前不支持中途加入、重连和联网对战。

## Implementation and tests

- [ironwood.xr](ironwood.xr) contains the camera, live portrait, tactical map, HUD and input surface. [lib.rs](lib.rs) projects the simulation into those views and streams scenery cells.
- [battle.rs](battle.rs) resolves the economy, projectiles, spells, raids and victory conditions at 20 Hz. [orders.rs](orders.rs) handles targeting, formation spacing and control groups.
- [vision.rs](vision.rs) keeps current sight and explored cells separate. [routing.rs](routing.rs) combines grid A* around fixed footprints with short-range steering around mobile units. Crowded passages can still require intermediate orders.
- [link.rs](link.rs) transports local spectator events. The skirmish includes one map, one player faction and one scripted opponent.

```sh
bazel test --config=fast-ui //examples/ironwood:simulation_test //examples/ironwood:interaction_test
bazel test --config=fast-ui //examples/ironwood:live_test //examples/ironwood:gpu_test
```

The interaction test compares generated Rust and the interpreter using the same .xr file. GPU checks cover local lighting, a 4K frame and an actual attack order from the tactical map followed by an area spell.

## Art and licensing

[素材来源与许可](CREDITS.md) · [File inventory and SHA-256 digests](assets/SOURCES.json) · [CC0 legal code](assets/licenses/CC0-1.0.txt)

Run `bazel test //examples/ironwood:asset_licenses_test` after reviewing any
new asset, updating its source record and preserving the original terms.

Kay Lousberg released the following packs under CC0 1.0. The original license
files are in [assets/licenses](assets/licenses). The checked-in files are a
subset of the linked revisions.

| Source | Files used and changes |
| --- | --- |
| [KayKit Adventurers](https://github.com/KayKit-Game-Assets/KayKit-Character-Pack-Adventures-1.0/tree/672074b73ba276876a19e8816ecdc5241817ab47) | Knight, Barbarian and Mage from Characters/gltf. Unused accessory nodes were disabled. |
| [KayKit Skeletons](https://github.com/KayKit-Game-Assets/KayKit-Character-Pack-Skeletons-1.0/tree/15b62b9bad122f72926c10fb14d622c73819fa54) | Skeleton_Warrior and Skeleton_Mage from Characters/gltf. |
| [KayKit Medieval Hexagon](https://github.com/KayKit-Game-Assets/KayKit-Medieval-Hexagon-Pack-1.0/tree/84fa4e91af6a88989be7c99e0891cede11f2ca38) | Two castles, two towers, barracks, home, blacksmith, two trees, mountain and rock from Assets/gltf. Mesh buffers were packed into GLB files with the shared hexagons_medieval.png atlas. |

Character files retain the original skeletons, embedded textures and four clips
named Idle, Running_A, Interact and 1H_Melee_Attack_Chop. Unused animation
buffers were stripped. The terrain, road and grass in ridge.glb are original
procedural geometry for this example.
The command icons in orders.svg and the area effect in starfall.svg are original vector artwork.
