//! Route around static footprints, then steer past moving neighbours.
use crate::battle::{Body, Pos};
use crate::{
    frontier::{BANK, LIMIT_X, LIMIT_Z, channel},
    terrain::Ground,
};
use std::collections::VecDeque;
use xrack_game::navigation::NavGrid;
use xrack_runtime::native::navigation;
use xrack_runtime::world::{Assignment, FormationScalar};

const W: usize = (2. * LIMIT_X / STEP + 0.5) as usize + 1;
const H: usize = (2. * LIMIT_Z / STEP + 0.5) as usize + 1;
const STEP: f64 = 0.4;

pub fn grid() -> Option<NavGrid> {
    NavGrid::new([-LIMIT_X, -LIMIT_Z], [W, H], STEP)
}
fn pos([x, z]: [f64; 2]) -> Pos {
    Pos(x, z).clamp()
}

fn segment(a: Pos, b: Pos, c: Pos) -> f64 {
    let (dx, dz) = (b.0 - a.0, b.1 - a.1);
    let t = (((c.0 - a.0) * dx + (c.1 - a.1) * dz) / (dx * dx + dz * dz).max(1e-8)).clamp(0., 1.);
    Pos(a.0 + t * dx, a.1 + t * dz).dist(c)
}

// Conservative broad phase. A point outside either expanded axis
// cannot touch the swept disc. Keep the exact distance checks at edges.
fn within_box(a: Pos, b: Pos, radius: f64) -> bool {
    (a.0 - b.0).abs() <= radius + 1e-7 && (a.1 - b.1).abs() <= radius + 1e-7
}

/// Share just the obstacle raster within one simulation tick. Goal
/// exclusions can change even for the same radius, so compare the actual
/// stationary footprints before borrowing a cached layer.
#[derive(Default)]
pub(crate) struct RouteGrids {
    layers: Vec<Layer>,
    pub timed: bool,
    pub searches: usize,
    pub reused: usize,
    pub search_ns: u128,
}
struct Layer {
    radius: f64,
    fixed: Vec<(Pos, f64)>,
    grid: NavGrid,
}

impl RouteGrids {
    pub fn new(timed: bool) -> Self {
        Self {
            timed,
            ..Self::default()
        }
    }

    fn obstacles<'a>(
        &'a mut self,
        radius: f64,
        solid: &[&Body],
    ) -> Option<std::borrow::Cow<'a, NavGrid>> {
        let fixed = || {
            solid
                .iter()
                .filter(|b| !b.kind.mobile())
                .map(|b| (b.pos, b.radius))
        };
        let index = if let Some(i) = self
            .layers
            .iter()
            .position(|l| l.radius == radius && l.fixed.iter().copied().eq(fixed()))
        {
            self.reused += 1;
            i
        } else {
            let mut base = grid()?;
            if self.layers.len() >= 8 {
                for b in solid {
                    base.block_disc([b.pos.0, b.pos.1], radius + b.radius + 0.04);
                }
                return Some(std::borrow::Cow::Owned(base));
            }
            let fixed: Vec<_> = fixed().collect();
            for (p, r) in &fixed {
                base.block_disc([p.0, p.1], radius + *r + 0.04);
            }
            self.layers.push(Layer {
                radius,
                fixed,
                grid: base,
            });
            self.layers.len() - 1
        };
        let mut nav = std::borrow::Cow::Borrowed(&self.layers[index].grid);
        for b in solid.iter().filter(|b| b.kind.mobile()) {
            nav.to_mut()
                .block_disc([b.pos.0, b.pos.1], radius + b.radius + 0.04);
        }
        Some(nav)
    }
}

fn route(
    body: Body,
    goal: Pos,
    solid: &[&Body],
    ground: &Ground,
    grids: &mut RouteGrids,
) -> VecDeque<Pos> {
    let Some(nav) = grids.obstacles(body.radius, solid) else {
        return VecDeque::new();
    };
    nav.path_toward(
        [body.pos.0, body.pos.1],
        [goal.0, goal.1],
        |p| ground.land(pos(p), body.radius),
        |a, b| ground.cross(pos(a), pos(b), body.radius),
    )
    .into_iter()
    .flatten()
    .skip(1)
    .map(pos)
    .collect()
}

