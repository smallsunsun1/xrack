//! Planar formation orders over the runtime navigation mesh. Only goals
//! and routes are persisted. Mesh and crowd scratch state are replaceable.
use crate::{
    combat::Vitals,
    map::Placement,
    physics::{Body, Shape},
    transform::{GlobalTransform, LocalTransform},
};
use std::collections::BTreeSet;
use xrack_ecs::{Component, Entity, Reflect, World};
use xrack_runtime::{
    Point3D, Vector3D,
    native::{crowd::CrowdSolver, mesh::NavigationMesh},
    world::{
        CrowdInput, MeshBake, MeshObstacles, NavigationMeshObstacle3D, NavigationPoint3D,
        NavigationTriangle3D, PlanarCrowdActor,
    },
};

#[derive(Default, Clone, Reflect, Component)]
pub struct SquadGoal {
    pub target: [f64; 2],
    path: Vec<[f64; 2]>,
    next: usize,
}
pub struct SquadNavigation {
    mesh: NavigationMesh,
    solver: CrowdSolver,
    obstacles: Vec<NavigationMeshObstacle3D>,
}
fn point([x, z]: [f64; 2]) -> Point3D {
    Point3D::new(x, 0., z)
}
fn current(world: &World, id: Entity) -> Option<Point3D> {
    let p = world.get::<LocalTransform>(id)?.0.origin();
    Some(Point3D::new(p.x, 0., p.z))
}
impl SquadNavigation {
    pub fn bake(
        [w, h]: [f64; 2],
        passable: impl Fn([f64; 2]) -> bool,
    ) -> Result<Self, &'static str> {
        if !(w.is_finite() && h.is_finite() && w > 0. && h > 0.) {
            return Err("invalid dimensions");
        }
        let nx = (w / 0.75).ceil().clamp(1., 100.) as usize;
        let nz = (h / 0.75).ceil().clamp(1., 100.) as usize;
        let position = |x: f64, z: f64| [(x / nx as f64 - 0.5) * w, (z / nz as f64 - 0.5) * h];
        let mut vertices = Vec::new();
        let mut triangles = Vec::new();
        for z in 0..=nz {
            for x in 0..=nx {
                vertices.push(NavigationPoint3D {
                    position: point(position(x as f64, z as f64)),
                });
                if z < nz && x < nx {
                    let a = (z * (nx + 1) + x) as i64;
                    let b = a + 1;
                    let c = b + nx as i64;
                    let enabled = passable(position(x as f64 + 0.5, z as f64 + 0.5));
                    triangles.push(NavigationTriangle3D { a, b, c, enabled });
                    triangles.push(NavigationTriangle3D {
                        a: c,
                        b,
                        c: c + 1,
                        enabled,
                    });
                }
            }
        }
        let mut mesh = NavigationMesh::default();
        if !mesh.bake(MeshBake::new(vertices, triangles)).ok {
            return Err("navigation bake failed");
        }
        Ok(Self {
            mesh,
            solver: Default::default(),
            obstacles: vec![],
        })
    }
    fn refresh(&mut self, w: &World, members: &[Entity]) -> Result<bool, &'static str> {
        let ids: BTreeSet<_> = members.iter().copied().collect();
        let next: Vec<_> = w
            .ordered::<Body>()
            .filter_map(|(e, body)| {
                if ids.contains(&e) || !w.has::<Placement>(e) {
                    return None;
                }
                let p = w.get::<GlobalTransform>(e)?.current.origin();
                let size = match body.shape {
                    Shape::Sphere(r) => Vector3D::new(r * 2., r * 2., r * 2.),
                    Shape::Box(v) => v,
                };
                Some(NavigationMeshObstacle3D {
                    center: p,
                    size,
                    enabled: true,
                })
            })
            .collect();
        if next == self.obstacles {
            return Ok(false);
        }
        let old = self.mesh.revision();
        let status = self.mesh.refresh_obstacles(MeshObstacles {
            obstacles: next.clone(),
            padding: 0.4,
            agent_height: 1.6,
        });
        if !status.ok {
            return Err("obstacle refresh failed");
        }
        self.obstacles = next;
        Ok(self.mesh.revision() != old)
    }
    fn route(&self, w: &World, id: Entity, target: [f64; 2]) -> Option<SquadGoal> {
        let plan = self
            .mesh
            .plan(current(w, id)?, point(target), 0.1, &[], false);
        if !plan.complete || !plan.route.found {
            return None;
        }
        let path: Vec<_> = plan
            .route
            .points
            .iter()
            .skip(1)
            .map(|p| [p.position.x, p.position.z])
            .collect();
        if path.len() > 64 {
            return None;
        }
        Some(SquadGoal {
            target,
            path,
            next: 0,
        })
    }
    /// All members or none. Preserve user assignment order when laying out slots.
    pub fn order(
        &mut self,
        w: &mut World,
        members: &[Entity],
        goal: [f64; 2],
    ) -> Result<(), &'static str> {
        if !(1..=64).contains(&members.len())
            || members.iter().collect::<BTreeSet<_>>().len() != members.len()
            || members
                .iter()
                .any(|&id| !w.has::<LocalTransform>(id) || w.parent(id).is_some())
        {
            return Err("invalid squad");
        }
        self.refresh(w, members)?;
        let width = (members.len() as f64).sqrt().ceil() as usize;
        let mut routes = Vec::new();
        for (i, &id) in members.iter().enumerate() {
            let row = i / width;
            let col = i % width;
            let count = width.min(members.len() - row * width);
            let target = [
                goal[0] + (col as f64 - (count - 1) as f64 / 2.) * 1.55,
                goal[1] + row as f64 * 1.55,
            ];
            routes.push((
                id,
                self.route(w, id, target)
                    .ok_or("unreachable formation slot")?,
            ));
        }
        for (id, route) in routes {
            let _ = w.insert(id, route);
        }
        Ok(())
    }
    pub fn step(&mut self, w: &mut World, seconds: f64) -> Result<(), &'static str> {
        if !seconds.is_finite() || seconds <= 0. {
            return Err("invalid step");
        }
        let ids: Vec<_> = w.ordered::<SquadGoal>().map(|(id, _)| id).collect();
        if ids.is_empty() {
            return Ok(());
        }
        if ids.len() > 64 {
            return Err("squad limit exceeded");
        }
        let changed = self.refresh(w, &ids)?;
        let mut actors = Vec::new();
        for (i, &id) in ids.iter().enumerate() {
            let pos = current(w, id).ok_or("missing pose")?;
            let goal = w.get::<SquadGoal>(id).ok_or("missing route")?.target;
            if changed {
                let updated = self.route(w, id, goal).unwrap_or_else(|| SquadGoal {
                    target: goal,
                    ..Default::default()
                });
                let _ = w.insert(id, updated);
            }
            let alive = w.get::<Vitals>(id).is_none_or(Vitals::alive);
            let route = w.get_mut::<SquadGoal>(id).ok_or("missing route")?;
            let mut preferred = Vector3D::default();
            while alive && let Some(&[x, z]) = route.path.get(route.next) {
                let dx = x - pos.x;
                let dz = z - pos.z;
                let d = dx.hypot(dz);
                if d < 0.06 {
                    route.next += 1;
                    continue;
                }
                let f = 6_f64.min(d / seconds) / d;
                preferred = Vector3D::new(dx * f, 0., dz * f);
                break;
            }
            actors.push(PlanarCrowdActor {
                id: i.to_string(),
                position: pos,
                preferred,
                radius: 0.4,
                segment_height: 0.8,
            });
        }
        let mesh = &self.mesh;
        let moves = self.solver.plan(
            CrowdInput {
                actors,
                seconds,
                margin: 0.06,
                lookahead: 0.42,
            },
            |a, v, dt| {
                let p = mesh.ground_location(a.position, 0.04);
                p.valid && mesh.allows_ground_step(&p, Vector3D::new(v.x * dt, 0., v.z * dt))
            },
        );
        if moves.len() != ids.len() {
            return Err("invalid crowd solution");
        }
        for (id, movement) in ids.into_iter().zip(moves) {
            if let Some(t) = w.get_mut::<LocalTransform>(id) {
                let mut matrix = t.0.coefficients();
                matrix[9] += movement.velocity.x * seconds;
                matrix[11] += movement.velocity.z * seconds;
                t.0 = xrack_runtime::scene3d::Transform3D::from_coefficients(matrix);
            }
        }
        Ok(())
    }
}
#[test]
fn formation_stays_separated_and_goes_around_a_barrier() {
    let mut nav =
        SquadNavigation::bake([16., 12.], |[x, z]| x.abs() > 1. || z.abs() > 1.8).unwrap();
    let mut w = World::new();
    let ids = [-1., 1.].map(|z| w.spawn((LocalTransform::at(-5., 0., z),)));
    nav.order(&mut w, &ids, [5., 0.]).unwrap();
    for _ in 0..270 {
        nav.step(&mut w, 0.02).unwrap();
        let [a, b] = ids.map(|e| current(&w, e).unwrap());
        assert!((a.x - b.x).hypot(a.z - b.z) >= 0.79);
        for p in [a, b] {
            assert!(p.x.abs() >= 0.7 || p.z.abs() >= 1.5);
        }
    }
    for id in ids {
        let p = current(&w, id).unwrap();
        assert!(p.x > 3.8, "{p:?}");
    }
}
