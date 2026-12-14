# 铁木 · 暮岭围城 | Ironwood

这是一场原创的即时战略遭遇战。西侧的蓝色主堡属于你。东侧的灰烬堡垒由两座尖塔守护，每摧毁一座都会削弱敌堡的减伤。摧毁敌堡获胜，自己的主堡被攻破则失败。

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

## 第一次上手

1. 开局已选中守望者。按 **K** 进入技能页，再按 **Q** 学习星落。回到主指令卡后按 **Q**，在目标位置左键施放。每个英雄初始有一个技能点。
2. 按 **2** 选工匠，右键主堡西侧赤金矿。交付一趟后，按 **B → B** 选择兵营，在主堡东南的空地左键落地。施工需要 5 秒，其他工匠可以右键工地协建。
3. 左键选中完工的兵营。按 **Y → L** 研究符文学。6 秒后按 **Esc** 返回兵营主卡，按 **L** 招募霜语者。可以在训练期间右键指定集结点。
4. 按 **F2** 选中霜语者，按 **K → W** 学习星幕，再按 **W** 保护附近部队。按 **1** 选择全军，**Tab** 切换分组，或点击下方兵种头像。选择英雄分组后可以单独施法，移动时仍然整队行动。
5. 按 **C** 找到低级营地，按 **A** 后点击营火。东堡每 35 秒尝试集结一次，出兵取决于经济和近期侦察到的防御。注意留兵守家。

## 英雄与指令卡

选中对象决定右下角四列三行的指令。图标、键帽、悬停说明和键盘共用一份指令表。选中英雄时只显示部队与英雄指令，工匠的建造目录、兵营生产和研究各有独立页面。灰色指令可查看未满足的条件。

| 操作 | 守望者 · F1 | 霜语者 · F2 |
| --- | --- | --- |
| Q，点地面 | 星落，范围伤害与短暂眩晕，30 法力 | 霜环，范围伤害与 4 秒减速，35 法力 |
| W，立即生效 | 春潮，恢复附近友军生命，40 法力 | 星幕，为附近友军提供 6 秒护盾，35 法力 |
| E，被动 | 铁腕，每级普攻 +4 | 铁腕，每级普攻 +4 |
| R，3 级可学 | 战吼，附近友军 10 秒内普攻 +12 | 极夜，附近可见敌军受 85 点伤害并冻结 3 秒 |

每名在击败地点 7 格内的存活英雄独立获得经验。每 90 经验升一级，最高 5 级。每升一级获得 1 点技能点。按 K 再按对应键学习，普通技能的第二级和终极技能需英雄达到 3 级。终极技能需 60 法力，冷却 45 秒。两名英雄的法力、冷却、背包、等级、技能和 20 秒复苏计时分别保存。阵亡期间保留人口。按一次 F1 或 F2 选中对应英雄，再按一次定位。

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

七处高地都可以沿坡面登上去。爬坡会减速，过陡的地面不能建造。高地延伸视野，树冠与山脊遮挡视线。守望者或其他侦察单位靠近坡顶才能看清高处的敌人。哨塔和已控制的烽台可以越过部分树冠。砍掉树木后，穿过林地的视线随之改变。星落和霜环需要施法者亲自看清目标区域。

野怪会攻击进入警戒范围的双方单位。引开野怪超过营地的追击范围，它们会返回出生地并恢复生命。击败最后一只野怪后，营地只结算一次。每次开局的掉落结果由主机种子决定，观战端沿用同一个种子。

| 营地 | 驻守 | 随机装备池 |
| --- | --- | --- |
| 一级 · 松烟坡、南风岗 | 两只碎岩灵 | 月牙坠、岩纹甲、鹰眼石、踏风靴 |
| 二级 · 鸦巢岭、月岩台 | 岩卫与两只碎岩灵 | 青藤心、岩纹甲、月牙坠、烬火印 |
| 三级 · 赤石峰、残星顶 | 岩王、岩卫与两只碎岩灵 | 烬火印、青藤心 |

每处营地必掉一件装备。一、二级有 35% 的机会附带药剂，三级必掉一瓶。宝箱标签可以直接点击，选中守望者后也可以右键宝箱。守望者必须到达物品附近才能拾取。背包满时物品留在原地。离开后，小地图的金色方框会标出已发现的宝箱，可以再按 G 回去取。

