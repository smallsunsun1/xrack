//! Shared GPU geometry for the independent sensor preview and scene debug view.
use super::{CollisionForm, Tab, bad, invalid, offset, play};
use crate::studio_ui::{ShapeView, VolumeForm};
use std::io;
use xrack_ecs::{ComponentData, Inspection, Registry};
use xrack_game::{
    map::WorldMap,
    physics::{Area3D, CharacterMotor, RayCast3D, VolumeShape},
    transform::{GlobalTransform, decompose},
};
use xrack_runtime::{Color, Point3D, Quaternion3D, Transform3D, Vector3D};

const SOLID: u32 = 0x60abffa0;
const RAY: u32 = 0xffbd4aff;
const AREA: u32 = 0x30e1af60;
const ACTIVE: u32 = 0xcaff7390;
const MUTED: u32 = 0x8b9eb640;

#[derive(Default)]
pub(super) struct Orbit {
    pub angle: i32,
    pub zoom: i32,
    pub rotating: bool,
}

pub(super) fn key(tab: Tab) -> &'static str {
    match tab {
        Tab::Solid => "Collider",
        Tab::Area => "Area3D",
        Tab::Probe => "RayCast3D",
        Tab::Layers => "CollisionLayers",
    }
}
fn shape(
    rows: &mut Vec<ShapeView>,
    position: Point3D,
    orientation: Quaternion3D,
    mesh: &str,
    extent: [f64; 3],
    color: u32,
) {
    rows.push(ShapeView {
        guide: false,
        mesh: mesh.into(),
        position,
        orientation,
        extent: Vector3D::new(extent[0], extent[1], extent[2]),
        tint: Color(color | 0xff),
        alpha: f64::from(color & 255) / 255.,
    });
}
fn sphere(rows: &mut Vec<ShapeView>, p: Point3D, r: f64, color: u32) {
    shape(
        rows,
        p,
        Quaternion3D::IDENTITY,
        "primitive:sphere",
        [r; 3],
        color,
    );
}
fn capsule(
    rows: &mut Vec<ShapeView>,
    p: Point3D,
    q: Quaternion3D,
    r: f64,
    segment: f64,
    color: u32,
) {
    if segment <= 0. {
        sphere(rows, p, r, color);
        return;
    }
    shape(
        rows,
        p,
        q,
        "primitive:cylinder",
        [2. * r, segment, 2. * r],
        color,
    );
    let d = q.rotate(Vector3D::new(0., segment * 0.5, 0.));
    for sign in [-1., 1.] {
        sphere(
            rows,
            Point3D::new(p.x + sign * d.x, p.y + sign * d.y, p.z + sign * d.z),
            r,
            color,
        );
    }
}
fn line(rows: &mut Vec<ShapeView>, [a, b]: [Point3D; 2], radius: f64, color: u32) {
    let (x, y, z) = (b.x - a.x, b.y - a.y, b.z - a.z);
    let length = x.hypot(y).hypot(z);
    if length < 1e-8 {
        return;
    }
    let axis = if x.hypot(z) < 1e-9 {
        Vector3D::new(1., 0., 0.)
    } else {
        Vector3D::new(z, 0., -x)
    };
    let q = Quaternion3D::from_axis_angle(axis, (y / length).clamp(-1., 1.).acos().to_degrees());
    let center = Point3D::new(a.x + x * 0.5, a.y + y * 0.5, a.z + z * 0.5);
    if radius > 0. {
        capsule(rows, center, q, radius, length, 0xffac373a);
    }
    let d = 0.038_f64.max(length * 0.006);
    shape(rows, center, q, "primitive:cylinder", [d, length, d], color);
    sphere(rows, b, d * 1.8, color);
}

