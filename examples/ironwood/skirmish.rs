//! A skirmish starts from one west-side layout. Rotation about the
//! origin preserves the river bends, all three crossings and the hills.
use crate::{
    battle::{
        Battle,
        Kind::{self, *},
        Pos,
    },
    doctrine::Academy,
    frontier::HOME,
    heroes::Hero,
    vision::Vision,
};

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, clap::ValueEnum)]
pub enum Bot {
    Passive,
    Easy,
    #[default]
    Normal,
    Hard,
}
impl Bot {
    pub const ALL: [Self; 4] = [Self::Passive, Self::Easy, Self::Normal, Self::Hard];
    pub fn name(self) -> &'static str {
        match self {
            Self::Passive => "Passive",
            Self::Easy => "Easy",
            Self::Normal => "Normal",
            Self::Hard => "Hard",
        }
    }
}
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub enum Arena {
    #[default]
    Ford,
    Forest,
    Custom,
}
impl Arena {
    pub const ALL: [Self; 2] = [Self::Ford, Self::Forest];
    pub fn name(self) -> &'static str {
        match self {
            Self::Ford => "Three Bridges",
            Self::Forest => "Mistpine Trail",
            Self::Custom => "Custom map",
        }
    }
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Side {
    #[default]
    West,
    East,
}
impl Side {
    pub const ALL: [Self; 2] = [Self::West, Self::East];
    pub fn position(self, p: Pos) -> Pos {
        match self {
            Self::West => p,
            Self::East => Pos(-p.0, -p.1),
        }
    }
    pub fn home(self) -> Pos {
        self.position(HOME)
    }
    pub fn unit(self, base: Kind) -> Kind {
        match self {
            Self::West => base.base(),
            Self::East => match base.base() {
                Kite => EastKite,
                Altar => EastAltar,
                Ranger => Huntress,
                Archer => Bowman,
                Rider => Reaver,
                Mender => RedMender,
                Guard => Raider,
                Mystic => Wraith,
                Worker => Forager,
                Tower => Spire,
                Keep => Citadel,
                Hall => EastHall,
                Cabin => EastCabin,
                Breaker => Crusher,
                Champion => Marshal,
                Oracle => Seer,
                k => k,
            },
        }
    }
    pub fn owns(self, kind: Kind) -> bool {
        match self {
            Self::West => kind.friendly(),
            Self::East => kind.enemy(),
        }
    }
}

impl Kind {
    // Red model tags exist only to choose art and ownership. All rules use
    // the same canonical unit type, including sight, cost and combat stats.
    pub fn base(self) -> Self {
        match self {
            EastKite => Kite,
            EastAltar => Altar,
            Huntress => Ranger,
            Bowman => Archer,
            Reaver => Rider,
            RedMender => Mender,
            Raider => Guard,
            Wraith => Mystic,
            Forager => Worker,
            Spire => Tower,
            Citadel => Keep,
            EastHall => Hall,
            EastCabin => Cabin,
            Crusher => Breaker,
            Marshal => Champion,
            Seer => Oracle,
            k => k,
        }
    }
    pub fn side(self) -> Option<Side> {
        if self.friendly() {
            Some(Side::West)
        } else if self.enemy() {
            Some(Side::East)
        } else {
            None
        }
    }
}

#[derive(Clone, Copy)]
pub(crate) struct Alert {
    pub at: Pos,
    pub tick: u32,
    pub kind: Kind,
    pub urgent: bool,
}

impl Alert {
    fn priority(self) -> u8 {
        if self.urgent {
            3
        } else if !self.kind.mobile() {
            2
        } else if self.kind == Worker || self.kind.hero_index().is_some() {
            1
        } else {
            0
        }
    }
}

#[derive(Clone)]
pub(crate) struct Faction {
    pub alert: Option<Alert>,
    pub hire_cd: u32,
    pub realm: crate::realm::Realm,
    pub missions: crate::tactics::Missions,
    pub stock: i32,
    pub gold: i32,
    pub heroes: [Hero; 3],
    pub academy: Academy,
    pub vision: Vision,
}
impl Default for Faction {
    fn default() -> Self {
        Self {
            alert: None,
            hire_cd: 0,
            gold: 185,
            stock: 145,
            missions: Default::default(),
            realm: Default::default(),
            heroes: Default::default(),
            academy: Default::default(),
            vision: Default::default(),
        }
    }
}
impl Faction {
    pub fn afford(&self, kind: Kind) -> bool {
        let (wood, gold) = kind.cost();
        self.stock >= wood && self.gold >= gold
    }
    pub fn pay(&mut self, kind: Kind) -> bool {
        if !self.afford(kind) {
            return false;
        }
        let (wood, gold) = kind.cost();
        self.stock -= wood;
        self.gold -= gold;
        true
    }
    pub fn reserved(&self) -> usize {
        self.heroes.iter().filter(|h| h.revival > 0).count()
    }
}

