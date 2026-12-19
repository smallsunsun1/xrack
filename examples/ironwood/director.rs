//! A bot is an order issuer. Costs, construction, population reservations,
//! research, movement, combat and fog use the same rules on both sides.
use crate::{
    battle::{Battle, Body, Kind::*, Order, Pos},
    doctrine::Study,
    frontier::{BRIDGES, HOME},
    skirmish::{Bot, Side::East},
};

#[derive(Default, Clone)]
pub(crate) struct Commander {
    risk: [u16; 3],
    last_lane: Option<usize>,
    pub sorties: u32,
    next_wave: u32,
    pub trained: u32,
    scouting: bool,
    defending: bool,
}

#[derive(Clone, Copy)]
enum Goal {
    UnderAttack,
    Defend,
    Explore,
    Scout,
    Ready,
    March,
}
#[derive(Clone, Copy)]
struct Intel {
    threat: Option<Pos>,
    explore: bool,
    ready: bool,
    decision: Option<Goal>,
}
fn decide(intel: &mut Intel) {
    use Goal::*;
    use xrack_game::gameplay::{
        Behavior::{self, *},
        Outcome::*,
    };
    static TREE: std::sync::LazyLock<Behavior<Goal>> = std::sync::LazyLock::new(|| {
        Selector(vec![
            Sequence(vec![Leaf(UnderAttack), Leaf(Defend)]),
            Sequence(vec![Leaf(Explore), Leaf(Scout)]),
            Sequence(vec![Leaf(Ready), Leaf(March)]),
        ])
    });
    TREE.tick(|&node| {
        let ok = match node {
            UnderAttack => intel.threat.is_some(),
            Explore => intel.explore,
            Ready => intel.ready,
            action => {
                intel.decision = Some(action);
                return Running;
            }
        };
        if ok { Success } else { Failure }
    });
}

impl Commander {
    fn choose(&self, preferred: usize) -> usize {
        [preferred, (preferred + 1) % 3, (preferred + 2) % 3]
            .into_iter()
            .min_by_key(|&i| self.risk[i] + u16::from(self.last_lane == Some(i)) * 4)
            .unwrap_or(preferred)
    }
}

