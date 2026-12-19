//! Rules introduced after the first three Ironwood recording formats.
use crate::{
    battle::{
        Battle, Body, CombatText,
        Kind::{self, *},
        Order, Pos, Pulse, Status, Unit,
    },
    skirmish::Side,
    wilds::Relic,
};
use xrack_ecs::Entity;
use xrack_game::gameplay::{Stacking, Trigger};

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Buff {
    Volley,
    Brace,
    Siege,
    Haste,
}
#[derive(Clone)]
pub struct Missions {
    pub deliveries: Trigger,
    pub camps: Trigger,
    pub control: Trigger,
    pub income: i32,
}
impl Default for Missions {
    fn default() -> Self {
        Self {
            deliveries: Trigger::new(4),
            camps: Trigger::new(2),
            control: Trigger::new(200),
            income: 100,
        }
    }
}
impl Status {
    pub fn tactic_power(&self, target: Kind) -> i32 {
        if !target.mobile() {
            self.buffs.get(Buff::Siege).map_or(0, |e| e.strength as i32)
        } else {
            0
        }
    }
    pub fn mitigate(&self, damage: i32) -> i32 {
        let armor = self.buffs.get(Buff::Brace).map_or(0, |e| e.strength);
        (damage * (100 - armor as i32) + 50) / 100
    }
    pub fn pace(&self) -> f64 {
        let speed = self.buffs.get(Buff::Haste).map_or(0, |e| e.strength);
        (1. + f64::from(speed) / 100.)
            * if self.buffs.get(Buff::Brace).is_some() {
                0.72
            } else {
                1.
            }
    }
    pub fn effect_line(&self) -> String {
        let mut names = Vec::new();
        for (name, left) in [
            ("Root", self.root),
            ("Stun", self.stun),
            ("Frost", self.chill),
            ("War Cry", self.inspiration),
            ("Star Veil", self.ward_time),
        ] {
            if left > 0 {
                names.push(format!("{name} {}s", left.div_ceil(20)));
            }
        }
        for (name, key) in [
            ("Volley", Buff::Volley),
            ("Shield wall", Buff::Brace),
            ("Earthshaker", Buff::Siege),
            ("Fleetfoot", Buff::Haste),
        ] {
            if let Some(e) = self.buffs.get(key) {
                names.push(format!("{name} {}s", e.remaining.div_ceil(20)));
            }
        }
        if let Some((_, left)) = self.recall {
            names.push(format!("Recall {:.1}s", left as f64 / 20.));
        }
        names.join("  ·  ")
    }
}
impl Battle {
    pub fn legacy(mut self, classic: bool) -> Self {
        self.classic = classic;
        for side in Side::ALL {
            for hero in &mut self.faction_mut(side).heroes {
                hero.classic = classic;
            }
        }
        self
    }
    pub fn idle_count(&self) -> usize {
        self.units()
            .filter(|(_, u)| {
                u.kind == Worker
                    && matches!(u.order, Order::Idle | Order::Halt)
                    && u.orders.is_empty()
            })
            .count()
    }
    pub fn next_idle(&mut self) {
        let idle: Vec<_> = self
            .units()
            .filter(|(_, u)| {
                u.kind == Worker
                    && matches!(u.order, Order::Idle | Order::Halt)
                    && u.orders.is_empty()
            })
            .map(|(id, _)| id)
            .collect();
        if idle.is_empty() {
            self.hint = "No idle workers".into();
            return;
        }
        let i = idle
            .iter()
            .position(|v| Some(*v) == self.idle)
            .map_or(0, |i| (i + 1) % idle.len());
        let id = idle[i];
        self.idle = Some(id);
        self.picked = vec![id];
        self.focus_group(Worker);
        if let Some(&p) = self.world.get::<Pos>(id) {
            self.center(p);
        }
        self.hint = format!(
            "Idle workers  {}/{}  ·  Right-click to gather or build",
            i + 1,
            idle.len()
        );
    }
    pub fn update_economy(&mut self) {
        let mut living = [0; 2];
        for (_, u) in self.world.without::<Unit, xrack_game::gameplay::Lifetime>() {
            if u.kind.mobile()
                && u.hp > 0
                && let Some(side) = u.kind.side()
            {
                living[side as usize] += 1;
            }
        }
        for side in Side::ALL {
            let controlled = self.sites.iter().any(|site| site.controlled_by(side));
            let state = self.faction_mut(side);
            state.missions.income = if state.heroes[0].melee {
                crate::balance::Rules::mining_income(living[side as usize])
            } else {
                match living[side as usize] {
                    0..=11 => 100,
                    12..=17 => 80,
                    _ => 60,
                }
            };
            if state.missions.control.observe(controlled) {
                state.gold += 45;
                if side == Side::West {
                    self.hint = "Outpost held · Gold +45".into();
                }
            }
        }
    }
    pub fn tactic(&mut self) {
        let Some(kind) = self.focused() else { return };
        if self.classic || self.paused || !self.result.is_empty() {
            return;
        }
        let ids: Vec<_> = self
            .picked
            .iter()
            .copied()
            .filter(|&id| self.unit(id).is_some_and(|u| u.kind == kind))
            .collect();
        let manual = ids
            .first()
            .and_then(|&id| self.world.get::<Status>(id))
            .is_some_and(|s| !s.manual);
        let mut count = 0;
        for id in ids {
            if kind == Mender {
                if let Some(s) = self.world.get_mut::<Status>(id) {
                    s.manual = manual;
                    count += 1
                }
            } else if self.activate_tactic(id) {
                count += 1
            }
        }
        self.hint = if count == 0 {
            "Ability cooling down or unit disabled".into()
        } else if kind == Mender {
            if manual {
                "Auto heal off"
            } else {
                "Auto heal on"
            }
            .into()
        } else {
            format!("{}  ·  {count} used abilities", kind.name())
        };
    }
    pub fn activate_tactic(&mut self, id: Entity) -> bool {
        let Some(u) = self.unit(id) else { return false };
        if u.hp <= 0 {
            return false;
        }
        let k = u.kind.base();
        let Some(side) = u.kind.side() else {
            return false;
        };
        let Some(&at) = self.world.get::<Pos>(id) else {
            return false;
        };
        let Some(s) = self.world.get_mut::<Status>(id) else {
            return false;
        };
        if s.stun > 0 || s.tactic_cd != 0 {
            return false;
        }
        match k {
            Kite => {
                s.tactic_cd = 400;
                self.wing_spell(side, at);
            }
            Archer => {
                s.buffs.apply(Buff::Volley, 1, 120, Stacking::Strongest);
                s.tactic_cd = 360;
            }
            Rider => {
                s.buffs.apply(Buff::Haste, 40, 100, Stacking::Strongest);
                s.tactic_cd = 320;
            }
            Guard => {
                s.buffs.apply(Buff::Brace, 40, 100, Stacking::Strongest);
                s.tactic_cd = 300;
            }
            Breaker => {
                s.buffs.apply(Buff::Siege, 18, 120, Stacking::Strongest);
                s.tactic_cd = 360;
            }
            Mystic => {
                s.tactic_cd = 280;
                for b in self
                    .bodies()
                    .into_iter()
                    .filter(|b| side.owns(b.kind) && b.kind.mobile() && b.pos.dist(at) <= 3.2)
                {
                    if let Some(friend) = self.world.get_mut::<Status>(b.id) {
                        friend.chill = 0;
                        friend.stun = 0;
                    }
                }
            }
            _ => return false,
        }
        if self.blue.vision.sees(at) {
            self.pulses.push(Pulse {
                caster: None,
                at,
                age: 0,
                heal: k != Breaker,
                frost: k == Mystic,
                ultimate: false,
            });
        }
        true
    }
    pub fn support_tick(&mut self) {
        let bodies = self.bodies();
        for b in bodies.iter().filter(|b| b.kind.hero_index().is_some()) {
            if self
                .world
                .get::<Status>(b.id)
                .is_some_and(|s| s.recall.is_some())
            {
                self.recall_tick(*b);
            }
        }
        for b in bodies.iter().filter(|b| b.kind.base() == Mender) {
            let Some(side) = b.kind.side() else { continue };
            if !self
                .world
                .get::<Status>(b.id)
                .is_some_and(|s| s.stun == 0 && !s.manual && s.tactic_cd == 0)
            {
                continue;
            }
            let ally = bodies
                .iter()
                .filter(|v| {
                    side.owns(v.kind)
                        && v.kind.mobile()
                        && v.pos.dist(b.pos) <= 3.6
                        && self.faction(side).vision.line(b.pos, v.pos, false)
                })
                .filter_map(|v| {
                    let u = self.unit(v.id)?;
                    (u.hp > 0 && u.hp < v.kind.max_hp())
                        .then_some((*v, u.hp * 1000 / v.kind.max_hp()))
                })
                .min_by_key(|(_, hp)| *hp);
            if let Some((target, _)) = ally
                && let Some(u) = self.edit(target.id)
            {
                let gain = (u.kind.max_hp() - u.hp).min(18);
                u.hp += gain;
                if let Some(s) = self.world.get_mut::<Status>(b.id) {
                    s.tactic_cd = 60;
                }
                if self.blue.vision.sees(target.pos) {
                    self.numbers.push(CombatText {
                        pos: target.pos,
                        amount: gain,
                        age: 0,
                    });
                    self.pulses.push(Pulse {
                        caster: None,
                        at: target.pos,
                        age: 0,
                        heal: true,
                        frost: false,
                        ultimate: false,
                    });
                }
            }
        }
    }
    pub fn recall_tick(&mut self, hero: Body) {
        let Some(i) = hero.kind.hero_index() else {
            return;
        };
        let Some(side) = hero.kind.side() else { return };
        let Some((unit, status)) = self.world.get_pair_mut::<Unit, Status>(hero.id) else {
            return;
        };
        let Some((slot, remaining)) = status.recall.take() else {
            return;
        };
        if status.stun > 0
            || unit.hp <= 0
            || unit.order != Order::Halt
            || (if side == Side::West {
                &self.blue
            } else {
                &self.red
            })
            .heroes[i]
                .bag[slot]
                .is_none_or(|item| item.relic != Relic::Return)
        {
            self.hint = "Recall canceled · Seal preserved".into();
            return;
        }
        if remaining > 1 {
            status.recall = Some((slot, remaining - 1));
            return;
        }
        let home = side.home();
        let mut bodies = self.bodies();
        let companions: Vec<_> = bodies
            .iter()
            .copied()
            .filter(|u| {
                side.owns(u.kind)
                    && u.kind.mobile()
                    && u.id != hero.id
                    && u.pos.dist(hero.pos) <= 2.8
            })
            .take(5)
            .collect();
        let mut count = 0;
        for b in std::iter::once(hero).chain(companions) {
            let dest = (0..72)
                .map(|n| {
                    let a = f64::from(n % 24) * std::f64::consts::TAU / 24.;
                    let r = 2.1 + f64::from(n / 24) * 1.1;
                    Pos(home.0 + r * a.cos(), home.1 + r * a.sin())
                })
                .find(|p| {
                    self.surface.land(*p, b.radius)
                        && bodies.iter().all(|other| {
                            other.id == b.id || other.pos.dist(*p) > other.radius + b.radius + 0.05
                        })
                });
            let Some(p) = dest else {
                if b.id == hero.id {
                    self.hint = "No space around keep".into();
                    return;
                }
                continue;
            };
            if let Some((unit, pos)) = self.world.get_pair_mut::<Unit, Pos>(b.id) {
                unit.command(Order::Halt);
                *pos = p;
                if let Some(row) = bodies.iter_mut().find(|row| row.id == b.id) {
                    row.pos = p
                }
                count += 1;
            }
        }
        self.faction_mut(side).heroes[i].bag[slot] = None;
        self.hint = format!("{count} returning to keep");
        self.pulses.push(Pulse {
            caster: None,
            at: home,
            age: 0,
            heal: true,
            frost: true,
            ultimate: true,
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        heroes::Hero,
        skirmish::{Arena, Bot},
        wilds::Item,
    };
    fn game() -> Battle {
        Battle::skirmish(55, Arena::Ford, Bot::Passive)
    }
    fn unit(b: &Battle, k: Kind) -> Body {
        b.bodies().into_iter().find(|v| v.kind == k).unwrap()
    }

    #[test]
    fn mirrored_tactics_expire_and_cleanse_only_allies() {
        let mut b = game();
        for side in Side::ALL {
            let basic = unit(&b, side.unit(Guard));
            let ally = unit(&b, side.unit(Mystic));
            assert!(b.activate_tactic(basic.id));
            assert!(!b.activate_tactic(basic.id));
            let s = b.world.get_mut::<Status>(basic.id).unwrap();
            assert_eq!(s.mitigate(50), 30);
            assert!(s.pace() < 1.);
            s.chill = 30;
            assert!(b.activate_tactic(ally.id));
            assert_eq!(b.world.get::<Status>(basic.id).unwrap().chill, 0);
        }
        for _ in 0..100 {
            b.step();
        }
        let s = b.world.get::<Status>(unit(&b, Guard).id).unwrap();
        assert_eq!(s.mitigate(50), 50);
        assert_eq!(s.tactic_cd, 200);
        let heavy = b.spawn(Breaker, Pos(-10., 3.));
        assert!(b.activate_tactic(heavy));
        let s = b.world.get::<Status>(heavy).unwrap();
        assert_eq!(s.tactic_power(Tower), 18);
        assert_eq!(s.tactic_power(Raider), 0);
    }

    #[test]
    fn healers_are_trained_with_real_resources_and_respect_the_toggle() {
        let mut b = game();
        b.spawn(Hall, Pos(-11., 4.));
        assert!(b.train_for(Side::West, Mender).is_err());
        b.blue.academy.runes = true;
        b.train_for(Side::West, Mender).unwrap();
        assert_eq!((b.blue.gold, b.blue.stock), (120, 120));
        for _ in 0..119 {
            b.step();
        }
        assert!(!b.units().any(|(_, u)| u.kind == Mender));
        b.step();
        let medic = unit(&b, Mender);
        let hero = b.hero().unwrap();
        *b.world.get_mut::<Pos>(medic.id).unwrap() = Pos(hero.pos.0 + 1., hero.pos.1);
        b.edit(hero.id).unwrap().hp = 42;
        b.picked = vec![medic.id];
        b.focus_group(Mender);
        b.invoke("q");
        b.step();
        assert_eq!(b.unit(hero.id).unwrap().hp, 42);
        b.invoke("q");
        b.step();
        assert_eq!(b.unit(hero.id).unwrap().hp, 60);
        for _ in 0..59 {
            b.step();
        }
        assert_eq!(b.unit(hero.id).unwrap().hp, 60);
        b.step();
        assert_eq!(b.unit(hero.id).unwrap().hp, 78);
    }

    #[test]
    fn recall_can_be_cancelled_and_only_success_consumes_the_item() {
        let mut b = game();
        let hero = b.hero().unwrap();
        let guard = unit(&b, Guard);
        *b.world.get_mut::<Pos>(hero.id).unwrap() = Pos(-5., 0.);
        *b.world.get_mut::<Pos>(guard.id).unwrap() = Pos(-6., 0.);
        b.blue.heroes[0].bag[0] = Some(Item {
            relic: Relic::Return,
            tier: 0,
        });
        b.use_slot(0, false);
        b.edit(hero.id).unwrap().command(Order::Move(Pos(-4., 0.)));
        b.step();
        assert!(b.profile().bag[0].is_some());
        assert!(b.world.get::<Status>(hero.id).unwrap().recall.is_none());
        b.use_slot(0, false);
        b.world.get_mut::<Status>(hero.id).unwrap().stun = 1;
        b.step();
        assert!(b.profile().bag[0].is_some());
        b.use_slot(0, false);
        for _ in 0..39 {
            b.step();
        }
        assert!(b.profile().bag[0].is_some());
        b.step();
        assert!(b.profile().bag[0].is_none());
        for id in [hero.id, guard.id] {
            assert!(b.world.get::<Pos>(id).unwrap().dist(Side::West.home()) < 5.)
        }
    }

    #[test]
    fn repair_pays_per_tick_and_stops_before_going_negative() {
        let mut b = game();
        let worker = unit(&b, Worker);
        let keep = unit(&b, Keep);
        b.picked = vec![worker.id];
        b.focus_group(Worker);
        b.edit(keep.id).unwrap().hp -= 30;
        *b.world.get_mut::<Pos>(worker.id).unwrap() = Pos(keep.pos.0 + 1.65, keep.pos.1);
        b.blue.stock = 1;
        b.input("map-order", Pos::default(), keep.pos);
        assert_eq!(b.unit(worker.id).unwrap().order, Order::Build(keep.id));
        for _ in 0..22 {
            b.step();
        }
        assert_eq!(b.blue.stock, 0);
        assert_eq!(b.unit(keep.id).unwrap().hp, keep.kind.max_hp() - 22);
        assert_eq!(b.unit(worker.id).unwrap().order, Order::Idle);
    }

    #[test]
    fn effective_population_and_capture_interruptions_apply_to_both_sides() {
        let mut b = game();
        for side in Side::ALL {
            for _ in 0..6 {
                b.spawn(side.unit(Guard), side.home());
            }
        }
        b.update_economy();
        assert_eq!((b.blue.missions.income, b.red.missions.income), (80, 80));
        for _ in 0..6 {
            b.spawn(Raider, Side::East.home());
        }
        b.sites[0].control.owner = Some(Side::West);
        for _ in 0..199 {
            b.update_economy();
        }
        assert_eq!(b.red.missions.income, 60);
        b.sites[0].control.owner = None;
        b.update_economy();
        b.sites[0].control.owner = Some(Side::West);
        assert_eq!(b.blue.missions.control.progress(), 0);
        for _ in 0..401 {
            b.update_economy();
        }
        assert_eq!(b.blue.gold, 230);
        assert_eq!(b.red.gold, 185);
    }

    #[test]
    fn hero_progression_and_old_recordings_have_independent_rules() {
        let mut h = Hero::default();
        h.experience = 810;
        for i in [0, 1, 2, 3, 0, 1, 2, 0, 1, 2] {
            h.learn(i);
        }
        assert_eq!((h.level(), h.ranks, h.skill_points()), (10, [3, 3, 3], 0));
        let mut b = game().legacy(true);
        b.input("restart", Pos::default(), Pos::default());
        b.blue.heroes[0].experience = 900;
        assert_eq!((b.level(), b.profile().max_rank(0)), (5, 2));
        assert!(b.classic);
    }
}

#[cfg(test)]
mod balance_tests {
    use super::*;
    use crate::{
        maps::{Scenario, template},
        skirmish::{Arena, Bot},
        wilds::Item,
    };
    use xrack_game::gameplay::Ability;
    #[test]
    fn both_casters_spend_the_edited_cost_and_bad_rules_fail_before_play() -> std::io::Result<()> {
        let mut map = template(Arena::Ford)?;
        map.scene.abilities.insert(
            "starfall".into(),
            Ability {
                cost: 101,
                cooldown: 160,
            },
        );
        assert!(Scenario::new(map.clone()).is_err());
        map.scene.abilities.insert(
            "starfall".into(),
            Ability {
                cost: 35,
                cooldown: 160,
            },
        );
        let mut b = Battle::from_layout(49, Arena::Custom, Bot::Passive, Some(Scenario::new(map)?));
        for team in Side::ALL {
            b.faction_mut(team).heroes[0].learn(0);
            let hero = b
                .bodies()
                .into_iter()
                .find(|u| u.kind == team.unit(Champion))
                .unwrap();
            b.cast_for(team, hero, hero.pos, false);
            b.cast_for(team, hero, hero.pos, false);
            assert_eq!(b.faction(team).heroes[0].mana, 65);
            assert_eq!(b.faction(team).heroes[0].cooldowns[0], 160);
        }
        Ok(())
    }

    #[test]
    fn drum_affects_only_nearby_allies_and_pause_preserves_duration() {
        let mut b = Battle::skirmish(3, Arena::Ford, Bot::Passive);
        let h = b.hero().unwrap();
        let enemy = b.spawn(Raider, Pos(h.pos.0 + 1., h.pos.1));
        let ally = b.spawn(Guard, Pos(h.pos.0 - 1., h.pos.1));
        b.blue.heroes[0].bag[2] = Some(Item {
            relic: Relic::Drum,
            tier: 0,
        });
        b.use_slot(2, false);
        assert!(b.profile().bag[2].is_none());
        b.paused = true;
        b.step();
        assert_eq!(
            b.world
                .get::<Status>(ally)
                .unwrap()
                .buffs
                .get(Buff::Haste)
                .unwrap()
                .remaining,
            140
        );
        assert!(
            b.world
                .get::<Status>(enemy)
                .unwrap()
                .buffs
                .get(Buff::Haste)
                .is_none()
        );
        assert_eq!(b.world.get::<Status>(h.id).unwrap().pace(), 1.30);
    }
}
