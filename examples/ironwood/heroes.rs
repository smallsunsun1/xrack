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
    pub melee: bool,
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
            melee: false,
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
    ("starfall", "Warden    Q   Starfall", 0, 0),
    ("spring", "Warden    W   Spring Tide", 0, 1),
    ("rally", "Warden    R   War Cry", 0, 3),
    ("frost", "Frostcaller    Q   Frost Ring", 1, 0),
    ("ward", "Frostcaller    W   Star Veil", 1, 1),
    ("winter", "Frostcaller    R   Polar Night", 1, 3),
    ("snare", "Ranger    Q   Entangle", 2, 0),
    ("tailwind", "Ranger    W   Tailwind", 2, 1),
    ("renewal", "Ranger    R   Revival grove", 2, 3),
];
pub fn spell(hero: usize, slot: usize, melee: bool) -> xrack_game::gameplay::Ability {
    let (cost, cooldown) = match (hero, slot) {
        (0, 0) => (30, 180),
        (0, 1) => (40, 300),
        (1, 0) if melee => (125, 160),
        (2, 0) if melee => (75, 160),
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

pub const MELEE_MANA: u32 = 300;
impl Hero {
    pub fn max_mana(&self) -> u32 {
        if self.melee { MELEE_MANA } else { 100 }
    }
    pub fn cast_range(&self, index: usize) -> f64 {
        if self.melee && (index == 1 || (index == 2 && self.rank(0) == 3)) {
            8.
        } else {
            6.
        }
    }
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
            Some("Max level")
        } else if self.melee && i == 3 && self.level() < 6 {
            Some("Requires level 6")
        } else if (i == 3 || self.rank(i) == 1) && self.level() < 3 {
            Some("requires 3 levels")
        } else if self.rank(i) == 2 && self.level() < 5 {
            Some("requires 5 levels")
        } else if self.skill_points() == 0 {
            Some("No skill points")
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
        if self.melee {
            crate::balance::level(self.experience)
        } else {
            (1 + self.experience / 90).min(self.max_level())
        }
    }
    pub fn progress(&self) -> (u32, u32) {
        if self.melee {
            crate::balance::progress(self.experience)
        } else {
            (
                if self.level() == self.max_level() {
                    90
                } else {
                    self.experience % 90
                },
                90,
            )
        }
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
        ["Warden", "Frostcaller", "Ranger"][self.active]
    }
    pub fn spell_name(&self, support: bool) -> &'static str {
        [
            ["Starfall", "Spring Tide"],
            ["Frost Ring", "Star Veil"],
            ["Entangle", "Tailwind"],
        ][self.active][usize::from(support)]
    }
    pub fn ability(&self, hero: usize, slot: usize) -> xrack_game::gameplay::Ability {
        if !self.classic
            && self.arena == crate::skirmish::Arena::Custom
            && let Some(map) = &self.scenario
            && let Some(&(name, _, _, _)) = SKILLS.iter().find(|s| s.2 == hero && s.3 == slot)
            && let Some(ability) = map.map().scene.abilities.get(name)
        {
            return self.tune_spell(*ability);
        }
        self.tune_spell(spell(hero, slot, self.rules().is_some()))
    }
    pub fn spell_cost(&self, support: bool) -> u32 {
        self.ability(self.active, usize::from(support)).cost
    }
    pub fn skill_meta(&self, i: usize) -> (&'static str, i64, &'static str) {
        let icon = 40 + (self.active * 4 + i) as i64;
        let (name, detail) = match (self.active, i) {
            (0, 0) => ("Starfall", "Area damage and brief stun"),
            (0, 1) => ("Spring Tide", "Heal nearby allies now"),
            (1, 0) if self.profile().melee => {
                ("Frost Ring", "Strike one enemy and chill nearby enemies")
            }
            (2, 0) if self.profile().melee => (
                "Entangle",
                "Bind one ground enemy and deal damage each second",
            ),
            (1, 0) => ("Frost Ring", "Area damage and slow for 4 s"),
            (1, 1) => ("Star Veil", "Shield nearby allies for 6 s"),
            (2, 0) => ("Entangle", "Area damage and root for 2 s"),
            (2, 1) => ("Tailwind", "Allies move 30% faster for 6 s"),
            (2, 3) => ("Revival Grove", "Cleanse allies and restore 110 health"),
            (_, 2) => ("Iron Fist", "+4 attack damage per level"),
            (0, _) => ("War Cry", "Allies gain 12 attack for 10 s"),
            _ => ("Polar Night", "Freeze enemies for 3 s and deal 85 damage"),
        };
        (name, icon, detail)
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
            "{} learned {} levels {}",
            self.hero_name(),
            self.profile().rank(i),
            self.skill_meta(i).0
        );
    }
    pub fn grant_experience(&mut self, side: Side, fallen: Body, points: u32) {
        if let Some(rules) = self.rules() {
            self.share_experience(side, fallen, rules);
            return;
        }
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
                h.mana = h.max_mana();
                if let Some(unit) = self.edit(b.id) {
                    unit.hp = (unit.hp + 60).min(b.kind.max_hp());
                }
                if side == Side::West {
                    self.hint = format!(
                        "{} Upgraded to {} levels · Gained 1 Skill points",
                        b.kind.name(),
                        level
                    );
                }
            }
        }
    }
}
