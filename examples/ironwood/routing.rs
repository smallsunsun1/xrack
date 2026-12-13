//! Route around static footprints, then steer past moving neighbours.
use crate::battle::{Body, Pos};
use crate::frontier::{LIMIT_X, LIMIT_Z, dry_segment, landing, on_land};
use std::{
    cmp::Reverse,
    collections::{BinaryHeap, VecDeque},
};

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
    let estimate = |i: usize| {
        let dx = (i % W).abs_diff(end % W);
        let dz = (i / W).abs_diff(end / W);
        10 * dx.max(dz) + 4 * dx.min(dz)
    };
    let mut parent = vec![usize::MAX; W * H];
    let mut cost = vec![usize::MAX; W * H];
    let mut open = BinaryHeap::from([Reverse((estimate(source), 0, source))]);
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
    let mut best = source;
    cost[source] = 0;
    while let Some(Reverse((_, spent, i))) = open.pop() {
        if spent > cost[i] {
            continue;
        }
        if estimate(i) < estimate(best) {
            best = i;
        }
        if i == end {
            break;
        }
        for z in (i / W).saturating_sub(1)..=(i / W + 1).min(H - 1) {
            for x in (i % W).saturating_sub(1)..=(i % W + 1).min(W - 1) {
                let j = x + z * W;
                let diagonal = x != i % W && z != i / W;
                let new = spent + if diagonal { 14 } else { 10 };
                if new >= cost[j] || !free(j) || !dry_segment(point(i), point(j), body.radius) {
                    continue;
                }
                if diagonal && (!free(x + i / W * W) || !free(i % W + z * W)) {
                    continue;
                }
                cost[j] = new;
                parent[j] = i;
                open.push(Reverse((new + estimate(j), new, j)));
            }
        }
    }
    let mut path = VecDeque::new();
    while best != source {
        path.push_front(point(best));
        best = parent[best];
    }
    path
}

#[derive(Clone, Default)]
pub(crate) struct Route {
    goal: Option<Pos>,
    nodes: VecDeque<Pos>,
    blocked: u8,
}
impl Route {
    pub fn advance(&mut self, body: Body, dest: Pos, speed: f64, bodies: &[Body]) -> Pos {
        let dest = landing(dest, body.radius);
        let solid: Vec<_> = bodies
            .iter()
            .filter(|b| b.stationary && b.id != body.id && b.pos.dist(dest) > b.radius)
            .collect();
        let clear = |p: Pos| {
            dry_segment(body.pos, p, body.radius)
                && solid
                    .iter()
                    .all(|b| segment(body.pos, p, b.pos) >= body.radius + b.radius - 0.001)
        };
        let direct = clear(dest);
        if direct {
            self.nodes.clear();
        } else if self.goal.is_none_or(|p| p.dist(dest) > 0.7)
            || self.blocked >= 8
            || self.nodes.front().is_none_or(|&p| !clear(p))
        {
            self.nodes = route(body, dest, &solid);
            self.goal = Some(dest);
            self.blocked = 0;
        }
        while self.nodes.front().is_some_and(|p| p.dist(body.pos) < 0.16) {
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
                self.blocked = 0;
                return p;
            }
        }
        self.blocked = self.blocked.saturating_add(1);
        body.pos
    }
}
