//! A baked mesh belongs to one component. Queries borrow the graph, spatial
//! index and current obstacle mask. Only a successful bake replaces topology.
use super::navigation::{area, at, diff, intersects_box, project_face, pull, squared};
use crate::{Point3D, Vector3D, world::*};
use std::collections::{HashMap, HashSet};
mod index;
mod routing;
use NavigationMeshIssue as Issue;
use index::{Bounds, Index};
const EPS: f64 = 1e-9;

fn finite(p: Point3D) -> bool {
    p.x.is_finite() && p.y.is_finite() && p.z.is_finite()
}
fn distance(a: Point3D, b: Point3D) -> f64 {
    (a.x - b.x).hypot(a.y - b.y).hypot(a.z - b.z)
}
fn edges(f: &MeshFace3D) -> [(Point3D, Point3D); 3] {
    [(f.a, f.b), (f.b, f.c), (f.c, f.a)]
}
fn side(a: Point3D, b: Point3D, p: Point3D) -> f64 {
    area(a, b, p) / (b.x - a.x).hypot(b.z - a.z)
}
fn contains(f: &MeshFace3D, p: Point3D) -> bool {
    edges(f).into_iter().all(|(a, b)| side(a, b, p) >= -EPS)
}
fn height(f: &MeshFace3D, p: Point3D) -> f64 {
    let n = f.normal;
    f.a.y - (n.x * (p.x - f.a.x) + n.z * (p.z - f.a.z)) / n.y
}
struct Transfer {
    id: String,
    faces: [usize; 2],
}
struct Edge {
    to: usize,
    cost: f64,
    transfer: Option<usize>,
}

#[derive(Default)]
struct Surface {
    faces: Vec<MeshFace3D>,
    index: Index,
    neighbors: Vec<[Option<usize>; 3]>,
    portals: usize,
    // One node per face, then a pair of endpoint nodes for each transfer.
    nodes: Vec<Point3D>,
    adjacency: Vec<Vec<Edge>>,
    transfers: Vec<Transfer>,
    weighted: bool,
    blocked: Vec<bool>,
    blocked_count: i64,
    boxes: Vec<MeshObstacleBox3D>,
}

impl MeshBake {
    /// Match the default settings on NavigationMesh3D.
    pub fn new(vertices: Vec<NavigationPoint3D>, triangles: Vec<NavigationTriangle3D>) -> Self {
        Self {
            vertices,
            triangles,
            max_slope: 45.,
            obstacles: MeshObstacles {
                agent_height: 1.,
                ..Default::default()
            },
            ..Default::default()
        }
    }
}

struct HalfEdge {
    face: usize,
    side: usize,
    from: usize,
}

