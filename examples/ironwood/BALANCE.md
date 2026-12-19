# Ironwood melee tuning

New Studio projects attach `IronwoodRules` to the starting keep. Both factions
read that component. The built-in quick skirmish and maps without it keep their
short-match tuning. This document covers the authored melee profile only.

## Public reference points

| System | Reference | Ironwood interpretation |
| --- | --- | --- |
| Mining | [Blizzard upkeep](https://classic.battle.net/war3/basics/upkeep.shtml) | 100% through 50 supply, 70% at 51–80, 40% above 80. Only gold deliveries are affected. Each living mobile unit counts once. Summons and training queues do not contribute to the mining rate. |
| Frost Ring | [Blizzard classic spell table](https://classic.battle.net/war3/undead/units/lich.shtml) | 125 mana, 8 s cooldown, 100 direct damage plus 50/100/150 splash. Chill lasts 4/6/8 s on units and 2/3/4 s on heroes. Ironwood uses an 8-tile cast range and a 2-tile radius. |
| Entangle | [Liquipedia ability variants, first hero entry](https://liquipedia.net/warcraft/Entangling_Roots) | 75 mana, 8 s cooldown, 15/20/30 damage per second. A single ground target is immobilized for 9/17/25 s or 3/4/6 s for heroes. Range is 6/6/8 tiles. |

These sources describe different rulesets. They do not establish a particular
current patch. Ironwood retains its own heroes, HP, movement scale, resources,
economy, artwork, spells, and faction abilities. Numbers are raw values before
shields, upgrades and scene-specific tuning. Ordinary units use Ironwood's
mobile and air flags for eligibility.

## Editing and verification

- Open the keep inspector to edit gold, lumber, progression, attack timing,
  damage, mana and cooldown percentages. The starter map uses 500 gold,
  150 lumber and 300 mana per hero. Normal skills can be learned at levels
  1, 3 and 5, with the ultimate available at 6.
- A map may override the base cost and cooldown in its ability table.
  The keep multipliers apply last. Mana is capped at the actual pool size.
  Cast validation runs before payment. Rejected casts preserve mana and timers.
- Timers run at 20 battle steps per second. Linked XRack actor scripts run
  at 50 fixed steps per second. Each player advances the script clock once
  after both seats submit their orders. Visual interpolation never spends mana.
- Run `bazel test --config=fast-ui //examples/ironwood:simulation_test` for
  target selection, damage, cooldowns, XP thresholds and mining breakpoints.
  `//examples/ironwood:studio_test` covers two levels sharing a source file,
  full and incremental builds, and refusal of malformed scripts.