### 英雄背包

底栏的六格背包跟随当前英雄分组，随复苏保留。悬停查看说明，左键用药，右键放下物品。装备放入背包后生效，同类效果可叠加。

| 物品 | 效果 |
| --- | --- |
| 月牙坠 / 岩纹甲 | 普攻 +6 / 每次普通攻击受到的伤害减少 3，至少扣 1 生命 |
| 鹰眼石 / 踏风靴 | 视野 +2 格 / 移速 +15% |
| 青藤心 / 烬火印 | 每秒恢复 6 生命 / 普攻 +10 且 Q 技能伤害 +20 |
| 赤露 / 蓝露 | 使用后恢复 100 生命 / 60 法力，相应数值已满时保留药剂 |

## 出征与补给

- **先夺视野**。守望者可以向友军发现的高地目标靠近。真正出手时仍需自身视线通畅。失去团队视野后只会前往最后看见的位置。
- **切断补给**。东堡的采集者会采金、伐木并回城交货。灰烬卫士每人消耗 16 赤金和 3 木材，暮影术士每人消耗 24 赤金和 8 木材。敌军会花 25 赤金补充损失的采集者，断供可以削弱进攻。
- **昼夜轮换**。每 180 秒循环一次。第 60 秒开始入夜，第 80 秒进入黑夜，第 130 秒开始天亮，第 150 秒恢复白昼。深夜移动单位基础视野缩小 27%，主堡、哨塔和北岭烽台仍能照明，野怪主动警戒范围也会缩小。
- **军需交易**。选中英雄按 V。主堡 5 格内或已控制的矿场前哨 3.5 格内可以交易。月牙坠和鹰眼石加 30 金可合成烬火印。点“出售物品”后左键点背包格出售，Esc 取消。
- **排队行军**。选中队伍时，战场上的连点提示领队当前行进方向，数字表示排队目标的顺序。排队指令之间的连线仅显示意图，部队会在执行时按实际地形重新规划。建造和星落模式下，红框会提示当前落点不可用的原因。

## 指令和资源

训练耗时 4 秒，入队时预占人口。选中生产建筑按 X 取消最后一项训练，返还费用。下表的费用按赤金和木材排列。

| 选中对象 | 按键 | 指令 | 赤金 | 木材 |
| --- | --- | --- | ---: | ---: |
| 主堡 | W | 工匠 | 25 | 0 |
| 工匠 | B → B | 兵营 | 35 | 60 |
| 工匠 | B → F | 民居，提升人口上限 5，最多 24 | 10 | 35 |
| 工匠 | B → T | 哨塔 | 25 | 45 |
| 兵营 | Q | 铁卫 | 40 | 10 |
| 兵营 | W | 星术师 | 60 | 20 |
| 兵营 | J | 破阵者，需重构 | 75 | 30 |
| 兵营 | L | 霜语者，需符文学，全军限一名 | 120 | 40 |

选中兵营按 **Y** 打开研究页，一次只能研究一项。所有兵营被毁时研究暂停，重建后继续。研究页按 **X** 取消并退款。

| 研究键 | 科技 | 前置 | 效果 | 赤金 / 木材 |
| --- | --- | --- | --- | --- |
| U | 锻造 | 兵营 | 部队普攻 +4，最多三级 | 65 / 35 |
| A | 列阵 | 锻造一级 | 铁卫、破阵者和哨塔减伤 2 | 55 / 35 |
| J | 重构 | 列阵 | 解锁破阵者 | 90 / 50 |
| L | 符文学 | 兵营 | 解锁霜语者 | 50 / 25 |
| W | 灵泉 | 符文学 | 两名英雄自然回蓝速度翻倍 | 80 / 45 |

步兵克制术师，术师克制重装，重装克制步兵。普通攻击顺向造成 125% 伤害，逆向 80%，重装攻击建筑为 150%，伤害取整后再结算防御。英雄和野怪不参与三类兵种之间的克制。东堡会从第三波起视资源和侦察情况派遣灰烬巨像。

