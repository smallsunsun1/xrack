use super::*;
use xrack_runtime::{
    RecordList, RecordValue, Value,
    scene3d::{SceneModel, record_objects},
};

#[derive(Clone, Copy, Debug, serde::Serialize, serde::Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Settings {
    pub seed: u32,
    pub density: f32,
    pub impact: V3,
    pub velocity: V3,
    pub radial_speed: f32,
    pub spin: f32,
    pub restitution: f32,
    pub friction: f32,
    pub damping: f32,
    pub layer: u32,
    pub mask: u32,
    pub lifetime: f32,
}
impl Default for Settings {
    fn default() -> Self {
        Self {
            seed: 1,
            density: 250.,
            impact: [0.; 3],
            velocity: [0.; 3],
            radial_speed: 2.4,
            spin: 3.,
            restitution: 0.28,
            friction: 0.56,
            damping: 0.2,
            layer: 1,
            mask: u32::MAX,
            lifetime: 8.,
        }
    }
}
impl Settings {
    fn validate(self) -> Result<(), String> {
        check(
            self.impact.into_iter().chain(self.velocity).all(finite)
                && (0.01..=1e6).contains(&self.density)
                && (0.0..=1.).contains(&self.restitution)
                && (0.0..=10.).contains(&self.friction)
                && (0.0..=1000.).contains(&self.damping)
                && (0.0..=1000.).contains(&self.radial_speed)
                && (0.0..=1000.).contains(&self.spin)
                && (0.001..=86400.).contains(&self.lifetime)
                && self.layer != 0,
            "Invalid fragment physics configuration",
        )
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Contact {
    pub fragment: usize,
    pub other: i64,
    pub position: V3,
    pub normal: V3,
    pub velocity: V3,
    pub impulse: f32,
}
impl Contact {
    pub fn event(
        self,
        program: &vfx::Compiled,
        signal: &vfx::Signal,
    ) -> Result<vfx::Event, String> {
        let value = vfx::Event::external(program, signal, self.position)?.with_motion(
            self.velocity,
            self.normal,
            self.impulse,
        );
        check(value.valid(program), "Invalid fragment contact payload")?;
        Ok(value)
    }
}
fn vector([x, y, z]: V3) -> Vector3D {
    Vector3D::new(x.into(), y.into(), z.into())
}
fn xyz(v: Vector3D) -> V3 {
    [v.x as f32, v.y as f32, v.z as f32]
}

/// A lease over the fragments in the host physics world. Keep the source
/// collider separate and retire it when attachment succeeds.
pub struct BodySet {
    world: PhysicsWorld3D,
    ids: Vec<i64>,
    shards: Vec<Shard>,
    remaining: f32,
}
impl BodySet {
    pub fn attach(
        world: &PhysicsWorld3D,
        shards: Vec<Shard>,
        cfg: Settings,
    ) -> Result<Self, String> {
        cfg.validate()?;
        check((1..=256).contains(&shards.len()), "Invalid fragment count")?;
        let mut group = Self {
            world: world.clone(),
            ids: vec![],
            shards,
            remaining: cfg.lifetime,
        };
        for (index, shard) in group.shards.iter().enumerate() {
            let mass = shard.volume * cfg.density as f64;
            check(
                shard.center.into_iter().all(finite) && (1e-6..=1e8).contains(&mass),
                "Fragment mass or pose out of range",
            )?;
            let id = world.add_body(
                point(shard.center),
                Vector3D::default(),
                shard.collider()?,
                mass,
                cfg.friction.into(),
                cfg.restitution.into(),
            );
            check(id != 0, "Cannot create rigid fragment")?;
            group.ids.push(id);
            let [x, y, z, w] = random(cfg.seed.wrapping_add(index as u32));
            let velocity = add(
                cfg.velocity,
                scale(
                    unit(sub(shard.center, cfg.impact)),
                    cfg.radial_speed * (0.8 + 0.4 * w),
                ),
            );
            let spin = scale([x - 0.5, y - 0.5, z - 0.5], 2. * cfg.spin);
            check(
                world.set_collision_layers(id, cfg.layer, cfg.mask)
                    && world.set_body_ccd(id, true)
                    && world.set_damping(id, cfg.damping.into(), cfg.damping.into())
                    && world.set_contact_reports(id, true, true)
                    && world.set_linear_velocity(id, vector(velocity))
                    && world.set_angular_velocity(id, vector(spin)),
                "Cannot configure rigid fragment",
            )?;
        }
        Ok(group)
    }
    pub fn handles(&self) -> &[i64] {
        &self.ids
    }
    pub fn pieces(&self) -> &[Shard] {
        &self.shards
    }
    pub fn clear(&mut self) {
        for id in self.ids.drain(..) {
            self.world.remove(id);
        }
        self.shards.clear();
        self.remaining = 0.;
    }
    /// Call once after a host physics step. Read only impulses strong enough
    /// to drive the selected downstream effect.
    pub fn collect(&mut self, seconds: f32, threshold: f32) -> Result<Vec<Contact>, String> {
        check(
            seconds.is_finite() && seconds >= 0. && threshold.is_finite() && threshold >= 0.,
            "Invalid contact threshold or tick",
        )?;
        self.remaining -= seconds;
        let mut out = vec![];
        for (i, &id) in self.ids.iter().enumerate() {
            let velocity = xyz(self.world.velocity(id));
            for hit in self.world.contacts(id) {
                if hit.normal_impulse <= threshold as f64 {
                    continue;
                }
                let p = hit.position;
                out.push(Contact {
                    fragment: i,
                    other: hit.body,
                    position: [p.x as f32, p.y as f32, p.z as f32],
                    normal: xyz(hit.normal),
                    velocity,
                    impulse: hit.normal_impulse as f32,
                });
            }
        }
        if self.remaining <= 0. {
            self.clear();
        }
        Ok(out)
    }
    /// Use the same stable object names for scene queries and scene draws.
    pub fn scene(&self, prefix: &str) -> Result<std::sync::Arc<SceneModel>, String> {
        check(
            !prefix.is_empty() && prefix.len() < 128,
            "Choose a short fragment ID prefix",
        )?;
        let rows = self
            .ids
            .iter()
            .zip(&self.shards)
            .enumerate()
            .map(|(index, (&id, shard))| {
                let p = self.world.position(id);
                let r = self.world.rotation(id);
                RecordValue::new(
                    "Fragment",
                    [
                        ("id", Value::String(format!("{prefix}-{index}"))),
                        ("mesh-asset", Value::MeshAsset3D(shard.asset())),
                        ("color", Value::Color(shard.color)),
                        ("collidable", Value::Bool(true)),
                        ("x", Value::Float(p.x)),
                        ("y", Value::Float(p.y)),
                        ("z", Value::Float(p.z)),
                        ("scale-x", Value::Float(1.)),
                        ("scale-y", Value::Float(1.)),
                        ("scale-z", Value::Float(1.)),
                        ("yaw", Value::Float(r.x)),
                        ("pitch", Value::Float(r.y)),
                        ("roll", Value::Float(r.z)),
                    ]
                    .into_iter()
                    .map(|(k, v)| (k.to_owned(), v))
                    .collect(),
                )
            })
            .collect();
        let model = record_objects(&RecordList::new("Fragment", rows), |_| None, |_| None);
        check(
            model.objects().len() == self.shards.len(),
            "Cannot compose fracture scene",
        )?;
        Ok(model)
    }
}
impl Drop for BodySet {
    fn drop(&mut self) {
        self.clear();
    }
}
