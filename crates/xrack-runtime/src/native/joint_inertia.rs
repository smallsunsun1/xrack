//! Short, interruptible handoffs in joint-local space. Bone names and rig
//! identity are part of the binding. No outgoing animation is sampled after a cut.
use crate::{
    Quaternion3D as Q, Vector3D,
    world::{InertialPose3D, JointPose3D, RootMotionPoseOverride3D as Joint},
};
use nalgebra::Vector3;
use std::collections::HashSet;
type V = Vector3<f64>;

fn v(x: Vector3D) -> V {
    V::new(x.x, x.y, x.z)
}
fn vector(x: V) -> Vector3D {
    Vector3D::new(x.x, x.y, x.z)
}
fn rotate(q: Q, x: V) -> V {
    v(q.rotate(vector(x)))
}

fn log_rotation(q: Q) -> V {
    // Quaternion3D canonicalizes the sign, including at half turns.
    let [x, y, z, w] = q.components();
    let axis = V::new(x, y, z);
    let sine = axis.norm();
    if sine < 1e-12 {
        axis * 2.
    } else {
        axis * (2. * sine.atan2(w) / sine)
    }
}
fn exp_rotation(x: V) -> Q {
    let angle = x.norm();
    let half = 0.5 * angle;
    let axis = x * if angle < 1e-12 {
        0.5
    } else {
        half.sin() / angle
    };
    Q::new(axis.x, axis.y, axis.z, half.cos())
}

#[derive(Clone, Copy, Debug, Default)]
struct Delta {
    position: V,
    angle: V,
    scale: V,
}
impl Delta {
    fn between(new: &Joint, old: &Joint) -> Self {
        let log = |s: Vector3D| v(s).map(|f| f.abs().ln());
        Self {
            position: v(new.translation) - v(old.translation),
            angle: log_rotation(old.rotation.inverse().then(new.rotation)),
            scale: log(new.scale) - log(old.scale),
        }
    }
    fn rate(self, dt: f64) -> Self {
        Self {
            position: self.position / dt,
            angle: self.angle / dt,
            scale: self.scale / dt,
        }
    }
    fn finite(self) -> bool {
        self.position
            .iter()
            .chain(self.scale.iter())
            .chain(self.angle.iter())
            .all(|x| x.is_finite())
    }
}

#[derive(Clone, Copy)]
struct Residual {
    offset: Delta,
    slope: Option<Delta>,
}
impl Residual {
    fn evaluate(
        &mut self,
        joint: &mut Joint,
        speed: &mut Delta,
        outgoing: Delta,
        weights: [f64; 4],
    ) {
        let [p, t, dp, dt] = weights;
        let offset = self.offset;
        let slope = *self.slope.get_or_insert_with(|| Delta {
            position: outgoing.position - speed.position,
            angle: outgoing.angle - rotate(exp_rotation(offset.angle), speed.angle),
            scale: outgoing.scale - speed.scale,
        });
        joint.translation = vector(v(joint.translation) + offset.position * p + slope.position * t);
        // Logarithmic scale never crosses a zero or flips a reflected bone.
        joint.scale = vector(
            v(joint.scale).component_mul(&(offset.scale * p + slope.scale * t).map(f64::exp)),
        );
        // Compose the velocity correction separately. Its axis can differ
        // from the offset axis, so angular derivatives must rotate with it.
        let turn = exp_rotation(slope.angle * t);
        let correction = exp_rotation(offset.angle * p).then(turn);
        joint.rotation = joint.rotation.then(correction);
        speed.position += offset.position * dp + slope.position * dt;
        speed.scale += offset.scale * dp + slope.scale * dt;
        speed.angle =
            rotate(correction, speed.angle) + rotate(turn, offset.angle * dp) + slope.angle * dt;
    }
}

struct Handoff {
    duration: f64,
    elapsed: f64,
    residual: Vec<Residual>,
    displayed: JointPose3D,
}
#[derive(Default)]
pub struct JointHistory {
    incoming: JointPose3D,
    speed: Vec<Delta>,
    handoff: Option<Handoff>,
}

fn valid(pose: &JointPose3D) -> bool {
    pose.joints.iter().all(|j| {
        !j.node.is_empty()
            && v(j.translation).iter().all(|n| (*n as f32).is_finite())
            && v(j.scale)
                .iter()
                .all(|n| (*n as f32).is_finite() && n.abs() > 1e-8)
    })
}

fn same_skeleton(a: &JointPose3D, b: &JointPose3D) -> bool {
    a.rig == b.rig
        && a.joints.len() == b.joints.len()
        && a.joints.iter().zip(&b.joints).all(|(old, new)| {
            old.node == new.node
                && v(old.scale)
                    .iter()
                    .zip(v(new.scale).iter())
                    .all(|(a, b)| a.signum() == b.signum())
        })
}

pub fn clear(history: &mut JointHistory) -> bool {
    *history = JointHistory::default();
    true
}

