//! Red-side economy and lane choice. Decisions run on the fixed clock.
//! Only units seen by a red scout affect the risk estimates.
use crate::{
    battle::{Battle, Kind::*, Order, Pos},
    frontier::{BRIDGES, HOME},
};

pub(crate) const STRONGHOLD: Pos = Pos(19.4, -2.6);
pub(crate) const PERIOD: u32 = 700;

pub(crate) struct Commander {
    pub gold: i32,
    pub timber: i32,
    risk: [u16; 3],
    ranged: u16,
    pub last_lane: Option<usize>,
    pub trained: u32,
}
impl Default for Commander {
    fn default() -> Self {
        Self {
            gold: 40,
            timber: 15,
            risk: [0; 3],
            ranged: 0,
            last_lane: None,
            trained: 0,
        }
    }
}
impl Commander {
    fn choose(&self, wave: u32) -> usize {
        // Cycle equal choices. Recent threats matter more than route length.
        let preferred = [2, 1, 0][(wave % 3) as usize];
        [preferred, (preferred + 1) % 3, (preferred + 2) % 3]
            .into_iter()
            .min_by_key(|&i| self.risk[i] + u16::from(self.last_lane == Some(i)) * 3)
            .unwrap_or(preferred)
    }
}

impl Battle {
    pub fn start_economy(&mut self) {
        let mine = self.spawn(Mine, Pos(25., -2.6));
        let tree = self.spawn(Wood, Pos(23.3, 1.6));
        for (x, z, resource) in [(21.3, -2.1, mine), (22.3, -3.2, mine), (21., -0.8, tree)] {
            let id = self.spawn(Forager, Pos(x, z));
            if let Some(unit) = self.edit(id) {
                unit.command(Order::Harvest(resource));
            }
        }
    }

