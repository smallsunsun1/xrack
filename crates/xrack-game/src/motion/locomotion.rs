//! Horizontal motion sampled in model space. The host forwards the resulting
//! velocity to the character controller, which owns the final transform.
use super::{MotionSample, PoseDatabase};
use xrack_ecs::{Component, Reflect};
use xrack_runtime::scene3d::MeshPlayback;

#[derive(Clone, Copy, Default, Reflect, Debug, PartialEq, Eq)]
pub struct RootPoint {
    pub x: i32,
    pub z: i32,
}
#[derive(Component, Clone, Default, Reflect, Debug, PartialEq, Eq)]
pub struct RootMotion {
    pub clip: String,
    pub duration_ms: u32,
    pub samples: Vec<RootPoint>,
    pub cursor_ms: u32,
    pub owns_motor: bool,
}
impl RootMotion {
    pub fn validate(&self) -> Result<(), &'static str> {
        if self.clip.is_empty()
            || self.duration_ms == 0
            || self.duration_ms > 600_000
            || self.cursor_ms >= self.duration_ms
            || !(2..=64).contains(&self.samples.len())
            || self.samples.first() != Some(&RootPoint::default())
        {
            return Err("Invalid horizontal root motion samples");
        }
        let step = self.duration_ms as f64 / (self.samples.len() - 1) as f64;
        if self.samples.windows(2).any(|p| {
            f64::from(p[1].x.abs_diff(p[0].x)).hypot(f64::from(p[1].z.abs_diff(p[0].z)))
                > step * 100.
        }) {
            return Err("Root motion speed exceeds 100 m/s");
        }
        Ok(())
    }
    fn at(&self, t: u32) -> [f64; 2] {
        let position = f64::from(t) / f64::from(self.duration_ms) * (self.samples.len() - 1) as f64;
        let k = (position as usize).min(self.samples.len() - 2);
        let a = self.samples[k];
        let b = self.samples[k + 1];
        let lerp = |x, y| f64::from(x) + (f64::from(y) - f64::from(x)) * (position - k as f64);
        [lerp(a.x, b.x), lerp(a.z, b.z)]
    }
    pub fn advance(&mut self, delta_ms: u32, yaw_degrees: f64, scale: f64) -> [f64; 2] {
        if self.samples.len() < 2
            || self.duration_ms == 0
            || delta_ms == 0
            || !yaw_degrees.is_finite()
            || !scale.is_finite()
        {
            return [0.; 2];
        }
        let before = self.at(self.cursor_ms);
        let t = u64::from(self.cursor_ms) + u64::from(delta_ms);
        let loops = t / u64::from(self.duration_ms);
        self.cursor_ms = (t % u64::from(self.duration_ms)) as u32;
        let end = self.at(self.duration_ms);
        let next = self.at(self.cursor_ms);
        let axis =
            |i: usize| (end[i] * loops as f64 + next[i] - before[i]) * scale / f64::from(delta_ms);
        let (s, c) = yaw_degrees.to_radians().sin_cos();
        [c * axis(0) + s * axis(1), c * axis(1) - s * axis(0)]
    }
}

