//! Optional rules for Studio-authored Ironwood maps. The keep stores one
//! mirrored component. The serialized map travels with replays and peers.
use crate::{
    battle::{Battle, Body, Kind},
    maps,
    skirmish::{Arena, Side},
};
use std::io;
use xrack_ecs::{Component, EditError, Inspection, Reflect, Registry};
use xrack_game::{gameplay::Ability, map::WorldMap};

pub const NAME: &str = "IronwoodRules";

#[derive(Component, Reflect, Clone, Copy, Debug, PartialEq, Eq)]
pub struct Rules {
    #[inspect(label = "Gold", min = 0, max = 10000)]
    pub gold: i32,
    #[inspect(label = "Wood", min = 0, max = 10000)]
    pub lumber: i32,
    #[inspect(label = "XP", min = 0, max = 5400)]
    pub starting_xp: u32,
    #[inspect(label = "XP %", min = 10, max = 500)]
    pub xp_percent: u32,
    #[inspect(label = "Mana %", min = 25, max = 200)]
    pub mana_percent: u32,
    #[inspect(label = "CD %", min = 25, max = 200)]
    pub cooldown_percent: u32,
    #[inspect(label = "Rush s", min = 0, max = 900)]
    pub first_attack_seconds: u32,
    #[inspect(label = "Hit %", min = 25, max = 200)]
    pub hero_damage_percent: i32,
}

impl Default for Rules {
    fn default() -> Self {
        Self {
            gold: 500,
            lumber: 150,
            starting_xp: 0,
            xp_percent: 100,
            mana_percent: 100,
            cooldown_percent: 100,
            first_attack_seconds: 105,
            hero_damage_percent: 80,
        }
    }
}

#[derive(Default)]
pub struct IronwoodModule;
impl xrack_game::Plugin for IronwoodModule {
    fn build(self, _: &mut xrack_ecs::World, _: &mut xrack_ecs::Schedule) {}
}
impl xrack_game::GameModule for IronwoodModule {
    const ID: &'static str = "ironwood";
    fn register(registry: &mut Registry) -> Result<(), EditError> {
        register(registry)
    }
}

pub fn register(registry: &mut Registry) -> Result<(), EditError> {
    registry.register::<Rules>(NAME)
}

pub fn template(arena: Arena) -> io::Result<WorldMap> {
    let mut map = maps::template(arena)?;
    let keep = map
        .objects
        .iter()
        .find(|p| p.kind == "keep")
        .ok_or_else(|| io::Error::other("Missing keep"))?
        .id;
    let mut data = map.scene.components(keep).cloned().unwrap_or_default();
    data.insert(NAME.into(), Inspection::collect(&Rules::default()).stored);
    map.set_components(keep, data)?;
    validate(&map)?;
    Ok(map)
}

#[cfg(feature = "studio")]
pub fn studio_template(arena: Arena) -> io::Result<WorldMap> {
    use xrack_game_editor::logic::{ActorSource, NAME as ACTOR};
    let mut map = template(arena)?;
    let hero = map
        .objects
        .iter()
        .find(|o| o.kind == "hero")
        .ok_or_else(|| io::Error::other("Missing hero"))?
        .id;
    let actor = ActorSource {
        source: include_str!("Hero.xr").into(),
        shared: "scripts/Hero.xr".into(),
        ..Default::default()
    };
    let mut data = map.scene.components(hero).cloned().unwrap_or_default();
    data.insert(ACTOR.into(), Inspection::collect(&actor).stored);
    map.set_components(hero, data)?;
    validate(&map)?;
    Ok(map)
}

/// An optional practice level with the same recruitment, targeting and
/// combat rules as an authored match. Both sides start with all three heroes.
#[cfg(feature = "studio")]
pub fn training() -> io::Result<WorldMap> {
    let mut map = studio_template(Arena::Ford)?;
    map.place("frostcaller", [2750, 1700])?;
    map.place("ranger", [2750, 1900])?;
    validate(&map)?;
    Ok(map)
}

pub fn validate(map: &WorldMap) -> io::Result<()> {
    maps::validate(map)?;
    read(map).map(|_| ())
}

