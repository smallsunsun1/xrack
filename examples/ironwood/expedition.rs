//! Combat and field services shared by local, network and replay matches.
use crate::{
    battle::{
        Battle,
        Kind::{self, *},
        Pos, Pulse, Status,
    },
    frontier::Place,
    heroes::ROLES,
    realm::House,
    skirmish::Side,
    tactics::Buff,
};
use xrack_game::gameplay::{Expired, Lifetime, Stacking};

pub const FLIGHT: f64 = 2.15;
impl Kind {
    pub fn air(self) -> bool {
        self.base() == Kite
    }
    pub fn can_hit(self, target: Self) -> bool {
        !target.air()
            || matches!(
                self.base(),
                Kite | Tower | Altar | Archer | Mystic | Mender | Ranger | Oracle
            )
    }
    pub fn windup_ticks(self) -> u32 {
        match self.base() {
            Rider | Kite => 3,
            Guard | Champion | Archer | Ranger => 4,
            Breaker => 7,
            _ => 5,
        }
    }
}

pub fn turn(yaw: f64, to: f64, kind: Kind) -> f64 {
    if !kind.mobile() || kind.neutral() {
        return to;
    }
    let limit = match kind.base() {
        Breaker => 24.,
        Rider => 32.,
        Kite => 29.,
        _ => 44.,
    };
    let delta = (to - yaw + 180.).rem_euclid(360.) - 180.;
    yaw + delta.clamp(-limit, limit)
}

impl House {
    pub(crate) fn wing(self) -> (&'static str, &'static str) {
        match self {
            House::Grove => ("Ivywing", "Q Shade · Grant nearby allies 40 shield"),
            House::Gale => (
                "Windwing",
                "Q Current · Nearby allies move 35% faster for 6 s",
            ),
            House::Ember => (
                "Flamewing",
                "vs buildings +12 · Q Embers hasten nearby attacks",
            ),
        }
    }
    pub(crate) fn mercenary(self) -> Kind {
        match self {
            House::Grove => Mender,
            House::Gale => Archer,
            House::Ember => Rider,
        }
    }
}

impl Battle {
    pub fn hero_armor(&self, side: Side, i: usize) -> i32 {
        let h = &self.faction(side).heroes[i];
        h.armor()
            + if self.expedition && i == 0 {
                (h.level() / 3) as i32
            } else {
                0
            }
    }
    pub fn sight_bonus(&self, side: Side, i: usize) -> usize {
        let h = &self.faction(side).heroes[i];
        h.sight()
            + if self.expedition && i == 2 {
                (h.level() / 3) as usize
            } else {
                0
            }
    }
    pub fn expedition_tick(&mut self) {
        // Keep selection cleanup, order repair and XP rules in the game's
        // normal retirement path. Only visit entities whose timer just fired.
        if !self.world.current_events::<Expired>().is_empty() {
            self.retire();
        }
        for side in Side::ALL {
            let state = self.faction_mut(side);
            state.hire_cd = state.hire_cd.saturating_sub(1);
            for h in &mut state.heroes {
                h.summon_cd = h.summon_cd.saturating_sub(1);
            }
        }
    }

    pub fn wing_spell(&mut self, side: Side, at: Pos) {
        let house = self.faction(side).realm.house;
        for b in self
            .bodies()
            .into_iter()
            .filter(|b| side.owns(b.kind) && b.kind.mobile() && at.dist(b.pos) <= 3.6)
        {
            if let Some(s) = self.world.get_mut::<Status>(b.id) {
                match house {
                    House::Grove => {
                        s.barrier = s.barrier.max(40);
                        s.ward_time = s.ward_time.max(120);
                    }
                    House::Gale => {
                        s.buffs.apply(Buff::Haste, 35, 120, Stacking::Strongest);
                    }
                    House::Ember => {
                        s.buffs.apply(Buff::Volley, 1, 90, Stacking::Strongest);
                    }
                }
            }
        }
    }