impl Battle {
    pub fn latest_alert(&self) -> Option<Alert> {
        self.blue
            .alert
            .filter(|a| self.tick.saturating_sub(a.tick) < 160)
    }

    pub fn signal_attack(&mut self, body: crate::battle::Body) {
        let Some(side) = body.kind.side() else { return };
        let kind = body.kind.base();
        let urgent = (kind.hero_index().is_some() || kind == Keep)
            && self
                .unit(body.id)
                .is_some_and(|u| u.hp * 3 <= kind.max_hp());
        let next = Alert {
            at: body.pos,
            tick: self.tick,
            kind,
            urgent,
        };
        let slot = &mut self.faction_mut(side).alert;
        // Keep the alert still long enough to click even in a crowded fight.
        if slot.is_none_or(|old| {
            next.priority() > old.priority()
                || next.tick.saturating_sub(old.tick)
                    >= if next.priority() < old.priority() {
                        80
                    } else {
                        40
                    }
        }) {
            *slot = Some(next);
        }
    }

    pub fn faction(&self, s: Side) -> &Faction {
        match s {
            Side::West => &self.blue,
            Side::East => &self.red,
        }
    }
    pub fn faction_mut(&mut self, s: Side) -> &mut Faction {
        match s {
            Side::West => &mut self.blue,
            Side::East => &mut self.red,
        }
    }
    pub fn population_for(&self, side: Side) -> usize {
        self.world
            .without::<crate::battle::Unit, xrack_game::gameplay::Lifetime>()
            .filter(|(_, n)| side.owns(n.kind))
            .map(|(_, n)| usize::from(n.kind.mobile()) + n.queue.len())
            .sum()
    }
    pub fn capacity_for(&self, side: Side) -> usize {
        let cabins = self
            .units()
            .filter(|(_, o)| o.kind == side.unit(Cabin) && o.remaining == 0)
            .count();
        (9 + 5 * cabins + 3 * (self.faction(side).realm.tier as usize - 1)).min(
            if self.rules().is_some() {
                100
            } else if self.expanded {
                30
            } else {
                24
            },
        )
    }
    pub fn western_layout(&self) -> Vec<(Kind, Pos)> {
        let mut west = vec![
            (Keep, HOME),
            (Tower, Pos(-13.8, -2.7)),
            (Guard, Pos(-12.4, 0.4)),
            (Guard, Pos(-12.25, 2.2)),
            (Mystic, Pos(-13.7, 1.75)),
            (Worker, Pos(-15.8, 2.8)),
            (Worker, Pos(-17.9, 2.1)),
            (Champion, Pos(-10.7, 1.1)),
            (Mine, Pos(-20.35, 0.)),
            (Mine, Pos(-15., 14.6)),
        ];
        for (x, z) in [
            (-18.6, 4.2),
            (-17.3, 4.8),
            (-15.9, 4.5),
            (-18.7, -2.5),
            (-11.3, -4.8),
            (-10.1, -4.3),
            (-20., 3.9),
            (-19.3, 5.3),
            (-21.9, -3.9),
            (-19.4, -3.1),
            (-17.9, -3.8),
            (-16.7, -4.3),
            (-9.7, -5.5),
            (-8.9, -4.4),
            (-9., -3.3),
            (-7.9, -3.),
            (-22.5, 3.9),
            (-22.8, 2.7),
            (-22.7, 1.6),
            (-22.4, 0.3),
            (-22.6, -1.1),
            (-21.7, -2.),
            (-9.1, 6.),
            (-7.8, 6.3),
            (-9.4, -12.4),
            (-10.5, -12.75),
            (-9.9, -11.5),
            (-4.8, -9.),
            (-5.6, -8.6),
            (-6.3, 12.4),
            (-5., 12.),
            (-6.8, 13.4),
            (-11.3, 10.3),
            (-11.8, 9.3),
            (-12.3, 10.6),
        ] {
            west.push((Wood, Pos(x, z)));
        }
        let mut woods = vec![
            (-15., -12.4),
            (-19.6, -8.7),
            (-21.6, -13.2),
            (-4.2, -14.3),
            (-16.9, 11.4),
            (-21., 8.9),
            (-3.6, 14.2),
            (-4.2, 5.3),
        ];
        if self.arena == Arena::Forest {
            woods.extend([
                (-5.8, -2.65),
                (-5.6, 3.9),
                (-10.9, 7.2),
                (-10.4, -8.),
                (-18.2, 6.5),
                (-17.6, -6.5),
                (-23.7, 7.9),
                (-20., -13.6),
                (-7.6, 8.1),
                (-3.7, -4.6),
            ]);
            for i in 0..8 {
                west.push((
                    Wood,
                    Pos(-7. + 0.14 * f64::from(i % 2), -2. + f64::from(i) * 0.98),
                ));
            }
        }
        for (x, z) in woods {
            for (dx, dz) in [
                (0., 0.),
                (-1.03, 0.35),
                (0.94, 0.4),
                (-0.6, -0.9),
                (0.56, -1.16),
            ] {
                west.push((Wood, Pos(x + dx, z + dz)));
            }
        }
        let mut trees = Vec::new();
        let mut layout = vec![];
        for (kind, p) in west {
            if kind == Wood {
                if !crate::frontier::on_land(p, Wood.radius())
                    || trees.iter().any(|q| p.dist(*q) < 0.92)
                    || Side::ALL.iter().any(|side| {
                        // Camps and sites are authored in world space, so also
                        // check the rotated tree before accepting the pair.
                        let pos = side.position(p);
                        self.wilds.camps.iter().any(|c| c.pos.dist(pos) < 2.4)
                            || self.sites.iter().any(|s| s.pos.dist(pos) < 1.55)
                    })
                {
                    continue;
                }
                trees.push(p);
            }
            layout.push((kind, p));
        }
        layout
    }
    pub fn populate_map(&mut self) {
        let layout = if self.arena == Arena::Custom
            && let Some(map) = self.scenario.clone()
        {
            map.populate(self)
        } else {
            self.western_layout()
        };
        for (kind, p) in layout {
            for side in Side::ALL {
                let id = self.spawn(side.unit(kind), side.position(p));
                if kind == Champion && side == Side::West {
                    self.picked.push(id);
                }
            }
        }
        self.populate();
    }
}