// Reserve distinct, reachable-width slots around the click before assigning
// them. Squared distances preserve the ordering of the front and back ranks.
pub fn formation(
    units: &[Body],
    target: Pos,
    bodies: &[Body],
    ground: &Ground,
    ranks: bool,
) -> Vec<Pos> {
    if units.iter().any(|u| u.kind.air()) {
        let foot: Vec<_> = units.iter().copied().filter(|u| !u.kind.air()).collect();
        let land = formation(&foot, target, bodies, ground, ranks);
        if land.len() != foot.len() {
            return vec![];
        }
        let mut ground_slots = land.into_iter();
        let mut sky = Vec::new();
        let mut result = Vec::new();
        for u in units {
            if u.kind.air() {
                let Some(slot) = (0..=120)
                    .map(|i| {
                        let a = i as f64 * 2.39996;
                        let radius = (i as f64).sqrt() * 0.94;
                        Pos(target.0 + a.cos() * radius, target.1 + a.sin() * radius).clamp()
                    })
                    .find(|&v| {
                        sky.iter().all(|p: &Pos| p.dist(v) > 0.96)
                            && bodies
                                .iter()
                                .filter(|b| b.kind.air() && !units.iter().any(|s| s.id == b.id))
                                .all(|b| b.pos.dist(v) >= b.radius + u.radius)
                    })
                else {
                    return vec![];
                };
                sky.push(slot);
                result.push(slot);
            } else if let Some(slot) = ground_slots.next() {
                result.push(slot);
            }
        }
        return result;
    }
    let n = units.len();
    if n < 2 {
        return units
            .iter()
            .map(|u| ground.landing(target, u.radius))
            .collect();
    }
    let radius = units.iter().map(|u| u.radius).fold(0.0, f64::max);
    // Leave a passable aisle for late arrivals after the leading ranks stop.
    let pitch = 4. * radius + 0.16;
    let center = ground.landing(target, radius);
    let cols = (n as f64).sqrt().ceil() as i32;
    let rows = (n as i32 + cols - 1) / cols;
    let mut slots = Vec::with_capacity(n);
    let fixed: Vec<_> = bodies
        .iter()
        .filter(|b| !b.kind.air() && b.stationary && !units.iter().any(|u| u.id == b.id))
        .collect();
    // Never send the last rank back across a river bend to fill a
    // blocked cell. Prefer nearby openings on the destination bank.
    let side = center.0 - channel(center.1);
    for ring in 0..=8 {
        for row in -ring..rows + ring {
            for col in -ring..cols + ring {
                if ring > 0
                    && col > -ring
                    && col < cols + ring - 1
                    && row > -ring
                    && row < rows + ring - 1
                {
                    continue;
                }
                let p = Pos(
                    center.0 + (f64::from(col) - f64::from(cols - 1) * 0.5) * pitch,
                    center.1 + (f64::from(row) - f64::from(rows - 1) * 0.5) * pitch,
                );
                if ground.0.is_none()
                    && side.abs() >= BANK + radius
                    && (p.0 - channel(p.1)) * side.signum()
                        < BANK
                            + radius
                            + if ranks && side.abs() > BANK + 3. * radius {
                                radius * 1.5
                            } else {
                                0.
                            }
                {
                    continue;
                }
                if p == p.clamp()
                    && ground.land(p, radius)
                    && fixed
                        .iter()
                        .all(|b| p.dist(b.pos) >= b.radius + radius + 0.04)
                {
                    slots.push(p);
                }
            }
        }
        if slots.len() >= n {
            slots.sort_by(|a, b| a.dist(center).total_cmp(&b.dist(center)));
            slots.truncate(n);
            break;
        }
    }
    if slots.len() != n {
        return vec![];
    }
    // Give melee units the leading edge on long marches. Assign only once
    // per command so ranks do not oscillate when the centroid changes.
    let mean = units.iter().fold(Pos::default(), |p, u| {
        Pos(p.0 + u.pos.0 / n as f64, p.1 + u.pos.1 / n as f64)
    });
    let length = mean.dist(center);
    let costs = units
        .iter()
        .flat_map(|u| {
            slots.iter().map(move |p| FormationScalar {
                value: u.pos.dist(*p).powi(2)
                    + if ranks && length > 4. && u.kind.reach() > 2. {
                        let front = ((p.0 - center.0) * (center.0 - mean.0)
                            + (p.1 - center.1) * (center.1 - mean.1))
                            / length;
                        4. * (front + pitch * n as f64)
                    } else {
                        0.
                    },
            })
        })
        .collect();
    navigation::assign(Assignment {
        count: n as i64,
        costs,
    })
    .into_iter()
    .map(|i| slots[i as usize])
    .collect()
}