impl Surface {
    fn node(&mut self, point: Point3D) -> usize {
        let index = self.nodes.len();
        self.nodes.push(point);
        self.adjacency.push(Vec::new());
        index
    }
    fn connect(&mut self, a: usize, b: usize, cost: f64, two_way: bool, transfer: Option<usize>) {
        if !cost.is_finite() {
            return;
        }
        self.adjacency[a].push(Edge {
            to: b,
            cost,
            transfer,
        });
        if two_way {
            self.adjacency[b].push(Edge {
                to: a,
                cost,
                transfer,
            });
        }
    }
    fn walk(&mut self, a: usize, b: usize) {
        self.connect(a, b, distance(self.nodes[a], self.nodes[b]), true, None);
    }
    fn build(input: MeshBake) -> Result<Self, Issue> {
        if !(0.0..90.).contains(&input.max_slope)
            || !input.min_portal_width.is_finite()
            || input.min_portal_width < 0.
        {
            return Err(Issue::InvalidSettings);
        }
        let boxes = obstacles(input.obstacles)?;
        let vertices = input.vertices;
        if !vertices.iter().all(|v| finite(v.position)) {
            return Err(Issue::InvalidVertex);
        }
        let min_normal = input.max_slope.to_radians().cos();
        let mut surface = Self::default();
        let mut faces = Vec::with_capacity(input.triangles.len());
        let vertex = |id: i64| {
            vertices
                .get(usize::try_from(id).map_err(|_| Issue::InvalidTriangle)?)
                .map(|v| v.position)
                .ok_or(Issue::InvalidTriangle)
        };
        for tri in input.triangles {
            let (a, mut b, mut c) = (vertex(tri.a)?, vertex(tri.b)?, vertex(tri.c)?);
            let turn = area(a, b, c);
            let mut ids = [tri.a as usize, tri.b as usize, tri.c as usize];
            if turn < 0. {
                std::mem::swap(&mut b, &mut c);
                ids.swap(1, 2);
            }
            let normal = diff(b, a).cross(diff(c, a));
            let normal_squared = normal.dot(normal);
            if turn.abs() <= EPS || !normal_squared.is_finite() {
                return Err(Issue::InvalidTriangle);
            }
            let walkable = tri.enabled && normal.y.abs() / normal_squared.sqrt() >= min_normal;
            surface.faces.push(MeshFace3D {
                a,
                b,
                c,
                normal,
                normal_squared,
                walkable,
                lower: Point3D::new(
                    a.x.min(b.x).min(c.x),
                    a.y.min(b.y).min(c.y),
                    a.z.min(b.z).min(c.z),
                ),
                upper: Point3D::new(
                    a.x.max(b.x).max(c.x),
                    a.y.max(b.y).max(c.y),
                    a.z.max(b.z).max(c.z),
                ),
            });
            surface.node(Point3D::new(
                a.x / 3. + b.x / 3. + c.x / 3.,
                a.y / 3. + b.y / 3. + c.y / 3.,
                a.z / 3. + b.z / 3. + c.z / 3.,
            ));
            faces.push(ids);
        }
        surface.neighbors.resize(faces.len(), [None; 3]);
        let mut pairs = HashMap::new();
        for (face, ids) in faces.into_iter().enumerate() {
            for side in 0..3 {
                let (a, b) = (ids[side], ids[(side + 1) % 3]);
                let key = (a.min(b), a.max(b));
                // Keep closed edges as sentinels. Disabled and narrow faces
                // still count when detecting a third incident triangle.
                use std::collections::hash_map::Entry;
                let other = match pairs.entry(key) {
                    Entry::Vacant(e) => {
                        e.insert(Some(HalfEdge {
                            face,
                            side,
                            from: a,
                        }));
                        continue;
                    }
                    Entry::Occupied(mut e) => e.get_mut().take().ok_or(Issue::NonManifold)?,
                };
                if other.from == a {
                    return Err(Issue::NonManifold);
                }
                let delta = diff(vertices[a].position, vertices[b].position);
                if surface.faces[face].walkable
                    && surface.faces[other.face].walkable
                    && delta.x.hypot(delta.z) >= input.min_portal_width
                {
                    surface.neighbors[face][side] = Some(other.face);
                    surface.neighbors[other.face][other.side] = Some(face);
                    surface.portals += 1;
                    surface.walk(other.face, face);
                }
            }
        }
        surface.index = Index::build(&surface.faces, &surface.nodes);
        surface.blocked.resize(surface.faces.len(), false);
        let mut costs = HashMap::new();
        for c in input.costs {
            if c.id.is_empty()
                || !c.cost.is_finite()
                || c.cost < 0.
                || costs.insert(c.id, c.cost).is_some()
            {
                return Err(Issue::InvalidLink);
            }
        }
        let mut seen = HashSet::new();
        for link in input.links {
            if link.id.is_empty()
                || !seen.insert(link.id.clone())
                || !finite(link.from)
                || !finite(link.to)
                || !link.tolerance.is_finite()
                || link.tolerance < 0.
                || !link.penalty.is_finite()
                || link.penalty < 0.
            {
                return Err(Issue::InvalidLink);
            }
            let fixed = costs.remove(&link.id);
            if !link.enabled {
                continue;
            }
            if fixed.is_some_and(|v| !(v + link.penalty).is_finite()) {
                return Err(Issue::InvalidLink);
            }
            let Some((a, from)) = surface.project(link.from, link.tolerance, false) else {
                continue;
            };
            let Some((b, to)) = surface.project(link.to, link.tolerance, false) else {
                continue;
            };
            let cost = fixed.unwrap_or_else(|| distance(from, to)) + link.penalty;
            if !cost.is_finite() || (a == b && fixed.is_none()) {
                continue;
            }
            let entry = surface.node(from);
            let exit = surface.node(to);
            let transfer = surface.transfers.len();
            surface.transfers.push(Transfer {
                id: link.id,
                faces: [a, b],
            });
            surface.weighted |= fixed.is_some();
            surface.walk(a, entry);
            surface.connect(entry, exit, cost, link.two_way, Some(transfer));
            surface.walk(exit, b);
        }
        if !costs.is_empty() {
            return Err(Issue::InvalidLink);
        }
        surface.set_obstacles(boxes);
        Ok(surface)
    }

