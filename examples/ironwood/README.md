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
5. 按 **F1** 定位守望者，按 **E** 再左键指定区域，或按 **D** 就地治疗友军。敌军每 35 秒出发一波，轮流走中桥、北桥、南桥。

## 探索暮岭

开场已选中守望者。按 **N** 或点右上角探索进度，定位一个未控制的据点。右键小地图西北的 **?** 就能派他出发。小地图可以先看地形，移动镜头不会驱散迷雾。发现据点后，靠近中心 2.2 格以内，连续驻留 2 秒即可控制。周围 3.6 格内有敌军时进度会重置。东岸的两个据点有守军，建议先用 **1** 集结部队。

| 据点 | 收益 |
| --- | --- |
| 西北的北岭烽台 | 永久照亮北桥一带，部队可以离开 |
| 西南的月辉泉 | 3.5 格内友军每秒回复 12 生命，守望者额外回复 8 法力 |
| 东北的矿场前哨 | 指派工匠采集附近金矿，交货时会在前哨和主堡中选择较近的一处 |
| 东南的失落商队 | 一次获得 120 赤金和 80 木材 |

河道只能从三座桥通过。直接右键对岸会自动找桥，也可以按住 Shift 依次指定桥头和终点。已探索的地形、资源和据点会保留在地图上，敌军离开视野后隐藏。

## 登高与清剿营地

按 **C** 或单击右上角的营地计数，镜头会按难度轮看未清剿营地。小地图上绿、橙、红三个颜色分别表示一至三级。开局选中守望者，按 **C** 找到松烟坡，再按 **A** 左键点营火。战斗结束后按 **G**，守望者就会走到最近的已发现宝箱旁拾取物品。先去南风岗或月辉泉补给，再决定何时挑战岩王。

七处高地都可以沿坡面登上去。爬坡会减速，过陡的地面不能建造。高地延伸视野，树冠与山脊遮挡视线。守望者或其他侦察单位靠近坡顶才能看清高处的敌人。哨塔和已控制的烽台可以越过部分树冠。砍掉树木后，穿过林地的视线随之改变。星落需要守望者亲自看清目标区域。

野怪会攻击进入警戒范围的双方单位。引开野怪超过营地的追击范围，它们会返回出生地并恢复生命。击败最后一只野怪后，营地只结算一次。每次开局的掉落结果由主机种子决定，观战端沿用同一个种子。

| 营地 | 驻守 | 随机装备池 |
| --- | --- | --- |
| 一级 · 松烟坡、南风岗 | 两只碎岩灵 | 月牙坠、岩纹甲、鹰眼石、踏风靴 |
| 二级 · 鸦巢岭、月岩台 | 岩卫与两只碎岩灵 | 青藤心、岩纹甲、月牙坠、烬火印 |
| 三级 · 赤石峰、残星顶 | 岩王、岩卫与两只碎岩灵 | 烬火印、青藤心 |

每处营地必掉一件装备。一、二级有 35% 的机会附带药剂，三级必掉一瓶。宝箱标签可以直接点击，选中守望者后也可以右键宝箱。守望者必须到达物品附近才能拾取。背包满时物品留在原地。离开后，小地图的金色方框会标出已发现的宝箱，可以再按 G 回去取。

### 守望者背包

左上角的六格背包随英雄复苏保留。悬停查看说明，左键用药，右键放下物品。装备放入背包后生效，同类效果可叠加。

| 物品 | 效果 |
| --- | --- |
| 月牙坠 / 岩纹甲 | 普攻 +6 / 每次普通攻击受到的伤害减少 3，至少扣 1 生命 |
| 鹰眼石 / 踏风靴 | 视野 +2 格 / 移速 +15% |
| 青藤心 / 烬火印 | 每秒恢复 6 生命 / 普攻 +10 且星落伤害 +20 |
| 赤露 / 蓝露 | 使用后恢复 100 生命 / 60 法力，相应数值已满时保留药剂 |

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
| 小地图左键点按或拖动 / 右键 | 移动镜头 / 向目标位置下令 |
| 滚轮或触控板纵向滚动 / Z | 围绕指针缩放 / 循环切换近景、远景、默认视野 |
| 中键拖动 / 方向键 | 平移镜头 |
| C / G | 轮看营地 / 守望者前往拾取最近的已发现物品 |
| N / Home / F1 或 H | 轮看未控制据点 / 回主堡 / 选中并定位守望者，保留缩放 |
| I 或 F3 | 显示碰撞范围，用 [ 和 ] 调整所选半径，0 恢复 |
| Esc / P / R | 取消指令模式 / 暂停或继续 / 立即重开 |

守望者在附近敌军被击败时获得经验，每 90 点升一级，最高 5 级。升级增强普通攻击和技能，阵亡后 20 秒在主堡复苏并保留等级。星落消耗 30 法力，冷却 9 秒，作用于 6 格内可见的敌方部队。春潮消耗 40 法力，冷却 15 秒，治疗英雄周围的友军。技能可在指挥其他部队时施放。

## 本机观战

在同一台电脑的两个终端分别运行下面的命令。主机会等待一个观战端接入再开局。

```sh
bazel run //examples/ironwood:play -- --host 43170
bazel run //examples/ironwood:play -- --watch 43170
```

本机 TCP 使用 IW04 版本传输开局种子、玩家指令和固定步事件。观战端只读，两端需使用同一版本。主机在观战端断开后继续运行。目前不支持中途加入、重连和联网对战。

## Implementation and tests

- [ironwood.xr](ironwood.xr) contains the camera, illustrated selection portraits, tactical map, HUD and input surface. [lib.rs](lib.rs) projects the simulation into those views and streams scenery cells.
- [battle.rs](battle.rs) resolves the economy, projectiles, spells, raids and victory conditions at 20 Hz. [orders.rs](orders.rs) handles targeting, formation spacing and control groups.
- [frontier.rs](frontier.rs) defines the 60 × 36 terrain, playable limits, three river crossings and four capturable sites. The camera uses a 15:8 elevation ratio and a default zoom of 0.86. The tactical map covers the full terrain and its frame excludes the top and bottom HUD.
- [terrain.rs](terrain.rs) defines the seven hills. Keep the terrain meshes and the inverse camera projection aligned when changing hill profiles. [wilds.rs](wilds.rs) controls camp pursuit, loot rolls and the persistent hero inventory.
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
