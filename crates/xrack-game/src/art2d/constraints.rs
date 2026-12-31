//! Planar constraints operate in the same frame as the bind mesh.
use super::rig::concatenate;
use super::*;
use std::collections::BTreeSet;

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub enum Solver {
    Limb,
    Fabrik,
    Ccd,
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Constraint {
    pub name: String,
    /// The final rotating joint. Its tip is the effector.
    pub end: u16,
    pub count: u16,
    pub solver: Solver,
    pub target: Point,
    pub pole: Point,
    pub weight: f32,
    pub iterations: u16,
}
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Target {
    pub point: Point,
    pub influence: Option<f32>,
}
#[derive(Clone, Copy, Default, Debug)]
pub struct Plant {
    anchor: Option<Point>,
}
impl Plant {
    /// Anchor in support-local coordinates so a moving platform carries
    /// the foot. Convert back to the actor only after applying support motion.
    pub fn track(
        &mut self,
        contact: Option<Point>,
        support: Transform,
        actor: Transform,
    ) -> Result<Option<Target>> {
        let Some(p) = contact else {
            self.anchor = None;
            return Ok(None);
        };
        require(valid(p), "Invalid ground contact")?;
        let ground = support.inverse().ok_or("Invalid support transform")?;
        let local = actor.inverse().ok_or("Invalid actor transform")?;
        let fixed = *self.anchor.get_or_insert_with(|| ground.map(p));
        Ok(Some(Target {
            point: local.map(support.map(fixed)),
            influence: Some(1.),
        }))
    }
}
impl Constraint {
    pub fn chain(&self, skin: &Skin) -> Result<Vec<usize>> {
        require(
            !self.name.trim().is_empty()
                && self.name.len() <= 128
                && valid(self.target)
                && valid(self.pole)
                && (0.0..=1.).contains(&self.weight)
                && (1..=64).contains(&self.iterations)
                && (1..=128).contains(&self.count)
                && (self.solver != Solver::Limb || self.count == 2),
            "Invalid IK name, limits or target",
        )?;
        let mut at = Some(self.end);
        let mut v = vec![];
        while v.len() < self.count as usize {
            let i = at.ok_or("Chain reaches above its root")? as usize;
            let j = skin.joints.get(i).ok_or("Unknown chain joint")?;
            v.push(i);
            at = j.parent;
        }
        v.reverse();
        require(
            len(skin.joints[self.end as usize].tip) > 1e-5,
            "IK needs a nonzero tip",
        )?;
        Ok(v)
    }
}
fn turn(t: &mut Transform, angle: f32) {
    let r = Transform::trs([0.; 2], angle, [1.; 2]);
    t.x = r.vector(t.x);
    t.y = r.vector(t.y);
}
fn angle(a: Point, b: Point) -> f32 {
    crate::math2d::heading([dot(a, b), cross(a, b)])
}
fn xyz([x, y]: Point) -> [f64; 3] {
    [x as f64, y as f64, 0.]
}
fn xy([x, y, _]: [f64; 3]) -> Point {
    [x as f32, y as f32]
}
fn parent(j: &Joint, w: &[Transform]) -> Result<Transform> {
    j.parent
        .map_or(Transform::default(), |i| w[i as usize])
        .inverse()
        .ok_or_else(|| "Singular IK parent".into())
}
impl Skin {
    pub(super) fn validate_constraints(&self) -> Result<()> {
        let mut names = BTreeSet::new();
        require(
            self.motion.constraints.len() <= 128,
            "Too many rig constraints",
        )?;
        for c in &self.motion.constraints {
            c.chain(self)?;
            require(names.insert(&c.name), "Repeated constraint name")?;
        }
        let mut joints = BTreeSet::new();
        for s in &self.motion.springs {
            require(
                (s.joint as usize) < self.joints.len()
                    && joints.insert(s.joint)
                    && valid(s.gravity)
                    && (0.01..=30.).contains(&s.frequency)
                    && (0.0..=2.).contains(&s.damping)
                    && (0.0..=std::f32::consts::PI).contains(&s.limit),
                "Invalid spring on the rig",
            )?;
        }
        Ok(())
    }
    /// Constraints run in authoring order. Each sees the solved parent pose.
    pub fn constrained(
        &self,
        base: &[Transform],
        goals: &BTreeMap<String, Target>,
    ) -> Result<Vec<Transform>> {
        let mut local = base.to_vec();
        require(
            goals
                .keys()
                .all(|name| self.motion.constraints.iter().any(|c| &c.name == name)),
            "Unknown IK goal",
        )?;
        let mut world = concatenate(&self.joints, &local)?;
        for c in &self.motion.constraints {
            let path = c.chain(self)?;
            let to = goals.get(&c.name);
            let weight = to.and_then(|v| v.influence).unwrap_or(c.weight);
            let target = to.map_or(c.target, |v| v.point);
            require(
                valid(target) && (0.0..=1.).contains(&weight),
                "IK override outside limits",
            )?;
            if weight == 0. {
                continue;
            }
            let tip = |w: &[Transform]| w[c.end as usize].map(self.joints[c.end as usize].tip);
            let mut points: Vec<_> = path.iter().map(|&i| xyz(world[i].offset)).collect();
            points.push(xyz(tip(&world)));
            let prev = local.clone();
            let direct = match c.solver {
                Solver::Limb => {
                    let d = sub(target, xy(points[0]));
                    let pole = if cross(d, sub(c.pole, xy(points[0]))).abs() < 1e-6 {
                        add(xy(points[0]), [-d[1], d[0]])
                    } else {
                        c.pole
                    };
                    let lengths =
                        std::array::from_fn(|i| len(sub(xy(points[i + 1]), xy(points[i]))) as f64);
                    points = crate::motion::two_bone(points[0], xyz(target), xyz(pole), lengths)
                        .ok_or("Degenerate IK limb")?
                        .to_vec();
                    true
                }
                Solver::Fabrik => {
                    crate::motion::reach(&mut points, xyz(target), c.iterations as usize, 1e-5)
                        .ok_or("Invalid FABRIK segment")?;
                    true
                }
                Solver::Ccd => false,
            };
            for _ in 0..if direct { 1 } else { c.iterations } {
                for k in 0..path.len() {
                    let index = if direct { k } else { path.len() - 1 - k };
                    let i = path[index];
                    let origin = world[i].offset;
                    let current = if direct && index + 1 < path.len() {
                        world[path[index + 1]].offset
                    } else {
                        tip(&world)
                    };
                    let dest = if direct {
                        xy(points[index + 1])
                    } else {
                        target
                    };
                    let t = parent(&self.joints[i], &world)?;
                    let (a, b) = (t.vector(sub(current, origin)), t.vector(sub(dest, origin)));
                    if len(a) > 1e-6 && len(b) > 1e-6 {
                        turn(&mut local[i], angle(a, b));
                    }
                    world = concatenate(&self.joints, &local)?;
                }
                if len(sub(tip(&world), target)) < 1e-4 {
                    break;
                }
            }
            if weight < 1. {
                for &i in &path {
                    let change = angle(prev[i].x, local[i].x);
                    local[i] = prev[i];
                    turn(&mut local[i], change * weight);
                }
                world = concatenate(&self.joints, &local)?;
            }
        }
        Ok(local)
    }
}
#[derive(Clone, Copy, Debug)]
pub struct Bumper {
    pub a: Point,
    pub b: Point,
    pub radius: f32,
}
impl ChainSpring {
    pub fn constrained_pose(
        &mut self,
        skin: &Skin,
        local: &[Transform],
        goals: &BTreeMap<String, Target>,
        collisions: &[Bumper],
        dt: f32,
    ) -> Result<Pose> {
        require(
            collisions
                .iter()
                .all(|b| valid(b.a) && valid(b.b) && b.radius.is_finite() && b.radius >= 0.),
            "Invalid spring obstacle",
        )?;
        let mut local = skin.constrained(local, goals)?;
        if skin.motion.springs.is_empty() {
            return skin.pose(&local);
        }
        let mut next = self.clone();
        let mut world = next.solve(skin, &local, &skin.motion.springs, dt)?.world;
        for (i, j) in skin.joints.iter().enumerate() {
            local[i] = world[i].then(parent(j, &world)?);
        }
        for spring in &skin.motion.springs {
            let i = spring.joint as usize;
            for obstacle in collisions {
                let tip = world[i].map(skin.joints[i].tip);
                let ab = sub(obstacle.b, obstacle.a);
                let u = (dot(sub(tip, obstacle.a), ab) / dot(ab, ab).max(1e-9)).clamp(0., 1.);
                let near = add(obstacle.a, mul(ab, u));
                if len(sub(tip, near)) >= obstacle.radius {
                    continue;
                }
                // Intersect the tip circle with the contact circle, retaining bone length.
                let v = sub(tip, world[i].offset);
                let c = sub(near, world[i].offset);
                let (l, d) = (len(v), len(c));
                if l * d < 1e-8 {
                    continue;
                }
                let cosine = ((l * l + d * d - obstacle.radius * obstacle.radius) / (2. * l * d))
                    .clamp(-1., 1.);
                let theta = f64::from(cosine).acos() as f32;
                let dir = if cross(c, v) < 0. { -1. } else { 1. };
                let dest = Transform::trs([0.; 2], theta * dir, [1.; 2]).vector(c);
                let inv = parent(&skin.joints[i], &world)?;
                turn(&mut local[i], angle(inv.vector(v), inv.vector(dest)));
                world = concatenate(&skin.joints, &local)?;
            }
        }
        *self = next;
        skin.from_world(world)
    }
}