impl Battle {
    fn develop(&mut self, bodies: &[Body], desired: usize) {
        let crew: Vec<_> = bodies.iter().filter(|u| u.kind == Forager).collect();
        let waiting = |kind| {
            self.units()
                .filter(|(_, o)| o.kind.enemy())
                .map(|(_, o)| o.queue.iter().filter(|(k, _)| *k == kind).count())
                .sum::<usize>()
        };
        let pending = waiting(Forager);
        let medics = waiting(RedMender);
        let building = bodies.iter().find(|u| u.kind.enemy() && !u.complete);
        let hall = bodies.iter().any(|u| u.kind == EastHall);
        let pop = self.population_for(East) + self.red.reserved();
        let cap = self.capacity_for(East);
        let capacity = cap < 24 && pop + 1 >= cap;
        let advanced = self.expanded && self.bot != Bot::Easy;
        let altar = advanced && hall && self.red.realm.tier >= 2 && !self.has_altar(East);
        let mut assigned = None;
        if let Some(site) = building {
            // If the builder dies another worker must walk to the same site.
            if !crew.iter().any(|w| {
                self.unit(w.id)
                    .is_some_and(|n| n.order == Order::Build(site.id))
            }) && let Some(w) = crew
                .iter()
                .min_by_key(|w| (w.pos.dist(site.pos) * 100.) as i32)
                && let Some(u) = self.edit(w.id)
            {
                u.command(Order::Build(site.id));
            }
        } else if (!hall || capacity || altar) && !crew.is_empty() {
            let kind = if !hall {
                Hall
            } else if capacity {
                Cabin
            } else {
                Altar
            };
            let plots = if !hall {
                [(11.3, -3.9), (14.3, -4.), (11., 3.6), (16., 5.6)]
            } else {
                [(14.1, -4.3), (12.5, 4.9), (15.5, 5.4), (18.5, 5.7)]
            };
            // A custom map may cover every built-in plot. Search a limited
            // set of nearby rings using the same placement and payment rules.
            let fallback = if (self.arena == crate::skirmish::Arena::Custom || kind == Altar)
                && self.red.afford(kind)
            {
                72
            } else {
                0
            };
            let alternatives = (0..fallback).map(|i| {
                let center = East.home();
                let angle = (i % 24) as f64 * std::f64::consts::TAU / 24.;
                let r = 3.3 + (i / 24) as f64 * 1.45;
                (center.0 + angle.cos() * r, center.1 + angle.sin() * r)
            });
            for (x, z) in plots.into_iter().chain(alternatives) {
                let p = Pos(x, z);
                let Some(w) = crew.iter().min_by_key(|w| (w.pos.dist(p) * 100.) as i32) else {
                    break;
                };
                if self.construct(East, w.id, kind, p) {
                    assigned = Some(w.id);
                    break;
                }
            }
        }
        let mut miners = 0;
        for w in &crew {
            if Some(w.id) == assigned {
                continue;
            }
            let Some(unit) = self.unit(w.id) else {
                continue;
            };
            if matches!(unit.order, Order::Build(_)) || unit.cargo > 0 {
                continue;
            }
            let material = if (miners == 0 && (self.red.gold < 100 || self.red.stock > 40))
                || miners % 2 == 1
            {
                Mine
            } else {
                Wood
            };
            miners += 1;
            // Only known deposits are legitimate gathering targets.
            let nearest = bodies
                .iter()
                .filter(|v| v.kind.resource() && self.red.vision.explored(v.pos))
                .min_by_key(|v| (v.kind != material, (v.pos.dist(East.home()) * 100.) as i32));
            if let Some(node) = nearest
                && unit.order != Order::Harvest(node.id)
                && let Some(u) = self.edit(w.id)
            {
                u.command(Order::Harvest(node.id));
            }
        }
        if crew.len() + pending < desired && pending == 0 && pop < cap && (hall || crew.is_empty())
        {
            let _ = self.train_for(East, Worker);
        }
        if !hall || building.is_some() || capacity {
            return;
        }
        if advanced && pop >= 8 {
            if self.red.realm.tier == 1 || (self.red.realm.tier == 2 && self.commander.trained >= 6)
            {
                self.upgrade(East);
            }
            if self.has_altar(East) && self.red.realm.tier >= 2 {
                let _ = self.train_for(East, Ranger);
            }
        }
        let ranged = bodies
            .iter()
            .filter(|u| u.kind == Mystic && self.red.vision.sees(u.pos))
            .count();
        if self.bot != Bot::Easy
            && self.red.academy.project.is_none()
            && self.red.gold >= 95
            && self.red.stock >= 50
        {
            for study in [
                Study::Forge,
                Study::Runes,
                Study::Plates,
                Study::Engines,
                Study::Wellspring,
                Study::Forge,
            ] {
                if study == Study::Forge && self.red.academy.forge >= 1 && !self.red.academy.engines
                {
                    continue;
                }
                if self.study_for(East, study).is_ok() {
                    break;
                }
            }
        }
        if self
            .units()
            .any(|(_, n)| n.kind == EastHall && n.queue.is_empty())
        {
            let mut plan = Vec::new();
            if self.expedition
                && advanced
                && self.red.realm.tier >= 2
                && !bodies.iter().any(|u| u.kind == EastKite)
            {
                plan.push(Kite);
            }
            if advanced && self.red.realm.tier >= 3 && self.commander.trained.is_multiple_of(3) {
                plan.push(Rider);
            }
            if advanced && self.red.realm.tier >= 2 && self.commander.trained % 3 == 2 {
                plan.push(Archer);
            }
            if self.red.academy.runes {
                plan.push(Oracle);
            }
            if !self.classic
                && self.red.academy.runes
                && bodies.iter().filter(|b| b.kind == RedMender).count() + medics < 1
            {
                plan.push(Mender);
            }
            if self.commander.trained % 4 == 3 && ranged == 0 {
                plan.push(Breaker);
            }
            if self.commander.trained % 3 == 1 && ranged < 2 {
                plan.push(Mystic);
            }
            plan.push(Guard);
            if plan.into_iter().any(|k| self.train_for(East, k).is_ok()) {
                self.commander.trained += 1;
            }
        }
    }

    fn issue_march(&mut self, army: &[Body], lane: usize) {
        for (i, b) in army.iter().enumerate() {
            let z = BRIDGES[lane].0 + ((i % 3) as f64 - 1.) * 0.86;
            if let Some(u) = self.edit(b.id) {
                if b.pos.0 > 2.4 {
                    u.command(Order::AttackMove(Pos(2.4, z)));
                    u.enqueue(Order::AttackMove(Pos(-2.4, z)));
                    u.enqueue(Order::AttackMove(HOME));
                } else {
                    u.command(Order::AttackMove(HOME));
                }
            }
        }
        self.commander.last_lane = Some(lane);
        self.commander.sorties += 1;
    }