    fn set_obstacles(&mut self, boxes: Vec<MeshObstacleBox3D>) -> bool {
        if boxes == self.boxes {
            return false;
        }
        let mut mask = vec![false; self.faces.len()];
        let mut count = 0;
        for obstacle in &boxes {
            let (p, r) = (obstacle.center, obstacle.half);
            let bounds = Bounds {
                low: Point3D::new(p.x - r.x, p.y - r.y, p.z - r.z),
                high: Point3D::new(p.x + r.x, p.y + r.y, p.z + r.z),
            };
            self.index.visit(&self.faces, bounds, |i| {
                if !mask[i] && intersects_box(&self.faces[i], obstacle) {
                    mask[i] = true;
                    count += 1;
                }
            });
        }
        self.boxes = boxes;
        if mask == self.blocked {
            return false;
        }
        self.blocked = mask;
        self.blocked_count = count;
        true
    }

    fn project(&self, p: Point3D, tolerance: f64, vertical: bool) -> Option<(usize, Point3D)> {
        if !finite(p) || !tolerance.is_finite() || tolerance < 0. {
            return None;
        }
        let mut best = None;
        let mut limit = if vertical {
            tolerance
        } else {
            tolerance * tolerance
        };
        self.index
            .visit(&self.faces, Bounds::around(p, tolerance), |i| {
                if self.blocked[i] {
                    return;
                }
                let face = &self.faces[i];
                let (point, d) = if vertical {
                    if !contains(face, p) {
                        return;
                    }
                    let y = height(face, p);
                    (Point3D::new(p.x, y, p.z), (p.y - y).abs())
                } else {
                    let q = project_face(face, p);
                    (q, squared(p, q))
                };
                if d.is_finite()
                    && (d < limit || (d == limit && best.is_none_or(|(old, _)| i < old)))
                {
                    best = Some((i, point));
                    limit = d;
                }
            });
        best
    }
}

fn obstacles(input: MeshObstacles) -> Result<Vec<MeshObstacleBox3D>, Issue> {
    let pad = input.padding;
    let offset = input.agent_height / 2.;
    if !pad.is_finite() || pad < 0. || !input.agent_height.is_finite() || input.agent_height <= 0. {
        return Err(Issue::InvalidSettings);
    }
    input
        .obstacles
        .into_iter()
        .filter(|o| o.enabled)
        .map(|o| {
            let s = o.size;
            let half = Vector3D::new(s.x / 2. + pad, s.y / 2. + offset, s.z / 2. + pad);
            let p = o.center;
            let center = Point3D::new(p.x, p.y - offset, p.z);
            if !(s.x > 0.
                && s.y > 0.
                && s.z > 0.
                && finite(Point3D::new(p.x - half.x, center.y - half.y, p.z - half.z))
                && finite(Point3D::new(p.x + half.x, center.y + half.y, p.z + half.z)))
            {
                return Err(Issue::InvalidSettings);
            }
            Ok(MeshObstacleBox3D { center, half })
        })
        .collect()
}

#[derive(Default)]
pub struct NavigationMesh {
    surface: Surface,
    revision: i64,
    last_issue: Option<Issue>,
}

