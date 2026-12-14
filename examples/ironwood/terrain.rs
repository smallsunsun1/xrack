//! The smooth shoulders of these ridges are part of the walkable ground.
//! The numbers are also baked into the terrain meshes. Keep the maximum
//! slope below DEPTH / HEIGHT so screen-to-ground has a single solution.
use crate::{
    battle::Pos,
    orders::{DEPTH, HEIGHT},
};

const HILLS: [(f64, f64, f64, f64); 7] = [
    (-7.4, -10.8, 5.2, 2.1),
    (-14., -8.9, 4.6, 1.45),
    (-24.2, -10.8, 5.3, 2.45),
    (-14., 9.05, 4.25, 1.45),
    (5.38, -14.96, 2.55, 1.37),
    (20.5, 12.2, 5.3, 2.55),
    (20., -13.35, 5.2, 2.35),
];

pub(crate) fn elevation(p: Pos) -> f64 {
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

pub(crate) fn flat(p: Pos, r: f64) -> bool {
    let h = elevation(p);
    (0..8).all(|i| {
        let a = f64::from(i) * std::f64::consts::FRAC_PI_4;
        (elevation(Pos(p.0 + a.cos() * r, p.1 + a.sin() * r)) - h).abs() < 0.15
    })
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
