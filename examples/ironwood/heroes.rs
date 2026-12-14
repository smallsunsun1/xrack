//! Persistent hero state is keyed by role. Object handles expire on death.
use crate::{
    battle::{Battle, Body, Kind},
    wilds::{Item, Relic},
};

pub(crate) const ROLES: [Kind; 2] = [Kind::Champion, Kind::Oracle];

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Hero {
    pub mana: u32,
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
            mana: 100,
            experience: 0,
            cooldowns: [0; 3],
            ultimate: false,
            revival: 0,
            ranks: [0; 3],
            bag: [None; 6],
        }
    }
}
impl Hero {
    pub fn level(&self) -> u32 {
        (1 + self.experience / 90).min(5)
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
        (self.level() as i32 - 1) * 6 + self.attack() + i32::from(self.ranks[2]) * 4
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
        match self {
            Self::Champion => Some(0),
            Self::Oracle => Some(1),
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
            .filter_map(|&id| self.world.get(id)?.component().kind.hero_index());
        if let Some(i) = selected.next()
            && selected.next().is_none()
        {
            self.choose_hero(i);
        }
    }
    pub fn hero_name(&self) -> &'static str {
        if self.active == 0 {
            "守望者"
        } else {
            "霜语者"
        }
    }
    pub fn spell_name(&self, support: bool) -> &'static str {
        [["星落", "春潮"], ["霜环", "星幕"]][self.active][usize::from(support)]
    }
    pub fn spell_cost(&self, support: bool) -> u32 {
        [[30, 40], [35, 35]][self.active][usize::from(support)]
    }
    pub fn skill_meta(&self, i: usize) -> (&'static str, i64, &'static str) {
        match (self.active, i) {
            (0, 0) => ("星落", 7, "区域伤害与短暂眩晕"),
            (0, 1) => ("春潮", 8, "立即治疗附近友军"),
            (1, 0) => ("霜环", 26, "区域伤害并减速 4 秒"),
            (1, 1) => ("星幕", 27, "为附近友军提供 6 秒护盾"),
            (_, 2) => ("铁腕", 21, "每级增加 4 点普通攻击"),
            (0, _) => ("战吼", 28, "周围友军攻击 +12，持续 10 秒"),
            _ => ("极夜", 29, "冻结周围敌军 3 秒并造成 85 点伤害"),
        }
    }
    pub fn learn_block(&self, i: usize) -> Option<&'static str> {
        if self.profile().rank(i) >= if i == 3 { 1 } else { 2 } {
            Some("已满级")
        } else if (i == 3 || self.profile().rank(i) == 1) && self.level() < 3 {
            Some("需 3 级")
        } else if self.profile().skill_points() == 0 {
            Some("没有技能点")
        } else {
            None
        }
    }
    pub fn learn(&mut self, i: usize) {
        if self.learn_block(i).is_some() {
            return;
        }
        let h = &mut self.blue.heroes[self.active];
        if i == 3 {
            h.ultimate = true;
        } else {
            h.ranks[i] += 1;
        }
        self.hint = format!(
            "{}学会了 {} 级{}",
            self.hero_name(),
            self.profile().rank(i),
            self.skill_meta(i).0
        );
    }
    pub fn grant_experience(&mut self, fallen: Body, points: u32) {
        for b in self.bodies() {
            let Some(i) = b.kind.hero_index() else {
                continue;
            };
            if b.pos.dist(fallen.pos) > 7.
                || !self.world.get(b.id).is_some_and(|n| n.component().hp > 0)
            {
                continue;
            }
            let h = &mut self.blue.heroes[i];
            let before = h.level();
            h.experience += points;
            let level = h.level();
            if level > before {
                h.mana = 100;
                if let Some(unit) = self.edit(b.id) {
                    unit.hp = (unit.hp + 60).min(b.kind.max_hp());
                }
                self.hint = format!("{}提升至 {} 级 · 获得 1 技能点", b.kind.name(), level);
            }
        }
    }
}