#[derive(Clone, Default, Reflect, Debug, PartialEq, Eq)]
pub struct Gait {
    pub clip: String,
    pub duration_ms: u32,
    /// Nominal m/s in centimeters per second for in-place motion.
    pub speed_cm: u32,
    pub trajectory: Vec<RootPoint>,
    /// Per-effector support intervals. Bit i describes trajectory sample i.
    pub support: [u32; 2],
}
#[derive(Component, Clone, Default, Reflect, Debug, PartialEq, Eq)]
pub struct MotionMatching {
    pub feet: Vec<u32>,
    pub clips: Vec<Gait>,
}
impl Gait {
    pub fn contacts(&self, at: usize) -> u8 {
        self.support.iter().enumerate().fold(0, |mask, (i, track)| {
            mask | (((track >> (at % 32)) & 1) as u8) << i
        })
    }
    pub fn contacts_at(&self, seconds: f64) -> u8 {
        if self.duration_ms == 0 || !seconds.is_finite() {
            return 0;
        }
        let n = self.trajectory.len().saturating_sub(1);
        let phase = (seconds * 1000. / f64::from(self.duration_ms)).rem_euclid(1.);
        self.contacts((phase * n as f64).floor() as usize)
    }
}
/// Serializable choice and normalized phase. The search tree itself is a
/// transient ECS cache, rebuilt lazily on restore or after a library edit.
#[derive(Clone, Debug, Default, Component, Reflect, PartialEq)]
pub struct MotionCursor {
    pub clip: String,
    pub time: f64,
    pub phase: f64,
    pub tick: u64,
    pub planted: u8,
}
#[derive(Component)]
struct Search {
    source: MotionMatching,
    db: PoseDatabase<6>,
}
/// Advance once per fixed step, independently of display refresh. Predict the
/// next speed from motor intent, while matching the actual post-collision pose.
pub fn update_matching(
    world: &mut xrack_ecs::World,
    entity: xrack_ecs::Entity,
    clock: crate::FixedTime,
    yaw: f64,
) -> Result<(), &'static str> {
    use crate::{
        animation::{Player, Pose},
        physics::{CharacterMotor, Grounding},
        transform::GlobalTransform,
    };
    let Some(library) = world.get::<MotionMatching>(entity) else {
        return Ok(());
    };
    if world
        .get::<Player>(entity)
        .is_some_and(|p| !matches!(p.state, Pose::Idle | Pose::Travel))
    {
        world.remove::<MotionCursor>(entity);
        return Ok(());
    }
    let delta = clock.delta.as_secs_f64();
    if !yaw.is_finite() || delta == 0. {
        return Err("Invalid matching clock or heading");
    }
    if world
        .get::<Search>(entity)
        .is_none_or(|index| index.source != *library)
    {
        let index = Search {
            source: library.clone(),
            db: library.database()?,
        };
        world
            .insert(entity, index)
            .map_err(|_| "Missing motion actor")?;
    }
    let index = world.get::<Search>(entity).ok_or("Missing motion index")?;
    let mut cursor = world
        .get::<MotionCursor>(entity)
        .filter(|state| {
            state.tick <= clock.tick && index.source.clips.iter().any(|g| g.clip == state.clip)
        })
        .cloned()
        .unwrap_or_default();
    if !cursor.clip.is_empty() && cursor.tick == clock.tick {
        return Ok(());
    }
    let Some(pose) = world.get::<GlobalTransform>(entity) else {
        return Ok(());
    };
    let a = pose.current.origin();
    let b = pose.sample(clock.tick, 0.).origin();
    let (x, z) = ((a.x - b.x) / delta, (a.z - b.z) / delta);
    let (s, c) = yaw.to_radians().sin_cos();
    let speed = x.hypot(z);
    let upcoming = world
        .get::<CharacterMotor>(entity)
        .map_or(speed, |m| m.velocity[0].hypot(m.velocity[2]));
    let angle = cursor.phase * std::f64::consts::TAU;
    let desired = [
        speed,
        upcoming,
        c * x - s * z,
        c * z + s * x,
        angle.sin(),
        angle.cos(),
    ];
    let old = cursor.time + clock.tick.saturating_sub(cursor.tick) as f64 * delta;
    let airborne = world.get::<Grounding>(entity).is_some_and(|g| !g.grounded);
    let support = if airborne {
        0
    } else {
        index.source.support_at(&cursor.clip, old)
    };
    let lookup = |mask| {
        index.db.find(
            desired,
            [1., 0.65, 0.18, 0.18, 0.22, 0.22],
            mask,
            &cursor.clip,
            0.15,
        )
    };
    let (target, _) = lookup(support)
        .or_else(|| lookup(0))
        .ok_or("No matching motion pose")?;
    let gait = index
        .source
        .clips
        .iter()
        .find(|g| g.clip == target.clip)
        .ok_or("Missing selected gait")?;
    let period = f64::from(gait.duration_ms) * 0.001;
    let wrapped = old.rem_euclid(period);
    let distance = (wrapped - target.time).abs();
    cursor.time = if cursor.clip == target.clip && distance.min(period - distance) < period * 0.1 {
        wrapped
    } else {
        target.time
    };
    cursor.phase = (cursor.time + delta).rem_euclid(period) / period;
    cursor.clip.clone_from(&target.clip);
    cursor.tick = clock.tick;
    cursor.planted = if airborne {
        0
    } else {
        gait.contacts_at(cursor.time)
    };
    world
        .insert(entity, cursor)
        .map_err(|_| "Missing motion actor")?;
    Ok(())
}

