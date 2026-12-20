//! Pure navigation kernels. The application resolves terrain and policy
//! callbacks before entering these algorithms.
use crate::{Point3D, Vector3D, world::*};
use std::collections::{HashMap, HashSet};

/// Use the same search order as authored links without rebuilding the graph
/// or converting a path into a reactive model for each native agent.
#[doc(hidden)]
pub fn indexed_path<I: IntoIterator<Item = (usize, f64)>>(
    count: usize,
    start: usize,
    goal: usize,
    edges: impl Fn(usize) -> I,
) -> Vec<usize> {
    use crate::scene3d::navigation::{path_to, visit_routes};
    if start >= count || goal >= count {
        return Vec::new();
    }
    let (costs, parents) = visit_routes(count, start, Some(goal), |node| {
        edges(node)
            .into_iter()
            .filter(move |&(dest, cost)| dest < count && cost.is_finite() && cost >= 0.)
    });
    path_to(&costs, &parents, start, goal)
}

/// Minimum-cost perfect matching. Rows are members, columns are slots.
/// Negative entries are forbidden. Ties use the first column encountered.
pub fn assign(input: Assignment) -> Vec<i64> {
    let n = input.count as usize;
    if !(1..=64).contains(&n)
        || input.costs.len() != n * n
        || input.costs.iter().any(|v| !v.value.is_finite())
    {
        return vec![];
    }
    let greatest = input.costs.iter().map(|c| c.value).fold(0., f64::max);
    let cost = |i: usize, j: usize| {
        let raw = input.costs[(i - 1) * n + j - 1].value;
        if raw < 0. {
            n as f64 + 1.
        } else if greatest > 0. {
            raw / greatest
        } else {
            0.
        }
    };
    let mut owner = vec![0; n + 1];
    let mut from = vec![0; n + 1];
    let mut row_bias = vec![0.; n + 1];
    let mut col_bias = vec![0.; n + 1];
    for row in 1..=n {
        owner[0] = row;
        let mut column = 0;
        let mut used = vec![false; n + 1];
        let mut distance = vec![f64::INFINITY; n + 1];
        while owner[column] != 0 {
            used[column] = true;
            let i = owner[column];
            let (mut next, mut delta) = (0, f64::INFINITY);
            for j in 1..=n {
                if used[j] {
                    continue;
                }
                let v = cost(i, j) - row_bias[i] - col_bias[j];
                if v < distance[j] {
                    distance[j] = v;
                    from[j] = column;
                }
                if distance[j] < delta {
                    next = j;
                    delta = distance[j];
                }
            }
            if next == 0 {
                return vec![];
            }
            for j in 0..=n {
                if used[j] {
                    row_bias[owner[j]] += delta;
                    col_bias[j] -= delta;
                } else {
                    distance[j] -= delta;
                }
            }
            column = next;
        }
        while column != 0 {
            let previous = from[column];
            owner[column] = owner[previous];
            column = previous;
        }
    }
    let mut slots = vec![0; n];
    for (slot, &row) in owner[1..].iter().enumerate() {
        let member = row - 1;
        if input.costs[member * n + slot].value < 0. {
            return vec![];
        }
        slots[member] = slot as i64;
    }
    slots
}