pub(crate) fn options(p: Pos) -> Option<(Arena, Bot)> {
    if p.0 < 0. || p.1 < 0. || p.0.fract() != 0. || p.1.fract() != 0. {
        return None;
    }
    Some((
        if p.0 == 2. {
            Arena::Custom
        } else {
            *Arena::ALL.get(p.0 as usize)?
        },
        *Bot::ALL.get(p.1 as usize)?,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn both_sides_start_with_local_vision_and_separate_balances() {
        for arena in Arena::ALL {
            let mut game = Battle::skirmish(23, arena, Bot::Normal);
            for side in Side::ALL {
                assert!(game.faction(side).vision.sees(side.home()));
                assert_eq!(
                    game.bodies()
                        .iter()
                        .filter(|unit| unit.kind == side.unit(Keep))
                        .count(),
                    1
                );
            }
            let gold = game.blue.gold;
            game.red.gold = 0;
            assert_eq!(game.blue.gold, gold);
            assert!(!game.red.afford(Worker));
        }
    }
}

#[cfg(test)]
mod rules_tests {
    use super::*;
    #[test]
    fn settings_are_transactional_and_recorded() {
        use crate::link::Event;
        let mut b = Battle::seeded(45);
        let send = |game: &mut Battle, code: &str, p: Pos| {
            let mut wire = vec![];
            Event::input(code, p, Pos::default())
                .unwrap()
                .write(&mut wire)
                .unwrap();
            Event::read(&mut wire.as_slice()).unwrap().apply(game);
        };
        send(&mut b, "configure", Pos::default());
        send(&mut b, "options", Pos(1., 3.));
        b.step();
        assert_eq!(b.tick, 0);
        assert_eq!(b.bot, Bot::Normal);
        send(&mut b, "begin", Pos::default());
        assert_eq!((b.arena, b.bot), (Arena::Forest, Bot::Hard));
        b.step();
        assert_eq!(b.tick, 1);
        send(&mut b, "configure", Pos::default());
        send(&mut b, "options", Pos(0., 0.));
        send(&mut b, "escape", Pos::default());
        assert_eq!((b.arena, b.bot, b.tick), (Arena::Forest, Bot::Hard, 1));
    }
    #[test]
    fn both_sides_pay_the_same_price_and_wait_for_the_same_completion_tick() {
        let mut b = Battle::skirmish(2, Arena::Ford, Bot::Passive);
        for side in Side::ALL {
            b.train_for(side, Worker).unwrap();
            assert_eq!(b.faction(side).gold, 160);
            assert_eq!(b.population_for(side), 7);
        }
        for _ in 0..79 {
            b.step();
        }
        for side in Side::ALL {
            assert_eq!(
                b.bodies()
                    .iter()
                    .filter(|v| v.kind == side.unit(Worker))
                    .count(),
                2
            );
        }
        b.step();
        for side in Side::ALL {
            assert_eq!(
                b.bodies()
                    .iter()
                    .filter(|v| v.kind == side.unit(Worker))
                    .count(),
                3
            );
        }
    }
}
