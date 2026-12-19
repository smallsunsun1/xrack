//! Neutral packs and the hero's six-slot inventory. All rolls happen in
//! simulation order, including when a spectator is replaying the match.
use crate::battle::{Battle, Body, Kind, Order, Pos};
use crate::battle::{Status, Unit};
use xrack_ecs::Entity;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(i64)]
pub(crate) enum Relic {
    Fang,
    Hide,
    Lens,
    Boots,
    Ember,
    Heart,
    Tonic,
    Dew,
    Drum,
    Return,
    Veil,
    Bell,
}
use Relic::*;

impl Relic {
    pub fn name(self) -> &'static str {
        match self {
            Fang => "Moon charm",
            Hide => "Rock armor",
            Lens => "Hawkstone",
            Boots => "Wind boots",
            Ember => "Ember Seal",
            Heart => "Ivy Heart",
            Tonic => "Red dew",
            Dew => "Blue dew",
            Drum => "Wind drum",
            Return => "Recall seal",
            Veil => "Mist charm",
            Bell => "Spring bell",
        }
    }
    pub fn effect(self) -> &'static str {
        match self {
            Fang => "Attack +6",
            Hide => "Damage reduced per hit 3",
            Lens => "Vision +2 cells",
            Boots => "Move speed +15%",
            Ember => "Attack +10, Q Damage +20",
            Heart => "Regen per second 6 Health",
            Tonic => "Use to restore 100 Health",
            Dew => "Use to restore 60 Mana",
            Drum => "Nearby allies 7 s movement speed +30%",
            Return => "Channel for 2 s to recall up to 5 nearby allies",
            Veil => "75 shield 7 s · Cooldown 30 s",
            Bell => "Group heal 38 and cleanse · Cooldown 24 s",
        }
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Item {
    pub relic: Relic,
    pub tier: u8,
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Drop {
    pub id: u32,
    pub pos: Pos,
    pub item: Item,
    pub known: bool,
}
#[derive(Clone, Copy)]
pub(crate) struct Camp {
    pub pos: Pos,
    pub name: &'static str,
    pub tier: u8,
    pub alive: usize,
    pub known: bool,
    pub seen_cleared: bool,
    pub quarry: Option<Entity>,
    pub dormant: bool,
    pub windup: u32,
    pub warning: Pos,
    pub recharge: u32,
    pub pair: u64,
}

#[derive(Clone)]
pub(crate) struct Wilds {
    pub camps: [Camp; 8],
    pub drops: Vec<Drop>,
    pub next: usize,
    pub seed: u64,
    serial: u32,
}
impl Wilds {
    pub fn new(seed: u64) -> Self {
        Self {
            seed,
            serial: 0,
            drops: vec![],
            next: 0,
            camps: std::array::from_fn(|i| {
                let (p, names, tier) = [
                    (Pos(-14., -8.9), ["Pinesmoke", "Whitefir"], 0),
                    (Pos(-14., 9.05), ["Southwatch", "Northwatch"], 1),
                    (Pos(-24.2, -10.8), ["Crow Ridge", "Redstone"], 2),
                    (Pos(-7.25, -15.), ["Starfall Peak", "Moonstone"], 1),
                ][i / 2];
                Camp {
                    pos: crate::skirmish::Side::ALL[i % 2].position(p),
                    name: names[i % 2],
                    tier,
                    alive: 2 + tier as usize,
                    known: false,
                    seen_cleared: false,
                    quarry: None,
                    dormant: false,
                    windup: 0,
                    warning: p,
                    recharge: 0,
                    pair: (i / 2) as u64,
                }
            }),
        }
    }
    // SplitMix64 uses explicit wrapping arithmetic on every target.
    pub fn roll(&mut self) -> u64 {
        Self::mix(&mut self.seed)
    }
    fn mix(seed: &mut u64) -> u64 {
        *seed = seed.wrapping_add(0x9e3779b97f4a7c15);
        let mut n = *seed;
        n = (n ^ (n >> 30)).wrapping_mul(0xbf58476d1ce4e5b9);
        n = (n ^ (n >> 27)).wrapping_mul(0x94d049bb133111eb);
        n ^ (n >> 31)
    }
    pub fn leave(&mut self, item: Item, pos: Pos) {
        self.serial += 1;
        self.drops.push(Drop {
            id: self.serial,
            known: false,
            pos,
            item,
        });
    }
    fn spoils(&mut self, camp: Camp) -> Item {
        let pool: &[Relic] = match camp.tier {
            0 => &[Fang, Hide, Lens, Boots],
            1 => &[Heart, Hide, Fang, Ember],
            _ => &[Ember, Heart],
        };
        // Mirrored camps have the same loot regardless of clear order.
        let mut rolls = self.seed ^ camp.pair.wrapping_mul(0x517cc1b727220a95);
        let sign = if camp.pos.0 < 0. { 1. } else { -1. };
        let relic = pool[(Self::mix(&mut rolls) % pool.len() as u64) as usize];
        let item = Item {
            relic,
            tier: match relic {
                Ember => 2,
                Heart | Hide => 1,
                _ => 0,
            },
        };
        self.leave(item, Pos(camp.pos.0 - sign * 1.12, camp.pos.1));
        if camp.tier == 2 || Self::mix(&mut rolls) % 100 < 35 {
            let relic = if Self::mix(&mut rolls) & 1 == 0 {
                Tonic
            } else {
                Dew
            };
            self.leave(
                Item { relic, tier: 0 },
                Pos(camp.pos.0 + sign * 1.6, camp.pos.1 + sign * 0.55),
            );
        }
        item
    }
}

pub fn guards(center: Pos, tier: u8, mirror: bool) -> impl Iterator<Item = (Kind, Pos)> {
    let formation = [(-0.76, 0.18), (0.76, 0.18), (0., -0.98), (0., 1.26)];
    formation
        .into_iter()
        .take(2 + usize::from(tier))
        .enumerate()
        .map(move |(i, (dx, dz))| {
            let kind = match (i, tier) {
                (0, 2) => Kind::Titan,
                (0, 1) | (1, 2) => Kind::Golem,
                _ => Kind::Wisp,
            };
            let sign = if mirror { -1. } else { 1. };
            (kind, Pos(center.0 + sign * dx, center.1 + sign * dz))
        })
}

impl Battle {
    pub fn populate(&mut self) {
        for (index, camp) in self.wilds.camps.into_iter().enumerate() {
            for (kind, pos) in guards(camp.pos, camp.tier, index % 2 == 1) {
                let id = self.spawn(kind, pos);
                if let Some(unit) = self.edit(id) {
                    unit.den = Some((index, pos));
                }
            }
        }
    }
    pub fn alert_camps(&mut self, bodies: &[Body]) {
        let night = self.night() > 0.65;
        for camp in &mut self.wilds.camps {
            if camp.alive == 0 {
                continue;
            }
            camp.dormant = night && camp.quarry.is_none();
            let range = if camp.dormant { 1.8 } else { 3.6 };
            let valid = |b: &Body| {
                !b.kind.neutral()
                    && !b.kind.air()
                    && !b.kind.resource()
                    && b.pos.dist(camp.pos) <= 5.8
                    && self.blue.vision.line(camp.pos, b.pos, false)
            };
            if bodies.iter().any(|b| Some(b.id) == camp.quarry && valid(b)) {
                continue;
            }
            camp.quarry = bodies
                .iter()
                .filter(|b| valid(b) && b.pos.dist(camp.pos) <= range)
                .min_by_key(|b| (b.pos.dist(camp.pos) * 100.) as u32)
                .map(|b| b.id);
            camp.dormant = night && camp.quarry.is_none();
        }
    }
    // Healing and the titan's delayed stomp belong to the living leader.
    // Resolve after target selection, before movement. The impact is fixed
    // in the world so leaving its radius is a meaningful counter.
    pub fn camp_abilities(&mut self, bodies: &[Body]) {
        for i in 0..self.wilds.camps.len() {
            let mut camp = self.wilds.camps[i];
            if camp.alive == 0 || camp.tier == 0 {
                continue;
            }
            camp.recharge = camp.recharge.saturating_sub(1);
            let leader = if camp.tier == 2 {
                Kind::Titan
            } else {
                Kind::Golem
            };
            let alive = bodies.iter().find(|b| {
                b.kind == leader
                    && self.unit(b.id).is_some_and(|n| {
                        let u = n;
                        u.hp > 0
                            && self.world.get::<Status>(b.id).is_some_and(|s| s.stun == 0)
                            && u.den.is_some_and(|(index, _)| index == i)
                    })
            });
            let target = bodies.iter().find(|b| Some(b.id) == camp.quarry);
            if let (Some(boss), Some(target)) = (alive, target) {
                if camp.windup > 0 {
                    camp.windup -= 1;
                    if camp.windup == 0 {
                        for body in bodies.iter().filter(|v| {
                            v.kind.side().is_some()
                                && v.kind.mobile()
                                && !v.kind.air()
                                && v.pos.dist(camp.warning) <= 2.
                        }) {
                            let seen = self.blue.vision.sees(body.pos);
                            if let Some((u, effects)) =
                                self.world.get_pair_mut::<Unit, Status>(body.id)
                            {
                                let absorbed = 28 - effects.hurt(u, 28, false, self.expanded);
                                u.last_hit = None;
                                effects.stun = effects.stun.max(10);
                                effects.flash = 4;
                                if seen && absorbed < 28 {
                                    self.numbers.push(crate::battle::CombatText {
                                        pos: body.pos,
                                        amount: absorbed - 28,
                                        age: 0,
                                    });
                                }
                            }
                        }
                        camp.recharge = 140;
                    }
                } else if camp.recharge == 0 && boss.pos.dist(target.pos) < 3.6 {
                    if camp.tier == 2 {
                        camp.warning = target.pos;
                        camp.windup = 24;
                    } else {
                        let wounded = bodies
                            .iter()
                            .filter(|v| v.kind.neutral() && v.pos.dist(boss.pos) <= 3.)
                            .filter_map(|v| {
                                let u = self.unit(v.id)?;
                                (u.hp > 0
                                    && u.hp < v.kind.max_hp()
                                    && u.den.is_some_and(|(index, _)| index == i))
                                .then_some((v, v.kind.max_hp() - u.hp))
                            })
                            .max_by_key(|(_, missing)| *missing);
                        if let Some((ally, missing)) = wounded {
                            let heal = missing.min(32);
                            if let Some(u) = self.edit(ally.id) {
                                u.hp += heal;
                            }
                            if self.blue.vision.sees(ally.pos) {
                                self.numbers.push(crate::battle::CombatText {
                                    pos: ally.pos,
                                    amount: heal,
                                    age: 0,
                                });
                            }
                            camp.recharge = 140;
                        }
                    }
                }
            } else if camp.windup > 0 {
                camp.windup = 0;
                camp.recharge = 60;
            }
            self.wilds.camps[i] = camp;
        }
    }

    pub fn camp_loss(&mut self, index: usize) {
        let camp = &mut self.wilds.camps[index];
        camp.alive -= 1;
        if camp.alive == 0 {
            camp.seen_cleared = self.blue.vision.sees(camp.pos);
            let camp = *camp;
            let item = self.wilds.spoils(camp);
            if self.blue.vision.sees(camp.pos) {
                self.hint = format!(
                    "{} Cleared  ·  {}  ·  G or right-click to collect",
                    camp.name,
                    item.relic.name()
                );
            }
        }
    }
    pub fn pickup(&mut self, id: u32, actor: Body) -> bool {
        let Some(owner) = actor.kind.hero_index() else {
            return true;
        };
        let pos = actor.pos;
        let Some(i) = self.wilds.drops.iter().position(|d| d.id == id) else {
            return true;
        };
        if self.wilds.drops[i].pos.dist(pos) > 1.28 {
            return false;
        }
        let Some(side) = actor.kind.side() else {
            return true;
        };
        let item = self.wilds.drops[i].item;
        let Some(slot) = self.faction_mut(side).heroes[owner]
            .bag
            .iter_mut()
            .find(|v| v.is_none())
        else {
            if side == crate::skirmish::Side::West {
                self.hint =
                    "Inventory full. Right-click an item to drop it, then press G to collect."
                        .into();
            }
            return true;
        };
        *slot = Some(item);
        self.wilds.drops.remove(i);
        if side == crate::skirmish::Side::East {
            return true;
        }
        self.hint = format!(
            "Collect {}  ·  {}  ·  Right-click to drop",
            item.relic.name(),
            item.relic.effect()
        );
        true
    }
    pub fn recover(&mut self, id: u32, queue: bool) {
        let Some(hero) = self.hero() else {
            self.hint = "Revive the hero before pickup".into();
            return;
        };
        let Some(drop) = self
            .wilds
            .drops
            .iter()
            .find(|d| d.id == id && (d.known || self.blue.vision.sees(d.pos)))
            .copied()
        else {
            return;
        };
        if self.blue.heroes[self.active]
            .bag
            .iter()
            .all(Option::is_some)
        {
            self.hint = "Inventory full  ·  Right-click an item to drop".into();
            return;
        }
        self.hint = format!(
            "{} Moving to collect {}",
            self.hero_name(),
            drop.item.relic.name()
        );
        self.marker = Some((drop.pos, self.tick + 20));
        if let Some(unit) = self.edit(hero.id) {
            if queue {
                if !unit.enqueue(Order::Loot(id)) {
                    self.hint = "Hero queue full  ·  Pickup not queued".into();
                }
            } else {
                unit.command(Order::Loot(id));
            }
        }
    }
    pub fn use_slot(&mut self, index: usize, discard: bool) {
        let Some(item) = self.blue.heroes[self.active]
            .bag
            .get(index)
            .copied()
            .flatten()
        else {
            self.hint = "Space  ·  After clearing the camp press G Collect loot".into();
            return;
        };
        let Some(hero) = self.hero() else {
            self.hint = "Hero reviving".into();
            return;
        };
        if self.paused {
            return;
        }
        if self
            .world
            .get::<Status>(hero.id)
            .is_some_and(|s| s.recall.is_some())
        {
            self.hint = "Channeling recall · Move canceled".into();
            return;
        }
        if self.training.selling && !discard {
            self.sell_slot(index);
            return;
        }
        if discard && self.field_orders && self.item_cooling(item.relic) {
            self.hint = "Item on cooldown. Cannot drop now".into();
            return;
        }
        if discard {
            // Keep the item on the same bank. Dropping never destroys it.
            let bodies = self.bodies();
            let point = (0..12)
                .map(|i| {
                    let a = std::f64::consts::TAU * f64::from(i) / 12.;
                    Pos(hero.pos.0 - 1.15 * a.cos(), hero.pos.1 + 1.15 * a.sin()).clamp()
                })
                .find(|p| {
                    self.surface.cross(hero.pos, *p, 0.15)
                        && self.blue.vision.sees(*p)
                        && bodies.iter().all(|b| p.dist(b.pos) > b.radius + 0.22)
                        && self.wilds.drops.iter().all(|d| p.dist(d.pos) > 1.05)
                })
                .unwrap_or(hero.pos);
            self.wilds.leave(item, point);
            self.hint = format!("Drop {}  ·  G Can be collected again", item.relic.name());
        } else {
            match item.relic {
                Veil | Bell => {
                    let slot = usize::from(item.relic == Bell);
                    if self.profile().item_cd[slot] != 0
                        || self.world.get::<Status>(hero.id).is_none_or(|s| s.stun > 0)
                    {
                        self.hint = "Item cooling down or hero stunned".into();
                        return;
                    }
                    let paired = self.expedition
                        && self.profile().count(Veil) > 0
                        && self.profile().count(Bell) > 0;
                    if slot == 0 {
                        if let Some(s) = self.world.get_mut::<Status>(hero.id) {
                            s.barrier = s.barrier.max(if paired { 95 } else { 75 });
                            s.ward_time = s.ward_time.max(140);
                        }
                    } else {
                        for b in self.bodies().into_iter().filter(|b| {
                            b.kind.friendly() && b.kind.mobile() && b.pos.dist(hero.pos) <= 3.5
                        }) {
                            if let Some((u, s)) = self.world.get_pair_mut::<Unit, Status>(b.id) {
                                s.root = 0;
                                s.stun = 0;
                                s.chill = 0;
                                u.hp = (u.hp + if paired { 50 } else { 38 }).min(u.kind.max_hp());
                            }
                        }
                    }
                    self.blue.heroes[self.active].item_cd[slot] = if slot == 0 { 600 } else { 480 };
                    self.pulses.push(crate::battle::Pulse {
                        caster: None,
                        at: hero.pos,
                        age: 0,
                        heal: true,
                        frost: slot == 0,
                        ultimate: false,
                    });
                    self.hint = if paired {
                        format!(
                            "Resonance · {} · {}",
                            item.relic.name(),
                            if slot == 0 {
                                "Shield 95"
                            } else {
                                "Group heal 50 and cleanse"
                            }
                        )
                    } else {
                        format!("Activate {} · {}", item.relic.name(), item.relic.effect())
                    };
                    return;
                }
                Return => {
                    if self.world.get::<Status>(hero.id).is_none_or(|s| s.stun > 0) {
                        self.hint = "Cannot recall while stunned".into();
                        return;
                    }
                    if let Some((u, s)) = self.world.get_pair_mut::<Unit, Status>(hero.id) {
                        u.command(Order::Halt);
                        s.recall = Some((index, 40));
                        self.hint = "Channeling recall · Wait here 2 s".into();
                    }
                    return;
                }
                Drum => {
                    for b in self.bodies().into_iter().filter(|b| {
                        b.kind.friendly() && b.kind.mobile() && b.pos.dist(hero.pos) <= 4.
                    }) {
                        if let Some(s) = self.world.get_mut::<Status>(b.id) {
                            s.buffs.apply(
                                crate::tactics::Buff::Haste,
                                30,
                                140,
                                xrack_game::gameplay::Stacking::Strongest,
                            );
                        }
                    }
                    self.pulses.push(crate::battle::Pulse {
                        caster: None,
                        at: hero.pos,
                        age: 0,
                        heal: true,
                        frost: true,
                        ultimate: false,
                    });
                }
                Tonic => {
                    let Some(unit) = self.edit(hero.id) else {
                        return;
                    };
                    if unit.hp >= hero.kind.max_hp() {
                        self.hint = "Full health".into();
                        return;
                    }
                    unit.hp = (unit.hp + 100).min(hero.kind.max_hp());
                }
                Dew => {
                    let max = self.profile().max_mana();
                    if self.blue.heroes[self.active].mana == max {
                        self.hint = "Full mana".into();
                        return;
                    }
                    self.blue.heroes[self.active].mana =
                        (self.blue.heroes[self.active].mana + 60).min(max);
                }
                _ => {
                    self.hint = format!(
                        "{}  ·  {}  ·  Passive while carried, Right-click to drop",
                        item.relic.name(),
                        item.relic.effect()
                    );
                    return;
                }
            }
            self.hint = format!("used {}", item.relic.name());
        }
        self.blue.heroes[self.active].bag[index] = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn order(b: &mut Battle, code: &str) {
        b.input(code, Pos::default(), Pos::default());
    }
    fn tick(b: &mut Battle, n: u32) {
        for _ in 0..n {
            b.step();
        }
    }

    #[test]
    fn the_first_hunt_pays_once_and_replays_with_the_same_seed() {
        let run = || {
            let mut b = Battle::seeded(2026);
            let camp = b.wilds.camps[0];
            order(&mut b, "c");
            order(&mut b, "a");
            b.input("select", Pos::default(), b.screen(camp.pos));
            tick(&mut b, 320);
            assert_eq!(
                b.wilds.camps[0].alive,
                0,
                "{:?} {}",
                b.hero().map(|h| h.pos),
                b.hint
            );
            assert_eq!(b.blue.gold, 205);
            assert_eq!(b.blue.heroes[0].experience, 50);
            assert!(!b.wilds.drops.is_empty());
            let drops: Vec<_> = b.wilds.drops.iter().filter(|d| d.known).copied().collect();
            tick(&mut b, 30);
            assert_eq!(
                b.wilds
                    .drops
                    .iter()
                    .filter(|d| d.known)
                    .copied()
                    .collect::<Vec<_>>(),
                drops
            );
            order(&mut b, "g");
            tick(&mut b, 60);
            assert!(b.blue.heroes[0].bag[0].is_some());
            let item = b.blue.heroes[0].bag[0];
            order(&mut b, "drop");
            assert!(b.blue.heroes[0].bag[0].is_none());
            let d = b.wilds.drops.last().unwrap().id;
            b.input("take", Pos(f64::from(d), 0.), Pos::default());
            tick(&mut b, 2);
            assert_eq!(b.blue.heroes[0].bag[0], item);
            b.edit(b.hero().unwrap().id).unwrap().hp = 0;
            tick(&mut b, 402);
            assert!(b.hero().is_some());
            assert_eq!(b.blue.heroes[0].bag[0], item);
            order(&mut b, "restart");
            assert_eq!(b.blue.heroes[0].bag, [None; 6]);
            assert!(b.wilds.drops.is_empty());
            drops
        };
        assert_eq!(run(), run());
    }

    #[test]
    fn active_items_reject_waste_and_inventory_overflow_keeps_the_drop() {
        let mut b = Battle::seeded(42);
        let hero = b.hero().unwrap();
        let potion = Item {
            relic: Tonic,
            tier: 0,
        };
        b.blue.heroes[0].bag = [Some(potion); 6];
        b.wilds.leave(
            Item {
                relic: Fang,
                tier: 0,
            },
            hero.pos,
        );
        order(&mut b, "g");
        order(&mut b, "use");
        assert_eq!(b.wilds.drops.len(), 1);
        assert!(b.blue.heroes[0].bag[0].is_some());
        b.edit(hero.id).unwrap().hp = 80;
        order(&mut b, "use");
        assert_eq!(b.edit(hero.id).unwrap().hp, 180);
        assert!(b.blue.heroes[0].bag[0].is_none());
        order(&mut b, "g");
        b.step();
        assert_eq!(b.blue.heroes[0].attack(), 6);
        assert!(b.wilds.drops.is_empty());
        b.blue.heroes[0].bag[2] = Some(Item {
            relic: Dew,
            tier: 0,
        });
        b.blue.heroes[0].mana = 12;
        b.input("use", Pos(2., 0.), Pos::default());
        assert_eq!(b.blue.heroes[0].mana, 72);
        assert!(b.blue.heroes[0].bag[2].is_none());
        b.blue.heroes[0].bag[1] = Some(Item {
            relic: Heart,
            tier: 1,
        });
        tick(&mut b, 19);
        assert_eq!(b.edit(hero.id).unwrap().hp, 186);
    }

    #[test]
    fn wild_pack_breaks_pursuit_and_returns_to_its_own_lair() {
        let mut b = Battle::seeded(43);
        let hero = b.hero().unwrap();
        let camp = b.wilds.camps[2];
        b.edit(hero.id).unwrap().command(Order::Halt);
        *b.world.get_mut::<Pos>(hero.id).unwrap() = Pos(camp.pos.0, camp.pos.1 + 2.8);
        tick(&mut b, 19);
        assert_eq!(b.wilds.camps[2].quarry, Some(hero.id));
        *b.world.get_mut::<Pos>(hero.id).unwrap() = hero.pos;
        tick(&mut b, 100);
        assert!(b.wilds.camps[2].quarry.is_none());
        for body in b.bodies() {
            if let Some((2, home)) = b.edit(body.id).unwrap().den {
                assert!(body.pos.dist(home) < 0.22);
            }
        }
    }

    #[test]
    fn loot_varies_between_seeds_and_titans_always_guard_a_consumable() {
        let mut outcomes = std::collections::BTreeSet::new();
        for seed in 0..64 {
            let mut w = Wilds::new(seed);
            outcomes.insert(w.spoils(w.camps[0]).relic as i64);
            w.drops.clear();
            w.spoils(w.camps[4]);
            assert_eq!(w.drops.len(), 2);
            assert!(matches!(w.drops[1].item.relic, Tonic | Dew));
        }
        assert_eq!(outcomes.len(), 4);
    }
}

#[cfg(test)]
mod encounters {
    use super::*;
    #[test]
    fn last_hits_do_not_pay_the_player_for_an_opponents_clear() {
        let mut b = Battle::seeded(2);
        let camp = b.wilds.camps[5];
        assert!(!b.blue.vision.sees(camp.pos));
        let initial = (b.blue.gold, b.blue.heroes[0].experience);
        for body in b.bodies() {
            if let Some(unit) = b.edit(body.id)
                && matches!(unit.den, Some((5, _)))
            {
                unit.hp = 0;
            }
        }
        b.step();
        assert_eq!(initial, (b.blue.gold, b.blue.heroes[0].experience));
        assert_eq!(b.wilds.drops.len(), 2);
        assert!(!b.wilds.camps[5].seen_cleared);
        let hero = b.hero().unwrap();
        *b.world.get_mut::<Pos>(hero.id).unwrap() = camp.pos;
        b.step();
        assert!(b.wilds.camps[5].seen_cleared);
        assert_eq!(b.wilds.drops.len(), 2);
    }

    #[test]
    fn the_largest_guardian_can_land_a_hit_without_overlapping_the_hero() {
        let mut b = Battle::seeded(6);
        let titan = b
            .bodies()
            .into_iter()
            .find(|b| b.kind == Kind::Titan)
            .unwrap();
        let hero = b.hero().unwrap();
        let p = Pos(titan.pos.0 - 1.3, titan.pos.1);
        *b.world.get_mut::<Pos>(hero.id).unwrap() = p;
        b.edit(hero.id).unwrap().command(Order::Halt);
        for _ in 0..8 {
            b.step();
        }
        assert_eq!(
            b.edit(hero.id).unwrap().hp,
            Kind::Champion.max_hp() - (Kind::Titan.power() * 65 + 50) / 100
        );
        assert!(p.dist(titan.pos) > hero.radius + titan.radius);
    }

    #[test]
    fn a_known_drop_remains_retrievable_after_the_scout_leaves() {
        let mut b = Battle::seeded(6);
        let hero = b.hero().unwrap();
        let pos = Pos(-25., 5.);
        b.wilds.leave(
            Item {
                relic: Ember,
                tier: 2,
            },
            pos,
        );
        b.input("g", Pos::default(), Pos::default());
        assert_eq!(b.edit(hero.id).unwrap().order, Order::Idle);
        *b.world.get_mut::<Pos>(hero.id).unwrap() = pos;
        b.step();
        *b.world.get_mut::<Pos>(hero.id).unwrap() = hero.pos;
        b.step();
        assert!(!b.blue.vision.sees(pos));
        b.input("g", Pos::default(), Pos::default());
        assert!(matches!(b.edit(hero.id).unwrap().order, Order::Loot(_)));
        for _ in 0..240 {
            b.step();
        }
        assert_eq!(b.blue.heroes[0].attack(), 10);
    }

    #[test]
    fn armor_reduces_actual_damage_and_dropping_it_restores_the_original_hit() {
        fn damage(armored: bool) -> i32 {
            let mut b = Battle::seeded(23);
            let hero = b.hero().unwrap();
            b.blue.heroes[0].bag[0] = Some(Item {
                relic: Hide,
                tier: 1,
            });
            if !armored {
                b.use_slot(0, true);
            }
            let p = Pos(-24.2, -9.4);
            *b.world.get_mut::<Pos>(hero.id).unwrap() = p;
            b.edit(hero.id).unwrap().command(Order::Halt);
            for _ in 0..25 {
                b.step();
                let hp = b.edit(hero.id).unwrap().hp;
                if hp < Kind::Champion.max_hp() {
                    return Kind::Champion.max_hp() - hp;
                }
            }
            panic!("expected a hit from a stone guardian")
        }
        let protected = damage(true);
        assert!(protected > 0 && protected < damage(false));
    }
}

#[cfg(test)]
mod mirrored_encounters {
    use super::*;
    use crate::skirmish::Side;
    #[test]
    fn reward_pairs_ignore_clear_order_and_rotate_with_the_map() {
        for seed in 0..32 {
            let mut w = Wilds::new(seed);
            for index in [0, 2, 4, 6] {
                w.drops.clear();
                w.spoils(w.camps[index + 1]);
                let other = std::mem::take(&mut w.drops);
                w.spoils(w.camps[index]);
                assert_eq!(w.drops.len(), other.len());
                for (a, b) in w.drops.iter().zip(other) {
                    assert_eq!(a.item, b.item);
                    assert_eq!(Side::East.position(a.pos), b.pos);
                }
            }
        }
    }
    #[test]
    fn stomp_marks_the_original_ground_and_allows_a_dodge() {
        let mut b = Battle::seeded(3);
        let p = b.wilds.camps[4].pos;
        let mut hero = b.hero().unwrap();
        hero.pos = p;
        let titan = b
            .bodies()
            .into_iter()
            .find(|v| v.kind == Kind::Titan)
            .unwrap();
        b.wilds.camps[4].quarry = Some(hero.id);
        b.camp_abilities(&[hero, titan]);
        assert_eq!(b.wilds.camps[4].windup, 24);
        hero.pos = Pos(p.0 + 2.5, p.1);
        for _ in 0..24 {
            b.camp_abilities(&[hero, titan]);
        }
        assert_eq!(b.edit(hero.id).unwrap().hp, Kind::Champion.max_hp());
        b.wilds.camps[4].recharge = 0;
        hero.pos = p;
        for _ in 0..25 {
            b.camp_abilities(&[hero, titan]);
        }
        assert_eq!(b.edit(hero.id).unwrap().hp, Kind::Champion.max_hp() - 28);
    }
}