| 操作 | 效果 |
| --- | --- |
| 左键点选或框选 | 选择友方建筑或部队，按住 Shift 增减选择 |
| 右键 | 移动、跟随未选中的友军、集火、采集、协建或设置集结点 |
| Shift + 右键 | 每个单位可追加 16 条指令，退格撤回最后一条 |
| M / S / H / A / P | 移动 / 停止并清空队列 / 在射程内坚守 / 进攻 / 往返巡逻 |
| 1 / 2 / Home | 全军 / 工匠 / 定位并选中主堡 |
| Ctrl 或 Command + 3 至 9 | 保存编队，单按数字召回，连按两次定位队伍 |
| C / N | 轮看营地 / 未控制据点 |
| G | 英雄拾取最近的已发现宝箱，工匠指定采集点或工地 |
| F | 选中主堡或兵营后设置集结点 |
| 小地图左键点按或拖动 / 右键 | 移动镜头 / 向目标位置下令 |
| 滚轮或触控板纵向滚动 / Z | 围绕指针缩放 / 切换三档视野 |
| 中键拖动、方向键、指针贴近战场边缘 | 平移镜头 |
| I 或 F3 | 显示碰撞范围，用 [ 和 ] 调整所选半径，0 恢复 |
| Esc / 空格 / O | 取消操作或返回主卡 / 暂停或继续 / 音效开关 |
| 右上角“重开” | 立即开始新对局 |

## 录像、回放和续玩

```sh
bazel run //examples/ironwood:play -- --seed 614 --record "$HOME/ironwood-614.iw"
bazel run //examples/ironwood:play -- --replay "$HOME/ironwood-614.iw"
bazel run //examples/ironwood:play -- --resume "$HOME/ironwood-614.iw"
```

录制只创建新文件，指定的文件已存在时会报错。回放按 20 Hz 重放种子和指令，暂停期间没有模拟步，停留时间会被跳过。续玩从开局顺序执行到末尾再交给玩家，长局的载入时间会增加。续玩不会继续写入原文件。录像和本机观战使用 IW06。旧版 IW05 的按键语义和对局规则不同，加载时会拒绝旧文件。

## 本机观战

在同一台电脑的两个终端分别运行下面的命令。主机会等待一个观战端接入再开局。

```sh
bazel run //examples/ironwood:play -- --host 43170
bazel run //examples/ironwood:play -- --watch 43170
```

本机 TCP 使用 IW06 版本传输开局种子、玩家指令和固定步事件。观战端只读，两端需使用同一版本。主机在观战端断开后继续运行。目前不支持中途加入、重连和联网对战。

## Implementation and tests

- [ironwood.xr](ironwood.xr) contains the camera, illustrated selection portraits, tactical map, HUD and input surface. [lib.rs](lib.rs) projects the simulation into those views and streams scenery cells.
- [battle.rs](battle.rs) resolves the economy, projectiles, spells, raids and victory conditions at 20 Hz. [orders.rs](orders.rs) handles targeting, formation spacing and control groups.
- [frontier.rs](frontier.rs) defines the 60 × 36 terrain, playable limits, three river crossings and four capturable sites. The camera uses a 15:8 elevation ratio and a default zoom of 0.86. The tactical map covers the full terrain and its frame excludes the top and bottom HUD.
- [terrain.rs](terrain.rs) defines the seven hills. Keep the terrain meshes and the inverse camera projection aligned when changing hill profiles. [wilds.rs](wilds.rs) controls camp pursuit, loot rolls and the persistent hero inventory.
- [director.rs](director.rs) manages red-side income and scout reports. [quartermaster.rs](quartermaster.rs) resolves hero trades. [heroes.rs](heroes.rs) stores per-hero progression. [commands.rs](commands.rs) derives the command card and handles its shortcuts. [doctrine.rs](doctrine.rs) defines the technology tree and unit matchups.
- [Grid](../../crates/xrack-runtime/src/world/grid.rs) shares A* with tile maps and tests elevation along a sight line. Ironwood chooses the cell size, bridge clearance, observer height and canopy policy. [routing.rs](routing.rs) reserves slots on the destination bank and feeds squared travel distances into the runtime's formation assignment.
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
