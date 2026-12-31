//! A replayable contact source for the fracture sample. The recording owns
//! transforms only. Meshes are shared by every sampled scene.
use super::*;
use std::sync::Arc;
use xrack::game::fracture::{BodySet, Settings, Solid};
use xrack_runtime::{
    MeshAsset3D, PhysicsCollider3D, PhysicsShape3D, PhysicsWorld3D, Point3D, RecordList,
    RecordValue, Value, Vector3D,
    scene3d::{Mesh3D, MeshAsset, SceneModel, SceneObject, record_objects},
};

const START: u64 = 24;
const SAMPLE_TICKS: u64 = 360;
const COLOR: Color = Color(0x61d5bcff);

#[derive(Clone, Copy)]
pub(super) struct Pose {
    pub at: Point3D,
    pub rotation: Vector3D,
}
pub(super) struct Preview {
    cascade: bool,
    meshes: Vec<MeshAsset3D>,
    frames: Vec<Vec<Pose>>,
}
pub(super) fn model(
    mesh: &MeshAsset3D,
    name: String,
    pose: Pose,
    size: [f64; 3],
    color: Color,
) -> RecordValue {
    let p = pose.at;
    let a = pose.rotation;
    RecordValue::new(
        "Shard",
        [
            ("id", Value::String(name)),
            ("mesh-asset", Value::MeshAsset3D(mesh.clone())),
            ("color", Value::Color(color)),
            ("x", Value::Float(p.x)),
            ("y", Value::Float(p.y)),
            ("z", Value::Float(p.z)),
            ("yaw", Value::Float(a.x)),
            ("pitch", Value::Float(a.y)),
            ("roll", Value::Float(a.z)),
            ("scale-x", Value::Float(size[0])),
            ("scale-y", Value::Float(size[1])),
            ("scale-z", Value::Float(size[2])),
        ]
        .into_iter()
        .map(|(n, v)| (n.to_owned(), v))
        .collect(),
    )
}

pub(super) fn graph() -> fx::EffectGraph {
    let mut graph = demos::impact();
    graph.space = fx::Space::World;
    graph.colliders.push(fx::Collider::Plane {
        normal: [0., 1., 0.],
        offset: -1.32,
    });
    let layer = &mut graph.emitters[0];
    layer.lifetime = 1.25;
    layer.spread = [2.5, 2.1, 2.2];
    layer.collision = Some(fx::Collision::default());
    let a = layer.update.push(
        fx::Operation::Curve(vec![
            fx::Key::linear(0., [0.045, 0., 0., 0.]),
            fx::Key::linear(1., [0.002, 0., 0., 0.]),
        ]),
        [fx::Input::Time],
    );
    layer.update.push(
        fx::Operation::Store(fx::Attribute::Style),
        [fx::Input::Socket(a)],
    );
    graph.channels.push("floor".into());
    graph.links[0].count = 120;
    let mut contact = fx::Link::new(None, fx::Signal::Channel("floor".into()), "shower", 7);
    contact.normal_speed = 0.65;
    graph.links.push(contact);
    graph
}

