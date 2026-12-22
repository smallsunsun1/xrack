//! Editor-only ground projections. The preview has no actor scripts, clock,
//! audio output or simulation. It reads the same primitives used during Play.
use super::{CollisionForm, Editor, invalid, play};
use std::{fmt::Write, io};
use xrack_ecs::{Registry, World};
use xrack_game::{
    map::{ObjectLayer, WorldMap},
    navigation::Point,
    physics::{Area2D, Body, BodyMode, Collider2D, Projection, RayCast2D, Shape, Space2D, Vehicle},
    transform::{GlobalTransform, LocalTransform},
};
use xrack_runtime::Vector3D;

const GRID: [i64; 12] = [5, 10, 20, 25, 50, 100, 200, 500, 1000, 2500, 5000, 20000];
pub(super) fn zoom(current: i64, change: i64) -> Option<usize> {
    let index = GRID.iter().position(|&g| g == current)?;
    (change != 0)
        .then_some((index as i64 + change.signum()).clamp(0, (GRID.len() - 1) as i64) as usize)
}

pub(super) struct Scene {
    world: World,
    layer: ObjectLayer,
    space: Space2D,
}
struct View {
    origin: Point,
    axis: Point,
    scale: f64,
}
impl View {
    fn joint(&self, out: &mut String, origin: Point, anchors: [Point; 2], end: Point) {
        let [a, b] = self.pixel(origin);
        let [x, z] = self.pixel(anchors[0]);
        let [u, v] = self.pixel(anchors[1]);
        let [c, d] = self.pixel(end);
        let _ = write!(
            out,
            "M{a:.2} {b:.2}L{x:.2} {z:.2}L{u:.2} {v:.2}L{c:.2} {d:.2}M{x:.2} {z:.2}m-4 0h8m-4 -4v8"
        );
    }
    fn pixel(&self, [x, z]: Point) -> Point {
        let [dx, dz] = [
            (x - self.origin[0]) * self.scale,
            (z - self.origin[1]) * self.scale,
        ];
        let [c, s] = self.axis;
        [228. + dx * c + dz * s, 171. + dz * c - dx * s]
    }
    fn path(&self, s: &mut String, shape: Projection) {
        let mut verb = 'M';
        shape.outline(10, |p| {
            let [x, y] = self.pixel(p);
            let _ = write!(s, "{verb}{x:.2} {y:.2}");
            verb = 'L';
        });
        s.push('Z');
    }
}

impl Scene {
    pub(super) fn load(editor: &Editor) -> io::Result<Self> {
        Self::from_map(editor.doc.current(), editor.inspector.registry())
    }
    fn from_map(map: &WorldMap, registry: &Registry) -> io::Result<Self> {
        let (mut world, layer) = map.instantiate_world(registry)?;
        for p in &map.objects {
            let e = layer
                .entity(p.id)
                .ok_or_else(|| invalid("Missing scene actor"))?;
            if !world.has::<LocalTransform>(e) {
                world
                    .insert(e, LocalTransform(map.point_basis(p)))
                    .map_err(|_| invalid("Invalid preview pose"))?;
            }
            let shape = if world.has::<Vehicle>(e) {
                Some(Shape::Box(Vector3D::new(2., 0.48, 4.)))
            } else {
                play::collider(map, p.id).map(|c| c.shape())
            };
            if let Some(shape) = shape {
                world
                    .insert(e, Body::new(BodyMode::Kinematic, shape))
                    .map_err(|_| invalid("Invalid preview shape"))?;
            }
        }
        let space = Space2D::capture(&world);
        Ok(Self {
            world,
            layer,
            space,
        })
    }