    pub fn command_enemy(&mut self) {
        let (interval, workers, threshold) = match self.bot {
            Bot::Passive => return,
            Bot::Easy => (55, 3, 9),
            Bot::Normal => (25, 4, 9),
            Bot::Hard => (12, 5, 7),
        };
        if !self.tick.is_multiple_of(interval) {
            return;
        }
        let bodies = self.bodies();
        self.develop(&bodies, workers);
        let army: Vec<_> = bodies
            .iter()
            .filter(|b| b.kind.enemy() && b.kind.mobile() && b.kind != Forager)
            .copied()
            .collect();
        let mut seen = [0u16; 3];
        let mut home_threat = None;
        for b in bodies
            .iter()
            .filter(|b| b.kind.friendly() && self.red.vision.sees(b.pos))
        {
            if b.pos.dist(East.home()) < 7. {
                home_threat = Some(b.pos);
            }
            if b.pos.0.abs() < 9. {
                let i = if b.pos.1 < -5. {
                    0
                } else if b.pos.1 > 5. {
                    2
                } else {
                    1
                };
                seen[i] += match b.kind {
                    Tower => 8,
                    Champion | Oracle | Ranger => 5,
                    Worker => 0,
                    _ => 2,
                };
            }
        }
        for (r, v) in self.commander.risk.iter_mut().zip(seen) {
            *r = r.saturating_sub(1).max(v * 3);
        }
        if self.bot != Bot::Easy {
            self.bot_heroes(&army, &bodies);
        }
        if !self.classic && self.bot != Bot::Easy {
            for b in &army {
                let nearby = bodies.iter().any(|other| {
                    other.kind.friendly()
                        && self.red.vision.sees(other.pos)
                        && other.pos.dist(b.pos) < 3.6
                        && (b.kind != Crusher || !other.kind.mobile())
                });
                let disabled = army.iter().any(|ally| {
                    ally.pos.dist(b.pos) < 3.2
                        && self
                            .world
                            .get::<crate::battle::Status>(ally.id)
                            .is_some_and(|s| s.chill > 0 || s.stun > 0)
                });
                if (nearby && matches!(b.kind, Raider | Crusher | Bowman | Reaver | EastKite))
                    || (b.kind == Wraith && disabled)
                {
                    self.activate_tactic(b.id);
                }
            }
        }
        let ready: Vec<_> = army
            .iter()
            .copied()
            .filter(|b| {
                b.pos.0 > 3.
                    && self
                        .unit(b.id)
                        .is_some_and(|n| matches!(n.order, Order::Idle | Order::Halt))
            })
            .collect();
        let out_of_income = !bodies.iter().any(|u| u.kind == Forager) && self.red.gold < 25;
        let regroup = army.iter().any(|b| b.pos.0 < 3.);
        let mut intel = Intel {
            threat: home_threat,
            explore: !self.commander.scouting
                && self.bot != Bot::Easy
                && self.tick >= 200
                && ready.len() >= 3,
            ready: ready.len() >= threshold
                || (ready.len() >= 3 && (out_of_income || (regroup && self.commander.sorties > 0))),
            decision: None,
        };
        let (first, interval, base) = match self.bot {
            Bot::Easy => (1320, 800, 4),
            Bot::Normal => (1080, 620, 5),
            Bot::Hard => (820, 460, 6),
            Bot::Passive => return,
        };
        if !self.classic {
            let first = self
                .rules()
                .map_or(first, |rules| rules.first_sortie(first));
            intel.ready &= self.tick >= first.max(self.commander.next_wave);
        }
        decide(&mut intel);
        if let (Some(Goal::Defend), Some(threat)) = (intel.decision, intel.threat) {
            if !self.commander.defending {
                for ally in &army {
                    if let Some(unit) = self.edit(ally.id) {
                        unit.command(Order::AttackMove(threat));
                    }
                }
                self.commander.defending = true;
            }
            return;
        }
        self.commander.defending = false;
        // Map objectives are public. Orders still require the usual vision,
        // movement, combat and capture checks at the destination.
        let campaign = self.plan();
        if let Some(i) = self.red.realm.campaign.current(campaign) {
            let objective = campaign[i].objective.as_str();
            let target = match objective {
                "hold" if !self.sites.iter().any(|s| s.controlled_by(East)) => self
                    .sites
                    .iter()
                    .filter(|s| s.pos.0 > 0.)
                    .min_by_key(|s| (s.pos.dist(East.home()) * 100.) as i32)
                    .map(|s| s.pos),
                "clear" if ready.len() >= 3 => self
                    .wilds
                    .camps
                    .iter()
                    .filter(|c| !self.red.vision.sees(c.pos) || c.alive > 0)
                    .min_by_key(|c| {
                        (
                            c.pos.0 < 0.,
                            c.tier,
                            (c.pos.dist(East.home()) * 100.) as i32,
                        )
                    })
                    .map(|c| c.pos),
                _ => None,
            };
            if let Some(p) = target
                && !ready.is_empty()
            {
                for b in ready.iter().take(4) {
                    if let Some(unit) = self.edit(b.id) {
                        unit.command(Order::AttackMove(p));
                    }
                }
                return;
            }
        }
        if matches!(intel.decision, Some(Goal::Scout)) {
            // Scout the nearest friendly-bank camp, then regroup at the keep.
            let camp = if self.arena == crate::skirmish::Arena::Custom {
                self.wilds
                    .camps
                    .iter()
                    .filter(|c| c.pos.0 > 0.)
                    .min_by_key(|c| (c.tier, (c.pos.dist(East.home()) * 100.) as i32))
                    .map_or(East.home(), |c| c.pos)
            } else {
                self.wilds.camps[1].pos
            };
            for b in ready.iter().take(4) {
                if let Some(u) = self.edit(b.id) {
                    u.command(Order::AttackMove(camp));
                    u.enqueue(Order::AttackMove(Pos(13., 0.)));
                }
            }
            self.commander.scouting = true;
            return;
        }
        // A depleted opponent can send its surviving force. No action
        // grants reinforcements simply because another minute elapsed.
        if matches!(intel.decision, Some(Goal::March)) {
            let preferred = [1, 0, 2][self.commander.sorties as usize % 3];
            let lane = self.commander.choose(preferred);
            let count = if self.classic {
                ready.len()
            } else {
                (base + self.commander.sorties as usize * 2).min(ready.len())
            };
            self.issue_march(&ready[..count], lane);
            self.commander.next_wave = self.tick.saturating_add(interval);
        }
    }