impl Preview {
    pub fn cascade(timeline: &mut Timeline) -> Result<Self> {
        use xrack::game::fracture::{Collection, JointMaterial};
        let mut shards = vec![];
        let mut groups = vec![];
        for row in 0..5 {
            for column in -3_i32..=3 {
                if row < 3 && column.abs() != 2 {
                    continue;
                }
                let tint = if row == 4 {
                    0xd5994dff
                } else if column.abs() == 2 {
                    0x57c5b6ff
                } else {
                    0x467798ff
                };
                let stone = SceneObject::cuboid(
                    "span",
                    [column as f32 * 0.54, -1.08 + row as f32 * 0.48, 0.],
                    [0.54, 0.48, 0.56],
                    [0.; 3],
                    Color(tint),
                )
                .ok_or("Invalid span")?;
                let solid = Solid::capture(&stone)?;
                let part = solid.break_at(1, 32, solid.center, 0., [0.2, 0.1, 0.04, 1.])?;
                shards.extend(part);
                groups.push((column + 3) as u32);
            }
        }
        let meshes = shards.iter().map(|s| s.asset()).collect();
        let assembly = Collection::weld(
            shards,
            &groups,
            3.,
            JointMaterial {
                strength: 155.,
                toughness: 300.,
                transfer: 0.05,
            },
            |s| s.center[1] < -1.,
        )?;
        let dt = 1. / f64::from(timeline.state().program().frequency);
        let world = PhysicsWorld3D::new(Vector3D::new(0., -7.7, 0.), dt);
        let floor = PhysicsShape3D::new(
            "box",
            Point3D::default(),
            Vector3D::new(14., 0.3, 9.),
            [0.; 3],
        )
        .ok_or("No ground")?;
        let ground = world.add_body(
            Point3D::new(0., -1.48, 0.),
            Vector3D::default(),
            PhysicsCollider3D::from_shapes(vec![floor]),
            0.,
            0.4,
            0.2,
        );
        if !world.set_contact_reports(ground, true, false) {
            return Err("Missing span contact records".into());
        }
        let mut span = assembly.attach(
            &world,
            Settings {
                layer: 2,
                mask: 3,
                lifetime: 12.,
                ..Default::default()
            },
        )?;
        let program = timeline.state().program().clone();
        let mut frames = vec![];
        for tick in START..=SAMPLE_TICKS {
            frames.push(
                span.parts()
                    .handles()
                    .iter()
                    .map(|&id| Pose {
                        at: world.position(id),
                        rotation: world.rotation(id),
                    })
                    .collect(),
            );
            let mut contacts = vec![];
            if tick == START {
                contacts.push(span.state().members()[0].center);
                let report = span.remove_support(0, 7.7)?;
                contacts.extend(
                    report
                        .broken
                        .iter()
                        .map(|&id| span.state().bonds()[id].center),
                );
                for (i, &handle) in span.parts().handles().iter().enumerate() {
                    if !span.state().attached(i) {
                        let side = if i % 2 == 0 { 1. } else { -1. };
                        world.apply_impulse(
                            handle,
                            Vector3D::new(0.12 * side, 0.07 * i as f64, 0.45 * side),
                        );
                    }
                }
            }
            if tick == START + 42 {
                let report = span.strike([0., 0.22, 0.], 4., 1380., 7.7)?;
                contacts.extend(
                    report
                        .broken
                        .iter()
                        .map(|&id| span.state().bonds()[id].center),
                );
            }
            if !world.step() {
                return Err("Structure step failed".into());
            }
            let (report, hits) = span.collect(dt as f32, 0.08, 7.7)?;
            contacts.extend(
                report
                    .broken
                    .iter()
                    .map(|&id| span.state().bonds()[id].center),
            );
            if program.channels.iter().any(|n| n == "break") {
                for at in contacts.into_iter().take(4) {
                    let burst =
                        fx::Event::external(&program, &fx::Signal::Channel("break".into()), at)?;
                    timeline.schedule(tick, Command::Trigger(burst))?;
                }
            }
            if program.channels.iter().any(|v| v == "floor") {
                for c in hits.into_iter().filter(|c| c.other == ground).take(4) {
                    timeline.schedule(
                        tick,
                        Command::Trigger(c.event(&program, &fx::Signal::Channel("floor".into()))?),
                    )?;
                }
            }
        }
        Ok(Self {
            frames,
            meshes,
            cascade: true,
        })
    }