/// Moves have already passed the application's can-enter predicate. Resolve
/// priority, diagonal crossings and occupancy chains without changing row order.
pub fn arbitrate(input: TrafficInput) -> TrafficResult {
    use GridMoveStatus::*;
    let cols = input.columns;
    let n = input.entries.len();
    if cols <= 0 || input.cells < 0 || input.turn < 0 {
        return Default::default();
    }
    let mut ids = HashSet::new();
    let mut occupants = HashMap::new();
    for (i, r) in input.entries.iter().enumerate() {
        let m = &r.intent;
        if m.id.is_empty()
            || !ids.insert(&m.id)
            || !(0..input.cells).contains(&m.from)
            || occupants.insert(m.from, i).is_some()
            || (r.status == Moved && !(0..input.cells).contains(&m.to))
        {
            return Default::default();
        }
    }
    let mut statuses = input
        .entries
        .iter()
        .map(|row| row.status)
        .collect::<Vec<_>>();
    let mut candidates = (0..n).filter(|&i| statuses[i] == Moved).collect::<Vec<_>>();
    let start = input.turn as usize % n.max(1);
    candidates.sort_by_key(|&i| {
        (
            std::cmp::Reverse(input.entries[i].intent.priority),
            (i + n - start) % n,
        )
    });
    let mut targets = HashSet::new();
    let mut slants = HashSet::new();
    let mut waits = vec![None; n];
    let mut follower = vec![None; n];
    for i in candidates {
        let m = &input.entries[i].intent;
        if targets.contains(&m.to) {
            statuses[i] = Contested;
            continue;
        }
        let (x, y, u, v) = (m.from % cols, m.from / cols, m.to % cols, m.to / cols);
        if x != u && y != v {
            let rising = (x < u) == (y < v);
            let (a, b) = (x.min(u), y.min(v));
            if slants.contains(&(a, b, !rising)) {
                statuses[i] = Crossing;
                continue;
            }
            slants.insert((a, b, rising));
        }
        targets.insert(m.to);
        if let Some(&j) = occupants.get(&m.to) {
            waits[i] = Some(j);
            follower[j] = Some(i);
        }
    }
    let mut settled = (0..n).filter(|&i| waits[i].is_none()).collect::<Vec<_>>();
    while let Some(i) = settled.pop() {
        if let Some(j) = follower[i] {
            if statuses[i] != Moved {
                statuses[j] = Occupied;
            }
            waits[j] = None;
            settled.push(j);
        }
    }
    let moves = input
        .entries
        .into_iter()
        .enumerate()
        .map(|(i, r)| {
            let m = r.intent;
            let status = match waits[i] {
                Some(peer) if !input.rotation || waits[peer] == Some(i) => Cycle,
                _ => statuses[i],
            };
            GridMove {
                id: m.id,
                from: m.from,
                requested: m.to,
                cell: if status == Moved { m.to } else { m.from },
                status,
            }
        })
        .collect();
    TrafficResult {
        valid: true,
        moves,
        turn: ((start + 1) % n.max(1)) as i64,
    }
}

pub fn turn(v: Vector3D, angle: f64) -> Vector3D {
    let (s, c) = angle.to_radians().sin_cos();
    Vector3D::new(v.x * c - v.z * s, 0., v.x * s + v.z * c)
}
pub fn separated(
    actor: PlanarCrowdActor,
    v: Vector3D,
    peer: PlanarCrowdActor,
    w: Vector3D,
    seconds: f64,
    margin: f64,
) -> bool {
    separated_pair(&actor, v, &peer, w, seconds, margin)
}
pub(super) fn separated_pair(
    actor: &PlanarCrowdActor,
    v: Vector3D,
    peer: &PlanarCrowdActor,
    w: Vector3D,
    seconds: f64,
    margin: f64,
) -> bool {
    let (x, z) = (
        actor.position.x - peer.position.x,
        actor.position.z - peer.position.z,
    );
    let (dx, dz) = (v.x - w.x, v.z - w.z);
    let speed = dx.hypot(dz);
    let radii = actor.radius + peer.radius;
    let height = radii + (actor.segment_height + peer.segment_height) / 2.;
    if (actor.position.y - peer.position.y).abs() >= height {
        return true;
    }
    if !speed.is_finite() || !seconds.is_finite() || seconds < 0. {
        return false;
    }
    let at = if speed > 0. {
        (-(x * (dx / speed) + z * (dz / speed)) / speed).clamp(0., seconds)
    } else {
        0.
    };
    (x + dx * at).hypot(z + dz * at) >= x.hypot(z).min(radii + margin) * 0.999999999999
}

pub(super) fn diff(a: Point3D, b: Point3D) -> Vector3D {
    Vector3D::new(a.x - b.x, a.y - b.y, a.z - b.z)
}
pub(super) fn squared(a: Point3D, b: Point3D) -> f64 {
    let d = diff(a, b);
    d.dot(d)
}
pub(super) fn at(a: Point3D, b: Point3D, t: f64) -> Point3D {
    Point3D::new(
        a.x + (b.x - a.x) * t,
        a.y + (b.y - a.y) * t,
        a.z + (b.z - a.z) * t,
    )
}
pub fn area(a: Point3D, b: Point3D, c: Point3D) -> f64 {
    (b.x - a.x) * (c.z - a.z) - (b.z - a.z) * (c.x - a.x)
}

pub fn on_face(face: MeshFace3D, p: Point3D) -> Point3D {
    project_face(&face, p)
}
pub(super) fn project_face(face: &MeshFace3D, p: Point3D) -> Point3D {
    let normal = face.normal;
    let offset = diff(p, face.a).dot(normal) / face.normal_squared;
    let q = Point3D::new(
        p.x - normal.x * offset,
        p.y - normal.y * offset,
        p.z - normal.z * offset,
    );
    let edges = [(face.a, face.b), (face.b, face.c), (face.c, face.a)];
    if edges.iter().all(|&(a, b)| area(a, b, q) >= 0.) {
        return q;
    }
    let (mut best, mut distance) = (face.a, f64::INFINITY);
    for (a, b) in edges {
        let v = diff(b, a);
        let t = (diff(p, a).dot(v) / v.dot(v)).clamp(0., 1.);
        let q = at(a, b, t);
        let d = squared(p, q);
        if d < distance {
            best = q;
            distance = d;
        }
    }
    best
}

