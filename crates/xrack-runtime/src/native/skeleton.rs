//! Parent-first skeletal sampling and inverse bind transforms, shared by XR and Rust.
use crate::{Length, Point2D, Transform2D, Vector2D, world::*};
use std::collections::HashMap;

pub fn bind(bones: BonesInput, root: String) -> SkeletonBind {
    let bones = bones.bones;
    let order = super::animation::order(&bones);
    if order.len() != bones.len() || !root.is_empty() && !bones.iter().any(|b| b.name == root) {
        return Default::default();
    }
    let mut joints = vec![BoundBone::default(); bones.len()];
    for &i in &order {
        let bone = &bones[i as usize];
        let parent = joints.get(bone.parent as usize);
        let inverse = Transform2D::translation(Length(-bone.anchor.x.0), Length(-bone.anchor.y.0))
            .then(Transform2D::rotation(-bone.angle));
        joints[i as usize] = BoundBone {
            bone: bone.clone(),
            inverse: parent.map_or(inverse, |p| p.inverse.then(inverse)),
            masked: root.is_empty() || bone.name == root || parent.is_some_and(|p| p.masked),
        };
    }
    SkeletonBind { order, joints }
}

pub(super) fn arc(delta: f64) -> f64 {
    let delta = delta % 360.;
    if delta > 180. {
        delta - 360.
    } else if delta < -180. {
        delta + 360.
    } else {
        delta
    }
}

fn mix(a: &BoneSample, b: &BoneSample, t: f64, additive: bool) -> BoneSample {
    let start = if additive { 1. } else { 1. - t };
    let delta = if additive {
        b.angle
    } else {
        arc(b.angle - a.angle)
    };
    BoneSample {
        angle: a.angle + delta * t,
        offset: Vector2D::new(
            Length(a.offset.x.0 * start + b.offset.x.0 * t),
            Length(a.offset.y.0 * start + b.offset.y.0 * t),
        ),
        keyed: a.keyed || b.keyed,
    }
}

pub fn sample(input: KeyTable, order: Vec<i64>, phase: f64) -> BoneSamples {
    let rows = super::animation::intervals(&input.keys, &order, phase).rows;
    let value = |k: &BoneKey2D| BoneSample {
        angle: k.angle,
        offset: k.offset,
        keyed: true,
    };
    let keys = rows
        .into_iter()
        .map(|row| {
            match (
                input.keys.get(row.first as usize),
                input.keys.get(row.last as usize),
            ) {
                (Some(a), Some(b)) if row.first != row.last => mix(
                    &value(a),
                    &value(b),
                    (phase - a.phase) / (b.phase - a.phase),
                    false,
                ),
                (Some(key), _) | (_, Some(key)) => value(key),
                _ => BoneSample::default(),
            }
        })
        .collect();
    BoneSamples { keys }
}

/// Blend local pose offsets, including a return to the bind pose for bones
/// absent from the destination. Masked overrides run after this operation.
pub fn blend(mut source: BoneSamples, target: BoneSamples, weight: f64) -> BoneSamples {
    if !(0.0..=1.0).contains(&weight) || source.keys.len() != target.keys.len() {
        return BoneSamples::default();
    }
    if weight == 1.0 {
        return target;
    }
    if weight > 0.0 {
        for (a, b) in source.keys.iter_mut().zip(target.keys) {
            *a = mix(a, &b, weight, false);
        }
    }
    source
}

pub fn solve(input: PoseInput) -> PoseOutput {
    let PoseInput {
        bind,
        motion,
        overlay,
        rotations,
        weight,
        mode,
    } = input;
    let size = bind.joints.len();
    if bind.order.len() != size
        || motion.keys.len() != size
        || !(0.0..=1.).contains(&weight)
        || weight > 0. && overlay.keys.len() != size
    {
        return Default::default();
    }
    let mut edits = HashMap::<&str, Vec<&JointRotation2D>>::new();
    for edit in &rotations {
        if edit.weight > 0. && edit.weight <= 1. && edit.angle.is_finite() {
            edits.entry(&edit.bone).or_default().push(edit);
        }
    }
    let mut joints = vec![Joint2D::default(); size];
    for i in bind.order {
        let Ok(i) = usize::try_from(i) else {
            return Default::default();
        };
        if i >= size || joints[i].valid {
            return Default::default();
        }
        let row = &bind.joints[i];
        let bone = &row.bone;
        let mut key = motion.keys[i].clone();
        if row.masked && weight > 0. {
            let secondary = &overlay.keys[i];
            if secondary.keyed || mode == ActionBlend::Blend {
                key = mix(&key, secondary, weight, mode == ActionBlend::Additive);
            }
        }
        let mut world =
            Transform2D::rotation(bone.angle + key.angle).then(Transform2D::translation(
                Length(bone.anchor.x.0 + key.offset.x.0),
                Length(bone.anchor.y.0 + key.offset.y.0),
            ));
        if bone.parent != -1 {
            let Some(parent) = usize::try_from(bone.parent)
                .ok()
                .and_then(|p| joints.get(p))
                .filter(|p| p.valid)
            else {
                return Default::default();
            };
            world = world.then(parent.transform);
        }
        if let Some(corrections) = edits.get(bone.name.as_str()) {
            for edit in corrections {
                let axis = world.map_vector(Vector2D::new(Length(1.), Length(0.)));
                let angle = axis.y.0.atan2(axis.x.0).to_degrees();
                world = Transform2D::rotation(arc(edit.angle - angle) * edit.weight).then(world);
            }
        }
        let skin = row.inverse.then(world);
        if skin.inverse().is_none() {
            return Default::default();
        }
        joints[i] = Joint2D {
            valid: true,
            name: bone.name.clone(),
            parent: bone.parent,
            position: world.map_point(Point2D::default()),
            transform: world,
            skin,
        };
    }
    PoseOutput { joints }
}

#[test]
fn blend_turns_through_the_short_arc_and_releases_unkeyed_bones() {
    let pose = |a, x| BoneSample {
        angle: a,
        offset: Vector2D::new(Length(x), Length(0.)),
        keyed: true,
    };
    let source = BoneSamples {
        keys: vec![pose(170., 0.), pose(-90., -4.)],
    };
    let target = BoneSamples {
        keys: vec![pose(-170., 4.), BoneSample::default()],
    };
    let half = blend(source.clone(), target.clone(), 0.5);
    assert_eq!(half.keys[0].angle.abs(), 180.);
    assert_eq!(half.keys[0].offset.x.0, 2.);
    assert_eq!(half.keys[1].angle, -45.);
    assert_eq!(half.keys[1].offset.x.0, -2.);
    assert!(!blend(source.clone(), target.clone(), 1.).keys[1].keyed);
    assert!(blend(source.clone(), target, f64::NAN).keys.is_empty());
    assert!(blend(source, BoneSamples::default(), 0.5).keys.is_empty());
}
