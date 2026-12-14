//! Incremental platform route construction. Rust owns the stop index, cheapest
//! edge per pair and airborne search frontier. Feasibility is still proven by
//! the actual character, portal and lift controllers used during play.
use crate::{
    Length, Point3D,
    scene3d::navigation::{path_to, visit_routes},
    world::*,
};
use std::collections::{HashMap, VecDeque};
const LIMIT: usize = 256;
fn distance(a: Point3D, b: Point3D) -> f64 {
    (a.x - b.x).hypot(a.y - b.y)
}
pub fn jump_lift(speed: Length, gravity: Length, seconds: f64) -> Length {
    Length(speed.0 * (speed.0 / gravity.0 / 2. + seconds))
}
struct Leg {
    slot: usize,
    ticks: i64,
    cost: f64,
}
struct Trial {
    from: usize,
    to: usize,
    priority: i64,
    tried: bool,
}
#[derive(Default)]
struct Air {
    candidates: Vec<Trial>,
    reachable: Vec<bool>,
    frontier: VecDeque<usize>,
    cursor: usize,
}
impl Air {
    fn mark(&mut self, node: usize) {
        if let Some(visited) = self.reachable.get_mut(node)
            && !*visited
        {
            *visited = true;
            self.frontier.push_back(node);
            self.cursor = 0;
        }
    }
}
#[derive(Default)]
pub struct PlatformGraph {
    input: PlatformInput,
    from: usize,
    to: usize,
    edges: HashMap<(usize, usize), Leg>,
    neighbors: Vec<Vec<usize>>,
    by_ticks: bool,
    air: Air,
}

pub fn begin(graph: &mut PlatformGraph, input: PlatformInput) -> bool {
    let n = input.points.len();
    let valid =
        input.ticket > 0 && n <= LIMIT && valid_node(input.start, n) && valid_node(input.goal, n);
    *graph = PlatformGraph::default();
    if !valid {
        return false;
    }
    graph.input = input;
    graph.neighbors.resize_with(n, Vec::new);
    true
}

fn valid_node(id: i64, n: usize) -> bool {
    usize::try_from(id).is_ok_and(|id| id < n)
}
impl PlatformGraph {
    fn matches(&self, ticket: i64) -> bool {
        ticket > 0 && self.input.ticket == ticket
    }
    fn point(&self, i: usize) -> Point3D {
        self.input.points[i].position
    }
    fn candidate(&self, from: usize, to: usize) -> PlatformCandidate {
        let (a, b) = (self.point(from), self.point(to));
        let (dx, dy) = ((b.x - a.x).abs(), b.y - a.y);
        let input = &self.input;
        let p = &input.profile;
        let seconds = input.max_ticks as f64 * input.seconds;
        let uphill = input.slopes && -dy <= input.height.0 && dx > 0.;
        let jump =
            p.jump_speed.0 > 0. && dx <= p.speed.0 * seconds && dy <= p.max_fall_speed.0 * seconds;
        let lift = jump_lift(p.jump_speed, p.gravity, input.seconds).0;
        PlatformCandidate {
            from: from as i64,
            to: to as i64,
            walk: dx <= input.width.0 + 1e-6 && (dy == 0. || dx > 0. && (dy > 0. || uphill)),
            climb: dx <= 1e-6 && dy != 0. && dy.abs() <= p.climb_speed.0 * seconds,
            drop: dy > 0. && dx <= input.width.0 / 2. && dy <= p.max_fall_speed.0 * seconds,
            jump: jump && dy >= -lift,
            double: jump
                && input.double_jump
                && input.max_ticks > 1
                && dy >= -lift - jump_lift(input.air_speed, p.gravity, input.seconds).0,
            done: false,
        }
    }
}

/// At most one row (256 cheap bounds checks) and one character trial per
/// budget unit. Preserve the original row-major simulation order.
pub fn next_pair(graph: &mut PlatformGraph, ticket: i64) -> PlatformCandidate {
    let n = graph.neighbors.len();
    if !graph.matches(ticket) || graph.from >= n {
        return PlatformCandidate {
            done: true,
            ..Default::default()
        };
    }
    while graph.to < n {
        let to = graph.to;
        graph.to += 1;
        if graph.from == to {
            continue;
        }
        let pair = graph.candidate(graph.from, to);
        if pair.walk || pair.climb || pair.drop || pair.jump || pair.double {
            return pair;
        }
    }
    graph.from += 1;
    graph.to = 0;
    PlatformCandidate {
        from: -1,
        ..Default::default()
    }
}