fn shapes(
    rows: &mut Vec<ShapeView>,
    t: Transform3D,
    motor: Option<&CharacterMotor>,
    area: Option<&Area3D>,
    ray: Option<&RayCast3D>,
    preview: bool,
) {
    if let Some(m) = motor {
        capsule(
            rows,
            t.origin(),
            Quaternion3D::IDENTITY,
            m.radius,
            m.segment,
            SOLID,
        );
    }
    if let Some(a) = area {
        let at = a.transform(t);
        let p = at.origin();
        let q = decompose(at).map_or(Quaternion3D::IDENTITY, |v| v.0);
        let [x, y, z] = a.dimensions();
        let color = if !a.monitoring {
            MUTED
        } else if !a.members().is_empty() {
            ACTIVE
        } else {
            AREA
        };
        match a.shape {
            VolumeShape::Box => shape(rows, p, q, "primitive:box", [x, y, z], color),
            VolumeShape::Sphere => sphere(rows, p, x * 0.5, color),
            VolumeShape::Capsule => capsule(rows, p, q, x * 0.5, y - x, color),
            VolumeShape::Cylinder => shape(rows, p, q, "primitive:cylinder", [x, y, z], color),
        }
    }
    if let Some(r) = ray.filter(|r| r.enabled || preview) {
        line(
            rows,
            r.segment(t),
            r.radius,
            if r.enabled { RAY } else { MUTED },
        );
        if let Some(hit) = r.result {
            let [x, y, z] = hit.point;
            let [nx, ny, nz] = hit.normal;
            let point = Point3D::new(x, y, z);
            sphere(rows, point, 0.08, 0xff644dff);
            line(
                rows,
                [
                    point,
                    Point3D::new(x + nx * 0.65, y + ny * 0.65, z + nz * 0.65),
                ],
                0.,
                0xff7955ff,
            );
        }
    }
}

pub(in crate::desktop) fn overlay(
    map: &WorldMap,
    session: Option<&play::Session>,
) -> io::Result<Vec<ShapeView>> {
    let mut rows = Vec::new();
    let matrices = if session.is_none() {
        Some(map.scene_matrices(|id| play::pivot(map, id))?)
    } else {
        None
    };
    for p in &map.objects {
        if rows.len() >= 4096 {
            break;
        }
        if let Some(s) = session {
            let w = &s.runtime.app.world;
            let Some(e) = s.entity(p.id) else {
                continue;
            };
            if let Some(t) = w.get::<GlobalTransform>(e) {
                shapes(
                    &mut rows,
                    t.current,
                    w.get::<CharacterMotor>(e),
                    w.get::<Area3D>(e),
                    w.get::<RayCast3D>(e),
                    false,
                );
            }
        } else if let Some(frame) = &matrices {
            let t = frame.world(p.id)?;
            shapes(
                &mut rows,
                t,
                play::read::<CharacterMotor>(map, p.id, "CharacterMotor").as_ref(),
                play::read::<Area3D>(map, p.id, "Area3D").as_ref(),
                play::read::<RayCast3D>(map, p.id, "RayCast3D").as_ref(),
                false,
            );
        }
    }
    Ok(rows)
}

