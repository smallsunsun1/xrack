//! Persistent hero state is keyed by role. Object handles expire on death.
use crate::{
    battle::{Battle, Body, Kind},
    skirmish::Side,
    wilds::{Item, Relic},
};

pub(crate) const ROLES: [Kind; 3] = [Kind::Champion, Kind::Oracle, Kind::Ranger];

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Hero {
    pub classic: bool,
    pub item_cd: [u32; 2],
    pub mana: u32,
    pub summon_cd: u32,
    pub experience: u32,
    pub cooldowns: [u32; 3],
    pub ultimate: bool,
    pub revival: u32,
    pub ranks: [u8; 3],
    pub bag: [Option<Item>; 6],
}

impl Default for Hero {
    fn default() -> Self {
        Self {
            classic: false,
            item_cd: [0; 2],
            mana: 100,
            summon_cd: 0,
            experience: 0,
            cooldowns: [0; 3],
            ultimate: false,
            revival: 0,
            ranks: [0; 3],
            bag: [None; 6],
        }
    }
}
pub const SKILLS: [(&str, &str, usize, usize); 9] = [
    ("starfall", "守望者    Q   星落", 0, 0),
    ("spring", "守望者    W   春潮", 0, 1),
    ("rally", "守望者    R   战吼", 0, 3),
    ("frost", "霜语者    Q   霜环", 1, 0),
    ("ward", "霜语者    W   星幕", 1, 1),
    ("winter", "霜语者    R   极夜", 1, 3),
    ("snare", "巡林使    Q   藤缚", 2, 0),
    ("tailwind", "巡林使    W   顺风", 2, 1),
    ("renewal", "巡林使    R   复苏林", 2, 3),
];
pub fn spell(hero: usize, slot: usize) -> xrack_game::gameplay::Ability {
    let (cost, cooldown) = match (hero, slot) {
        (0, 0) => (30, 180),
        (0, 1) => (40, 300),
        (1, 0) => (35, 220),
        (1, 1) => (35, 280),
        (2, 0) => (28, 160),
        (2, 1) => (32, 240),
        (2, 3) => (70, 800),
        (_, 3) => (60, 900),
        _ => (0, 0),
    };
    xrack_game::gameplay::Ability { cost, cooldown }
}

impl Hero {
    pub fn max_rank(&self, i: usize) -> u8 {
        if i == 3 {
            1
        } else if self.classic {
            2
        } else {
            3
        }
    }
    pub fn max_level(&self) -> u32 {
        if self.classic { 5 } else { 10 }
    }
    pub fn learn_block(&self, i: usize) -> Option<&'static str> {
        if i >= 4 || self.rank(i) >= self.max_rank(i) {
            Some("已满级")
        } else if (i == 3 || self.rank(i) == 1) && self.level() < 3 {
            Some("需 3 级")
        } else if self.rank(i) == 2 && self.level() < 5 {
            Some("需 5 级")
        } else if self.skill_points() == 0 {
            Some("没有技能点")
        } else {
            None
        }
    }
    pub fn can_learn(&self, i: usize) -> bool {
        i < 4 && self.learn_block(i).is_none()
    }
    pub fn learn(&mut self, i: usize) {
        if !self.can_learn(i) {
            return;
        }
        if i == 3 {
            self.ultimate = true;
        } else {
            self.ranks[i] += 1;
        }
    }

    pub fn level(&self) -> u32 {
        (1 + self.experience / 90).min(self.max_level())
    }
    pub fn count(&self, relic: Relic) -> usize {
        self.bag
            .iter()
            .flatten()
            .filter(|item| item.relic == relic)
            .count()
    }
    pub fn sight(&self) -> usize {
        self.count(Relic::Lens) * 2
    }
    pub fn attack(&self) -> i32 {
        (self.count(Relic::Fang) * 6 + self.count(Relic::Ember) * 10) as i32
    }
    pub fn bonus(&self) -> i32 {
        (self.level().min(5) as i32 - 1) * 6
            + self.level().saturating_sub(5) as i32 * 3
            + self.attack()
            + i32::from(self.ranks[2]) * 4
    }
    pub fn armor(&self) -> i32 {
        self.count(Relic::Hide) as i32 * 3
    }
    pub fn rank(&self, i: usize) -> u8 {
        match i {
            0..=2 => self.ranks[i],
            _ => u8::from(self.ultimate),
        }
    }
    pub fn skill_points(&self) -> u32 {
        self.level().saturating_sub(
            u32::from(self.ultimate) + self.ranks.iter().copied().map(u32::from).sum::<u32>(),
        )
    }
}

