//! Neutral packs and the hero's six-slot inventory. All rolls happen in
//! simulation order, including when a spectator is replaying the match.
use crate::battle::{Battle, Body, Kind, Order, Pos};
use xrack_runtime::scene3d::ObjectId3D;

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
}
use Relic::*;

impl Relic {
    pub fn name(self) -> &'static str {
        match self {
            Fang => "月牙坠",
            Hide => "岩纹甲",
            Lens => "鹰眼石",
            Boots => "踏风靴",
            Ember => "烬火印",
            Heart => "青藤心",
            Tonic => "赤露",
            Dew => "蓝露",
        }
    }
    pub fn effect(self) -> &'static str {
        match self {
            Fang => "攻击 +6",
            Hide => "每次受击减伤 3",
            Lens => "视野 +2 格",
            Boots => "移速 +15%",
            Ember => "攻击 +10，Q 伤害 +20",
            Heart => "每秒回复 6 生命",
            Tonic => "使用后回复 100 生命",
            Dew => "使用后回复 60 法力",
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
    pub quarry: Option<ObjectId3D>,
}

pub(crate) struct Wilds {
    pub camps: [Camp; 6],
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
            camps: [
                (Pos(-14., -8.9), "松烟坡", 0),
                (Pos(-14., 9.05), "南风岗", 0),
                (Pos(-24.2, -10.8), "鸦巢岭", 1),
                (Pos(5.38, -14.96), "月岩台", 1),
                (Pos(20.5, 12.2), "赤石峰", 2),
                (Pos(20., -13.35), "残星顶", 2),
            ]
            .map(|(pos, name, tier)| Camp {
                pos,
                name,
                tier,
                alive: 2 + tier as usize,
                known: false,
                seen_cleared: false,
                quarry: None,
            }),
        }
    }
    // SplitMix64 uses explicit wrapping arithmetic on every target.
    pub fn roll(&mut self) -> u64 {
        self.seed = self.seed.wrapping_add(0x9e3779b97f4a7c15);
        let mut n = self.seed;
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
        let relic = pool[(self.roll() % pool.len() as u64) as usize];
        let item = Item {
            relic,
            tier: match relic {
                Ember => 2,
                Heart | Hide => 1,
                _ => 0,
            },
        };
        self.leave(item, Pos(camp.pos.0 - 1.12, camp.pos.1));
        if camp.tier == 2 || self.roll() % 100 < 35 {
            let relic = if self.roll() & 1 == 0 { Tonic } else { Dew };
            self.leave(
                Item { relic, tier: 0 },
                Pos(camp.pos.0 + 1.6, camp.pos.1 + 0.55),
            );
        }
        item
    }
}