impl NavigationMesh {
    pub fn revision(&self) -> i64 {
        self.revision
    }
    fn status(&self, ok: bool) -> MeshStatus {
        MeshStatus {
            ok,
            issue: self.last_issue.unwrap_or(Issue::Empty),
            revision: self.revision,
            walkable_count: self.surface.index.len() as i64,
            portal_count: self.surface.portals as i64,
            traversal_link_count: self.surface.transfers.len() as i64,
            blocked_face_count: self.surface.blocked_count,
        }
    }
    pub fn bake(&mut self, input: MeshBake) -> MeshStatus {
        match Surface::build(input) {
            Ok(surface) => {
                self.last_issue = Some(if surface.index.len() == 0 {
                    Issue::Empty
                } else {
                    Issue::Valid
                });
                self.surface = surface;
                self.revision = self.revision.saturating_add(1);
                self.status(true)
            }
            Err(issue) => {
                self.last_issue = Some(issue);
                self.status(false)
            }
        }
    }
    pub fn refresh_obstacles(&mut self, input: MeshObstacles) -> MeshStatus {
        let Ok(boxes) = obstacles(input) else {
            return self.status(false);
        };
        if self.surface.set_obstacles(boxes) {
            self.revision = self.revision.saturating_add(1);
        }
        self.status(true)
    }
    pub fn locate(&self, point: Point3D, tolerance: f64) -> NavigationLocation3D {
        match self.surface.project(point, tolerance, false) {
            Some((face, position)) => NavigationLocation3D {
                valid: true,
                face: face as i64,
                position,
            },
            None => NavigationLocation3D {
                face: -1,
                ..Default::default()
            },
        }
    }
    pub fn ground_location(&self, point: Point3D, tolerance: f64) -> NavigationGroundLocation3D {
        match self.surface.project(point, tolerance, true) {
            Some((face, position)) => NavigationGroundLocation3D {
                valid: true,
                face: face as i64,
                position,
                revision: self.revision,
            },
            None => Default::default(),
        }
    }
    pub fn allows_ground_step(
        &self,
        origin: &NavigationGroundLocation3D,
        displacement: Vector3D,
    ) -> bool {
        let Ok(mut i) = usize::try_from(origin.face) else {
            return false;
        };
        let mut start = origin.position;
        let to = Point3D::new(start.x + displacement.x, start.y, start.z + displacement.z);
        if !origin.valid
            || origin.revision != self.revision
            || displacement.y != 0.
            || !finite(start)
            || !finite(to)
        {
            return false;
        }
        let s = &self.surface;
        for depth in 0..s.faces.len() {
            let Some(face) = s.faces.get(i) else {
                return false;
            };
            if !face.walkable
                || s.blocked[i]
                || !contains(face, start)
                || (depth == 0 && (height(face, start) - start.y).abs() > EPS)
            {
                return false;
            }
            if contains(face, to) {
                return true;
            }
            let length = (to.x - start.x).hypot(to.z - start.z);
            let slack = if length > 0. {
                (EPS / length).min(1.)
            } else {
                1.
            };
            let (mut fraction, mut next) = (2., None);
            for (j, (a, b)) in edges(face).into_iter().enumerate() {
                let end = side(a, b, to);
                let begin = side(a, b, start).max(0.);
                if end >= -EPS || !end.is_finite() || !begin.is_finite() {
                    continue;
                }
                let t = begin / (begin - end);
                let candidate = s.neighbors[i][j].filter(|&id| !s.blocked[id]);
                if t < fraction - slack
                    || ((t - fraction).abs() <= slack && next.is_none() && candidate.is_some())
                {
                    fraction = t;
                    next = candidate;
                }
            }
            let Some(neighbor) = next else { return false };
            i = neighbor;
            start = at(start, to, fraction);
        }
        false
    }
}

// Typed SDK entry points share the same component-owned NavigationMesh.
pub fn bake(mesh: &mut NavigationMesh, input: MeshBake) -> MeshStatus {
    mesh.bake(input)
}
pub fn refresh(mesh: &mut NavigationMesh, input: MeshObstacles) -> MeshStatus {
    mesh.refresh_obstacles(input)
}
pub fn locate(mesh: &mut NavigationMesh, point: Point3D, tolerance: f64) -> NavigationLocation3D {
    mesh.locate(point, tolerance)
}
pub fn ground(
    mesh: &mut NavigationMesh,
    point: Point3D,
    tolerance: f64,
) -> NavigationGroundLocation3D {
    mesh.ground_location(point, tolerance)
}
pub fn step(
    mesh: &mut NavigationMesh,
    origin: NavigationGroundLocation3D,
    displacement: Vector3D,
) -> bool {
    mesh.allows_ground_step(&origin, displacement)
}
pub fn plan(
    mesh: &mut NavigationMesh,
    start: Point3D,
    goal: Point3D,
    tolerance: f64,
    avoiding: Vec<String>,
    partial: bool,
) -> NavigationPlan3D {
    mesh.plan(start, goal, tolerance, &avoiding, partial)
}

#[cfg(test)]
#[test]
fn local_query_skips_distant_faces_and_uses_source_order_for_ties() {
    let mut bake = MeshBake::new(Vec::new(), Vec::new());
    for i in 0..512 {
        let x = (i % 256) as f64 * 2.;
        let a = bake.vertices.len() as i64;
        for p in [(x, 0.), (x + 1., 0.), (x, 1.)] {
            bake.vertices.push(NavigationPoint3D {
                position: Point3D::new(p.0, 0., p.1),
            });
        }
        bake.triangles.push(NavigationTriangle3D {
            a,
            b: a + 1,
            c: a + 2,
            enabled: true,
        });
    }
    let mut mesh = NavigationMesh::default();
    assert_eq!(mesh.bake(bake).walkable_count, 512);
    let point = Point3D::new(36.25, 0., 0.25);
    let mut candidates = Vec::new();
    let surface = &mesh.surface;
    surface
        .index
        .visit(&surface.faces, Bounds::around(point, 0.05), |i| {
            candidates.push(i)
        });
    candidates.sort_unstable();
    assert_eq!(candidates, [18, 274]);
    assert_eq!(mesh.ground_location(point, 0.).face, 18);
    assert_eq!(mesh.locate(point, 0.).face, 18);
}
