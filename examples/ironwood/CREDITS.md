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

- 五个角色保留原骨骼和内嵌贴图，只保留待机、奔跑、交互和攻击四段动画。移除了未使用的动画数据，关闭了冒险者模型中多余的配件节点。
- 十一个场景模型由原始 glTF 描述文件和配套二进制缓冲区打包为 GLB。它们使用同一张未经改动的 `hexagons_medieval.png`。
- `ridge.glb` 是为示例程序化生成的地面、道路和草地，使用固定随机种子 47。它单独登记，不属于 KayKit 的 CC0 素材。

- `orders.svg` 和 `starfall.svg` 是为本示例绘制的原创矢量图形，包含 14 个指令、2 个资源图标和星落的范围特效，无外部图像来源。

## 软件许可

XRack 代码沿用仓库的 [MIT](../../LICENSE-MIT) 或 [Apache-2.0](../../LICENSE-APACHE) 许可。第三方依赖各自保留其许可。以上 CC0 声明只覆盖列出的 KayKit 素材。

## 更新素材时

先核对发布者和对应版本的许可，确认允许预定用途和分发方式，再登记文件及其改动。运行 `bazel test //examples/ironwood:asset_licenses_test` 检查是否有未登记的文件、缺少的许可或内容变化。哈希只能核对文件身份，授权范围仍以原始声明为准。