impl MotionMatching {
    pub fn support_at(&self, name: &str, seconds: f64) -> u8 {
        self.clips
            .iter()
            .find(|g| g.clip == name)
            .map_or(0, |g| g.contacts_at(seconds))
    }
    /// Match current and future local velocity, preserving phase across loops.
    pub fn database(&self) -> Result<PoseDatabase<6>, &'static str> {
        if self.feet.len() > 2 || (self.feet.len() == 2 && self.feet[0] == self.feet[1]) {
            return Err("Duplicate or excess support joints");
        }
        if self.clips.is_empty() || self.clips.len() > 12 {
            return Err("The motion library requires 1 to 12 clips");
        }
        let mut rows = vec![];
        let mut names = std::collections::BTreeSet::new();
        for gait in &self.clips {
            let n = gait.trajectory.len().saturating_sub(1);
            if !(1..=24).contains(&n)
                || gait.clip.is_empty()
                || !names.insert(&gait.clip)
                || gait.duration_ms == 0
                || gait.speed_cm > 10000
            {
                return Err("Duplicate motion clip or invalid sample");
            }
            let velocity = |i: usize| {
                let a = gait.trajectory[i % n];
                let b = gait.trajectory[i % n + 1];
                let d = n as f64 / f64::from(gait.duration_ms);
                [
                    (f64::from(b.x) - f64::from(a.x)) * d,
                    (f64::from(b.z) - f64::from(a.z)) * d,
                ]
            };
            let in_place = (0..n).all(|i| {
                let [x, z] = velocity(i);
                x.hypot(z) < 0.025
            });
            for i in 0..n {
                let phase = i as f64 / n as f64;
                let (sin, cos) = (phase * std::f64::consts::TAU).sin_cos();
                let [vx, vz] = velocity(i);
                let [fx, fz] = velocity(i + (n / 4).max(1));
                let speed = f64::from(gait.speed_cm) * 0.01;
                let features = if in_place {
                    [speed, speed, 0., 0., sin, cos]
                } else {
                    [vx.hypot(vz), fx.hypot(fz), vx, vz, sin, cos]
                };
                rows.push(MotionSample {
                    features,
                    contacts: gait.contacts(i),
                    play: MeshPlayback {
                        clip: gait.clip.clone(),
                        time: phase * f64::from(gait.duration_ms) * 0.001,
                        looping: true,
                    },
                });
            }
        }
        PoseDatabase::build(rows)
    }
}

#[test]
fn root_steps_accumulate_across_loops_and_gait_search_selects_speed() {
    let mut path = RootMotion {
        clip: "walk".into(),
        duration_ms: 500,
        samples: vec![RootPoint::default(), RootPoint { x: 1000, z: 0 }],
        ..Default::default()
    };
    assert!(path.validate().is_ok());
    assert_eq!(path.advance(1200, 0., 1.), [2., 0.]);
    assert_eq!(path.cursor_ms, 200);
    assert!((path.advance(10, 90., 1.)[1] + 2.).abs() < 1e-9);
    let db = MotionMatching {
        feet: vec![],
        clips: [("idle", 0), ("walk", 200)]
            .into_iter()
            .map(|(name, speed_cm)| Gait {
                clip: name.into(),
                speed_cm,
                duration_ms: 500,
                trajectory: vec![RootPoint::default(); 9],
                support: [0; 2],
            })
            .collect(),
    }
    .database()
    .unwrap();
    assert_eq!(
        db.find([1.9, 2., 0., 0., 0., 1.], [1.; 6], 0, "idle", 0.05)
            .unwrap()
            .0
            .clip,
        "walk"
    );
}

#[test]
fn support_windows_constrain_transitions_and_wrap() {
    let gait = |name: &str, mask| Gait {
        clip: name.into(),
        duration_ms: 1000,
        speed_cm: 0,
        trajectory: vec![RootPoint::default(); 5],
        support: mask,
    };
    let library = MotionMatching {
        feet: vec![11, 23],
        clips: vec![gait("stand", [3, 12]), gait("step", [0, 15])],
    };
    assert_eq!(library.support_at("stand", 0.24), 1);
    assert_eq!(library.support_at("stand", 0.5), 2);
    assert_eq!(library.support_at("stand", 1.1), 1);
    let db = library.database().unwrap();
    let (selected, _) = db.find([0.; 6], [1.; 6], 1, "step", 10.).unwrap();
    assert_eq!(selected.clip, "stand");
    assert!(db.find([0.; 6], [1.; 6], 3, "", 0.).is_none());
}
