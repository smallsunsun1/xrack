//! Finite-duration inertial blending in bind-relative local coordinates.
//! Retain one pose and its velocity. A cut never keeps the old clip alive.
use super::skeleton::arc;
use crate::world::{Bone2D, BoneSample, BoneSamples, BonesInput, InertialPose2D};
use crate::{Length, Vector2D};

type Channels = [f64; 3];

#[derive(Default)]
pub struct PoseHistory {
    bones: Vec<Bone2D>,
    incoming: BoneSamples,
    // Only a transition needs a second copy of the skeleton.
    corrected: Option<BoneSamples>,
    velocity: Vec<Channels>,
    correction: Option<Correction>,
}

struct Correction {
    elapsed: f64,
    duration: f64,
    offsets: Vec<Channels>,
    // Filled after the first two samples of the destination are known.
    slopes: Option<Vec<Channels>>,
}

pub fn clear(history: &mut PoseHistory) -> bool {
    *history = PoseHistory::default();
    true
}

fn values(key: &BoneSample) -> Channels {
    [key.offset.x.0, key.offset.y.0, key.angle]
}

fn difference(a: &BoneSample, b: &BoneSample) -> Channels {
    [
        a.offset.x.0 - b.offset.x.0,
        a.offset.y.0 - b.offset.y.0,
        arc(a.angle % 360. - b.angle % 360.),
    ]
}

// Quintic Hermite residual. Match the outgoing velocity at the start.
// Both derivatives of the correction vanish at the end of the interval.
pub(super) fn weights(time: f64, duration: f64) -> [f64; 4] {
    let t = time / duration;
    let u = 1. - t;
    let q = u * u;
    let p = q * u;
    [
        p * (1. + 3. * t + 6. * t * t),
        time * p * (1. + 3. * t),
        -30. * q * t * t / duration,
        q * (1. + 2. * t - 15. * t * t),
    ]
}

impl Correction {
    fn sample(
        &mut self,
        input: &BoneSamples,
        velocity: &mut [Channels],
        previous: &[Channels],
    ) -> BoneSamples {
        let slopes = self.slopes.get_or_insert_with(|| {
            previous
                .iter()
                .zip(velocity.iter())
                .map(|(old, new)| std::array::from_fn(|i| old[i] - new[i]))
                .collect()
        });
        let [position, speed, dp, dv] = weights(self.elapsed, self.duration);
        let mut result = input.clone();
        for (((key, v), offset), slope) in result
            .keys
            .iter_mut()
            .zip(velocity)
            .zip(&self.offsets)
            .zip(slopes)
        {
            let mut point = values(key);
            for i in 0..3 {
                point[i] += offset[i] * position + slope[i] * speed;
                v[i] += offset[i] * dp + slope[i] * dv;
            }
            key.offset = Vector2D::new(Length(point[0]), Length(point[1]));
            key.angle = point[2];
            key.keyed = true;
        }
        result
    }
}

fn finite(pose: &BoneSamples) -> bool {
    pose.keys
        .iter()
        .all(|k| values(k).into_iter().all(f64::is_finite))
}

