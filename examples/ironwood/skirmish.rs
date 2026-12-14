//! A skirmish starts from one west-side layout. Rotation about the
//! origin preserves the river bends, all three crossings and the hills.
use crate::{
    battle::{
        Battle, Faction,
        Kind::{self, *},
        Pos,
    },
    frontier::HOME,
};

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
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
            Self::Passive => "静态陪练",
            Self::Easy => "简单",
            Self::Normal => "普通",
            Self::Hard => "困难",
        }
    }
}
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub enum Arena {
    #[default]
    Ford,
    Forest,
}
impl Arena {
    pub const ALL: [Self; 2] = [Self::Ford, Self::Forest];
    pub fn name(self) -> &'static str {
        match self {
            Self::Ford => "三桥河谷",
            Self::Forest => "雾松林道",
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

impl Battle {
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
            .iter()
            .filter(|(_, n)| side.owns(n.component().kind))
            .map(|(_, n)| usize::from(n.component().kind.mobile()) + n.component().queue.len())
            .sum()
    }
    pub fn capacity_for(&self, side: Side) -> usize {
        let cabins = self
            .world
            .iter()
            .filter(|(_, o)| o.component().kind == side.unit(Cabin) && o.component().remaining == 0)
            .count();
        (9 + 5 * cabins).min(24)
    }
    pub fn populate_map(&mut self) {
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
        for (kind, p) in west {
            if kind == Wood {
                if !crate::frontier::on_land(p, Wood.radius())
                    || trees.iter().any(|q| p.dist(*q) < 0.92)
                    || self.wilds.camps.iter().any(|c| c.pos.dist(p) < 2.4)
                    || self.sites.iter().any(|s| s.pos.dist(p) < 1.55)
                {
                    continue;
                }
                trees.push(p);
            }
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