impl Battle {
    pub fn populate(&mut self) {
        for (index, camp) in self.wilds.camps.into_iter().enumerate() {
            let formation = [(-0.76, 0.18), (0.76, 0.18), (0., -0.98), (0., 1.26)];
            for (i, (dx, dz)) in formation.into_iter().take(camp.alive).enumerate() {
                let kind = match (i, camp.tier) {
                    (0, 2) => Kind::Titan,
                    (0, 1) | (1, 2) => Kind::Golem,
                    _ => Kind::Wisp,
                };
                let pos = Pos(camp.pos.0 + dx, camp.pos.1 + dz);
                let id = self.spawn(kind, pos);
                if let Some(unit) = self.edit(id) {
                    unit.den = Some((index, pos));
                }
            }
        }
    }
    pub fn alert_camps(&mut self, bodies: &[Body]) {
        let range = 3.6 - self.night() * 1.1;
        for camp in &mut self.wilds.camps {
            if camp.alive == 0 {
                continue;
            }
            let valid = |b: &Body| {
                !b.kind.neutral()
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
                    "{}已肃清  ·  {}  ·  G 或右键拾取",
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
        let Some(slot) = self.blue.heroes[owner].bag.iter_mut().find(|v| v.is_none()) else {
            self.hint = "背包已满  ·  右键物品放下，腾出空格后按 G 拾取".into();
            return true;
        };
        let item = self.wilds.drops.remove(i).item;
        *slot = Some(item);
        self.hint = format!(
            "拾取{}  ·  {}  ·  右键放下",
            item.relic.name(),
            item.relic.effect()
        );
        true
    }
    pub fn recover(&mut self, id: u32, queue: bool) {
        let Some(hero) = self.hero() else {
            self.hint = "英雄复苏后才能拾取".into();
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
        if self.blue.heroes[self.active].bag.iter().all(Option::is_some) {
            self.hint = "背包已满  ·  右键物品放下".into();
            return;
        }
        self.hint = format!("{}前往拾取{}", self.hero_name(), drop.item.relic.name());
        self.marker = Some((drop.pos, self.tick + 20));
        if let Some(unit) = self.edit(hero.id) {
            if queue {
                if !unit.enqueue(Order::Loot(id)) {
                    self.hint = "英雄队列已满  ·  未追加拾取".into();
                }
            } else {
                unit.command(Order::Loot(id));
            }
        }
    }
    pub fn use_slot(&mut self, index: usize, discard: bool) {
        let Some(item) = self.blue.heroes[self.active].bag.get(index).copied().flatten() else {
            self.hint = "空格  ·  清剿营地后按 G 拾取战利品".into();
            return;
        };
        let Some(hero) = self.hero() else {
            self.hint = "英雄正在复苏".into();
            return;
        };
        if self.paused {
            return;
        }
        if self.training.selling && !discard {
            self.sell_slot(index);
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
                    crate::frontier::dry_segment(hero.pos, *p, 0.15)
                        && self.blue.vision.sees(*p)
                        && bodies.iter().all(|b| p.dist(b.pos) > b.radius + 0.22)
                        && self.wilds.drops.iter().all(|d| p.dist(d.pos) > 1.05)
                })
                .unwrap_or(hero.pos);
            self.wilds.leave(item, point);
            self.hint = format!("放下{}  ·  G 可重新拾取", item.relic.name());
        } else {
            match item.relic {
                Tonic => {
                    let Some(unit) = self.edit(hero.id) else {
                        return;
                    };
                    if unit.hp >= hero.kind.max_hp() {
                        self.hint = "生命已满".into();
                        return;
                    }
                    unit.hp = (unit.hp + 100).min(hero.kind.max_hp());
                }
                Dew => {
                    if self.blue.heroes[self.active].mana == 100 {
                        self.hint = "法力已满".into();
                        return;
                    }
                    self.blue.heroes[self.active].mana = (self.blue.heroes[self.active].mana + 60).min(100);
                }
                _ => {
                    self.hint = format!(
                        "{}  ·  {}  ·  携带生效，右键放下",
                        item.relic.name(),
                        item.relic.effect()
                    );
                    return;
                }
            }
            self.hint = format!("使用了{}", item.relic.name());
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
            let drops = b.wilds.drops.clone();
            tick(&mut b, 30);
            assert_eq!(b.wilds.drops, drops);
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
        b.world
            .get_mut(hero.id)
            .unwrap()
            .set_local(Some(Pos(camp.pos.0, camp.pos.1 + 2.8).transform()));
        tick(&mut b, 19);
        assert_eq!(b.wilds.camps[2].quarry, Some(hero.id));
        b.world
            .get_mut(hero.id)
            .unwrap()
            .set_local(Some(hero.pos.transform()));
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
        b.world
            .get_mut(hero.id)
            .unwrap()
            .set_local(Some(camp.pos.transform()));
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
        b.world
            .get_mut(hero.id)
            .unwrap()
            .set_local(Some(p.transform()));
        b.edit(hero.id).unwrap().command(Order::Halt);
        for _ in 0..8 {
            b.step();
        }
        assert_eq!(
            b.edit(hero.id).unwrap().hp,
            Kind::Champion.max_hp() - Kind::Titan.power()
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
        b.world
            .get_mut(hero.id)
            .unwrap()
            .set_local(Some(pos.transform()));
        b.step();
        b.world
            .get_mut(hero.id)
            .unwrap()
            .set_local(Some(hero.pos.transform()));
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
            b.world
                .get_mut(hero.id)
                .unwrap()
                .set_local(Some(p.transform()));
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