    pub(super) fn draw(
        &self,
        actor: u32,
        zoom: Option<usize>,
        form: &mut CollisionForm,
    ) -> io::Result<()> {
        let w = &self.world;
        let e = self
            .layer
            .entity(actor)
            .ok_or_else(|| invalid("Missing preview actor"))?;
        let pose = w
            .get::<GlobalTransform>(e)
            .map(|g| g.current)
            .or_else(|| w.get::<LocalTransform>(e).map(|t| t.0))
            .ok_or_else(|| invalid("Missing preview pose"))?;
        let p = pose.origin();
        let origin = [p.x, p.z];
        let dx = pose.basis_x();
        let norm = dx.x.hypot(dx.z);
        let axis = if norm > 1e-10 {
            [dx.x / norm, dx.z / norm]
        } else {
            [1., 0.]
        };
        let solid = w
            .get::<Collider2D>(e)
            .and_then(|s| s.footprint.at(pose))
            .or_else(|| Space2D::body(w, e));
        let zone = w.get::<Area2D>(e).and_then(|s| s.footprint.at(pose));
        let probe = w.get::<RayCast2D>(e);
        let mut reach = 0.20f64;
        for shape in [solid, zone].into_iter().flatten() {
            let [x, z] = shape.center();
            let [a, b] = [x - p.x, z - p.z];
            let dx = (a * axis[0] + b * axis[1]).abs();
            let dz = (b * axis[0] - a * axis[1]).abs();
            reach = reach
                .max((dx + shape.reach()) / 5.)
                .max((dz + shape.reach()) / 3.5);
        }
        if let Some(r) = probe {
            reach = reach
                .max((f64::from(r.x).abs() + f64::from(r.radius)) / 500.)
                .max((f64::from(r.z).abs() + f64::from(r.radius)) / 350.);
        }
        let fit = GRID
            .iter()
            .position(|&cm| cm as f64 * 0.01 >= reach)
            .unwrap_or(GRID.len() - 1);
        form.grid = GRID[zoom.unwrap_or(fit)];
        let view = View {
            origin,
            axis,
            scale: 4200. / form.grid as f64,
        };
        for i in -5..=5 {
            let _ = write!(form.grid_lines, "M{} 0V342", 228 + 42 * i);
        }
        for i in -4..=4 {
            let _ = write!(form.grid_lines, "M0 {}H456", 171 + 42 * i);
        }
        if let Some(s) = solid {
            view.path(&mut form.outline, s);
        }
        if let Some(j) = w.get::<xrack_game::physics::Joint2D>(e)
            && let Some(other) = j.target.id().and_then(|id| self.layer.entity(id))
            && let Some(g) = w.get::<GlobalTransform>(other)
        {
            let q = g.current.origin();
            let end = [q.x, q.z];
            let anchors = if j.kind == xrack_game::physics::JointKind2D::Distance {
                [origin, end]
            } else {
                [[q.x + j.anchor_x, q.z + j.anchor_z]; 2]
            };
            view.joint(&mut form.joints, origin, anchors, end);
        }
        if let Some(a) = zone {
            view.path(&mut form.range, a);
        }
        if let Some(r) = probe {
            let [from, to] = r.segment(pose);
            let [x, z] = view.pixel(to);
            let _ = write!(form.trace, "M228 171L{x:.2} {z:.2}");
            if r.radius > 0
                && let Some(beam) = Projection::capsule(from, to, f64::from(r.radius) * 0.01)
            {
                view.path(&mut form.beam, beam);
            }
            if let Some(hit) = r.cast(w, e, &self.space) {
                let [x, z] = view.pixel(hit.point);
                form.hit = hit.hit.target.id.into();
                let _ = write!(
                    form.trace,
                    "M{:.2} {z:.2}h12M{x:.2} {:.2}v12",
                    x - 6.,
                    z - 6.
                );
            }
        }
        form.handle_x = 228. + form.dx as f64 * 42. / form.grid as f64;
        form.handle_z = 171. + form.dz as f64 * 42. / form.grid as f64;
        // Limit preview path data independently of scene size or zoom.
        for (key, shape) in self.space.shapes() {
            if key.entity == e {
                continue;
            }
            let [x, z] = view.pixel(shape.center());
            let r = shape.reach() * view.scale;
            if !(x + r >= 0. && x - r <= 456. && z + r >= 0. && z - r <= 342.) {
                continue;
            }
            view.path(&mut form.others, shape);
            if form.others.len() > 32000 {
                break;
            }
        }
        Ok(())
    }
}

