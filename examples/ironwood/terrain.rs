//! The smooth shoulders of these ridges are part of the walkable ground.
//! The numbers are also baked into the terrain meshes. Keep the maximum
//! slope below DEPTH / HEIGHT so screen-to-ground has a single solution.
use crate::{
    battle::Pos,
    orders::{DEPTH, HEIGHT},
};

const HILLS: [(f64, f64, f64, f64); 4] = [
    (-7.4, -10.8, 5.2, 2.1),
    (-14., -8.9, 4.6, 1.45),
    (-24.2, -10.8, 5.3, 2.45),
    (-14., 9.05, 4.25, 1.45),
];

pub(crate) fn elevation(p: Pos) -> f64 {
    let p = if p.0 > 0. { Pos(-p.0, -p.1) } else { p };
    let mut peak: f64 = 0.;
    for (x, z, r, h) in HILLS {
        let d2 = (p.0 - x).powi(2) + (p.1 - z).powi(2);
        if d2 < r * r {
            let t = ((r - d2.sqrt()) / (r * 0.62)).min(1.);
            peak = peak.max(h * t * t * (3. - 2. * t));
        }
    }
    peak
}

impl Ground {
    pub(crate) fn flat(&self, p: Pos, r: f64) -> bool {
        let h = self.height(p);
        (0..8).all(|i| {
            let a = f64::from(i) * std::f64::consts::FRAC_PI_4;
            (self.height(Pos(p.0 + a.cos() * r, p.1 + a.sin() * r)) - h).abs() < 0.15
        })
    }
}
pub(crate) fn projected_z(p: Pos) -> f64 {
    p.1 - elevation(p) * HEIGHT / DEPTH
}

pub(crate) fn unproject(p: Pos) -> Pos {
    if elevation(p) == 0. {
        return p;
    }
    let (mut a, mut b) = (p.1, p.1 + 3. * HEIGHT / DEPTH);
    for _ in 0..24 {
        let z = (a + b) * 0.5;
        if projected_z(Pos(p.0, z)) < p.1 {
            a = z;
        } else {
            b = z;
        }
    }
    Pos(p.0, (a + b) * 0.5)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        battle::Battle,
        frontier::{BANK, channel, on_land},
    };

    #[test]
    fn authored_terrain_is_per_world_and_reprojects() -> std::io::Result<()> {
        use crate::{
            maps,
            skirmish::{Arena, Bot},
        };
        use xrack_game::terrain::Brush;
        let mut t = initial()?;
        let mut map = maps::template(Arena::Ford)?;
        let p = Pos(-10.7, 1.1);
        t.stroke([p.0, p.1], [p.0, p.1], 2.2, Brush::Raise(35), true)?;
        map.scene.terrain = Some(t);
        let custom = maps::Scenario::new(map)?;
        let edited = Battle::from_layout(5, Arena::Workshop, Bot::Normal, Some(custom));
        let original = Battle::seeded(5);
        assert!(edited.surface.height(p) > 0.25);
        assert_eq!(original.surface.height(p), 0.);
        assert!(edited.ground(edited.screen(p)).dist(p) < 1e-5);
        assert!(
            edited
                .scene_frame()
                .rows()
                .iter()
                .any(|row| row.instance.prefab == crate::battle::Kind::Champion
                    && row.instance.transform.origin().y > 0.25)
        );
        Ok(())
    }
    #[test]
    fn map_probe_and_live_movement_share_water_and_bridge_rules() -> std::io::Result<()> {
        use crate::{
            battle::Order,
            maps,
            skirmish::{Arena, Bot},
        };
        use xrack_game::terrain::{Brush, Surface};
        let mut map = maps::template(Arena::Ford)?;
        let mut t = initial()?;
        let start = Pos(-7., 0.);
        let end = Pos(-3., 0.);
        t.stroke(
            [-5., -1.5],
            [-5., 1.5],
            0.8,
            Brush::Paint(Surface::Water),
            true,
        )?;
        map.scene.terrain = Some(t.clone());
        let (detour, arrived) = maps::probe(&map, start, end)?;
        assert!(arrived && detour.iter().any(|p| p.1.abs() > 2.));
        let mut b = Battle::from_layout(
            39,
            Arena::Workshop,
            Bot::Passive,
            Some(maps::Scenario::new(map.clone())?),
        );
        let id = b.hero().unwrap().id;
        *b.world.get_mut::<Pos>(id).unwrap() = start;
        b.edit(id).unwrap().command(Order::Move(end));
        let mut last = start;
        for _ in 0..140 {
            b.step();
            let hero = b.hero().unwrap();
            assert!(b.surface.cross(last, hero.pos, hero.radius));
            last = hero.pos;
        }
        assert!(last.dist(end) < 0.3);
        t.stroke(
            [-7., 0.],
            [-3., 0.],
            1.,
            Brush::Paint(Surface::Bridge),
            true,
        )?;
        map.scene.terrain = Some(t);
        let (direct, arrived) = maps::probe(&map, start, end)?;
        assert!(arrived && direct.len() < detour.len());
        Ok(())
    }
    #[test]
    fn hills_clear_the_water_and_all_guards_spawn_on_free_ground() {
        for i in -180..=180 {
            let z = f64::from(i) / 10.;
            for dx in [-BANK, 0., BANK] {
                assert_eq!(elevation(Pos(channel(z) + dx, z)), 0.);
            }
        }
        let game = Battle::seeded(1);
        let bodies = game.bodies();
        for guard in bodies.iter().filter(|b| b.kind.neutral()) {
            assert!(on_land(guard.pos, guard.radius));
            assert!(elevation(guard.pos) > 0.);
            for other in &bodies {
                if guard.id != other.id {
                    assert!(
                        guard.pos.dist(other.pos) >= guard.radius + other.radius,
                        "{:?} and {:?}",
                        guard.pos,
                        other.pos
                    );
                }
            }
        }
    }
}