/// Return the stable leg slot, or -1 if an existing leg is no slower.
pub fn record(
    graph: &mut PlatformGraph,
    ticket: i64,
    from: i64,
    to: i64,
    ticks: i64,
    travel: f64,
    portal: bool,
) -> i64 {
    let n = graph.neighbors.len();
    if !graph.matches(ticket)
        || !valid_node(from, n)
        || !valid_node(to, n)
        || from == to
        || ticks <= 0
    {
        return -1;
    }
    graph.by_ticks |= portal;
    let (a, b) = (from as usize, to as usize);
    let input = &graph.input;
    let p = &input.profile;
    let speed = if input.double_jump {
        input.air_speed.0
    } else {
        0.
    };
    let vertical = speed
        .max(p.jump_speed.0)
        .max(p.climb_speed.0)
        .max(p.max_fall_speed.0);
    let cost = distance(graph.point(a), graph.point(b))
        + (ticks as f64 * input.seconds * p.speed.0.hypot(vertical) - travel).max(0.);
    let slot = if let Some(old) = graph.edges.get(&(a, b)) {
        if old.ticks <= ticks {
            return -1;
        }
        old.slot
    } else {
        graph.neighbors[a].push(b);
        graph.edges.len()
    };
    graph.edges.insert((a, b), Leg { slot, ticks, cost });
    if graph.air.reachable.get(a) == Some(&true) {
        graph.air.mark(b);
    }
    slot as i64
}

pub fn path(graph: &mut PlatformGraph, ticket: i64) -> PlatformPath {
    if !graph.matches(ticket) {
        return Default::default();
    }
    let start = graph.input.start as usize;
    let goal = graph.input.goal as usize;
    let edges = &graph.edges;
    let by_ticks = graph.by_ticks;
    let (costs, parents) = visit_routes(graph.neighbors.len(), start, Some(goal), |i| {
        graph.neighbors[i].iter().map(move |&j| {
            let leg = &edges[&(i, j)];
            (j, if by_ticks { leg.ticks as f64 } else { leg.cost })
        })
    });
    let nodes = path_to(&costs, &parents, start, goal);
    let slots = nodes
        .windows(2)
        .map(|p| graph.edges[&(p[0], p[1])].slot as i64)
        .collect();
    let found = !nodes.is_empty();
    let air = &mut graph.air;
    if !found && !air.candidates.is_empty() && air.reachable.is_empty() {
        air.candidates.sort_by_key(|t| t.priority);
        air.reachable.resize(graph.neighbors.len(), false);
        air.mark(start);
    }
    PlatformPath {
        found,
        slots,
        has_air: !air.candidates.is_empty(),
    }
}

pub fn queue_air(graph: &mut PlatformGraph, ticket: i64, from: i64, to: i64) -> bool {
    let n = graph.neighbors.len();
    if !graph.matches(ticket)
        || !valid_node(from, n)
        || !valid_node(to, n)
        || graph.air.candidates.len() >= n * n
    {
        return false;
    }
    let (from, to) = (from as usize, to as usize);
    let p = graph.point(to);
    let priority = crate::round_to_int(
        distance(p, graph.point(graph.input.goal as usize)) * 1024.
            + distance(graph.point(from), p),
    );
    graph.air.candidates.push(Trial {
        from,
        to,
        priority,
        tried: false,
    });
    true
}

/// A single unit visits one reachable node, or tests one candidate for
/// eligibility. A successful new leg schedules only its newly reachable row.
pub fn next_air(graph: &mut PlatformGraph, ticket: i64) -> PlatformAirStep {
    let done = PlatformAirStep {
        done: true,
        ..Default::default()
    };
    if !graph.matches(ticket) {
        return done;
    }
    let air = &mut graph.air;
    if air.reachable.get(graph.input.goal as usize) != Some(&false) {
        return done;
    }
    if let Some(i) = air.frontier.pop_front() {
        for &to in &graph.neighbors[i] {
            air.mark(to);
        }
        return Default::default();
    }
    let Some(trial) = air.candidates.get_mut(air.cursor) else {
        return done;
    };
    air.cursor += 1;
    if !trial.tried && air.reachable[trial.from] && !air.reachable[trial.to] {
        trial.tried = true;
        return PlatformAirStep {
            from: trial.from as i64,
            to: trial.to as i64,
            active: true,
            done: false,
        };
    }
    Default::default()
}