/// Only requested by the editor's collision toggle. Studio uses 20 logical
/// units per metre before the Camera2D transform in both fit and follow modes.
pub(in crate::desktop) fn overlay(
    map: &WorldMap,
    registry: &Registry,
    session: Option<&play::Session>,
) -> io::Result<crate::studio_ui::CollisionLines> {
    let (w, h, k) = map.scene_units();
    let view = View {
        origin: [228. / 20. - w / k / 2., 171. / 20. - h / k / 2.],
        axis: [1., 0.],
        scale: 20.,
    };
    let authored;
    let live;
    let (world, space) = if let Some(s) = session {
        let world = &s.runtime.app.world;
        live = Space2D::capture(world);
        (world, &live)
    } else {
        authored = Scene::from_map(map, registry)?;
        (&authored.world, &authored.space)
    };
    let mut lines = crate::studio_ui::CollisionLines::default();
    const LIMIT: usize = 192 * 1024;
    let positions = world
        .join::<xrack_game::map::Placement, GlobalTransform>()
        .map(|(_, p, pose)| {
            let q = pose.current.origin();
            (p.id, [q.x, q.z])
        })
        .collect::<std::collections::BTreeMap<_, _>>();
    for (e, j) in world.ordered::<xrack_game::physics::Joint2D>() {
        if lines.joints.len() > LIMIT {
            break;
        }
        let Some(&end) = j.target.id().and_then(|id| positions.get(&id)) else {
            continue;
        };
        let Some(&start) = world
            .get::<xrack_game::map::Placement>(e)
            .and_then(|p| positions.get(&p.id))
        else {
            continue;
        };
        let anchors = session
            .and_then(|s| s.runtime.app.host.joint_2d(e))
            .map_or_else(
                || {
                    if j.kind == xrack_game::physics::JointKind2D::Distance {
                        [start, end]
                    } else {
                        [[end[0] + j.anchor_x, end[1] + j.anchor_z]; 2]
                    }
                },
                |live| live.anchors,
            );
        view.joint(&mut lines.joints, start, anchors, end);
    }
    for (key, shape) in space.shapes() {
        let out = if !key.area {
            &mut lines.solids
        } else if world
            .get::<Area2D>(key.entity)
            .is_some_and(|a| !a.members().is_empty())
        {
            &mut lines.occupied
        } else {
            &mut lines.areas
        };
        if out.len() < LIMIT {
            view.path(out, shape);
        }
    }
    for (e, ray) in world.ordered::<RayCast2D>() {
        if !ray.enabled {
            continue;
        }
        if lines.rays.len() > LIMIT || lines.hits.len() > LIMIT {
            break;
        }
        let Some(t) = world
            .get::<GlobalTransform>(e)
            .map(|g| g.current)
            .or_else(|| world.get::<LocalTransform>(e).map(|t| t.0))
        else {
            continue;
        };
        let [from, to] = ray.segment(t);
        let [a, b] = view.pixel(from);
        let [x, y] = view.pixel(to);
        let _ = write!(lines.rays, "M{a:.2} {b:.2}L{x:.2} {y:.2}");
        if ray.radius > 0
            && let Some(c) = Projection::capsule(from, to, f64::from(ray.radius) * 0.01)
        {
            view.path(&mut lines.rays, c);
        }
        let hit = if session.is_some() {
            ray.result
        } else {
            ray.cast(world, e, space)
        };
        if let Some(hit) = hit {
            let [x, z] = view.pixel(hit.point);
            let [nx, nz] = hit.hit.contact.normal;
            let _ = write!(
                lines.hits,
                "M{:.2} {z:.2}h8M{x:.2} {:.2}v8M{x:.2} {z:.2}l{:.2} {:.2}",
                x - 4.,
                z - 4.,
                nx * 16.,
                nz * 16.
            );
        }
    }
    Ok(lines)
}