use crate::frontier::{self, BANK, channel};
use std::{io, sync::Arc};
use xrack_game::terrain::{Surface, Terrain};

/// Built-in games keep their analytic surface and baked art. A painted
/// layout owns the complete replacement grid for this match only.
#[derive(Clone, Default)]
pub(crate) struct Ground(pub Option<Arc<Terrain>>);

pub fn initial() -> io::Result<Terrain> {
    Terrain::sample(
        [120, 72],
        50,
        |[x, z]| (elevation(Pos(x, z)) * 100.).round() as i16,
        |[x, z]| {
            if !frontier::on_land(Pos(x, z), 0.) {
                Surface::Water
            } else if (x - channel(z)).abs() < BANK + 0.5
                && frontier::BRIDGES
                    .iter()
                    .any(|&(center, width)| (z - center).abs() <= width)
            {
                Surface::Bridge
            } else if (z - 0.96 * (x * 0.32).sin()).abs() < 0.7
                || (z.abs() - 10.).abs() < 0.5 && x.abs() < 11.
            {
                Surface::Road
            } else {
                Surface::Grass
            }
        },
    )
}
pub fn check(t: &Terrain) -> io::Result<()> {
    if t.size() != [120, 72] || t.spacing() != 0.5 || !t.symmetric() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "Terrain must be 120 × 72 rotationally symmetric grid",
        ));
    }
    if t.max_rise() > 80 || t.heights().iter().any(|h| !(-100..=400).contains(h)) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "Height or slope limit exceeded, Smooth the slope first",
        ));
    }
    Ok(())
}

fn flooded(surface: Surface) -> bool {
    surface == Surface::Water
}

impl Ground {
    pub fn height(&self, p: Pos) -> f64 {
        self.0
            .as_ref()
            .map_or_else(|| elevation(p), |t| t.elevation([p.0, p.1]))
    }
    pub fn depth(&self, p: Pos) -> f64 {
        p.1 - self.height(p) * HEIGHT / DEPTH
    }
    pub fn unproject(&self, p: Pos) -> Pos {
        if self.0.is_none() {
            return unproject(p);
        }
        let (mut a, mut b) = (p.1 - HEIGHT / DEPTH, p.1 + 4. * HEIGHT / DEPTH);
        for _ in 0..26 {
            let z = (a + b) * 0.5;
            if self.depth(Pos(p.0, z)) < p.1 {
                a = z
            } else {
                b = z
            }
        }
        Pos(p.0, (a + b) * 0.5)
    }
    pub fn land(&self, p: Pos, r: f64) -> bool {
        self.0.as_ref().map_or_else(
            || frontier::on_land(p, r),
            |t| t.clear([p.0, p.1], [p.0, p.1], r, flooded),
        )
    }
    pub fn cross(&self, a: Pos, b: Pos, r: f64) -> bool {
        self.0.as_ref().map_or_else(
            || frontier::dry_segment(a, b, r),
            |t| t.clear([a.0, a.1], [b.0, b.1], r, flooded),
        )
    }
    pub fn landing(&self, p: Pos, r: f64) -> Pos {
        if self.0.is_none() {
            return frontier::landing(p, r);
        }
        let p = p.clamp();
        if self.land(p, r) {
            return p;
        }
        for ring in 1..=92 {
            for i in 0..32 {
                let angle = f64::from(i) * std::f64::consts::TAU / 32.;
                let reach = f64::from(ring) * 0.4;
                let q = Pos(p.0 + reach * angle.cos(), p.1 + reach * angle.sin()).clamp();
                if self.land(q, r) {
                    return q;
                }
            }
        }
        p
    }
    pub fn can_build(&self, p: Pos, r: f64) -> bool {
        self.0.as_ref().map_or_else(
            || (p.0 - channel(p.1)).abs() >= BANK + r + 0.8,
            |t| {
                t.clear([p.0, p.1], [p.0, p.1], r + 0.12, |s| {
                    matches!(s, Surface::Water | Surface::Bridge)
                })
            },
        )
    }
    pub fn pace(&self, p: Pos) -> f64 {
        match self.0.as_ref().map(|t| t.surface([p.0, p.1])) {
            Some(Surface::Road) => 1.18,
            Some(Surface::Rock) => 0.78,
            _ => 1.,
        }
    }
}

/// Shared palette for the tactical map, editor and runtime mesh.
pub fn palette(surface: Surface) -> [u8; 3] {
    match surface {
        Surface::Grass => [89, 119, 64],
        Surface::Earth => [157, 107, 65],
        Surface::Rock => [118, 122, 133],
        Surface::Road => [190, 155, 93],
        Surface::Water => [44, 115, 146],
        Surface::Bridge => [161, 109, 62],
    }
}