#[derive(xrack_ecs::Component, Default, Clone)]
pub(crate) struct Route {
    pub swept: bool,
    pub steer: bool,
    goal: Option<Pos>,
    nodes: VecDeque<Pos>,
    stalled: u8,
    best_distance: f64,
    detour: u8,
}
impl Route {
    pub fn waypoints(&self) -> impl Iterator<Item = Pos> + '_ {
        self.nodes.iter().copied()
    }
    pub fn advance(
        &mut self,
        body: Body,
        dest: Pos,
        speed: f64,
        bodies: &[Body],
        ground: &Ground,
    ) -> Pos {
        self.advance_in(
            body,
            dest,
            speed,
            bodies,
            ground,
            &mut RouteGrids::default(),
        )
    }

    pub fn advance_in(
        &mut self,
        body: Body,
        dest: Pos,
        speed: f64,
        bodies: &[Body],
        ground: &Ground,
        grids: &mut RouteGrids,
    ) -> Pos {
        let air = body.kind.air();
        let dest = if air {
            dest.clamp()
        } else {
            ground.landing(dest, body.radius)
        };
        let distance = body.pos.dist(dest);
        let changed = self.goal.is_none_or(|p| p.dist(dest) > 0.7);
        if changed || distance + speed * 0.5 < self.best_distance {
            self.best_distance = distance;
            self.stalled = 0;
        } else {
            self.stalled = self.stalled.saturating_add(1);
        }
        // Sliding sideways can keep an agent "moving" indefinitely. If it
        // stops closing distance, plan around the other movers temporarily.
        let replan = self.stalled >= 12;
        if replan {
            self.detour = 16;
            self.stalled = 0;
            self.best_distance = distance;
        } else {
            self.detour = self.detour.saturating_sub(1);
        }
        // All candidate directions share the same maximum step. Build
        // the local collision list once, while retaining every obstacle
        // needed for long paths, including detours around other movers.
        let mut solid = Vec::new();
        let mut nearby = Vec::new();
        let reach = body.radius + speed.abs() + body.pos.dist(body.pos.clamp());
        for other in bodies {
            if other.id == body.id || other.kind.air() != air {
                continue;
            }
            if within_box(body.pos, other.pos, reach + other.radius) {
                nearby.push(other);
            }
            if !air
                && (other.stationary
                    || (self.detour > 0
                        && within_box(body.pos, other.pos, 3.6)
                        && other.pos.dist(body.pos) < 3.6))
                && (!within_box(dest, other.pos, other.radius)
                    || other.pos.dist(dest) > other.radius)
            {
                solid.push(other);
            }
        }
        let clear = |p: Pos| {
            if !air && !ground.cross(body.pos, p, body.radius) {
                return false;
            }
            let lo = Pos(body.pos.0.min(p.0), body.pos.1.min(p.1));
            let hi = Pos(body.pos.0.max(p.0), body.pos.1.max(p.1));
            solid.iter().all(|b| {
                let r = body.radius + b.radius;
                b.pos.0 < lo.0 - r
                    || b.pos.0 > hi.0 + r
                    || b.pos.1 < lo.1 - r
                    || b.pos.1 > hi.1 + r
                    || segment(body.pos, p, b.pos) >= r - 0.001
            })
        };
        while self.nodes.front().is_some_and(|p| p.dist(body.pos) < 0.16) {
            self.nodes.pop_front();
        }
        if clear(dest) {
            self.nodes.clear();
            self.goal = Some(dest);
        } else if changed || replan || self.nodes.front().is_none_or(|&p| !clear(p)) {
            let start = grids.timed.then(std::time::Instant::now);
            self.nodes = route(body, dest, &solid, ground, grids);
            grids.searches += 1;
            if let Some(at) = start {
                grids.search_ns += at.elapsed().as_nanos();
            }
            self.goal = Some(dest);
        }
        // Skip grid corners when the swept footprint fits. Avoid walking
        // back to the rounded source cell after a new route is computed.
        while self.nodes.get(1).is_some_and(|&p| clear(p)) {
            self.nodes.pop_front();
        }
        let target = self.nodes.front().copied().unwrap_or(dest);
        let angle = (target.1 - body.pos.1).atan2(target.0 - body.pos.0);
        let step = body.pos.dist(target).min(speed);
        // Slow down when a narrow passage is occupied. Prefer an opening
        // on the right before backing up, without intersecting another disc.
        let steps = if self.steer { 3 } else { 1 };
        for rate in [1., 0.55, 0.25].into_iter().take(steps) {
            let step = step * rate;
            for offset in [
                0., 0.42, -0.42, 0.88, -0.88, 1.35, -1.35, 1.68, -1.68, 2.25, -2.25,
            ]
            .into_iter()
            .take(if self.steer && self.detour > 0 { 11 } else { 9 })
            {
                let a = angle + offset;
                let p = Pos(body.pos.0 + a.cos() * step, body.pos.1 + a.sin() * step).clamp();
                if p != body.pos
                    && (air || ground.cross(body.pos, p, body.radius))
                    && nearby.iter().all(|b| {
                        if self.swept {
                            let d = body.pos.dist(b.pos);
                            let limit = body.radius + b.radius;
                            let separation = segment(body.pos, p, b.pos);
                            if d < limit {
                                p.dist(b.pos) > d && separation + 1e-8 >= d
                            } else {
                                separation + 1e-8 >= limit
                            }
                        } else {
                            p.dist(b.pos) >= body.radius + b.radius
                                || p.dist(b.pos) > body.pos.dist(b.pos)
                        }
                    })
                {
                    return p;
                }
            }
        }
        body.pos
    }
}

