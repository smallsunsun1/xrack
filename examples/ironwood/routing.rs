//! Route around static footprints, then steer past moving neighbours.
use crate::battle::{Body, Pos};
use crate::frontier::{BANK, LIMIT_X, LIMIT_Z, channel, dry_segment, landing, on_land};
use std::collections::VecDeque;
use xrack_runtime::native::navigation;
use xrack_runtime::world::{Assignment, FormationScalar, grid::Grid};

const W: usize = (2. * LIMIT_X / STEP + 0.5) as usize + 1;
const H: usize = (2. * LIMIT_Z / STEP + 0.5) as usize + 1;
const STEP: f64 = 0.4;

fn point(i: usize) -> Pos {
    Pos(
        (i % W) as f64 * STEP - LIMIT_X,
        (i / W) as f64 * STEP - LIMIT_Z,
    )
    .clamp()
}
fn cell(p: Pos) -> usize {
    (((p.0 + LIMIT_X) / STEP).round() as usize).min(W - 1)
        + W * (((p.1 + LIMIT_Z) / STEP).round() as usize).min(H - 1)
}

fn segment(a: Pos, b: Pos, c: Pos) -> f64 {
    let (dx, dz) = (b.0 - a.0, b.1 - a.1);
    let t = (((c.0 - a.0) * dx + (c.1 - a.1) * dz) / (dx * dx + dz * dz).max(1e-8)).clamp(0., 1.);
    Pos(a.0 + t * dx, a.1 + t * dz).dist(c)
}

fn route(body: Body, goal: Pos, solid: &[&Body]) -> VecDeque<Pos> {
    let source = cell(body.pos);
    let end = cell(goal);
    // Rasterise only the small area covered by each static footprint.
    let mut blocked = vec![false; W * H];
    for b in solid {
        let r = body.radius + b.radius + 0.04;
        let lo = cell(Pos(b.pos.0 - r, b.pos.1 - r));
        let hi = cell(Pos(b.pos.0 + r, b.pos.1 + r));
        for z in lo / W..=hi / W {
            for x in lo % W..=hi % W {
                let i = x + z * W;
                blocked[i] |= point(i).dist(b.pos) < r;
            }
        }
    }
    let free = |i: usize| !blocked[i] && on_land(point(i), body.radius);
    Grid::new(W, W * H)
        .path_toward(source, end, free, |a, b| {
            dry_segment(point(a), point(b), body.radius)
        })
        .into_iter()
        .flatten()
        .skip(1)
        .map(point)
        .collect()
}

// Reserve distinct, reachable-width slots around the click before assigning
// them. Squared distances preserve the ordering of the front and back ranks.
pub fn formation(units: &[Body], target: Pos, bodies: &[Body]) -> Vec<Pos> {
    let n = units.len();
    if n < 2 {
        return units.iter().map(|u| landing(target, u.radius)).collect();
    }
    let radius = units.iter().map(|u| u.radius).fold(0.0, f64::max);
    // Leave a passable aisle for late arrivals after the leading ranks stop.
    let pitch = 4. * radius + 0.16;
    let center = landing(target, radius);
    let cols = (n as f64).sqrt().ceil() as i32;
    let rows = (n as i32 + cols - 1) / cols;
    let mut slots = Vec::with_capacity(n);
    let fixed: Vec<_> = bodies
        .iter()
        .filter(|b| b.stationary && !units.iter().any(|u| u.id == b.id))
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
                if side.abs() >= BANK + radius
                    && (p.0 - channel(p.1)) * side.signum() < BANK + radius
                {
                    continue;
                }
                if p == p.clamp()
                    && on_land(p, radius)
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
    let costs = units
        .iter()
        .flat_map(|u| {
            slots.iter().map(move |p| FormationScalar {
                value: u.pos.dist(*p).powi(2),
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

#[derive(Clone, Default)]
pub(crate) struct Route {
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
    pub fn advance(&mut self, body: Body, dest: Pos, speed: f64, bodies: &[Body]) -> Pos {
        let dest = landing(dest, body.radius);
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
        let solid: Vec<_> = bodies
            .iter()
            .filter(|b| {
                b.id != body.id
                    && b.pos.dist(dest) > b.radius
                    && (b.stationary || (self.detour > 0 && b.pos.dist(body.pos) < 3.6))
            })
            .collect();
        let clear = |p: Pos| {
            dry_segment(body.pos, p, body.radius)
                && solid
                    .iter()
                    .all(|b| segment(body.pos, p, b.pos) >= body.radius + b.radius - 0.001)
        };
        while self.nodes.front().is_some_and(|p| p.dist(body.pos) < 0.16) {
            self.nodes.pop_front();
        }
        if clear(dest) {
            self.nodes.clear();
            self.goal = Some(dest);
        } else if changed || replan || self.nodes.front().is_none_or(|&p| !clear(p)) {
            self.nodes = route(body, dest, &solid);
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
        for offset in [0., 0.42, -0.42, 0.88, -0.88, 1.35, -1.35, 1.68, -1.68] {
            let a = angle + offset;
            let p = Pos(body.pos.0 + a.cos() * step, body.pos.1 + a.sin() * step).clamp();
            if p != body.pos
                && dry_segment(body.pos, p, body.radius)
                && bodies.iter().all(|b| {
                    b.id == body.id
                        || p.dist(b.pos) >= body.radius + b.radius
                        || p.dist(b.pos) > body.pos.dist(b.pos)
                })
            {
                return p;
            }
        }
        body.pos
    }
}