pub fn read(map: &WorldMap) -> io::Result<Option<Rules>> {
    let mut result = None;
    for p in &map.objects {
        let Some(fields) = map.scene.components(p.id).and_then(|c| c.get(NAME)) else {
            continue;
        };
        if p.kind != "keep" || result.is_some() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "Attach IronwoodRules only to the starting keep",
            ));
        }
        let rules = Rules::from_fields(fields).map_err(|e| {
            io::Error::new(io::ErrorKind::InvalidData, format!("Invalid {NAME}: {e}"))
        })?;
        result = Some(rules);
    }
    Ok(result)
}

// Cumulative thresholds. Level N costs 100*N XP beyond level N-1.
const THRESHOLDS: [u32; 10] = [0, 200, 500, 900, 1400, 2000, 2700, 3500, 4400, 5400];
pub fn level(xp: u32) -> u32 {
    THRESHOLDS.partition_point(|&limit| limit <= xp) as u32
}
pub fn progress(xp: u32) -> (u32, u32) {
    let n = (level(xp) as usize).min(9);
    (
        xp.min(5400) - THRESHOLDS[n - 1],
        THRESHOLDS[n] - THRESHOLDS[n - 1],
    )
}
fn base_reward(kind: Kind, hero_level: u32) -> u32 {
    use Kind::*;
    if kind.hero_index().is_some() {
        return [100, 120, 160, 220, 300, 400, 500, 600, 700, 800]
            [(hero_level.clamp(1, 10) - 1) as usize];
    }
    // Ironwood's unit tiers fit its smaller army and short travel distances.
    let tier = match kind.base() {
        Worker => 1,
        Guard | Archer | Wisp => 2,
        Mystic | Mender | Kite => 3,
        Tower | Altar | Rider | Golem => 4,
        Breaker => 5,
        Titan => 7,
        _ => return 0,
    };
    (2..=tier).fold(25, |xp, i| xp + 5 * i + 5)
}

impl Rules {
    pub fn mining_income(living: usize) -> i32 {
        match living {
            0..=50 => 100,
            51..=80 => 70,
            _ => 40,
        }
    }
    // Preserve the existing easy/normal/hard ratios. The setting is the
    // earliest normal sortie, never a ceasefire or a limit on defence.
    pub fn first_sortie(&self, original: u32) -> u32 {
        (original * self.first_attack_seconds * 20).div_ceil(1080)
    }
    pub(crate) fn physical_damage(&self, kind: Kind, raw: i32) -> i32 {
        if kind.hero_index().is_some() {
            ((raw.max(1) * self.hero_damage_percent + 50) / 100).max(1)
        } else {
            raw.max(1)
        }
    }
}