    pub fn record(timeline: &mut Timeline) -> Result<Self> {
        let cube = SceneObject::cuboid(
            "jade",
            [0., 0.12, 0.],
            [1.95, 1.95, 1.95],
            [17., 12., 0.],
            COLOR,
        )
        .ok_or("Invalid fracture example")?;
        let solid = Solid::capture(&cube)?;
        let shards = solid.break_at(21, 38, [0.2, 0.05, 0.53], 0.18, [0.82, 0.35, 0.09, 1.])?;
        let meshes = shards.iter().map(|s| s.asset()).collect();
        let dt = 1. / f64::from(timeline.state().program().frequency);
        let world = PhysicsWorld3D::new(Vector3D::new(0., -7.7, 0.), dt);
        let floor = PhysicsShape3D::new(
            "box",
            Point3D::default(),
            Vector3D::new(14., 0.3, 9.),
            [0.; 3],
        )
        .ok_or("Invalid stage floor")?;
        let ground = world.add_body(
            Point3D::new(0., -1.48, 0.),
            Vector3D::default(),
            PhysicsCollider3D::from_shapes(vec![floor]),
            0.,
            0.55,
            0.45,
        );
        if !world.set_contact_reports(ground, true, false) {
            return Err("Missing floor impulse reports".into());
        }
        let mut bodies = BodySet::attach(
            &world,
            shards,
            Settings {
                density: 3.,
                impact: [0., -0.64, 0.15],
                radial_speed: 3.2,
                velocity: [0., 0.42, 0.],
                spin: 4.,
                restitution: 0.4,
                layer: 2,
                mask: 1,
                ..Default::default()
            },
        )?;
        let mut frames = vec![];
        let program = timeline.state().program().clone();
        if program.channels.iter().any(|s| s == "break") {
            let flash = fx::Event::external(
                &program,
                &fx::Signal::Channel("break".into()),
                [0., 0.1, 0.],
            )?;
            timeline.schedule(START, Command::Trigger(flash))?;
        }
        let floor = fx::Signal::Channel("floor".into());
        for tick in START..=SAMPLE_TICKS {
            let frame = bodies
                .handles()
                .iter()
                .map(|&id| Pose {
                    at: world.position(id),
                    rotation: world.rotation(id),
                })
                .collect();
            frames.push(frame);
            if !world.step() {
                return Err("Physics clock failed".into());
            }
            let contacts = bodies.collect(dt as f32, 0.45)?;
            if program.signal(&floor).is_some() {
                for hit in contacts
                    .into_iter()
                    .filter(|hit| hit.other == ground)
                    .take(4)
                {
                    timeline.schedule(tick, Command::Trigger(hit.event(&program, &floor)?))?;
                }
            }
        }
        Ok(Self {
            meshes,
            frames,
            cascade: false,
        })
    }
    pub fn scene(&self, tick: u64) -> Arc<SceneModel> {
        let box_mesh = MeshAsset3D::new(MeshAsset::Static(Mesh3D::Box));
        let floor = Pose {
            at: Point3D::new(0., -1.48, 0.),
            rotation: Vector3D::default(),
        };
        let mut rows = vec![model(
            &box_mesh,
            "floor".into(),
            floor,
            [14., 0.3, 9.],
            Color(0x344561ff),
        )];
        if tick < START && !self.cascade {
            rows.push(model(
                &box_mesh,
                "solid".into(),
                Pose {
                    at: Point3D::new(0., 0.12, 0.),
                    rotation: Vector3D::new(17., 12., 0.),
                },
                [1.95; 3],
                COLOR,
            ));
        } else {
            let frame = &self.frames[tick.min(SAMPLE_TICKS).saturating_sub(START) as usize];
            for (i, (&pose, mesh)) in frame.iter().zip(&self.meshes).enumerate() {
                rows.push(model(
                    mesh,
                    format!("jade-{i}"),
                    pose,
                    [1.; 3],
                    Color(0xffffffff),
                ));
            }
        }
        record_objects(&RecordList::new("Shard", rows), |_| None, |_| None)
    }
}

pub(super) fn receiver() -> Arc<SceneModel> {
    let material = MeshAsset3D::new(MeshAsset::Static(Mesh3D::Box));
    let rows = [
        ("wall", [0., 0., -1.3], [12., 8., 0.1]),
        ("floor", [0., -1.4, 0.], [12., 0.1, 5.]),
    ]
    .into_iter()
    .map(|(id, [x, y, z], size)| {
        model(
            &material,
            id.into(),
            Pose {
                at: Point3D::new(x, y, z),
                rotation: Vector3D::default(),
            },
            size,
            Color(0x8792a7ff),
        )
    })
    .collect();
    record_objects(&RecordList::new("Shard", rows), |_| None, |_| None)
}

pub(super) fn lamp(l: fx::SceneLamp) -> atelier_ui::EffectLamp {
    let gain = l.spec.color.into_iter().fold(1f32, f32::max);
    let rgb = l.spec.color.map(|v| {
        let c = (v / gain).clamp(0., 1.);
        let u = if c <= 0.0031308 {
            c * 12.92
        } else {
            1.055 * c.powf(1. / 2.4) - 0.055
        };
        (u * 255.).round() as u8
    });
    atelier_ui::EffectLamp {
        kind: "point".into(),
        x: l.at[0].into(),
        y: l.at[1].into(),
        z: l.at[2].into(),
        yaw: 0.,
        elevation: 0.,
        intensity: (gain * l.spec.gain).into(),
        range: l.spec.range.into(),
        inner_angle: 0.,
        outer_angle: 45.,
        color: Color(u32::from_be_bytes([rgb[0], rgb[1], rgb[2], 255])),
        casts_shadow: l.spec.shadows,
        layers: i64::from(l.spec.mask),
    }
}