pub fn step(
    history: &mut JointHistory,
    pose: JointPose3D,
    seconds: f64,
    transition: f64,
) -> InertialPose3D {
    if pose.joints.is_empty()
        || !valid(&pose)
        || !seconds.is_finite()
        || seconds < 0.
        || !transition.is_finite()
        || transition < 0.
        || (seconds == 0. && transition == 0.)
    {
        return InertialPose3D::default();
    }
    if !same_skeleton(&history.incoming, &pose) {
        let mut ids = HashSet::with_capacity(pose.joints.len());
        if pose.joints.iter().any(|joint| !ids.insert(&joint.node)) {
            return InertialPose3D::default();
        }
        history.speed = vec![Delta::default(); pose.joints.len()];
        history.handoff = None;
    } else if transition > 0. {
        let displayed = history
            .handoff
            .as_ref()
            .map_or(&history.incoming, |h| &h.displayed);
        let residual = displayed
            .joints
            .iter()
            .zip(&pose.joints)
            .map(|(a, b)| Residual {
                offset: Delta::between(a, b),
                slope: None,
            })
            .collect();
        history.handoff = Some(Handoff {
            duration: transition,
            elapsed: 0.,
            residual,
            displayed: displayed.clone(),
        });
    } else {
        let mut handoff = history
            .handoff
            .take()
            .filter(|h| h.elapsed + seconds < h.duration * (1. - 8. * f64::EPSILON));
        let mut finite = true;
        let weights = handoff.as_mut().map(|h| {
            h.elapsed += seconds;
            h.displayed.clone_from(&pose);
            super::inertia::weights(h.elapsed, h.duration)
        });
        for (i, ((new, old), rate)) in pose
            .joints
            .iter()
            .zip(&history.incoming.joints)
            .zip(&mut history.speed)
            .enumerate()
        {
            let mut incoming = Delta::between(new, old).rate(seconds);
            if let (Some(h), Some(w)) = (&mut handoff, weights) {
                h.residual[i].evaluate(&mut h.displayed.joints[i], &mut incoming, *rate, w);
            }
            finite &= incoming.finite();
            *rate = incoming;
        }
        if !finite || handoff.as_ref().is_some_and(|h| !valid(&h.displayed)) {
            history.speed.fill(Delta::default());
        } else {
            history.handoff = handoff;
        }
    }
    history.incoming = pose;
    InertialPose3D {
        valid: true,
        active: history.handoff.is_some(),
        pose: history
            .handoff
            .as_ref()
            .map(|h| h.displayed.clone())
            .unwrap_or_default(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn joint(name: &str, x: f64, rotation: Q, scale: f64) -> Joint {
        Joint {
            node: name.into(),
            translation: Vector3D::new(x, 0., 0.),
            rotation,
            scale: Vector3D::new(scale, 1., 1.),
        }
    }
    fn pose(joints: Vec<Joint>) -> JointPose3D {
        JointPose3D {
            rig: "walker".into(),
            joints,
        }
    }
    #[test]
    fn cuts_keep_spatial_angular_velocity_even_on_non_parallel_axes() {
        let h = &mut JointHistory::default();
        let z = Vector3D::new(0., 0., 1.);
        let y = Vector3D::new(0., 1., 0.);
        let initial = Q::from_axis_angle(z, 68.);
        let destination = Q::from_axis_angle(y, 102.);
        let prior = joint("hip", 1., initial, -2.);
        step(
            h,
            pose(vec![joint("hip", 0.9, Q::from_axis_angle(z, 60.), -1.8)]),
            0.1,
            0.,
        );
        step(h, pose(vec![prior.clone()]), 0.1, 0.);
        let cut = step(h, pose(vec![joint("hip", 8., destination, -0.4)]), 0., 0.4);
        assert!(cut.active);
        assert_eq!(cut.pose.joints[0], prior);
        let dt = 1e-6;
        let next = step(
            h,
            pose(vec![joint(
                "hip",
                8. - dt,
                Q::from_axis_angle(y, 102. + dt * 60.),
                -0.4 + 0.05 * dt,
            )]),
            dt,
            0.,
        );
        let speed = Delta::between(&next.pose.joints[0], &prior).rate(dt);
        assert!((speed.angle - V::new(0., 0., 80f64.to_radians())).norm() < 1e-6);
        assert!((speed.position.x - 1.).abs() < 1e-6);
        assert!((speed.scale.x - (2f64 / 1.8).ln() / 0.1).abs() < 1e-6);
        let again = step(h, pose(vec![joint("hip", -8., Q::IDENTITY, -1.)]), 0., 0.8);
        assert_eq!(next.pose, again.pose);
        let mut end = None;
        for _ in 0..8 {
            let sample = step(h, pose(vec![joint("hip", -8., Q::IDENTITY, -1.)]), 0.1, 0.);
            if sample.active {
                assert!(sample.pose.joints[0].scale.x < 0.);
            }
            end = Some(sample);
        }
        let end = end.unwrap();
        assert!(end.valid && !end.active);
    }
    #[test]
    fn duplicate_bones_invalid_times_and_extreme_values_do_not_poison_a_cut() {
        let h = &mut JointHistory::default();
        let a = joint("a", 0., Q::IDENTITY, 1.);
        let b = joint("b", 3., Q::IDENTITY, 1.);
        assert!(!step(h, pose(vec![a.clone(), a.clone()]), 0.1, 0.).valid);
        assert!(step(h, pose(vec![a.clone(), b.clone()]), 0.1, 0.).valid);
        let mut next = pose(vec![a.clone(), b.clone()]);
        next.joints[1].translation.x = 6.;
        assert!(step(h, next.clone(), 0., 0.3).active);
        for dt in [f64::NAN, -0.1, 0.] {
            assert!(!step(h, next.clone(), dt, 0.).valid);
        }
        let mut broken = next.clone();
        broken.joints[1].scale.y = 0.;
        assert!(!step(h, broken, 0.1, 0.).valid);
        assert!(step(h, next.clone(), 0.1, 0.).active);
        next.joints.swap(0, 1);
        assert!(!step(h, next.clone(), 0., 0.4).active);
        next.rig = "replacement".into();
        assert!(!step(h, next.clone(), 0., 0.4).active);
        next.joints[1].scale.z = -1.;
        assert!(!step(h, next, 0., 0.4).active);
        assert!(clear(h));
        assert!(h.incoming.joints.is_empty());
    }
}