impl Battle {
    pub fn rules(&self) -> Option<Rules> {
        if self.arena != Arena::Custom {
            return None;
        }
        self.scenario.as_ref()?.1
    }
    pub fn apply_rules(&mut self) {
        let Some(rules) = self.rules() else { return };
        for faction in [&mut self.blue, &mut self.red] {
            faction.gold = rules.gold;
            faction.stock = rules.lumber;
            for hero in &mut faction.heroes {
                hero.melee = true;
                hero.mana = hero.max_mana();
                hero.experience = rules.starting_xp;
            }
        }
    }
    pub fn tune_spell(&self, mut ability: Ability) -> Ability {
        if let Some(r) = self.rules() {
            ability.cost =
                ((ability.cost * r.mana_percent + 50) / 100).min(crate::heroes::MELEE_MANA);
            ability.cooldown = (ability.cooldown * r.cooldown_percent + 50) / 100;
        }
        ability
    }
    pub fn share_experience(&mut self, side: Side, fallen: Body, rules: Rules) {
        let victim_level = fallen
            .kind
            .side()
            .zip(fallen.kind.hero_index())
            .map_or(1, |(team, i)| self.faction(team).heroes[i].level());
        let reward = base_reward(fallen.kind, victim_level);
        let mut live = Vec::with_capacity(3);
        for b in self.bodies() {
            if side.owns(b.kind)
                && let Some(i) = b.kind.hero_index()
                && self.unit(b.id).is_some_and(|u| u.hp > 0)
            {
                live.push((b, i, b.pos.dist(fallen.pos) <= 7.));
            }
        }
        let faction = self.faction(side);
        let solo = live.len() == 1 && !faction.heroes.iter().any(|h| h.revival > 0);
        let bonus = match (solo, faction.realm.tier) {
            (true, 2) => 115,
            (true, 3) => 130,
            _ => 100,
        };
        if live.iter().any(|v| v.2) {
            live.retain(|v| v.2);
        }
        let count = live.len() as u32;
        for (body, index, _) in live {
            let hero = &mut self.faction_mut(side).heroes[index];
            let before = hero.level();
            let (factor, cap) = if fallen.kind.neutral() {
                (
                    [80, 70, 62, 55]
                        .get((before - 1) as usize)
                        .copied()
                        .unwrap_or(0),
                    1400,
                )
            } else {
                (100, 5400)
            };
            if hero.experience >= cap {
                continue;
            }
            let award = reward * factor * bonus * rules.xp_percent / (count * 1_000_000);
            hero.experience = (hero.experience + award).min(cap);
            let gained = hero.level() - before;
            if gained > 0 {
                hero.mana = hero.max_mana();
                if let Some(unit) = self.edit(body.id) {
                    unit.hp = (unit.hp + 60 * gained as i32).min(body.kind.max_hp());
                }
                if side == Side::West {
                    self.hint = format!(
                        "{} · Level {} · +{} skill points",
                        body.kind.name(),
                        before + gained,
                        gained
                    );
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{battle::Pos, link, skirmish::Bot};

    fn game() -> io::Result<Battle> {
        Ok(Battle::from_layout(
            1,
            Arena::Custom,
            Bot::Passive,
            Some(maps::Scenario::new(template(Arena::Ford)?)?),
        ))
    }

    #[test]
    fn mirrored_rules_survive_restart_and_replay_without_changing_legacy_maps() -> io::Result<()> {
        let mut map = template(Arena::Forest)?;
        let id = map.objects.iter().find(|p| p.kind == "keep").unwrap().id;
        let rules = Rules {
            gold: 724,
            lumber: 231,
            starting_xp: 2000,
            xp_percent: 150,
            mana_percent: 50,
            cooldown_percent: 75,
            ..Rules::default()
        };
        map.set_components(
            id,
            [(NAME.into(), Inspection::collect(&rules).stored)].into(),
        )?;
        let scenario = maps::Scenario::new(map)?;
        let mut bytes = Vec::new();
        link::match_header(&mut bytes, 17, Some(&scenario))?;
        let mut battle = link::read_header(&mut bytes.as_slice())?;
        for _ in 0..2 {
            for player in [&battle.blue, &battle.red] {
                assert_eq!((player.gold, player.stock), (724, 231));
                assert_eq!(player.heroes[0].level(), 6);
                assert!(player.heroes[0].can_learn(3));
            }
            let ability = battle.ability(0, 0);
            assert_eq!((ability.cost, ability.cooldown), (15, 135));
            battle.input("restart", Pos::default(), Pos::default());
        }
        let legacy = maps::Scenario::new(maps::template(Arena::Ford)?)?;
        let old = Battle::from_layout(3, Arena::Custom, Bot::Passive, Some(legacy));
        assert_eq!((old.blue.gold, old.red.stock), (185, 145));
        assert_eq!(old.profile().progress(), (0, 90));
        Ok(())
    }

    #[test]
    fn creep_cap_split_remote_kills_and_ultimate_gate() -> io::Result<()> {
        let mut b = game()?;
        let mut fallen = b.hero().unwrap();
        fallen.kind = Kind::Titan;
        b.blue.heroes[0].experience = 900;
        b.grant_experience(Side::West, fallen, 0);
        assert_eq!(b.profile().experience, 1004);
        b.blue.heroes[0].experience = 1399;
        b.grant_experience(Side::West, fallen, 0);
        b.grant_experience(Side::West, fallen, 0);
        assert_eq!(b.profile().experience, 1400);
        assert!(!b.profile().can_learn(3));
        let other = b.spawn(Kind::Oracle, fallen.pos);
        b.grant_experience(Side::West, fallen, 0);
        assert_eq!(b.profile().experience, 1400);
        assert_eq!(b.blue.heroes[1].experience, 76);
        b.edit(other).unwrap().hp = 0;
        fallen.pos = Side::East.home();
        fallen.kind = Kind::Marshal;
        b.red.heroes[0].experience = 3500;
        b.grant_experience(Side::West, fallen, 0);
        assert_eq!(b.profile().experience, 2000);
        assert!(b.profile().can_learn(3));
        assert_eq!(b.profile().progress(), (0, 700));
        b.blue.heroes[0].experience = 5399;
        b.grant_experience(Side::West, fallen, 0);
        assert_eq!((b.profile().experience, b.profile().level()), (5400, 10));
        assert_eq!(b.profile().progress(), (1000, 1000));
        Ok(())
    }

    #[test]
    fn authored_spell_targets_and_income_breakpoints() -> io::Result<()> {
        use crate::battle::Status;
        assert_eq!(
            [0, 50, 51, 80, 81, 100].map(Rules::mining_income),
            [100, 100, 70, 70, 40, 40]
        );
        for (role, price) in [(1, 125), (2, 75)] {
            let mut battle = game()?;
            let source = battle.hero().unwrap().pos;
            let caster = battle.spawn(crate::heroes::ROLES[role], source);
            let hero = battle
                .bodies()
                .into_iter()
                .find(|v| v.id == caster)
                .unwrap();
            battle.blue.heroes[role].ranks[0] = 1;
            let spell = battle.ability(role, 0);
            assert_eq!((spell.cost, spell.cooldown), (price, 160));
            battle.cast_for(Side::West, hero, source, false);
            assert_eq!(battle.blue.heroes[role].mana, 300);
            let victim = battle.spawn(Kind::Marshal, source);
            let other = battle.spawn(Kind::Raider, Pos(source.0 + 1.1, source.1));
            battle.edit(victim).unwrap().hp = 1000;
            battle.edit(other).unwrap().hp = 1000;
            battle.cast_for(Side::West, hero, source, false);
            assert_eq!(battle.blue.heroes[role].mana, 300 - price);
            assert_eq!(battle.blue.heroes[role].cooldowns[0], 160);
            let status = battle.world.get::<Status>(victim).unwrap();
            if role == 1 {
                assert_eq!(status.chill, 40);
                assert_eq!(battle.world.get::<Status>(other).unwrap().chill, 80);
                assert_eq!(battle.unit(victim).unwrap().hp, 850);
                assert_eq!(battle.unit(other).unwrap().hp, 950);
            } else {
                assert_eq!(status.root, 60);
                assert_eq!(battle.world.get::<Status>(other).unwrap().root, 0);
                for _ in 0..60 {
                    battle
                        .simulation
                        .run_stage(xrack_ecs::Stage::Update, &mut battle.world)
                        .map_err(io::Error::other)?;
                }
                assert_eq!(battle.unit(victim).unwrap().hp, 955);
                assert!(battle.world.get::<Status>(victim).unwrap().vines.is_none());
            }
        }
        Ok(())
    }

    #[test]
    fn attack_modifiers_are_symmetric_and_do_not_weaken_creeps_or_soldiers() {
        let rules = Rules::default();
        assert_eq!(rules.first_sortie(1080), 2100);
        assert!(rules.first_sortie(820) < 2100 && rules.first_sortie(1320) > 2100);
        for hero in [
            Kind::Champion,
            Kind::Marshal,
            Kind::Oracle,
            Kind::Seer,
            Kind::Ranger,
            Kind::Huntress,
        ] {
            assert_eq!(rules.physical_damage(hero, 30), 24);
            assert_eq!(rules.physical_damage(hero, -1), 1);
        }
        for unit in [Kind::Guard, Kind::Titan, Kind::Archer] {
            assert_eq!(rules.physical_damage(unit, 30), 30);
        }
    }

    #[test]
    fn rules_reject_invalid_fields_and_wrong_owners() -> io::Result<()> {
        let mut map = template(Arena::Ford)?;
        let id = map.objects.iter().find(|p| p.kind == "keep").unwrap().id;
        let hero = map.objects.iter().find(|p| p.kind == "hero").unwrap().id;
        let original = map.scene.components(id).unwrap().clone();
        for (field, value) in [
            ("xp_percent", "0"),
            ("cooldown_percent", "4000000000"),
            ("gold", "10001"),
            ("unknown", "1"),
        ] {
            let mut data = original.clone();
            data.get_mut(NAME)
                .unwrap()
                .insert(field.into(), value.into());
            map.set_components(id, data)?;
            assert!(maps::Scenario::new(map.clone()).is_err(), "{field}");
        }
        map.set_components(id, Default::default())?;
        map.set_components(hero, original)?;
        assert!(maps::Scenario::new(map).is_err());
        Ok(())
    }
}