    pub fn summon_block(&self) -> Option<&'static str> {
        if self.profile().summon_cd > 0 {
            return Some("Cooldown");
        }
        if self.profile().mana < 45 {
            return Some("Low mana");
        }
        if self.hero().is_none_or(|h| {
            self.world
                .get::<Status>(h.id)
                .is_none_or(|s| s.stun > 0 || s.recall.is_some())
        }) {
            return Some("Controlled");
        }
        None
    }
    pub fn summon(&mut self) {
        let Some(hero) = self.hero() else { return };
        if self.summon_block().is_some() {
            return;
        }
        let Some(pos) = self.release_point(hero.pos, 0.85, Kite) else {
            self.hint = "Airspace full. Cannot summon".into();
            return;
        };
        let duration = 12 + self.level() * 2;
        let profile = &mut self.blue.heroes[self.active];
        profile.mana -= 45;
        profile.summon_cd = 900;
        let id = self.spawn(Kite, pos);
        // id was just allocated by spawn, before any intervening command.
        let _ = self.world.insert(id, Lifetime::notify_after(duration * 20));
        self.pulses.push(Pulse {
            caster: None,
            at: pos,
            age: 0,
            heal: false,
            frost: true,
            ultimate: false,
        });
        self.picked.push(id);
        self.hint = format!(
            "Summon {}  ·  {duration} s   ·   Tab to switch, Q to cast",
            self.blue.realm.house.wing().0
        );
    }
    pub fn near_caravan(&self) -> bool {
        self.hero().is_some_and(|h| {
            self.sites
                .iter()
                .any(|s| s.place == Place::Caravan && s.claimed() && s.pos.dist(h.pos) <= 3.5)
        })
    }
    pub fn hire_block(&self) -> Option<&'static str> {
        if !self.near_caravan() {
            Some("Approach your caravan")
        } else if self.blue.hire_cd > 0 {
            Some("Restocking")
        } else if self.population() + self.reserved() >= self.capacity() {
            Some("Not enough supply")
        } else if self.blue.gold < 95 {
            Some("Not enough gold")
        } else {
            None
        }
    }
    pub fn hire(&mut self) {
        let Some(hero) = self.hero().filter(|_| self.hire_block().is_none()) else {
            return;
        };
        let kind = self.blue.realm.house.mercenary();
        let Some(pos) = self.release_point(hero.pos, 1.2, kind) else {
            self.hint = "No landing spot near caravan".into();
            return;
        };
        let id = self.spawn(kind, pos);
        self.blue.gold -= 95;
        self.blue.hire_cd = 600;
        self.picked.push(id);
        self.hint = format!("{} joined. Caravan restocks in 30 s.", kind.name());
    }
    pub fn spring_return(&self) -> Option<(usize, Pos)> {
        let index = self.blue.heroes.iter().position(|h| h.revival > 0)?;
        let site = self.sites.iter().find(|s| {
            s.place == Place::Spring
                && s.claimed()
                && !self
                    .bodies()
                    .iter()
                    .any(|b| b.kind.hostile() && b.pos.dist(s.pos) < 3.6)
        })?;
        Some((index, site.pos))
    }
    pub fn revive(&mut self) {
        let Some((i, at)) = self.spring_return().filter(|_| self.blue.gold >= 90) else {
            return;
        };
        let Some(pos) = self.release_point(at, 1.35, ROLES[i]) else {
            self.hint = "Spring exit blocked".into();
            return;
        };
        self.blue.gold -= 90;
        self.blue.heroes[i].revival = 0;
        self.blue.heroes[i].mana = 60;
        let id = self.spawn(ROLES[i], pos);
        self.picked = vec![id];
        self.refresh_selection();
        self.center(pos);
        self.hint = format!("{} Revive at Moonspring", ROLES[i].name());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        battle::Order,
        skirmish::{Arena, Bot},
    };
    fn game() -> Battle {
        Battle::skirmish(8, Arena::Ford, Bot::Passive)
    }
    #[test]
    fn flight_crosses_water_and_only_anti_air_can_intercept() {
        let mut b = game();
        let p = Pos(-3.5, 5.);
        let kite = b.spawn(Kite, p);
        let goal = Pos(4., 5.);
        b.edit(kite).unwrap().command(Order::Move(goal));
        let mut over_water = false;
        for _ in 0..65 {
            b.step();
            let pos = *b.world.get::<Pos>(kite).unwrap();
            over_water |= !b.surface.land(pos, 0.2);
        }
        assert!(over_water && b.world.get::<Pos>(kite).unwrap().dist(goal) < 0.2);
        let mut b = game();
        let at = b.hero().unwrap().pos;
        let kite = b.spawn(EastKite, Pos(at.0 + 0.6, at.1));
        b.edit(kite).unwrap().command(Order::Halt);
        for body in b
            .bodies()
            .into_iter()
            .filter(|b| b.kind.friendly() && b.kind.can_hit(EastKite))
        {
            b.edit(body.id).unwrap().command(Order::Halt);
        }
        b.explore(&b.bodies());
        for _ in 0..25 {
            b.step();
        }
        assert_eq!(b.unit(kite).unwrap().hp, Kite.max_hp());
        let archer = b.spawn(Archer, Pos(at.0 + 2., at.1));
        b.edit(archer).unwrap().command(Order::Focus(kite));
        for _ in 0..23 {
            b.step();
        }
        assert!(b.unit(kite).unwrap().hp < Kite.max_hp());
    }

    #[test]
    fn summoned_wing_can_cast_but_cannot_reserve_supply_or_persist() {
        for h in House::ALL {
            let mut b = game();
            b.set_houses([h, h]);
            let p = b.population();
            b.input("t", Pos::default(), Pos::default());
            assert_eq!(b.profile().mana, 55);
            assert_eq!(b.population(), p);
            let kite = b.picked[1];
            let id = b.hero().unwrap().id;
            b.input("t", Pos::default(), Pos::default());
            assert_eq!(b.picked.len(), 2);
            b.input("tab", Pos::default(), Pos::default());
            b.input("q", Pos::default(), Pos::default());
            let hero = b.world.get::<Status>(id).unwrap();
            match h {
                House::Grove => assert_eq!(hero.barrier, 40),
                House::Gale => assert!(hero.buffs.get(Buff::Haste).is_some()),
                House::Ember => assert!(hero.buffs.get(Buff::Volley).is_some()),
            }
            for _ in 0..280 {
                b.step();
            }
            assert!(b.unit(kite).is_none());
            assert_eq!(b.picked, [id]);
            assert!(b.profile().summon_cd > 0);
        }
    }
    #[test]
    fn caravan_and_spring_require_control_and_a_free_exit() {
        let mut b = game();
        let at = b.hero().unwrap().pos;
        b.sites[3].pos = at;
        b.input("v", at, at);
        b.input("hire", at, at);
        assert_eq!(b.blue.gold, 185);
        b.sites[3].control.owner = Some(Side::West);
        for _ in 0..2 {
            b.input("hire", at, at);
        }
        assert_eq!(b.blue.gold, 90);
        assert_eq!(b.population(), 7);
        assert!(b.units().any(|(_, u)| u.kind == Mender));
        let hero = b.hero().unwrap().id;
        b.edit(hero).unwrap().hp = 0;
        b.retire();
        b.input("home", at, at);
        b.input("j", at, at);
        assert!(b.hero().is_none());
        b.sites[1].control.owner = Some(Side::West);
        b.sites[1].pos = at;
        b.input("j", at, at);
        assert_eq!(b.blue.gold, 0);
        assert_ne!(b.hero().unwrap().id, hero);
        assert_eq!(b.profile().revival, 0);
    }
    #[test]
    fn turn_uses_short_arc_and_recovery_does_not_consume_a_move() {
        assert!((turn(179., -179., Guard) - 181.).abs() < 0.001);
        assert_eq!(turn(0., 160., Breaker), 24.);
        let mut b = game();
        let id = b.hero().unwrap().id;
        let pos = b.hero().unwrap().pos;
        let foe = b.spawn(Raider, Pos(pos.0 + 1., pos.1));
        b.edit(foe).unwrap().command(Order::Halt);
        b.edit(id).unwrap().command(Order::Focus(foe));
        for _ in 0..10 {
            b.step();
            if b.unit(foe).unwrap().hp < Raider.max_hp() {
                break;
            }
        }
        assert!(b.unit(foe).unwrap().hp < Raider.max_hp());
        b.edit(id)
            .unwrap()
            .command(Order::Move(Pos(pos.0 - 3., pos.1)));
        b.step();
        assert!(b.hero().unwrap().pos.0 < pos.0);
    }
}