    fn bot_heroes(&mut self, army: &[Body], bodies: &[Body]) {
        for b in army {
            let Some(i) = b.kind.hero_index() else {
                continue;
            };
            let profile = &mut self.red.heroes[i];
            let skill = if i == 0 { 0 } else { 1 };
            if profile.skill_points() > 0 {
                let rank = if profile.rank(skill) == 0 {
                    skill
                } else if profile.level() >= 3 && !profile.ultimate {
                    3
                } else if profile.rank(1 - skill) == 0 {
                    1 - skill
                } else {
                    2
                };
                if profile.can_learn(rank) {
                    profile.learn(rank);
                } else if !self.classic
                    && let Some(next) = [skill, 1 - skill, 2, 3]
                        .into_iter()
                        .find(|&j| profile.can_learn(j))
                {
                    profile.learn(next);
                }
            }
            let foes: Vec<_> = bodies
                .iter()
                .filter(|v| {
                    !v.kind.enemy()
                        && !v.kind.resource()
                        && v.kind.mobile()
                        && self.red.vision.sees(v.pos)
                        && v.pos.dist(b.pos) <= self.red.heroes[i].cast_range(i)
                        && self.red.vision.line(b.pos, v.pos, false)
                })
                .collect();
            if !self.classic && foes.iter().filter(|v| v.pos.dist(b.pos) <= 4.8).count() >= 2 {
                self.ultimate_for(East, *b);
            }
            if let Some(v) = foes
                .iter()
                .min_by_key(|v| (v.pos.dist(b.pos) * 100.) as i32)
            {
                let support = i == 1
                    || army.iter().any(|a| {
                        b.pos.dist(a.pos) < 3.5
                            && self.unit(a.id).is_some_and(|n| n.hp < a.kind.max_hp() / 2)
                    });
                if support {
                    self.cast_for(East, *b, b.pos, true);
                }
                if self.unit(v.id).is_some() {
                    self.cast_for(East, *b, v.pos, false);
                }
            } else if let Some(drop) = self
                .wilds
                .drops
                .iter()
                .find(|d| d.pos.dist(b.pos) < 3.2 && self.red.vision.sees(d.pos))
                && self.red.heroes[i].bag.iter().any(Option::is_none)
            {
                let id = drop.id;
                if let Some(unit) = self.edit(b.id)
                    && unit.order != Order::Loot(id)
                {
                    unit.command(Order::Loot(id));
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::skirmish::{Arena, Side};
    #[test]
    fn custom_map_bot_can_build_outside_the_four_default_plots() -> std::io::Result<()> {
        let map = crate::maps::Scenario::new(crate::maps::template(Arena::Ford)?)?;
        let mut b = Battle::from_layout(7, Arena::Custom, Bot::Normal, Some(map));
        let plots = [
            Pos(11.3, -3.9),
            Pos(14.3, -4.),
            Pos(11., 3.6),
            Pos(16., 5.6),
        ];
        for p in plots {
            b.spawn(Wood, p);
        }
        let bodies = b.bodies();
        let balance = b.red.gold;
        b.develop(&bodies, 2);
        let hall = b.bodies().into_iter().find(|b| b.kind == EastHall).unwrap();
        assert!(!plots.contains(&hall.pos));
        assert_eq!(b.red.gold, balance - Hall.cost().1);
        assert!(!hall.complete);
        Ok(())
    }

    #[test]
    fn starting_resources_and_every_unit_are_rotational_pairs() {
        for map in Arena::ALL {
            for bot in Bot::ALL {
                let game = Battle::skirmish(1, map, bot);
                let bodies = game.bodies();
                for team in Side::ALL {
                    assert_eq!(
                        (game.faction(team).gold, game.faction(team).stock),
                        (185, 145)
                    );
                    assert_eq!((game.population_for(team), game.capacity_for(team)), (6, 9));
                    for kind in [
                        Worker, Guard, Mystic, Hall, Keep, Cabin, Tower, Oracle, Champion, Breaker,
                        Mender,
                    ] {
                        let k = team.unit(kind);
                        assert_eq!(
                            (k.max_hp(), k.power(), k.cost(), k.radius()),
                            (kind.max_hp(), kind.power(), kind.cost(), kind.radius())
                        );
                    }
                }
                for u in &bodies {
                    let p = East.position(u.pos);
                    assert!(
                        bodies
                            .iter()
                            .any(|v| v.kind.base() == u.kind.base() && v.pos.dist(p) < 0.0001),
                        "{:?} {:?}",
                        u.kind,
                        u.pos
                    );
                    assert_eq!(
                        crate::terrain::elevation(p),
                        crate::terrain::elevation(u.pos)
                    );
                }
            }
        }
    }
    #[test]
    fn raiders_need_delivered_resources_and_real_training() {
        let mut game = Battle::seeded(3);
        let mut cut = Battle::seeded(3);
        // Isolate income: even a side with no workers can otherwise earn
        // kill bounties from its starting army and replace those workers.
        for body in cut
            .bodies()
            .into_iter()
            .filter(|b| b.kind.enemy() && b.kind.mobile())
        {
            cut.world.despawn(body.id);
        }
        cut.red.gold = 0;
        let mut foundation = false;
        let mut queued = false;
        for _ in 0..1650 {
            cut.step();
            game.step();
            for (_, unit) in game.units().filter(|(_, o)| o.kind == EastHall) {
                let u = unit;
                foundation |= u.remaining > 0;
                queued |= u.remaining == 0 && !u.queue.is_empty();
            }
        }
        assert!(foundation && queued);
        assert!(game.commander.trained > 0 && game.commander.sorties > 0);
        assert_eq!(cut.commander.trained, 0);
        assert_eq!(cut.population_for(East), 0);
        assert_eq!(cut.red.gold, 0);
        assert!(!cut.bodies().iter().any(|b| b.kind == EastHall));
    }
    #[test]
    fn destroying_a_hall_removes_pending_orders_and_prevents_training() {
        let mut b = Battle::skirmish(1, Arena::Ford, Bot::Passive);
        let id = b.spawn(EastHall, Pos(11.3, -3.9));
        assert!(b.train_for(East, Guard).is_ok());
        assert_eq!(b.population_for(East), 7);
        b.world.despawn(id);
        let budget = (b.red.gold, b.red.stock);
        assert!(b.train_for(East, Guard).is_err());
        for _ in 0..800 {
            b.step();
        }
        assert_eq!(b.population_for(East), 6);
        assert_eq!(budget, (b.red.gold, b.red.stock));
    }
    #[test]
    fn only_scouted_defenses_change_the_route() {
        let mut b = Battle::seeded(31);
        b.spawn(Tower, Pos(-2.8, 0.));
        b.tick = 25;
        b.command_enemy();
        assert_eq!(b.commander.choose(1), 1);
        let scout = b.spawn(Raider, Pos(2., 0.));
        b.explore(&b.bodies());
        b.command_enemy();
        assert_ne!(b.commander.choose(1), 1);
        b.world.despawn(scout);
        b.explore(&b.bodies());
        for _ in 0..40 {
            b.command_enemy();
        }
        assert_eq!(b.commander.choose(1), 1);
    }
}
