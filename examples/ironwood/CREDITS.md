# Ironwood assets and licensing

Ironwood uses three KayKit packs by **Kay Lousberg**. The links below identify the exact upstream commits and the accompanying license notices. Local copies are available for offline review.

| Asset pack | Content used | Original notice | Local copy |
| --- | --- | --- | --- |
| KayKit Adventurers 1.0 | Knight, Barbarian and Mage with textures, rigs and animations | [672074b](https://github.com/KayKit-Game-Assets/KayKit-Character-Pack-Adventures-1.0/blob/672074b73ba276876a19e8816ecdc5241817ab47/LICENSE.txt) | [Adventures.txt](assets/licenses/Adventures.txt) |
| KayKit Skeletons 1.0 | Skeleton Warrior and Skeleton Mage with textures, rigs and animations | [15b62b9](https://github.com/KayKit-Game-Assets/KayKit-Character-Pack-Skeletons-1.0/blob/15b62b9bad122f72926c10fb14d622c73819fa54/LICENSE.txt) | [Skeletons.txt](assets/licenses/Skeletons.txt) |
| KayKit Medieval Hexagon 1.0 | Two castles, two towers, barracks, a house, a blacksmith used as a mine, two tree types, mountains, rocks and a shared texture | [84fa4e9](https://github.com/KayKit-Game-Assets/KayKit-Medieval-Hexagon-Pack-1.0/blob/84fa4e91af6a88989be7c99e0891cede11f2ca38/LICENSE.txt) | [Medieval.txt](assets/licenses/Medieval.txt) |

The packs include the [CC0 1.0 Universal](https://creativecommons.org/publicdomain/zero/1.0/) dedication. Review the [local text](assets/licenses/CC0-1.0.txt) or the [official text](https://creativecommons.org/publicdomain/zero/1.0/legalcode.txt). It permits copying, modification and distribution, including commercial use. Review trademarks, patents and other parties' rights separately. Attribution records provenance and implies no endorsement.

## Files and processing

The [asset inventory](assets/SOURCES.json) records repositories, commits, notices, original paths, Git blob hashes and local SHA-256 digests. Use the repository, commit and path to recover an original file.

- The five characters retain their original skinning and embedded textures. The project adjusts head, hand, hip and leg transforms and the corresponding animation tracks. It keeps idle, run, interact and attack clips and hides extra accessories.
- Eleven scene models combine the original glTF files and binary buffers into GLBs. All use the unmodified `hexagons_medieval.png`.
- Buildings add weathered vertex colors, contact shadows and procedural walls, towers, roofs, flags, window lights and braziers. Both original trees remain available as import fixtures.

### Ironwood artwork

- [pack_characters.py](pack_characters.py) generates `army_Knight.glb`, `army_Mage.glb`, `army_Barbarian.glb`, `army_Skeleton_Mage.glb` and `army_Skeleton_Warrior.glb` from KayKit CC0 models. It merges adjacent opaque parts only when they share the same skin and material. The inventory records attribution and SHA-256 for both inputs and outputs.
- Bazel runs [mirror.py](mirror.py) on the original terrain, grass, rock and river models to generate `twin_ridge.glb`, `twin_underbrush.glb`, `twin_scree.glb` and `twin_crossings.glb`. The banks share rotated terrain pairs. Bridges and the river appear once. The inventory tracks inputs and outputs separately.
- [maneuvers.png](assets/maneuvers.png) contains original action and unit icons. The Frostcaller reuses the mage rig and the heavy unit uses the stone guardian model.
- `clash.wav`, `fall.wav` and `horn.wav` are original 32 kHz mono PCM effects synthesized with sine waves, envelopes and seeded noise. They contain no third-party samples.
- [treasures.png](assets/treasures.png) contains original equipment, consumable and supply icons. The terrain, camp, loot chest and animated stone guardian are original Ironwood assets, separate from the KayKit packs.
- `crossings.glb` contains water, ripples, banks, reeds and three wooden bridges. `beacon.glb`, `spring.glb`, `outpost.glb` and `caravan.glb` represent the beacon, spring, outpost and caravan. See [SOURCES.json](assets/SOURCES.json) for the provenance and hashes of this procedural geometry.
- `ridge.glb` and `underbrush.glb` contain procedural terrain, rocks and grass. `fir.glb` and `pine.glb` contain procedural conifers. `chassis.svg` is an original frame with copper trim.
- OpenAI ImageGen generated `portraits.png`, `commands.png`, `ground.png` and `iron.png` from the [original text prompts](ART.md) without reference images from other games. These assets have separate records and fall outside the KayKit CC0 dedication.
- The original vector assets `orders.svg` and `starfall.svg` cover 14 commands, two resource icons and the Starfall area effect.

## Software licenses

XRack code uses the repository's [MIT](../../LICENSE-MIT) or [Apache-2.0](../../LICENSE-APACHE) license. Third-party dependencies retain their own licenses. The CC0 notices above cover only the listed KayKit assets.

## Updating assets

Verify the publisher, version, permitted use and distribution terms before recording new files and changes. Run `bazel test //examples/ironwood:asset_licenses_test` to detect unregistered files, missing notices and changes. Hashes establish file identity. Consult the original notices for permissions.

## Procedural air units

The Rust `wing_mesh` function in [atlas.rs](atlas.rs) generates the patrol unit's body, gold spars, feathers and tail at runtime with per-face normals and vertex colors. UI and combat logic drive hit sparks, flight height and the auxiliary keep tower. The tower uses the KayKit model listed above.

[legends.png](assets/legends.png) is an original OpenAI ImageGen atlas created for Ironwood. [Prompt and provenance](ART.md#legendspng). The atlas uses no third-party game artwork.

### Hero variants

The CC0 [KayKit Adventurers](https://github.com/KayKit-Game-Assets/KayKit-Character-Pack-Adventures-1.0/tree/672074b73ba276876a19e8816ecdc5241817ab47) pack by Kay Lousberg supplies the Knight, Mage and [hooded Rogue](https://github.com/KayKit-Game-Assets/KayKit-Character-Pack-Adventures-1.0/blob/672074b73ba276876a19e8816ecdc5241817ab47/addons/kaykit_character_pack_adventures/Characters/gltf/Rogue_Hooded.glb). [License](assets/licenses/Adventures.txt) · [CC0 terms](assets/licenses/CC0-1.0.txt). The three hero meshes have custom head and shoulder geometry attached to the skeleton. The crown bands, layered pauldrons, chased metal and luminous glass inlays are original Ironwood additions. Weapon details follow the shield, wand and crossbow attachments. The Ranger uses a crossbow and a ranged attack animation. [author_heroes.py](author_heroes.py) generates the derivative meshes. [arcana.svg](assets/arcana.svg) contains original vector masks for nine spells and three attack effects.

Both new atlases were created with OpenAI ImageGen using original text prompts, without third-party game images. See [maneuvers](ART.md#maneuverspng), [treasures](ART.md#treasurespng) and the SHA-256 entries in [SOURCES.json](assets/SOURCES.json).