fn cm(v: f64) -> i64 {
    (100. * v).round() as i64
}
pub(super) fn publish(map: &WorldMap, id: u32, tab: Tab, orbit: &Orbit, form: &mut CollisionForm) {
    let area = play::read::<Area3D>(map, id, "Area3D");
    let ray = play::read::<RayCast3D>(map, id, "RayCast3D");
    let motor = play::read::<CharacterMotor>(map, id, "CharacterMotor");
    let collider = play::collider(map, id);
    let mut rows = Vec::new();
    let origin = Point3D::default();
    if let Some(c) = collider {
        if c.shape == play::Geometry::Box {
            shape(
                &mut rows,
                origin,
                Quaternion3D::IDENTITY,
                "primitive:box",
                [2. * c.extent(); 3],
                SOLID,
            );
        } else {
            sphere(&mut rows, origin, c.extent(), SOLID);
        }
    } else if motor.is_none() {
        sphere(&mut rows, origin, 0.075, 0xe7f2ffff);
    }
    shapes(
        &mut rows,
        Transform3D::IDENTITY,
        motor.as_ref(),
        area.as_ref(),
        ray.as_ref(),
        true,
    );
    let (focus, eye, distance) = fit(&rows, orbit);
    reference_grid(&mut rows, distance);
    let enabled = match tab {
        Tab::Probe => ray.as_ref().is_some_and(|r| r.enabled),
        Tab::Area => area.as_ref().is_some_and(|a| a.monitoring),
        _ => true,
    };
    let r = ray.unwrap_or_default();
    let a = area.unwrap_or_default();
    let solid = collider.unwrap_or_default();
    let [w, h, d] = a.size.map(i64::from);
    let [x, y, z] = if tab == Tab::Probe {
        r.offset.map(cm)
    } else {
        a.offset.map(i64::from)
    };
    let [tx, ty, tz] = r.target.map(cm);
    let [pitch, yaw, roll] = a.angles.map(i64::from);
    let kind = if tab == Tab::Solid {
        i64::from(solid.shape == play::Geometry::Box)
    } else {
        match a.shape {
            VolumeShape::Sphere => 0,
            VolumeShape::Box => 1,
            VolumeShape::Capsule => 2,
            VolumeShape::Cylinder => 3,
        }
    };
    let (bodies, areas) = if tab == Tab::Probe {
        (r.bodies, r.areas)
    } else {
        (a.bodies, a.areas)
    };
    form.attached = map
        .scene
        .components(id)
        .is_some_and(|data| data.contains_key(key(tab)));
    form.enabled = enabled;
    form.spatial = true;
    form.volume = VolumeForm {
        shapes: rows.into(),
        distance,
        eye,
        focus,
        name: key(tab).into(),
        enabled,
        rotating: orbit.rotating,
        kind,
        w,
        h,
        d,
        x,
        y,
        z,
        pitch,
        yaw,
        roll,
        tx,
        ty,
        tz,
        radius: if tab == Tab::Probe {
            cm(r.radius)
        } else {
            solid.radius.into()
        },
        bounce: solid.bounce.into(),
        bodies,
        areas,
        monitorable: a.monitorable,
    };
}

pub(super) fn edit(
    reg: &Registry,
    map: &WorldMap,
    id: u32,
    tab: Tab,
    verb: &str,
    k: i64,
) -> io::Result<ComponentData> {
    let mut data = map.scene.components(id).cloned().unwrap_or_default();
    let name = key(tab);
    if verb == "attach" {
        if data.contains_key(name) {
            reg.detach_data(&mut data, name).map_err(io::Error::other)?;
        } else {
            reg.attach_data(&mut data, name).map_err(io::Error::other)?;
        }
        return Ok(data);
    }
    let old = data.get(name).ok_or_else(bad)?;
    let mut fields = match tab {
        Tab::Solid => {
            let mut c = play::read::<play::Collider>(map, id, name).ok_or_else(bad)?;
            match verb {
                "kind" if matches!(k, 0 | 1) => {
                    c.shape = if k == 1 {
                        play::Geometry::Box
                    } else {
                        play::Geometry::Sphere
                    }
                }
                "radius" if (10..=400).contains(&k) => c.radius = k as i32,
                "bounce" if (0..=100).contains(&k) => c.bounce = k as i32,
                _ => return Err(bad()),
            }
            Inspection::collect(&c).stored
        }
        Tab::Area => {
            let mut a = play::read::<Area3D>(map, id, name).ok_or_else(bad)?;
            match verb {
                "kind" => {
                    a.shape = match k {
                        0 => VolumeShape::Sphere,
                        1 => VolumeShape::Box,
                        2 => VolumeShape::Capsule,
                        3 => VolumeShape::Cylinder,
                        _ => return Err(bad()),
                    }
                }
                "width" => a.size[0] = k.try_into().map_err(|_| bad())?,
                "height" => a.size[1] = k.try_into().map_err(|_| bad())?,
                "depth" => a.size[2] = k.try_into().map_err(|_| bad())?,
                "x" => a.offset[0] = offset(k)?,
                "y" => a.offset[1] = offset(k)?,
                "z" => a.offset[2] = offset(k)?,
                "pitch" => a.angles[0] = offset(k)?,
                "yaw" => a.angles[1] = offset(k)?,
                "roll" => a.angles[2] = offset(k)?,
                "bodies" => a.bodies = !a.bodies,
                "areas" => a.areas = !a.areas,
                "enabled" => a.monitoring = !a.monitoring,
                "monitorable" => a.monitorable = !a.monitorable,
                _ => return Err(bad()),
            }
            if !a.valid() {
                return Err(invalid(
                    "Check the shape size and rotation. A capsule must be at least as tall as its diameter",
                ));
            }
            Inspection::collect(&a).stored
        }
        Tab::Probe => {
            let mut r = play::read::<RayCast3D>(map, id, name).ok_or_else(bad)?;
            let cm = || offset(k).map(|n| f64::from(n) * 0.01);
            match verb {
                "x" => r.offset[0] = cm()?,
                "y" => r.offset[1] = cm()?,
                "z" => r.offset[2] = cm()?,
                "target-x" => r.target[0] = cm()?,
                "target-y" => r.target[1] = cm()?,
                "target-z" => r.target[2] = cm()?,
                "radius" => r.radius = cm()?,
                "enabled" => r.enabled = !r.enabled,
                "bodies" => r.bodies = !r.bodies,
                "areas" => r.areas = !r.areas,
                _ => super::edit_exclusions(map, id, &mut r.filter, verb, k)?,
            }
            if !r.valid() {
                return Err(invalid(
                    "Choose a probe with nonzero length and nonnegative radius",
                ));
            }
            Inspection::collect(&r).stored
        }
        Tab::Layers => return Err(bad()),
    };
    if let Some(version) = old.get("$version") {
        fields.insert("$version".into(), version.clone());
    }
    data.insert(name.into(), fields);
    Ok(data)
}