pub fn step(
    history: &mut PoseHistory,
    bones: BonesInput,
    pose: BoneSamples,
    seconds: f64,
    transition: f64,
) -> InertialPose2D {
    let count = pose.keys.len();
    if count == 0
        || count != bones.bones.len()
        || !finite(&pose)
        || !seconds.is_finite()
        || seconds <= 0.
        || !transition.is_finite()
        || transition < 0.
    {
        return InertialPose2D::default();
    }
    if history.bones != bones.bones {
        // Reordering bones must not transfer momentum between joints.
        if super::animation::order(&bones.bones).len() != count {
            return InertialPose2D::default();
        }
        history.bones = bones.bones;
        history.corrected = None;
        history.velocity = vec![[0.; 3]; count];
        history.correction = None;
    } else if transition > 0. {
        let offsets: Vec<_> = history
            .corrected
            .as_ref()
            .unwrap_or(&history.incoming)
            .keys
            .iter()
            .zip(&pose.keys)
            .map(|(old, new)| difference(old, new))
            .collect();
        if !offsets.iter().flatten().all(|v| v.is_finite()) {
            return InertialPose2D::default();
        }
        if history.corrected.is_none() {
            history.corrected = Some(std::mem::take(&mut history.incoming));
        }
        history.correction = Some(Correction {
            elapsed: 0.,
            duration: transition,
            offsets,
            slopes: None,
        });
    } else {
        let mut velocity = if history
            .correction
            .as_ref()
            .is_some_and(|c| c.slopes.is_none())
        {
            // The first derivative estimate needs both old and new velocity.
            vec![[0.; 3]; count]
        } else {
            std::mem::take(&mut history.velocity)
        };
        for ((new, old), speed) in pose
            .keys
            .iter()
            .zip(&history.incoming.keys)
            .zip(&mut velocity)
        {
            *speed = difference(new, old).map(|d| d / seconds);
        }
        let mut correction = history.correction.take();
        if let Some(c) = &mut correction {
            c.elapsed += seconds;
        }
        let mut displayed = None;
        if let Some(c) = &mut correction
            && c.elapsed < c.duration * (1. - 8. * f64::EPSILON)
        {
            let sample = c.sample(&pose, &mut velocity, &history.velocity);
            // Extreme time scales must never leave a non-finite pose in the rig.
            if finite(&sample) && velocity.iter().flatten().all(|v| v.is_finite()) {
                displayed = Some(sample);
                history.correction = correction;
            }
        }
        history.corrected = displayed;
        if !velocity.iter().flatten().all(|v| v.is_finite()) {
            velocity.fill([0.; 3]);
        }
        history.velocity = velocity;
    }
    history.incoming = pose;
    InertialPose2D {
        valid: true,
        active: history.corrected.is_some(),
        pose: history.corrected.clone().unwrap_or_default(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tick(
        h: &mut PoseHistory,
        name: &str,
        x: f64,
        angle: f64,
        dt: f64,
        fade: f64,
    ) -> InertialPose2D {
        let bones = BonesInput {
            bones: vec![Bone2D {
                name: name.into(),
                parent: -1,
                ..Default::default()
            }],
        };
        let pose = BoneSamples {
            keys: vec![BoneSample {
                angle,
                offset: Vector2D::new(Length(x), Length(0.)),
                keyed: true,
            }],
        };
        step(h, bones, pose, dt, fade)
    }

    #[test]
    fn history_tracks_the_displayed_derivative_and_rebinds_without_a_cut() {
        let h = &mut PoseHistory::default();
        let start = tick(h, "hat", 0., 175., 0.1, 0.3);
        assert!(start.valid && !start.active);
        tick(h, "hat", 2., -180., 0.1, 0.);
        assert_eq!(h.velocity[0], [20., 0., 50.]);
        let cut = tick(h, "hat", 10., 0., 0.1, 0.4);
        assert!(cut.active);
        assert_eq!(cut.pose.keys[0].offset.x.0, 2.);
        let half = tick(h, "hat", 10., 0., 0.2, 0.);
        assert!(half.active);
        let previous = half.pose.keys[0].offset.x.0;
        let v = h.velocity[0][0];
        assert!((v - (8. * 1.875 / 0.4 - 20. * 0.4375)).abs() < 1e-10);
        assert_eq!(tick(h, "hat", 80., 30., 0.1, 0.3).pose, half.pose);
        let next = tick(h, "hat", 80., 30., 1e-6, 0.);
        assert!(((next.pose.keys[0].offset.x.0 - previous) / 1e-6 - v).abs() < 1e-5);
        let fresh = tick(h, "cape", 120., 30., 0.1, 0.3);
        assert!(fresh.valid && !fresh.active);
        assert_eq!(h.velocity[0], [0.; 3]);
        clear(h);
        assert!(!tick(h, "cape", 40., 30., 0.1, 0.3).active);
    }

    #[test]
    fn corrupt_inputs_leave_an_active_cut_untouched() {
        let h = &mut PoseHistory::default();
        tick(h, "arm", 1., 0., 0.1, 0.);
        tick(h, "arm", 11., 0., 0.1, 0.2);
        assert!(!tick(h, "arm", 1., 0., 0., 0.).valid);
        assert!(!tick(h, "arm", 1., 0., f64::INFINITY, 0.).valid);
        assert!(!tick(h, "arm", f64::NAN, 0., 0.1, 0.).valid);
        assert!(!tick(h, "arm", 1., 0., 0.1, -0.1).valid);
        assert!(!tick(h, "", 1., 0., 0.1, 0.).valid);
        assert_eq!(tick(h, "arm", 11., 0., 0.1, 0.).pose.keys[0].offset.x.0, 6.);
        assert!(!tick(h, "arm", 11., 0., 0.1, 0.).active);
        assert!(h.corrected.is_none());
    }
}
