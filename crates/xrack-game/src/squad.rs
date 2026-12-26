//! Planar formation orders over the runtime navigation mesh. Only goals
//! and routes are persisted. Mesh and crowd scratch state are replaceable.
use crate::{
    combat::Vitals,
    map::Placement,
    physics::{Body, Collider2D, Shape},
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
    pub(crate) path: Vec<[f64; 2]>,
    next: usize,
    waiting: u32,
    retry: u32,
    stalled: u32,
    distance: Option<f64>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct RouteStats {
    pub attempted: usize,
    pub blocked: usize,
    pub waiting: usize,
    pub oldest_wait: u32,
    pub stalled: usize,
}

pub struct SquadNavigation {
    replans: usize,
    stats: RouteStats,
    pub(crate) mesh: NavigationMesh,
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
        Self::bake_cells([w, h], [nx, nz], passable)
    }
    /// Align to the authored terrain when possible. A coarser sampling
    /// can close a narrow pass even if both actors start on open cells.
    pub fn bake_cells(
        [w, h]: [f64; 2],
        [nx, nz]: [usize; 2],
        passable: impl Fn([f64; 2]) -> bool,
    ) -> Result<Self, &'static str> {
        if !w.is_finite()
            || !h.is_finite()
            || w <= 0.
            || h <= 0.
            || nx == 0
            || nz == 0
            || nx.saturating_mul(nz) > 10_000
        {
            return Err("invalid navigation grid");
        }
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
            replans: 8,
            stats: RouteStats::default(),
        })
    }
    pub(crate) fn refresh(&mut self, w: &World, members: &[Entity]) -> Result<bool, &'static str> {
        let ids: BTreeSet<_> = members.iter().copied().collect();
        let mut next: Vec<_> = w
            .ordered::<Body>()
            .filter_map(|(e, body)| {
                if ids.contains(&e) || !w.has::<Placement>(e) || w.has::<Collider2D>(e) {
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
        // A declared footprint overrides the 3D proxy, just like Space2D.
        for (e, c) in w.ordered::<Collider2D>() {
            if !c.enabled || ids.contains(&e) || !w.has::<Placement>(e) {
                continue;
            }
            let Some(shape) = w
                .get::<GlobalTransform>(e)
                .and_then(|g| c.footprint.at(g.current))
            else {
                continue;
            };
            let [x, z] = shape.center();
            let [a, b] = shape.half_extents();
            let [u, v] = shape.axis().map(f64::abs);
            let r = shape.radius();
            next.push(NavigationMeshObstacle3D {
                center: point([x, z]),
                size: Vector3D::new(2. * (a * u + b * v + r), 1.6, 2. * (a * v + b * u + r)),
                enabled: true,
            });
        }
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
    pub(crate) fn route(&self, w: &World, id: Entity, target: [f64; 2]) -> Option<SquadGoal> {
        Self::plan_path(&self.mesh, current(w, id)?, target)
    }
    fn plan_path(mesh: &NavigationMesh, origin: Point3D, target: [f64; 2]) -> Option<SquadGoal> {
        let plan = mesh.plan(origin, point(target), 0.1, &[], false);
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
            ..Default::default()
        })
    }
    fn plan_paths(
        &self,
        w: &World,
        orders: impl Iterator<Item = (Entity, [f64; 2])>,
    ) -> Vec<(Entity, Option<SquadGoal>)> {
        let mut jobs: Vec<_> = orders
            .map(|(id, target)| (id, current(w, id), target, None))
            .collect();
        let mesh = &self.mesh;
        let plan = |(_, source, target, output): &mut (
            Entity,
            Option<Point3D>,
            [f64; 2],
            Option<SquadGoal>,
        )| {
            *output = source.and_then(|at| Self::plan_path(mesh, at, *target));
        };
        if jobs.len() >= 4 {
            xrack_ecs::ComputeBudget::current().for_each_adaptive(&mut jobs, plan);
        } else {
            jobs.iter_mut().for_each(plan);
        }
        jobs.into_iter()
            .map(|(id, _, _, result)| (id, result))
            .collect()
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
            routes.push((id, target));
        }
        let ready = self
            .plan_paths(w, routes.into_iter())
            .into_iter()
            .map(|(id, path)| {
                path.map(|route| (id, route))
                    .ok_or("unreachable formation slot")
            })
            .collect::<Result<Vec<_>, _>>()?;
        for (id, route) in ready {
            let _ = w.insert(id, route);
        }
        Ok(())
    }
    /// Limit follow-up path searches. New formations still validate every slot
    /// before committing the initial order.
    pub fn set_replan_budget(&mut self, count: usize) -> Result<(), &'static str> {
        if !(1..=64).contains(&count) {
            return Err("expected 1 to 64 replans per step");
        }
        self.replans = count;
        Ok(())
    }
    pub fn stats(&self) -> RouteStats {
        self.stats
    }
    fn replan(&mut self, w: &mut World, ids: &[Entity], changed: bool) -> Result<(), &'static str> {
        let mut queue = Vec::new();
        for &id in ids {
            if !crate::play::LocalStep::active(w, id)
                || w.get::<Vitals>(id).is_some_and(|v| !v.alive())
            {
                continue;
            }
            let route = w.get_mut::<SquadGoal>(id).ok_or("missing route")?;
            if changed || route.stalled >= 30 {
                self.stats.stalled += usize::from(route.stalled >= 30);
                route.stalled = 0;
                route.waiting = route.waiting.max(1);
                route.retry = 0;
            }
            if route.waiting > 0 {
                route.waiting = route.waiting.saturating_add(1);
                route.retry = route.retry.saturating_sub(1);
                if route.retry == 0 {
                    queue.push((std::cmp::Reverse(route.waiting), id, route.target));
                }
            }
        }
        // Stable order on equal ages prevents a frequently changing obstacle
        // from starving the end of the formation.
        queue.sort_by_key(|v| v.0);
        let orders = queue
            .into_iter()
            .take(self.replans)
            .map(|(_, id, target)| (id, target));
        for (id, result) in self.plan_paths(w, orders) {
            self.stats.attempted += 1;
            if let Some(path) = result {
                w.insert(id, path).map_err(|_| "missing actor")?;
            } else {
                let route = w.get_mut::<SquadGoal>(id).ok_or("missing route")?;
                route.retry = 15;
                route.path.clear();
                route.next = 0;
                self.stats.blocked += 1;
            }
        }
        for (_, route) in w.query::<SquadGoal>() {
            self.stats.waiting += usize::from(route.waiting > 0);
            self.stats.oldest_wait = self.stats.oldest_wait.max(route.waiting.saturating_sub(1));
        }
        Ok(())
    }
    pub fn step(&mut self, w: &mut World, seconds: f64) -> Result<(), &'static str> {
        if !seconds.is_finite() || seconds <= 0. {
            return Err("invalid step");
        }
        self.stats = RouteStats::default();
        let ids: Vec<_> = w.ordered::<SquadGoal>().map(|(id, _)| id).collect();
        if ids.is_empty() {
            return Ok(());
        }
        if ids.len() > 64 {
            return Err("squad limit exceeded");
        }
        let changed = self.refresh(w, &ids)?;
        self.replan(w, &ids, changed)?;
        let mut actors = Vec::new();
        for (i, &id) in ids.iter().enumerate() {
            let pos = current(w, id).ok_or("missing pose")?;
            let alive = crate::play::LocalStep::active(w, id)
                && w.get::<Vitals>(id).is_none_or(Vitals::alive);
            let route = w.get_mut::<SquadGoal>(id).ok_or("missing route")?;
            let mut preferred = Vector3D::default();
            while alive
                && route.waiting == 0
                && let Some(&[x, z]) = route.path.get(route.next)
            {
                let dx = x - pos.x;
                let dz = z - pos.z;
                let d = dx.hypot(dz);
                if d < 0.06 {
                    route.next += 1;
                    route.distance = None;
                    route.stalled = 0;
                    continue;
                }
                if route.distance.is_some_and(|last| d >= last - 1e-5) {
                    route.stalled = route.stalled.saturating_add(1);
                } else {
                    route.distance = Some(d);
                    route.stalled = 0;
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
            if !crate::play::LocalStep::active(w, id) {
                continue;
            }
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

#[test]
fn queued_routes_are_fair_and_blocked_members_retry() {
    let mut nav = SquadNavigation::bake([20., 16.], |_| true).unwrap();
    assert!(nav.set_replan_budget(0).is_err());
    nav.set_replan_budget(1).unwrap();
    let mut world = World::new();
    let ids = [-2., 0., 2.].map(|z| world.spawn((LocalTransform::at(-5., 0., z),)));
    nav.order(&mut world, &ids, [4., 0.]).unwrap();
    for expected in [2u32, 1, 0] {
        nav.stats = RouteStats::default();
        nav.replan(&mut world, &ids, true).unwrap();
        assert_eq!(nav.stats().attempted, 1);
        assert_eq!(
            nav.stats().oldest_wait,
            if expected == 0 { 2 } else { 3 - expected }
        );
    }
    assert_eq!(world.get::<SquadGoal>(ids[2]).unwrap().waiting, 0);
    nav.set_replan_budget(3).unwrap();
    let goal = world.get_mut::<SquadGoal>(ids[0]).unwrap();
    goal.target = [999., 999.];
    goal.stalled = 30;
    nav.step(&mut world, 0.02).unwrap();
    assert_eq!(nav.stats().blocked, 1);
    let goal = world.get_mut::<SquadGoal>(ids[0]).unwrap();
    goal.target = [4., 0.];
    for _ in 0..14 {
        nav.step(&mut world, 0.02).unwrap();
        assert_eq!(nav.stats().attempted, 0);
    }
    nav.step(&mut world, 0.02).unwrap();
    assert_eq!(nav.stats().attempted, 1);
    assert_eq!(nav.stats().waiting, 0);
}

#[test]
fn parallel_orders_are_stable_and_a_bad_slot_preserves_every_prior_route() {
    use std::num::NonZeroUsize;
    let mut nav =
        SquadNavigation::bake([32., 24.], |[x, z]| x.abs() > 1.0 || z.abs() > 2.0).unwrap();
    let mut world = World::new();
    let ids = (0..16)
        .map(|i| world.spawn((LocalTransform::at(-9. + (i % 4) as f64, 0., (i / 4) as f64),)))
        .collect::<Vec<_>>();
    let paths = |world: &World| {
        ids.iter()
            .map(|&e| world.get::<SquadGoal>(e).unwrap().path.clone())
            .collect::<Vec<_>>()
    };
    xrack_ecs::ComputeBudget::new(NonZeroUsize::MIN)
        .run(|| nav.order(&mut world, &ids, [7., -1.]))
        .unwrap();
    let reference = paths(&world);
    xrack_ecs::ComputeBudget::new(NonZeroUsize::new(4).unwrap())
        .run(|| nav.order(&mut world, &ids, [7., -1.]))
        .unwrap();
    assert_eq!(paths(&world), reference);
    assert!(nav.order(&mut world, &ids, [15., -1.]).is_err());
    assert_eq!(paths(&world), reference);
}