/// Separating axis test after rejecting boxes outside the triangle bounds.
pub fn intersects(face: MeshFace3D, obstacle: MeshObstacleBox3D) -> bool {
    intersects_box(&face, &obstacle)
}
pub(super) fn intersects_box(face: &MeshFace3D, obstacle: &MeshObstacleBox3D) -> bool {
    let (p, h) = (obstacle.center, obstacle.half);
    if !(face.lower.x < p.x + h.x
        && face.upper.x > p.x - h.x
        && face.lower.y < p.y + h.y
        && face.upper.y > p.y - h.y
        && face.lower.z < p.z + h.z
        && face.upper.z > p.z - h.z)
    {
        return false;
    }
    let (a, b, c) = (diff(face.a, p), diff(face.b, p), diff(face.c, p));
    let overlaps = |axis: Vector3D| {
        let (x, y, z) = (axis.dot(a), axis.dot(b), axis.dot(c));
        let r = axis.x.abs() * h.x + axis.y.abs() * h.y + axis.z.abs() * h.z;
        x.min(y).min(z) <= r && x.max(y).max(z) >= -r
    };
    overlaps(face.normal)
        && [
            diff(face.b, face.a),
            diff(face.c, face.b),
            diff(face.a, face.c),
        ]
        .into_iter()
        .all(|e| {
            overlaps(Vector3D::new(0., e.z, -e.y))
                && overlaps(Vector3D::new(-e.z, 0., e.x))
                && overlaps(Vector3D::new(e.y, -e.x, 0.))
        })
}

const EPS: f64 = 1e-9;
fn same(a: Point3D, b: Point3D) -> bool {
    (a.x - b.x).abs() <= EPS && (a.z - b.z).abs() <= EPS
}
fn on_gate(p: Point3D, g: &MeshGate3D) -> bool {
    let (a, b) = (g.left, g.right);
    area(a, b, p).abs() <= (b.x - a.x).hypot(b.z - a.z) * EPS
        && p.x >= a.x.min(b.x) - EPS
        && p.x <= a.x.max(b.x) + EPS
        && p.z >= a.z.min(b.z) - EPS
        && p.z <= a.z.max(b.z) + EPS
}
fn crossing(a: Point3D, b: Point3D, g: &MeshGate3D, cursor: f64) -> Point3D {
    let d = diff(b, a);
    let v = diff(g.right, g.left);
    let det = d.x * v.z - d.z * v.x;
    let factor = if det.abs() > EPS {
        ((g.left.x - a.x) * d.z - (g.left.z - a.z) * d.x) / det
    } else if v.x == 0. && v.z == 0. {
        0.
    } else {
        let p = diff(at(a, b, cursor), g.left);
        (p.x * v.x + p.z * v.z) / (v.x * v.x + v.z * v.z)
    };
    at(g.left, g.right, factor.clamp(0., 1.))
}

/// String-pull an oriented XZ corridor and split each straight span at its
/// portals to retain the height of a sloping mesh.
pub fn pull(mut corridor: MeshCorridor) -> MeshPath {
    let (start, end) = (corridor.start, corridor.end);
    let gates = &mut corridor.gates;
    gates.insert(
        0,
        MeshGate3D {
            left: start,
            right: start,
        },
    );
    gates.push(MeshGate3D {
        left: end,
        right: end,
    });
    let mut corners = vec![(0, start)];
    let (mut apex, mut left, mut right) = (start, (0, start), (0, start));
    let mut cursor = 1;
    while cursor < gates.len() {
        let gate = &gates[cursor];
        if same(apex, left.1) && same(apex, right.1) && on_gate(apex, gate) {
            cursor += 1;
            continue;
        }
        let mut corner = None;
        if area(apex, right.1, gate.right) >= 0. {
            if same(apex, right.1) || area(apex, left.1, gate.right) < 0. {
                right = (cursor, gate.right);
            } else {
                corner = Some(left);
            }
        }
        if corner.is_none() && area(apex, left.1, gate.left) <= 0. {
            if same(apex, left.1) || area(apex, right.1, gate.left) > 0. {
                left = (cursor, gate.left);
            } else {
                corner = Some(right);
            }
        }
        if let Some(c) = corner {
            if c.0 <= corners.last().map_or(0, |p| p.0) {
                cursor += 1;
                continue;
            }
            corners.push(c);
            apex = c.1;
            left = c;
            right = c;
            cursor = c.0 + 1;
        } else {
            cursor += 1;
        }
    }
    if corners.last().is_some_and(|last| last.0 != gates.len() - 1) {
        corners.push((gates.len() - 1, end));
    }
    let mut points = vec![NavigationPoint3D { position: start }];
    let mut add = |p| {
        if points
            .last()
            .is_none_or(|last| squared(last.position, p) > 1e-18)
        {
            points.push(NavigationPoint3D { position: p });
        }
    };
    for span in corners.windows(2) {
        let ((i, a), (j, b)) = (span[0], span[1]);
        let mut t: f64 = 0.;
        let d = diff(b, a);
        let size = d.x * d.x + d.z * d.z;
        for gate in &gates[i + 1..j] {
            let point = crossing(a, b, gate, t);
            add(point);
            let p = diff(point, a);
            if size > 0. {
                t = t.max(((p.x * d.x + p.z * d.z) / size).clamp(0., 1.));
            }
        }
        add(b);
    }
    MeshPath { points }
}

