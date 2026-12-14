//! Per-query overlays on the baked graph. Explicit traversal costs need two
//! virtual endpoints so that walking within a face can compete with a shortcut.
use super::*;
use crate::scene3d::navigation::{path_to, visit_routes};

#[derive(Clone, Copy)]
struct Location {
    face: usize,
    point: Point3D,
}

impl Surface {
    fn open(&self, node: usize) -> bool {
        if node < self.faces.len() {
            return !self.blocked[node];
        }
        self.transfers[(node - self.faces.len()) / 2]
            .faces
            .iter()
            .all(|&face| !self.blocked[face])
    }

    fn owner(&self, node: usize) -> usize {
        if node < self.faces.len() {
            return node;
        }
        let offset = node - self.faces.len();
        self.transfers[offset / 2].faces[offset % 2]
    }

    fn route(&self, from: Location, to: Location, excluded: &HashSet<&str>) -> Vec<usize> {
        let n = self.nodes.len();
        let (count, start, goal) = if self.weighted {
            (n + 2, n, n + 1)
        } else {
            (n, from.face, to.face)
        };
        let mut access = Vec::new();
        if self.weighted {
            access.push((from.face, distance(from.point, self.nodes[from.face])));
            if from.face == to.face {
                access.push((goal, distance(from.point, to.point)));
            }
            for node in self.faces.len()..n {
                if self.owner(node) == from.face && self.open(node) {
                    access.push((node, distance(from.point, self.nodes[node])));
                }
            }
        }
        let (costs, parents) = visit_routes(count, start, Some(goal), |node| {
            let first = if node == n { &access[..] } else { &[] };
            let last = (self.weighted && node < n && self.owner(node) == to.face)
                .then(|| (goal, distance(self.nodes[node], to.point)));
            first
                .iter()
                .copied()
                .chain(
                    self.adjacency
                        .get(node)
                        .into_iter()
                        .flatten()
                        .filter_map(|edge| {
                            self.usable(edge, excluded).then_some((edge.to, edge.cost))
                        }),
                )
                .chain(last)
        });
        path_to(&costs, &parents, start, goal)
    }

    fn usable(&self, edge: &Edge, excluded: &HashSet<&str>) -> bool {
        self.open(edge.to)
            && edge
                .transfer
                .is_none_or(|index| !excluded.contains(self.transfers[index].id.as_str()))
    }

    // Partial plans use reachability, not distance from the nearest node.
    // Each reachable triangle contributes a closest point on its surface.
    fn closest(&self, start: Location, target: Point3D, excluded: &HashSet<&str>) -> Location {
        let mut best = start;
        let mut radius = distance(start.point, target);
        if !radius.is_finite() {
            return start;
        }
        let mut visited = vec![false; self.nodes.len()];
        visited[start.face] = true;
        let mut stack = vec![start.face];
        let mut chosen = None;
        while let Some(node) = stack.pop() {
            if let Some(face) = self.faces.get(node) {
                let point = project_face(face, target);
                let d = distance(point, target);
                if d < radius || (d == radius && chosen.is_none_or(|i| node < i)) {
                    radius = d;
                    chosen = Some(node);
                    best = Location { face: node, point };
                }
            }
            for edge in &self.adjacency[node] {
                if !visited[edge.to] && self.usable(edge, excluded) {
                    visited[edge.to] = true;
                    stack.push(edge.to);
                }
            }
        }
        best
    }

    fn assemble(&self, start: Location, goal: Location, path: &[usize]) -> NavigationRoute3D {
        if path.is_empty() {
            return NavigationRoute3D::default();
        }
        let mut result = NavigationRoute3D {
            found: true,
            faces: vec![start.face as i64],
            ..Default::default()
        };
        let mut gates = Vec::new();
        let mut origin = start.point;
        let faces = self.faces.len();
        let mut previous: Option<usize> = None;
        for &node in path.iter().filter(|&&node| node < self.nodes.len()) {
            if node < faces {
                record_face(&mut result, node);
                if let Some(prev) = previous.filter(|&i| i < faces) {
                    let Some(side) = self.neighbors[prev].iter().position(|n| *n == Some(node))
                    else {
                        return Default::default();
                    };
                    let (right, left) = edges(&self.faces[prev])[side];
                    gates.push(MeshGate3D { left, right });
                }
            } else if let Some(prev) = previous.filter(|&i| i >= faces) {
                let offset = prev - faces;
                let transfer = &self.transfers[offset / 2];
                let (from, to) = (self.nodes[prev], self.nodes[node]);
                append_walk(&mut result, std::mem::take(&mut gates), origin, from);
                if result.points.last().is_none_or(|p| p.position != from) {
                    result.points.push(NavigationPoint3D { position: from });
                }
                let arrival = result.points.len() as i64;
                result.transfers.push(NavigationTransfer3D {
                    id: transfer.id.clone(),
                    departure: arrival - 1,
                    arrival,
                    from,
                    to,
                    reversed: !offset.is_multiple_of(2),
                });
                result.points.push(NavigationPoint3D { position: to });
                origin = to;
            }
            previous = Some(node);
        }
        record_face(&mut result, goal.face);
        append_walk(&mut result, gates, origin, goal.point);
        result
    }
}

fn record_face(route: &mut NavigationRoute3D, face: usize) {
    if route.faces.last().copied() != Some(face as i64) {
        route.faces.push(face as i64);
    }
}
fn append_walk(
    route: &mut NavigationRoute3D,
    gates: Vec<MeshGate3D>,
    start: Point3D,
    end: Point3D,
) {
    let segment = pull(MeshCorridor { gates, start, end });
    let skip = usize::from(!route.points.is_empty());
    route.points.extend(segment.points.into_iter().skip(skip));
}

impl NavigationMesh {
    pub fn plan(
        &self,
        from: Point3D,
        to: Point3D,
        tolerance: f64,
        avoiding: &[String],
        allow_partial: bool,
    ) -> NavigationPlan3D {
        let s = &self.surface;
        let locate = |p| {
            s.project(p, tolerance, false)
                .map(|(face, point)| Location { face, point })
        };
        let Some(start) = locate(from) else {
            return Default::default();
        };
        let excluded = avoiding.iter().map(String::as_str).collect();
        if let Some(goal) = locate(to) {
            let path = s.route(start, goal, &excluded);
            if !path.is_empty() {
                return NavigationPlan3D {
                    route: s.assemble(start, goal, &path),
                    complete: true,
                };
            }
        }
        if !allow_partial || !finite(to) {
            return Default::default();
        }
        let goal = s.closest(start, to, &excluded);
        let path = s.route(start, goal, &excluded);
        NavigationPlan3D {
            route: s.assemble(start, goal, &path),
            complete: false,
        }
    }
}