    pub fn command_enemy(&mut self) {
        if !self.tick.is_multiple_of(20) {
            return;
        }
        let bodies = self.bodies();
        let mut crew = 0;
        let mut troops = 0;
        for worker in bodies.iter().filter(|b| b.kind == Forager) {
            crew += 1;
            if self
                .world
                .get(worker.id)
                .is_some_and(|u| u.component().order == Order::Idle)
            {
                let material = if self.commander.timber * 3 < self.commander.gold {
                    Wood
                } else {
                    Mine
                };
                let nearest = bodies
                    .iter()
                    .filter(|v| v.kind.resource() && v.pos.0 > 5.)
                    .min_by_key(|v| (v.kind != material, (v.pos.dist(worker.pos) * 100.) as i32));
                if let Some(node) = nearest
                    && let Some(unit) = self.edit(worker.id)
                {
                    unit.command(Order::Harvest(node.id));
                }
            }
        }
        let sight = 7. - self.night() * 2.;
        let mut seen = [0u16; 3];
        let mut ranged = 0;
        for scout in bodies
            .iter()
            .filter(|b| matches!(b.kind, Raider | Wraith | Spire | Crusher))
        {
            if scout.kind.mobile() {
                troops += 1;
            }
            if scout.pos.0 > 9. {
                continue;
            }
            let lane = if scout.pos.1 < -5. {
                0
            } else if scout.pos.1 > 5. {
                2
            } else {
                1
            };
            let mut threat = 0;
            let mut casters = 0;
            for v in bodies
                .iter()
                .filter(|v| v.kind.friendly() && v.kind.power() > 0)
            {
                if scout.pos.dist(v.pos) < sight
                    && self.blue.vision.line(scout.pos, v.pos, scout.kind == Spire)
                {
                    threat += match v.kind {
                        Tower => 8,
                        Champion | Oracle => 5,
                        _ => 2,
                    };
                    casters += u16::from(v.kind == Mystic);
                }
            }
            seen[lane] = seen[lane].max(threat);
            ranged = ranged.max(casters);
        }
        for (risk, now) in self.commander.risk.iter_mut().zip(seen) {
            *risk = risk.saturating_sub(1).max(now * 3);
        }
        self.commander.ranged = self.commander.ranged.saturating_sub(1).max(ranged * 8);
        if crew < 3
            && self.commander.gold >= 25
            && self.tick.is_multiple_of(200)
            && let Some(p) = self.muster_position()
        {
            self.commander.gold -= 25;
            self.spawn(Forager, p);
        }
        if !self.tick.is_multiple_of(PERIOD) {
            return;
        }
        let wave = self.tick / PERIOD;
        let lane = self.commander.choose(wave);
        let mut deployed = 0;
        for i in 0..(wave + 3).min(9).min(32u32.saturating_sub(troops)) {
            let magic = if self.commander.ranged > 0 {
                i % 4 == 2
            } else {
                i % 3 == 1
            };
            let (kind, gold, wood) = if wave >= 3
                && i == 0
                && self.commander.ranged == 0
                && self.commander.gold >= 32
                && self.commander.timber >= 14
            {
                (Crusher, 32, 14)
            } else if magic && self.commander.gold >= 24 && self.commander.timber >= 8 {
                (Wraith, 24, 8)
            } else {
                (Raider, 16, 3)
            };
            if self.commander.gold < gold || self.commander.timber < wood {
                break;
            }
            let Some(p) = self.muster_position() else {
                break;
            };
            self.commander.gold -= gold;
            self.commander.timber -= wood;
            self.commander.trained += 1;
            deployed += 1;
            let id = self.spawn(kind, p);
            let z = BRIDGES[lane].0 + (f64::from(i % 3) - 1.) * 0.86;
            if let Some(u) = self.edit(id) {
                u.command(Order::AttackMove(Pos(2.4, z)));
                u.enqueue(Order::AttackMove(Pos(-2.4, z)));
                u.enqueue(Order::AttackMove(HOME));
            }
        }
        if deployed > 0 {
            self.horn = true;
            self.commander.last_lane = Some(lane);
            self.hint = format!(
                "第 {wave} 波  ·  敌军 {deployed} 人正沿{}逼近",
                ["北桥", "中桥", "南桥"][lane]
            );
        } else {
            self.hint = "本轮东堡未派出援军".into();
        }
    }

    fn muster_position(&self) -> Option<Pos> {
        let bodies = self.bodies();
        (0..25)
            .map(|i| {
                Pos(
                    17.6 + f64::from(i % 5) * 0.88,
                    -1. + f64::from(i / 5) * 0.86,
                )
            })
            .find(|p| bodies.iter().all(|b| p.dist(b.pos) > b.radius + 0.35))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn raiders_need_delivered_resources() {
        let mut normal = Battle::seeded(3);
        let mut cut = Battle::seeded(3);
        for b in cut.bodies().into_iter().filter(|b| b.kind == Forager) {
            cut.world.despawn(b.id);
        }
        cut.commander.gold = 0;
        for _ in 0..PERIOD {
            normal.step();
            cut.step();
        }
        assert_eq!(normal.commander.trained, 4);
        assert_eq!(normal.commander.last_lane, Some(1));
        assert_eq!(cut.commander.trained, 0);
        assert_eq!(cut.commander.last_lane, None);
        assert_eq!(cut.blue.gold, normal.blue.gold);
    }
    #[test]
    fn only_scouted_defenses_change_the_route() {
        let mut b = Battle::seeded(31);
        b.spawn(Tower, Pos(-2.8, 0.));
        b.tick = 20;
        b.command_enemy();
        assert_eq!(b.commander.choose(1), 1);
        let scout = b.spawn(Raider, Pos(2., 0.));
        b.command_enemy();
        assert_ne!(b.commander.choose(1), 1);
        b.world.despawn(scout);
        for _ in 0..40 {
            b.command_enemy();
        }
        assert_eq!(b.commander.choose(1), 1);
    }
}
