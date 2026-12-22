//! Direct and point-order motion share terrain cells, actor geometry and masks.
use super::Point;
use crate::{
    map::WorldMap,
    physics::{
        Collider2D, CollisionObject, Projection, Query2D, Space2D, Sweep2D,
        planar::{add, dot, mul, sub},
    },
    transform::LocalTransform,
};
use xrack_ecs::{Entity, World};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GroundTarget {
    Boundary,
    Tile([usize; 2]),
    Object(CollisionObject),
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GroundHit {
    pub target: GroundTarget,
    pub contact: Sweep2D,
}

#[derive(Clone, Debug, PartialEq)]
pub struct GroundMotion {
    pub position: Point,
    /// At most four contacts in the order the movement encountered them.
    pub hits: Vec<GroundHit>,
}

#[derive(Clone, Copy, Debug)]
pub struct GroundAgent {
    origin: Point,
    shape: Projection,
    clearance: f64,
    query: Query2D,
}

impl GroundAgent {
    pub fn for_actor(w: &World, actor: Entity, radius: f64) -> Option<Self> {
        let p = w.get::<LocalTransform>(actor)?.0.origin();
        let origin = [p.x, p.z];
        let fallback = Projection::circle(origin, radius)?;
        let shape = Space2D::body(w, actor).unwrap_or(fallback);
        let offset = sub(shape.center(), origin);
        let mut query = Query2D::movement(w, actor);
        if w.get::<Collider2D>(actor).is_some_and(|c| !c.enabled) {
            query.mask = 0;
        }
        // Terrain sampling and map limits use a conservative enclosing
        // circle. Against other props, use both actors' actual footprints.
        let clearance = radius.max(offset[0].hypot(offset[1]) + shape.reach());
        Some(Self {
            origin,
            shape,
            clearance,
            query,
        })
    }

    pub fn clearance(self) -> f64 {
        self.clearance
    }

    pub fn route(self, map: &WorldMap, space: &Space2D, goal: Point) -> Option<Vec<Point>> {
        map.ground_route_with(self.origin, goal, self.clearance, |a, b| {
            space
                .cast(
                    self.shape.translated(sub(a, self.origin)),
                    sub(b, a),
                    self.query,
                )
                .is_none()
        })
    }

    pub fn obstacle(self, space: &Space2D, goal: Point) -> Option<CollisionObject> {
        space
            .cast(self.shape, sub(goal, self.origin), self.query)
            .map(|h| h.target)
    }

    pub fn move_and_slide(
        self,
        map: &WorldMap,
        space: &Space2D,
        delta: Point,
    ) -> Option<GroundMotion> {
        self.slide(map, Some(space), delta)
    }

    pub(super) fn terrain(
        map: &WorldMap,
        origin: Point,
        delta: Point,
        radius: f64,
    ) -> Option<Point> {
        let agent = Self {
            origin,
            shape: Projection::circle(origin, radius)?,
            clearance: radius,
            query: Query2D::default(),
        };
        Some(agent.slide(map, None, delta)?.position)
    }

    fn slide(self, map: &WorldMap, space: Option<&Space2D>, delta: Point) -> Option<GroundMotion> {
        let (w, h, k) = map.scene_units();
        let span = [w / k, h / k];
        let bounds = span.map(|length| length * 0.5 - self.clearance);
        if (0..2).any(|i| {
            !bounds[i].is_finite() || self.origin[i].abs() > bounds[i] || !delta[i].is_finite()
        }) {
            return None;
        }
        let terrain = map.scene.terrain.as_ref().map(|t| {
            let [nx, nz] = t.size();
            (t, [span[0] / nx as f64, span[1] / nz as f64])
        });
        if terrain.is_some_and(|(t, pitch)| {
            !t.clear_grid(self.origin, self.origin, self.clearance, pitch, |s| {
                !s.passable()
            })
        }) {
            return None;
        }
        let mut position = self.origin;
        let mut end = add(position, delta);
        let mut hits = Vec::new();
        for _ in 0..4 {
            let move_by = sub(end, position);
            if move_by[0].hypot(move_by[1]) < 1e-12 {
                break;
            }
            let mut best = None::<GroundHit>;
            let mut consider = |target, contact: Sweep2D| {
                if best.is_none_or(|hit| contact.fraction < hit.contact.fraction) {
                    best = Some(GroundHit { target, contact });
                }
            };
            for i in 0..2 {
                if end[i].abs() > bounds[i] && move_by[i] != 0. {
                    let mut normal = [0.; 2];
                    normal[i] = -end[i].signum();
                    let fraction =
                        ((bounds[i].copysign(end[i]) - position[i]) / move_by[i]).clamp(0., 1.);
                    consider(
                        GroundTarget::Boundary,
                        Sweep2D {
                            normal,
                            fraction,
                            penetration: 0.,
                        },
                    );
                }
            }
            if let Some(space) = space
                && let Some(hit) = space.cast(
                    self.shape.translated(sub(position, self.origin)),
                    move_by,
                    self.query,
                )
            {
                consider(GroundTarget::Object(hit.target), hit.contact);
            }
            if let Some((t, pitch)) = terrain {
                let shape = Projection::circle(position, self.clearance)?;
                let half = pitch.map(|n| n * 0.5);
                for (tile, center, surface) in t.sweep_cells(position, end, self.clearance, pitch) {
                    if !surface.passable()
                        && let Some(contact) =
                            shape.cast(move_by, Projection::rectangle(center, half)?)
                    {
                        consider(GroundTarget::Tile(tile), contact);
                    }
                }
            }
            let Some(hit) = best else {
                position = end;
                break;
            };
            hits.push(hit);
            let Sweep2D {
                fraction, normal, ..
            } = hit.contact;
            // Retain a sub-micrometre gap. A held input can then move
            // tangentially without re-hitting the same wall at t=0.
            let gap = if hit.target == GroundTarget::Boundary {
                0.
            } else {
                1e-7
            };
            let length = move_by[0].hypot(move_by[1]);
            position = add(position, mul(move_by, (fraction - gap / length).max(0.)));
            if hit.target == GroundTarget::Boundary {
                for i in 0..2 {
                    if normal[i] != 0. {
                        position[i] = -normal[i] * bounds[i];
                    }
                }
            }
            let into = dot(sub(end, position), normal);
            if into >= 0. {
                break;
            }
            end = sub(end, mul(normal, into));
        }
        Some(GroundMotion { position, hits })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        navigation::TopDownController,
        physics::{Area2D, CollisionLayers, Footprint, Shape2D},
    };

    fn wall(yaw: i16) -> Collider2D {
        Collider2D {
            footprint: Footprint {
                shape: Shape2D::Rectangle,
                width: 20,
                depth: 800,
                yaw,
                ..Default::default()
            },
            enabled: true,
        }
    }

    #[test]
    fn orders_and_stick_motion_use_the_same_finite_obstacles_on_a_flat_map() {
        let map = WorldMap::new([36, 24], [10; 2]).unwrap();
        let mut w = World::new();
        let actor = w.spawn((
            LocalTransform::at(-4., 0., 0.),
            TopDownController::default(),
        ));
        let gate = w.spawn((LocalTransform::at(0., 0., 0.), wall(0)));
        w.spawn((LocalTransform::at(-2., 0., 0.), Area2D::default()));
        let first = Space2D::capture(&w);
        let agent = GroundAgent::for_actor(&w, actor, 0.24).unwrap();
        let result = agent.move_and_slide(&map, &first, [14., 3.]).unwrap();
        assert!((result.position[0] + 0.34).abs() < 1e-6);
        assert!((result.position[1] - 3.).abs() < 1e-7);
        assert!(matches!(result.hits[0].target,GroundTarget::Object(o) if o.entity == gate));
        assert!(agent.route(&map, &first, [0., 0.]).is_none());
        let goal = [8., 0.];
        let route = agent.route(&map, &first, goal).unwrap();
        assert!(route.len() > 1);
        assert_eq!(route.last(), Some(&goal));
        for p in route {
            let mover = GroundAgent::for_actor(&w, actor, 0.24).unwrap();
            assert!(mover.obstacle(&first, p).is_none());
            w.get_mut::<LocalTransform>(actor)
                .unwrap()
                .set_position(p[0], 0., p[1]);
        }
        w.insert(gate, CollisionLayers { layer: 1, mask: 0 })
            .unwrap();
        let open = Space2D::capture(&w);
        assert_eq!(agent.route(&map, &open, goal), Some(vec![goal]));
        assert_eq!(
            agent
                .move_and_slide(&map, &open, [12., 0.])
                .unwrap()
                .position,
            goal
        );
    }

    #[test]
    fn slides_follow_rotated_tangents_and_a_second_wall_stops_motion() {
        let map = WorldMap::new([36, 24], [10; 2]).unwrap();
        let mut w = World::new();
        let actor = w.spawn((
            LocalTransform::at(-2., 0., 0.),
            TopDownController::default(),
        ));
        let diagonal = w.spawn((LocalTransform::at(0., 0., 0.), wall(45)));
        let agent = GroundAgent::for_actor(&w, actor, 0.24).unwrap();
        let step = agent
            .move_and_slide(&map, &Space2D::capture(&w), [4., 0.])
            .unwrap();
        assert!(step.position[0] > 0.7 && step.position[1] > 1.2, "{step:?}");
        assert_eq!(step.hits.len(), 1);
        w.get_mut::<Collider2D>(diagonal).unwrap().footprint.yaw = 0;
        w.spawn((LocalTransform::at(0., 0., 2.), wall(90)));
        let corner = agent
            .move_and_slide(&map, &Space2D::capture(&w), [4., 3.])
            .unwrap();
        assert_eq!(corner.hits.len(), 2, "{corner:?}");
        assert!(
            (corner.position[0] + 0.34).abs() < 1e-6 && (corner.position[1] - 1.66).abs() < 1e-6
        );
    }
}
