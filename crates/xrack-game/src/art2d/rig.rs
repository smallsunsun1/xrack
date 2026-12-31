use super::*;
use std::collections::BTreeSet;

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Joint {
    pub name: String,
    pub parent: Option<u16>,
    pub rest: Transform,
    /// End point of the rest segment in joint coordinates.
    pub tip: Point,
}
#[derive(Clone, Copy, Default, Debug, Serialize, Deserialize, PartialEq)]
pub struct Influences {
    pub joints: [u16; 4],
    pub weight: [f32; 4],
}
impl Influences {
    pub fn rigid(joint: u16) -> Self {
        Self {
            joints: [joint, 0, 0, 0],
            weight: [1., 0., 0., 0.],
        }
    }
    fn normalize(&mut self) {
        let total = self.weight.iter().sum::<f32>();
        if total > 0. {
            for x in &mut self.weight {
                *x /= total;
            }
        }
    }
    fn valid(&self, count: usize) -> bool {
        self.joints.iter().all(|&i| (i as usize) < count)
            && self.weight.iter().all(|&w| (0.0..=1.).contains(&w))
            && (self.weight.iter().sum::<f32>() - 1.).abs() < 1e-4
            && (0..4).all(|i| {
                self.weight[i] == 0.
                    || (0..i).all(|j| self.weight[j] == 0. || self.joints[j] != self.joints[i])
            })
    }
    pub fn influence(self, id: u16) -> f32 {
        self.joints
            .iter()
            .zip(self.weight)
            .filter_map(|(&k, w)| (id == k).then_some(w))
            .sum()
    }
    fn paint(&mut self, id: u16, delta: f32, locked: &BTreeSet<u16>) {
        let mut slot = None;
        let mut lowest = 2.;
        for i in 0..4 {
            if locked.contains(&self.joints[i]) && self.weight[i] > 0. {
                continue;
            }
            if self.joints[i] == id && self.weight[i] > 0. {
                slot = Some(i);
                break;
            }
            if self.weight[i] < lowest {
                lowest = self.weight[i];
                slot = Some(i)
            }
        }
        let Some(i) = slot else { return };
        if self.joints[i] != id && delta <= 0. {
            return;
        }
        let mut others = 0.;
        let mut pinned = 0.;
        for j in 0..4 {
            if j != i {
                if locked.contains(&self.joints[j]) {
                    pinned += self.weight[j]
                } else {
                    others += self.weight[j]
                }
            }
        }
        let free = (1f32 - pinned).max(0.);
        if free <= 1e-6 {
            return;
        }
        let target = if self.joints[i] == id {
            self.weight[i] + delta
        } else {
            delta
        };
        self.joints[i] = id;
        self.weight[i] = if others > 0. {
            target.clamp(0., free)
        } else {
            free
        };
        if others > 0. {
            let scale = (free - self.weight[i]) / others;
            for j in 0..4 {
                if j != i && !locked.contains(&self.joints[j]) {
                    self.weight[j] *= scale
                }
            }
        }
    }
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Morph {
    pub name: String,
    pub delta: Vec<Point>,
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Skin {
    pub mesh: Mesh,
    pub joints: Vec<Joint>,
    pub weights: Vec<Influences>,
    pub shapes: Vec<Morph>,
    #[serde(default)]
    pub motion: MotionBank,
}
#[derive(Clone, Debug, PartialEq)]
pub struct Pose {
    pub world: Vec<Transform>,
    pub skin: Vec<Transform>,
}
#[derive(Clone, Debug, PartialEq)]
pub struct Deformed {
    pub positions: Vec<Point>,
    pub min: Point,
    pub max: Point,
}

pub(super) fn concatenate(joints: &[Joint], local: &[Transform]) -> Result<Vec<Transform>> {
    require(
        !joints.is_empty() && joints.len() <= 1024 && local.len() == joints.len(),
        "Pose does not match skeleton",
    )?;
    let mut names = BTreeSet::new();
    let mut world = Vec::with_capacity(local.len());
    for (joint, &t) in joints.iter().zip(local) {
        require(
            !joint.name.is_empty()
                && joint.name.len() <= 128
                && names.insert(&joint.name)
                && valid(joint.tip)
                && t.valid(),
            "Invalid joint name, tip or pose",
        )?;
        let m = if let Some(index) = joint.parent {
            let parent = world
                .get(index as usize)
                .copied()
                .ok_or("Joint parents must precede children")?;
            t.then(parent)
        } else {
            t
        };
        require(m.valid(), "Transform overflow")?;
        world.push(m);
    }
    Ok(world)
}
impl Skin {
    pub fn bind(mesh: Mesh, joints: Vec<Joint>, softness: f32) -> Result<Self> {
        mesh.validate()?;
        require(
            softness.is_finite() && softness > 0.0,
            "Bind softness must be positive",
        )?;
        let world = concatenate(&joints, &joints.iter().map(|b| b.rest).collect::<Vec<_>>())?;
        require(
            world.iter().all(|m| m.inverse().is_some()),
            "Singular rest joint",
        )?;
        let segments: Vec<_> = world
            .iter()
            .zip(&joints)
            .map(|(m, b)| (m.offset, m.map(b.tip)))
            .collect();
        let weights = mesh
            .points
            .iter()
            .map(|&p| {
                let mut near = [(f32::INFINITY, 0); 4];
                for (i, &(a, b)) in segments.iter().enumerate() {
                    let ab = sub(b, a);
                    let t = (dot(sub(p, a), ab) / dot(ab, ab).max(1e-10)).clamp(0., 1.);
                    let delta = sub(p, lerp(a, b, t));
                    let dist = dot(delta, delta);
                    if let Some(slot) = near.iter().position(|pair| dist < pair.0) {
                        near.copy_within(slot..3, slot + 1);
                        near[slot] = (dist, i as u16);
                    }
                }
                let mut result = Influences {
                    joints: near.map(|x| x.1),
                    weight: near.map(|x| 1. / (x.0 + softness * softness)),
                };
                result.normalize();
                result
            })
            .collect();
        let skin = Self {
            mesh,
            joints,
            weights,
            shapes: vec![],
            motion: Default::default(),
        };
        skin.validate()?;
        Ok(skin)
    }
    pub fn rest(&self) -> Vec<Transform> {
        self.joints.iter().map(|b| b.rest).collect()
    }
    pub fn validate(&self) -> Result<()> {
        self.mesh.validate()?;
        let rest = concatenate(&self.joints, &self.rest())?;
        require(
            rest.iter().all(|t| t.inverse().is_some())
                && self.weights.len() == self.mesh.points.len()
                && self.weights.iter().all(|w| w.valid(self.joints.len())),
            "Invalid bind pose or vertex weights",
        )?;
        let mut names = BTreeSet::new();
        require(
            self.shapes.len() <= 64
                && self.shapes.iter().all(|s| {
                    !s.name.is_empty()
                        && names.insert(&s.name)
                        && s.delta.len() == self.mesh.points.len()
                        && s.delta.iter().copied().all(valid)
                }),
            "Invalid morph target",
        )?;
        self.motion.validate(self)
    }
    pub fn pose(&self, local: &[Transform]) -> Result<Pose> {
        let world = concatenate(&self.joints, local)?;
        self.from_world(world)
    }
    pub fn from_world(&self, world: Vec<Transform>) -> Result<Pose> {
        let rest = concatenate(&self.joints, &self.rest())?;
        require(
            world.len() == rest.len() && world.iter().all(|t| t.valid()),
            "Incomplete joint transforms",
        )?;
        let skin = rest
            .into_iter()
            .zip(&world)
            .map(|(bind, pose)| {
                bind.inverse()
                    .map(|m| m.then(*pose))
                    .ok_or_else(|| "Singular rest joint".into())
            })
            .collect::<Result<_>>()?;
        Ok(Pose { world, skin })
    }
    pub fn morph(&self, weights: &BTreeMap<String, f32>) -> Result<Vec<Point>> {
        let mut out = self.mesh.points.clone();
        for (name, &weight) in weights {
            let shape = self
                .shapes
                .iter()
                .find(|s| s.name == *name)
                .ok_or_else(|| format!("Unknown morph '{name}'"))?;
            require(
                weight.is_finite() && weight.abs() <= 4. && shape.delta.len() == out.len(),
                "Invalid morph weight or data",
            )?;
            for (p, &d) in out.iter_mut().zip(&shape.delta) {
                *p = add(*p, mul(d, weight));
            }
        }
        require(out.iter().copied().all(valid), "Invalid morphed coordinate")?;
        Ok(out)
    }
    pub fn deform(&self, pose: &Pose, weights: &BTreeMap<String, f32>) -> Result<Deformed> {
        self.validate()?;
        require(
            pose.skin.len() == self.joints.len(),
            "Pose does not match the skin",
        )?;
        let mut positions = self.morph(weights)?;
        let mut min = [f32::INFINITY; 2];
        let mut max = [f32::NEG_INFINITY; 2];
        for (p, w) in positions.iter_mut().zip(&self.weights) {
            let mut transformed = [0.; 2];
            for k in 0..4 {
                transformed = add(
                    transformed,
                    mul(pose.skin[w.joints[k] as usize].map(*p), w.weight[k]),
                );
            }
            require(valid(transformed), "Invalid deformed vertex")?;
            *p = transformed;
            for k in 0..2 {
                min[k] = min[k].min(p[k]);
                max[k] = max[k].max(p[k])
            }
        }
        Ok(Deformed {
            positions,
            min,
            max,
        })
    }
    pub fn paint(
        &mut self,
        id: u16,
        center: Point,
        radius: f32,
        amount: f32,
        locked: &BTreeSet<u16>,
    ) -> Result<usize> {
        self.validate()?;
        require(
            (id as usize) < self.joints.len()
                && !locked.contains(&id)
                && valid(center)
                && radius.is_finite()
                && radius > 0.
                && (-1.0..=1.0).contains(&amount),
            "Invalid brush or locked bone",
        )?;
        let mut changed = 0;
        for (&pos, w) in self.mesh.points.iter().zip(&mut self.weights) {
            let d = len(sub(pos, center)) / radius;
            if d >= 1. {
                continue;
            }
            let before = *w;
            w.paint(id, amount * (1. - d * d).powi(2), locked);
            changed += usize::from(*w != before);
        }
        Ok(changed)
    }
    pub fn sculpt(
        &mut self,
        name: &str,
        center: Point,
        radius: f32,
        delta: Point,
    ) -> Result<usize> {
        self.validate()?;
        require(
            !name.is_empty()
                && name.len() <= 128
                && valid(center)
                && valid(delta)
                && radius.is_finite()
                && radius > 0.,
            "Invalid shape brush",
        )?;
        let slot = self.shapes.iter().position(|s| s.name == name);
        require(
            slot.is_some() || self.shapes.len() < 64,
            "Too many morph targets",
        )?;
        let mut values = slot.map_or_else(
            || vec![[0.; 2]; self.mesh.points.len()],
            |i| self.shapes[i].delta.clone(),
        );
        let mut count = 0;
        for (&p, v) in self.mesh.points.iter().zip(&mut values) {
            let d = len(sub(p, center)) / radius;
            if d < 1. {
                *v = add(*v, mul(delta, (1. - d * d).powi(2)));
                require(valid(*v), "Morph displacement overflow")?;
                count += 1;
            }
        }
        if count > 0 {
            if let Some(i) = slot {
                self.shapes[i].delta = values;
            } else {
                self.shapes.push(Morph {
                    name: name.into(),
                    delta: values,
                })
            }
        }
        Ok(count)
    }
}

/// Damped angular constraints for cloth, tails and hair. The actual joint
/// offset is not integrated, so bone lengths do not drift.
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq)]
pub struct Spring {
    pub joint: u16,
    pub frequency: f32,
    pub damping: f32,
    pub limit: f32,
    pub gravity: Point,
}
#[derive(Default, Clone)]
pub struct ChainSpring {
    state: BTreeMap<u16, [f32; 2]>,
}
impl ChainSpring {
    pub fn reset(&mut self) {
        self.state.clear()
    }
    pub fn solve(
        &mut self,
        rig: &Skin,
        animated: &[Transform],
        springs: &[Spring],
        dt: f32,
    ) -> Result<Pose> {
        let mut local = animated.to_vec();
        let mut world = concatenate(&rig.joints, &local)?;
        let mut next = BTreeMap::new();
        require(
            dt.is_finite() && (0.0..=0.25).contains(&dt),
            "Invalid spring step",
        )?;
        let mut ordered = springs.to_vec();
        ordered.sort_by_key(|s| s.joint);
        for spring in &ordered {
            let i = spring.joint as usize;
            require(
                i < world.len()
                    && !next.contains_key(&spring.joint)
                    && valid(spring.gravity)
                    && (0.01..=30.).contains(&spring.frequency)
                    && (0.0..=2.).contains(&spring.damping)
                    && (0.0..=std::f32::consts::PI).contains(&spring.limit),
                "Invalid spring",
            )?;
            let target = world[i].vector(rig.joints[i].tip);
            let goal = crate::math2d::heading(target);
            let [mut angle, mut speed] =
                self.state.get(&spring.joint).copied().unwrap_or([goal, 0.]);
            let steps = (dt * 240.).ceil().max(1.) as usize;
            let h = dt / steps as f32;
            let k = std::f32::consts::TAU * spring.frequency;
            for _ in 0..steps {
                let diff = crate::math2d::angle_delta(angle - goal);
                let (s, c) = crate::math2d::sin_cos(angle);
                let torque = cross([c, s], spring.gravity);
                speed = (speed + h * (torque - k * k * diff)) / (1. + 2. * k * h * spring.damping);
                let d = diff + h * speed;
                let clamped = d.clamp(-spring.limit, spring.limit);
                if d != clamped {
                    speed = 0.;
                }
                angle = goal + clamped;
            }
            next.insert(spring.joint, [angle, speed]);
            let correction = Transform::trs([0.; 2], angle - goal, [1., 1.]);
            local[i].x = correction.vector(local[i].x);
            local[i].y = correction.vector(local[i].y);
            world = concatenate(&rig.joints, &local)?;
        }
        let pose = rig.from_world(world)?;
        self.state = next;
        Ok(pose)
    }
}