impl Kind {
    pub fn hero_index(self) -> Option<usize> {
        match self.base() {
            Self::Champion => Some(0),
            Self::Oracle => Some(1),
            Self::Ranger => Some(2),
            _ => None,
        }
    }
}

impl Battle {
    pub fn profile(&self) -> &Hero {
        &self.blue.heroes[self.active]
    }
    pub fn active_kind(&self) -> Kind {
        ROLES[self.active]
    }
    pub fn hero(&self) -> Option<Body> {
        self.bodies()
            .into_iter()
            .find(|v| v.kind == self.active_kind())
    }
    pub fn reserved(&self) -> usize {
        self.blue.reserved()
    }
    pub fn choose_hero(&mut self, i: usize) {
        if self.active != i {
            self.training.selling = false;
            self.blast = false;
            self.active = i;
        }
    }
    /// A single hero in a selection takes command. A mixed group containing
    /// both heroes preserves the currently active hero.
    pub fn sync_hero(&mut self) {
        let mut selected = self
            .picked
            .iter()
            .filter_map(|&id| self.unit(id)?.kind.hero_index());
        if let Some(i) = selected.next()
            && selected.next().is_none()
        {
            self.choose_hero(i);
        }
    }
    pub fn hero_name(&self) -> &'static str {
        ["守望者", "霜语者", "巡林使"][self.active]
    }
    pub fn spell_name(&self, support: bool) -> &'static str {
        [["星落", "春潮"], ["霜环", "星幕"], ["藤缚", "顺风"]][self.active][usize::from(support)]
    }
    pub fn ability(&self, hero: usize, slot: usize) -> xrack_game::gameplay::Ability {
        if !self.classic
            && self.arena == crate::skirmish::Arena::Workshop
            && let Some(map) = &self.scenario
            && let Some(&(name, _, _, _)) = SKILLS.iter().find(|s| s.2 == hero && s.3 == slot)
            && let Some(ability) = map.map().scene.abilities.get(name)
        {
            return *ability;
        }
        spell(hero, slot)
    }
    pub fn spell_cost(&self, support: bool) -> u32 {
        self.ability(self.active, usize::from(support)).cost
    }
    pub fn skill_meta(&self, i: usize) -> (&'static str, i64, &'static str) {
        match (self.active, i) {
            (0, 0) => ("星落", 7, "区域伤害与短暂眩晕"),
            (0, 1) => ("春潮", 8, "立即治疗附近友军"),
            (1, 0) => ("霜环", 26, "区域伤害并减速 4 秒"),
            (1, 1) => ("星幕", 27, "为附近友军提供 6 秒护盾"),
            (2, 0) => ("藤缚", 26, "范围伤害并定身 2 秒"),
            (2, 1) => ("顺风", 24, "友军移速提高 30%，持续 6 秒"),
            (2, 3) => ("复苏林", 8, "净化并治疗附近友军 110 生命"),
            (_, 2) => ("铁腕", 21, "每级增加 4 点普通攻击"),
            (0, _) => ("战吼", 28, "周围友军攻击 +12，持续 10 秒"),
            _ => ("极夜", 29, "冻结周围敌军 3 秒并造成 85 点伤害"),
        }
    }
    pub fn learn_block(&self, i: usize) -> Option<&'static str> {
        self.profile().learn_block(i)
    }
    pub fn learn(&mut self, i: usize) {
        if self.learn_block(i).is_some() {
            return;
        }
        self.blue.heroes[self.active].learn(i);
        self.hint = format!(
            "{}学会了 {} 级{}",
            self.hero_name(),
            self.profile().rank(i),
            self.skill_meta(i).0
        );
    }
    pub fn grant_experience(&mut self, side: Side, fallen: Body, points: u32) {
        for b in self.bodies() {
            if !side.owns(b.kind) {
                continue;
            }
            let Some(i) = b.kind.base().hero_index() else {
                continue;
            };
            if b.pos.dist(fallen.pos) > 7. || !self.unit(b.id).is_some_and(|n| n.hp > 0) {
                continue;
            }
            let h = &mut self.faction_mut(side).heroes[i];
            let before = h.level();
            h.experience += points;
            let level = h.level();
            if level > before {
                h.mana = 100;
                if let Some(unit) = self.edit(b.id) {
                    unit.hp = (unit.hp + 60).min(b.kind.max_hp());
                }
                if side == Side::West {
                    self.hint = format!("{}提升至 {} 级 · 获得 1 技能点", b.kind.name(), level);
                }
            }
        }
    }
}
