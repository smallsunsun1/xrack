# Ironwood 素材来源与许可

本示例使用 **Kay Lousberg** 发布的三个 KayKit 素材包。下表中的原始声明链接固定到本次采用的 Git 提交。打开本地副本即可离线查看作者的许可声明。

| 素材包 | 采用的内容 | 作者原始声明 | 离线副本 |
| --- | --- | --- | --- |
| KayKit Adventurers 1.0 | Knight、Barbarian、Mage 三个角色及其贴图、骨骼和动画 | [672074b](https://github.com/KayKit-Game-Assets/KayKit-Character-Pack-Adventures-1.0/blob/672074b73ba276876a19e8816ecdc5241817ab47/LICENSE.txt) | [Adventures.txt](assets/licenses/Adventures.txt) |
| KayKit Skeletons 1.0 | Skeleton Warrior 和 Skeleton Mage 两个角色及其贴图、骨骼和动画 | [15b62b9](https://github.com/KayKit-Game-Assets/KayKit-Character-Pack-Skeletons-1.0/blob/15b62b9bad122f72926c10fb14d622c73819fa54/LICENSE.txt) | [Skeletons.txt](assets/licenses/Skeletons.txt) |
| KayKit Medieval Hexagon 1.0 | 两座城堡、两座塔、兵营、民居、铁匠铺（用作矿场）、两种树木、山地、岩石和共用贴图 | [84fa4e9](https://github.com/KayKit-Game-Assets/KayKit-Medieval-Hexagon-Pack-1.0/blob/84fa4e91af6a88989be7c99e0891cede11f2ca38/LICENSE.txt) | [Medieval.txt](assets/licenses/Medieval.txt) |

这三套素材均附有 [CC0 1.0 Universal](https://creativecommons.org/publicdomain/zero/1.0/) 声明，可查阅[完整法律文本](assets/licenses/CC0-1.0.txt)和[官方原文](https://creativecommons.org/publicdomain/zero/1.0/legalcode.txt)。CC0 允许复制、修改和分发作品，包括商业用途。商标、专利和他人可能持有的权利需要分别判断。列出作者是为了方便追溯，不表示作者为本示例背书。

## 文件和处理记录

[逐文件清单](assets/SOURCES.json)记录每个素材包的仓库地址、提交号、许可声明，以及文件的原始路径、Git blob 哈希和本地 SHA-256。按清单中的仓库、提交号和路径可以找回对应版本。

- 五个角色沿用原始蒙皮和内嵌贴图。重新调整头部、手部、髋部和腿部的骨骼变换及对应动画轨道，保留待机、奔跑、交互和攻击四段动画，关闭了多余配件。
- 十一个场景模型由原始 glTF 描述文件和配套二进制缓冲区打包为 GLB。它们使用同一张未经改动的 `hexagons_medieval.png`。
- 建筑增加了风化顶点色和底部阴影，并增建程序化城墙、塔楼、屋顶、旗帜、窗灯和火盆。原版两种树木保留为导入测试素材。

### Ironwood 新美术

- `army_Knight.glb`、`army_Mage.glb`、`army_Barbarian.glb`、`army_Skeleton_Mage.glb` 和 `army_Skeleton_Warrior.glb` 由 [pack_characters.py](pack_characters.py) 从上述 KayKit CC0 模型生成。仅合并相邻且共用蒙皮和材质的不透明部件。原始输入和生成物均在清单中记录归属与 SHA-256。
- `twin_ridge.glb`、`twin_underbrush.glb`、`twin_scree.glb` 与 `twin_crossings.glb` 由 Bazel 运行 [mirror.py](mirror.py)，用原有地形、草丛、岩石和河道模型生成。两岸共享旋转配对的地形，桥面与河流保留一份。生成物与输入模型分别登记 SHA-256。

- [maneuvers.png](assets/maneuvers.png) contains original action and unit icons. The Frostcaller reuses the mage rig and the heavy unit uses the stone guardian model.

- `clash.wav`、`fall.wav` 和 `horn.wav` 是原创的短音效，使用正弦波、包络和带种子的噪声合成，均为 32 kHz 单声道 PCM，没有引入第三方采样。

- [treasures.png](assets/treasures.png) contains original equipment, consumable and supply icons. The terrain, camp, loot chest and animated stone guardian are original Ironwood assets, separate from the KayKit packs.

- `crossings.glb` 包含河面、浪纹、河岸、芦苇和三座木桥。`beacon.glb`、`spring.glb`、`outpost.glb` 和 `caravan.glb` 分别是烽台、泉水、前哨和商队。均为本示例原创的程序化几何体，来源与文件哈希见 [SOURCES.json](assets/SOURCES.json)。
- `ridge.glb` 和 `underbrush.glb` 为程序生成的地形、石块与草丛。`fir.glb` 和 `pine.glb` 为程序生成的三维针叶树。`chassis.svg` 为原创的铜饰框架。
- `portraits.png`、`commands.png`、`ground.png`、`iron.png` 由内置 OpenAI ImageGen 根据文本生成，未上传其他游戏的美术作参考。详见[原始提示词](ART.md)。这些文件独立登记，不套用 KayKit 的 CC0 声明。

- `orders.svg` 和 `starfall.svg` 是为本示例绘制的原创矢量图形，包含 14 个指令、2 个资源图标和星落的范围特效，无外部图像来源。

## 软件许可

XRack 代码沿用仓库的 [MIT](../../LICENSE-MIT) 或 [Apache-2.0](../../LICENSE-APACHE) 许可。第三方依赖各自保留其许可。以上 CC0 声明只覆盖列出的 KayKit 素材。

## 更新素材时

先核对发布者和对应版本的许可，确认允许预定用途和分发方式，再登记文件及其改动。运行 `bazel test //examples/ironwood:asset_licenses_test` 检查是否有未登记的文件、缺少的许可或内容变化。哈希只能核对文件身份，授权范围仍以原始声明为准。

## 程序生成的空中单位

巡卫的机身、金色翼梁、羽片和尾翼由本项目的 Rust 代码在运行时生成，使用逐面法线与顶点颜色。参见 examples/ironwood/atlas.rs 中的 wing_mesh。受击火星、飞行高度和主堡附塔由本项目的界面与战斗逻辑驱动，附塔使用上表中的 KayKit 塔楼模型。

[legends.png](assets/legends.png) is an original OpenAI ImageGen atlas created for Ironwood. [Prompt and provenance](ART.md#legendspng). The atlas uses no third-party game artwork.

### Hero variants

The CC0 [KayKit Adventurers](https://github.com/KayKit-Game-Assets/KayKit-Character-Pack-Adventures-1.0/tree/672074b73ba276876a19e8816ecdc5241817ab47) pack by Kay Lousberg supplies the Knight, Mage and [hooded Rogue](https://github.com/KayKit-Game-Assets/KayKit-Character-Pack-Adventures-1.0/blob/672074b73ba276876a19e8816ecdc5241817ab47/addons/kaykit_character_pack_adventures/Characters/gltf/Rogue_Hooded.glb). [License](assets/licenses/Adventures.txt) · [CC0 terms](assets/licenses/CC0-1.0.txt). The three hero meshes have custom head and shoulder geometry attached to the skeleton. The crown bands, layered pauldrons, chased metal and luminous glass inlays are original Ironwood additions. Weapon details follow the shield, wand and crossbow attachments. The Ranger uses a crossbow and a ranged attack animation. [author_heroes.py](author_heroes.py) generates the derivative meshes. [arcana.svg](assets/arcana.svg) contains original vector masks for nine spells and three attack effects.

Both new atlases were created with OpenAI ImageGen using original text prompts, without third-party game images. See [maneuvers](ART.md#maneuverspng), [treasures](ART.md#treasurespng) and the SHA-256 entries in [SOURCES.json](assets/SOURCES.json).