/// Fit in camera space so a long diagonal probe does not shrink the actor
/// to a dot, even when the sensor is offset from the actor origin.
fn fit(rows: &[ShapeView], orbit: &Orbit) -> (Point3D, Point3D, f64) {
    let (s, c) = (38. + 30. * f64::from(orbit.angle)).to_radians().sin_cos();
    let (up, flat) = 0.6_f64.atan().sin_cos();
    let axes = [
        Vector3D::new(c, 0., -s),
        Vector3D::new(-s * up, flat, -c * up),
        Vector3D::new(s * flat, up, c * flat),
    ];
    let mut focus = Point3D::default();
    let mut lengths = [0.; 3];
    for (index, axis) in axes.into_iter().enumerate() {
        let (mut low, mut high) = (-0.25f64, 0.25f64);
        for shape in rows {
            let p = shape.position;
            let d = axis.x * p.x + axis.y * p.y + axis.z * p.z;
            let n = shape.orientation.inverse().rotate(axis);
            let e = shape.extent;
            let half = match shape.mesh.as_str() {
                "primitive:sphere" => e.x,
                "primitive:cylinder" => 0.5 * (n.x.hypot(n.z) * e.x + n.y.abs() * e.y),
                _ => 0.5 * (n.x.abs() * e.x + n.y.abs() * e.y + n.z.abs() * e.z),
            };
            low = low.min(d - half);
            high = high.max(d + half);
        }
        lengths[index] = high - low;
        let middle = 0.5 * (high + low);
        focus.x += axis.x * middle;
        focus.y += axis.y * middle;
        focus.z += axis.z * middle;
    }
    let distance = (lengths[0] * 338. / 456.).max(lengths[1]) * 1.28 * 1.4_f64.powi(orbit.zoom);
    let depth = (lengths[2] * 0.6 + 1.).max(distance * 1.8);
    let dir = axes[2];
    let eye = Point3D::new(
        focus.x + depth * dir.x,
        focus.y + depth * dir.y,
        focus.z + depth * dir.z,
    );
    (focus, eye, distance)
}

fn reference_grid(rows: &mut Vec<ShapeView>, span: f64) {
    let spacing = 2.0_f64.powf((span / 6.).log2().round());
    let thickness = span / 570.;
    let y = -1.;
    for i in -5..=5 {
        let a = f64::from(i) * spacing;
        let tint = if i == 0 { 0x4e8cbfa0 } else { 0x4c6a8b60 };
        shape(
            rows,
            Point3D::new(a, y, 0.),
            Quaternion3D::IDENTITY,
            "primitive:box",
            [thickness, thickness, spacing * 10.],
            tint,
        );
        shape(
            rows,
            Point3D::new(0., y, a),
            Quaternion3D::IDENTITY,
            "primitive:box",
            [spacing * 10., thickness, thickness],
            tint,
        );
    }
}