pub fn interval(start: f64, travel: f64, low: f64, high: f64) -> TileCrowdInterval {
    let (enter, leave) = if travel > 0. {
        ((low - start) / travel, (high - start) / travel)
    } else if travel < 0. {
        ((high - start) / travel, (low - start) / travel)
    } else if start > low && start < high {
        (0., 1.)
    } else {
        (1., 0.)
    };
    TileCrowdInterval { enter, leave }
}
pub fn clear_map(input: TileSweep, tiles: crate::VecModel<i64>, blocking: Vec<i64>) -> bool {
    let (w, h) = (input.width.0, input.height.0);
    let p = input.position;
    let (dx, dy) = (
        input.velocity.x * input.seconds,
        input.velocity.z * input.seconds,
    );
    let (x, y) = (p.x + dx, p.z + dy);
    if !x.is_finite() || !y.is_finite() {
        return false;
    }
    if tiles.is_empty() {
        return true;
    }
    if !(w > 0. && h > 0. && input.columns > 0) {
        return false;
    }
    let r = input.radius;
    let Some(grid) = crate::TileGrid::new(crate::TileCells::Model(&tiles), input.columns) else {
        return false;
    };
    let [cols, rows] = grid.size();
    let range = |start: f64, end: f64, unit: f64, n: usize| {
        let low = ((start.min(end) - r) / unit).floor() as usize;
        let high = ((start.max(end) + r) / unit).floor() as i64;
        low..(high.saturating_add(1).max(0) as usize).min(n)
    };
    let columns = range(p.x, x, w, cols);
    for row in range(p.z, y, h, rows) {
        let v = interval(p.z, dy, row as f64 * h - r, (row + 1) as f64 * h + r);
        for col in columns.clone() {
            if grid
                .tile([col, row])
                .is_none_or(|cell| cell < 0 || !blocking.contains(&cell))
            {
                continue;
            }
            let u = interval(p.x, dx, col as f64 * w - r, (col + 1) as f64 * w + r);
            if u.enter.max(v.enter).max(0.) < u.leave.min(v.leave).min(1.) {
                return false;
            }
        }
    }
    true
}
pub fn ground_probes(a: Point3D, b: Point3D, origin: Point3D, size: f64) -> GroundProbes {
    let mut result = GroundProbes::default();
    let cells = (b.x - a.x).hypot(b.z - a.z) / size;
    if !cells.is_finite() || size <= 0. || cells > 64_f64.hypot(64.) {
        return result;
    }
    for (l, r, base) in [(a.x, b.x, origin.x), (a.z, b.z, origin.z)] {
        let (start, end) = ((l - base) / size, (r - base) / size);
        if start == end || start.min(end) < 0. || start.max(end) > 64. {
            continue;
        }
        for i in start.min(end).floor() as i64..start.max(end).floor() as i64 {
            let f = ((i + 1) as f64 - start) / (end - start);
            if f > 0. && f < 1. {
                result.samples.push(GroundProbe { fraction: f });
            }
        }
    }
    let steps = 2 * (cells.ceil() as i64).max(1);
    result.samples.extend((1..steps).map(|i| GroundProbe {
        fraction: i as f64 / steps as f64,
    }));
    result
}
pub fn ground_near(a: Point3D, b: Point3D, radius: f64, height: f64) -> bool {
    let range = |v: f64, fallback| if v.is_finite() { v.max(0.) } else { fallback };
    (a.x - b.x).hypot(a.z - b.z) <= range(radius, 0.08) && (a.y - b.y).abs() <= range(height, 0.18)
}