#[cfg(test)]
mod swept_tests {
    use super::*;
    use crate::{
        battle::{Battle, Kind},
        skirmish::{Arena, Bot},
    };
    #[test]
    fn grid_reuse_is_radius_and_footprint_specific_and_never_leaks_a_detour() {
        let b = Battle::skirmish(7, Arena::Ford, Bot::Passive);
        let mut fixed = b.hero().unwrap();
        fixed.kind = Kind::Tower;
        fixed.pos = Pos(-8., 0.);
        fixed.radius = 0.6;
        let mut mobile = b.hero().unwrap();
        mobile.pos = Pos(-4., 0.);
        mobile.radius = 0.4;
        let mut grids = RouteGrids::default();
        let open = |nav: &NavGrid| nav.is_open([-4., 0.], |_| true);
        assert!(open(&grids.obstacles(0.3, &[&fixed]).unwrap()));
        assert!(!open(&grids.obstacles(0.3, &[&fixed, &mobile]).unwrap()));
        assert!(open(&grids.obstacles(0.3, &[&fixed]).unwrap()));
        assert_eq!(grids.reused, 2);
        grids.obstacles(0.5, &[&fixed]).unwrap();
        fixed.pos = Pos(-4., 0.);
        assert!(!open(&grids.obstacles(0.3, &[&fixed]).unwrap()));
        assert!(open(&grids.obstacles(0.3, &[]).unwrap()));
        assert_eq!(grids.reused, 2);
        for n in 1..=12 {
            let radius = f64::from(n) * 0.1;
            assert!(!open(&grids.obstacles(radius, &[&fixed]).unwrap()));
        }
        assert_eq!(grids.layers.len(), 8);
    }

    #[test]
    fn candidate_bounds_include_clamped_steps_and_touching_neighbors() {
        let start = Pos(-5., 0.);
        assert!(within_box(start, Pos(-4., 0.), 1.));
        assert!(within_box(start, Pos(-4. + 1e-9, 0.), 1.));
        assert!(!within_box(start, Pos(0., 0.), 1.));
        for p in [start, Pos(LIMIT_X + 1., 0.), Pos(0., -LIMIT_Z - 1.)] {
            let step = 0.15;
            let reach = step + p.dist(p.clamp());
            for angle in 0..48 {
                let a = f64::from(angle) * std::f64::consts::TAU / 48.;
                let end = Pos(p.0 + step * a.cos(), p.1 + step * a.sin()).clamp();
                for t in [0., 0.33, 0.75, 1.] {
                    let center = Pos(p.0 + (end.0 - p.0) * t, p.1 + (end.1 - p.1) * t);
                    let neighbor = Pos(center.0 + 0.7 * a.cos(), center.1 + 0.7 * a.sin());
                    assert!(within_box(p, neighbor, reach + 0.7));
                }
            }
        }
    }

    #[test]
    fn a_large_step_cannot_cross_a_stationary_footprint() {
        let b = Battle::skirmish(7, Arena::Ford, Bot::Passive);
        let mut mover = b.hero().unwrap();
        mover.pos = Pos(-9., 0.);
        let mut other = b
            .bodies()
            .into_iter()
            .find(|v| v.kind == Kind::Tower)
            .unwrap();
        other.pos = Pos(-7., 0.);
        // A moving neighbour is absent from the static planner, so this
        // exercises the final dynamic sweep rather than the grid path.
        other.stationary = false;
        let mut route = Route {
            swept: true,
            ..Default::default()
        };
        let result = route.advance(mover, Pos(-5., 0.), 4., &[mover, other], &b.surface);
        assert!(segment(mover.pos, result, other.pos) >= mover.radius + other.radius - 1e-8);
        assert_ne!(result, Pos(-5., 0.));
    }
}
