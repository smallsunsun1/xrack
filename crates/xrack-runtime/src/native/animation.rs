//! Animation math shared by the 2D and 3D hosts.
use crate::{Length, Point3D, Quaternion3D, Vector3D, world::*};

/// Pair unique contact names once when clip metadata changes. An unshared
/// cue (such as a weapon sound) must not move a foot contact.
pub fn phase_map(input: ClipSyncInput) -> ClipPhaseMap {
    use std::collections::BTreeMap;
    let durations = [input.source_duration, input.target_duration];
    if input.source.is_empty()
        || input.target.is_empty()
        || !durations.iter().all(|&n| n.is_finite() && n > 0.)
    {
        return ClipPhaseMap::default();
    }
    let mut names = BTreeMap::<&str, [Option<f64>; 2]>::new();
    for marker in &input.markers {
        if marker.name.is_empty() {
            continue;
        }
        for (i, clip) in [&input.source, &input.target].into_iter().enumerate() {
            if marker.clip != *clip {
                continue;
            }
            let value = if (0.0..=durations[i]).contains(&marker.position) {
                if marker.position == durations[i] {
                    0.
                } else {
                    marker.position / durations[i]
                }
            } else {
                f64::NAN
            };
            let slot = &mut names.entry(&marker.name).or_default()[i];
            // Duplicate names are ambiguous only if both clips use them.
            *slot = Some(if slot.is_some() { f64::NAN } else { value });
        }
    }
    let mut anchors = Vec::new();
    for pair in names.into_values() {
        if let [Some(source), Some(target)] = pair {
            if !source.is_finite() || !target.is_finite() {
                return ClipPhaseMap::default();
            }
            anchors.push(ClipPhaseAnchor { source, target });
        }
    }
    anchors.sort_by(|a, b| a.source.total_cmp(&b.source));
    // A cyclic permutation is valid. A second wrap would run a second
    // destination cycle in one source cycle or reverse the contact order.
    if anchors.len() > 1 {
        let mut wraps = 0;
        for (a, b) in anchors.iter().zip(anchors.iter().cycle().skip(1)) {
            if a.source == b.source || a.target == b.target {
                return ClipPhaseMap::default();
            }
            if b.target < a.target {
                wraps += 1;
            }
        }
        if wraps != 1 {
            return ClipPhaseMap::default();
        }
    }
    ClipPhaseMap {
        anchors,
        valid: true,
    }
}

/// The empty map falls back to normalized time. Sampling never emits cues.
pub fn sync_phase(plan: ClipPhaseMap, phase: f64) -> f64 {
    if !phase.is_finite() {
        return 0.;
    }
    let phase = phase - phase.floor();
    let count = plan.anchors.len();
    if !plan.valid || count == 0 {
        return phase;
    }
    let end = plan
        .anchors
        .partition_point(|anchor| anchor.source <= phase);
    let start = if end == 0 { count - 1 } else { end - 1 };
    let a = &plan.anchors[start];
    let b = &plan.anchors[end % count];
    let span = |a: f64, b: f64| if b <= a { (1. - a) + b } else { b - a };
    let source = span(a.source, b.source);
    let target = span(a.target, b.target);
    let elapsed = if phase < a.source {
        (1. - a.source) + phase
    } else {
        phase - a.source
    };
    if !(source > 0. && target > 0. && elapsed >= 0. && elapsed <= source) {
        return phase;
    }
    let time = a.target + (elapsed / source) * target;
    if time.is_finite() {
        time - time.floor()
    } else {
        phase
    }
}

pub fn advance_position(current: f64, duration: f64, travel: f64, looping: bool) -> f64 {
    if looping && duration > 0. {
        let base = if current == duration { 0. } else { current };
        (base + travel % duration).rem_euclid(duration)
    } else {
        crate::clamp_float(current + travel, 0., duration)
    }
}

/// Traverse the open start / closed end interval. Equal-time markers retain
/// author order in both directions, including the seam of a looping clip.
pub fn collect_markers(input: MarkerInput) -> MarkerOutput {
    let mut result = MarkerOutput::default();
    let d = input.duration;
    if !(d > 0. && d.is_finite() && input.travel != 0. && input.travel.is_finite()) {
        return result;
    }
    let normalize = |p: f64| if input.looping && p == d { 0. } else { p };
    let forward = input.travel > 0.;
    let start = normalize(input.start);
    let before = |t: f64| if forward { t <= start } else { t >= start };
    let mut markers = input
        .markers
        .into_iter()
        .filter(|m| m.clip == input.clip && !m.name.is_empty() && (0.0..=d).contains(&m.position))
        .map(|m| (normalize(m.position), m))
        .collect::<Vec<_>>();
    if markers.is_empty() {
        return result;
    }
    markers.sort_by(|a, b| {
        if forward {
            a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal)
        } else {
            b.0.partial_cmp(&a.0).unwrap_or(std::cmp::Ordering::Equal)
        }
    });
    let extra = if forward {
        input.end < start
    } else {
        input.end > start
    };
    let magnitude = input.travel.abs();
    let laps = if input.looping {
        ((magnitude - magnitude % d) / d).min(129.).round() as usize + usize::from(extra)
    } else {
        0
    };
    let limit = input.remaining.clamp(0, 128) as usize;
    for lap in 0..=laps {
        for (t, m) in &markers {
            if lap == 0 && before(*t) {
                continue;
            }
            if lap == laps
                && if forward {
                    *t > input.end
                } else {
                    *t < input.end
                }
            {
                continue;
            }
            if result.markers.len() == limit {
                result.overflow = true;
                return result;
            }
            result.markers.push(m.clone());
        }
    }
    result
}

/// Barycentric weights inside the triangle, nearest closed edge outside it.
pub fn project_blend(face: BlendFace, x: f64, y: f64) -> BlendProjection {
    project_face(&face, x, y)
}
pub(super) fn project_face(face: &BlendFace, x: f64, y: f64) -> BlendProjection {
    let dx = x - face.a.x;
    let dy = y - face.a.y;
    let b = (dx * (face.c.y - face.a.y) - dy * (face.c.x - face.a.x)) / face.determinant;
    let c = ((face.b.x - face.a.x) * dy - (face.b.y - face.a.y) * dx) / face.determinant;
    let a = 1. - b - c;
    if a >= 0. && b >= 0. && c >= 0. {
        return BlendProjection {
            a,
            b,
            c,
            distance: 0.,
        };
    }
    let mut best = BlendProjection {
        distance: f64::INFINITY,
        ..Default::default()
    };
    let points = [&face.a, &face.b, &face.c];
    for i in 0..3 {
        let j = (i + 1) % 3;
        let p = &points[i];
        let (dx, dy) = (points[j].x - p.x, points[j].y - p.y);
        let span = dx * dx + dy * dy;
        if span <= 0. {
            continue;
        }
        let t = (((x - p.x) * dx + (y - p.y) * dy) / span).clamp(0., 1.);
        let distance = (x - (p.x + t * dx)).hypot(y - (p.y + t * dy));
        if distance < best.distance {
            let mut w = [0.; 3];
            w[i] = 1. - t;
            w[j] = t;
            best = BlendProjection {
                a: w[0],
                b: w[1],
                c: w[2],
                distance,
            };
        }
    }
    best
}

fn magnitude(v: Vector3D) -> f64 {
    v.x.hypot(v.y).hypot(v.z)
}
fn mul(v: Vector3D, n: f64) -> Vector3D {
    Vector3D::new(v.x * n, v.y * n, v.z * n)
}
fn sub(a: Vector3D, b: Vector3D) -> Vector3D {
    Vector3D::new(a.x - b.x, a.y - b.y, a.z - b.z)
}
fn offset(a: Point3D, v: Vector3D, n: f64) -> Point3D {
    Point3D::new(a.x + v.x * n, a.y + v.y * n, a.z + v.z * n)
}
fn finite(p: Point3D) -> bool {
    p.x.is_finite() && p.y.is_finite() && p.z.is_finite()
}

/// Solve in units of the longer bone to avoid squaring scene distances.
pub fn two_bone(
    anchor: Point3D,
    target: Point3D,
    upper: f64,
    lower: f64,
    pole: Vector3D,
) -> TwoBonePose3D {
    let delta = Vector3D::new(
        target.x - anchor.x,
        target.y - anchor.y,
        target.z - anchor.z,
    );
    let distance = magnitude(delta);
    let pole_size = magnitude(pole);
    if !(upper > 0.
        && lower > 0.
        && upper.is_finite()
        && lower.is_finite()
        && distance.is_finite()
        && pole_size.is_finite())
    {
        return Default::default();
    }
    let aim = if distance > 0. {
        delta.normalized()
    } else {
        Vector3D::new(1., 0., 0.)
    };
    let seed = if aim.y.abs() < 0.9 {
        Vector3D::new(0., 1., 0.)
    } else {
        Vector3D::new(1., 0., 0.)
    };
    let reject = |v: Vector3D| sub(v, mul(aim, v.dot(aim)));
    let projected = reject(if pole_size > 0. {
        pole.normalized()
    } else {
        seed
    });
    let bend = if magnitude(projected) > 1e-9 {
        projected
    } else {
        reject(seed)
    }
    .normalized();
    let scale = upper.max(lower);
    let (u, l, requested) = (upper / scale, lower / scale, distance / scale);
    let (min, max) = ((u - l).abs(), u + l);
    let reach = requested.clamp(min, max);
    let along = if reach == 0. {
        0.
    } else if reach == max {
        u
    } else if reach == min {
        if u >= l { u } else { -u }
    } else {
        ((reach + (u - l) * (u + l) / reach) * 0.5).clamp(-u, u)
    };
    let across = ((u - along) * (u + along)).max(0.).sqrt();
    let first = sub(mul(aim, along), mul(bend, -across));
    let second = sub(mul(aim, reach), first);
    let reached = (min..=max).contains(&requested);
    let joint = offset(anchor, first, scale);
    let end = if reached {
        target
    } else {
        offset(anchor, aim, reach * scale)
    };
    if !finite(joint) || !finite(end) || magnitude(first) == 0. || magnitude(second) == 0. {
        return Default::default();
    }
    let normal = aim.cross(bend);
    TwoBonePose3D {
        valid: true,
        reached,
        joint,
        end,
        upper_orientation: Quaternion3D::look_rotation(first, normal),
        lower_orientation: Quaternion3D::look_rotation(second, normal),
    }
}

pub fn follow_weight(seconds: f64, half: f64) -> f64 {
    if half > 0. && half.is_finite() {
        1. - 0.5_f64.powf(seconds / half)
    } else {
        1.
    }
}
pub fn follow_axis(current: Length, target: Length, margin: Length, weight: f64) -> Length {
    let r = if margin.0.is_finite() {
        margin.0.max(0.)
    } else {
        0.
    };
    let error = target.0 - current.0;
    let outside = (error - r).max(0.) + (error + r).min(0.);
    if outside.is_finite() {
        Length(current.0 + outside * weight)
    } else {
        current
    }
}
pub fn follow_lag(p: Point3D, target: Point3D, weight: f64, lag: f64) -> Point3D {
    let v = Vector3D::new(p.x - target.x, p.y - target.y, p.z - target.z);
    let distance = v.x.hypot(v.z).hypot(v.y);
    if distance == 0. || !distance.is_finite() {
        return target;
    }
    let limit = if lag.is_finite() { lag.max(0.) } else { 0. };
    offset(target, v, (1. - weight).min(limit / distance))
}
pub fn lead(speed: Length, limit: Length, ahead: f64) -> Length {
    let cap = if limit.0.is_finite() {
        limit.0.max(0.)
    } else {
        0.
    };
    if ahead > 0. && ahead.is_finite() && speed.0.is_finite() {
        Length((speed.0 * ahead).clamp(-cap, cap))
    } else {
        Length(0.)
    }
}

/// Visit parents before descendants while retaining declaration indices.
/// Invalid parent references, names and cycles invalidate the entire pose.
pub(super) fn order(bones: &[Bone2D]) -> Vec<i64> {
    let mut names = std::collections::HashSet::new();
    let mut children = vec![Vec::new(); bones.len()];
    let mut order = Vec::with_capacity(bones.len());
    for (i, bone) in bones.iter().enumerate() {
        if bone.name.is_empty()
            || !names.insert(&bone.name)
            || !bone.angle.is_finite()
            || !bone.anchor.x.0.is_finite()
            || !bone.anchor.y.0.is_finite()
        {
            return vec![];
        }
        if bone.parent == -1 {
            order.push(i as i64);
        } else if let Ok(parent) = usize::try_from(bone.parent)
            && let Some(row) = children.get_mut(parent)
        {
            row.push(i as i64);
        } else {
            return vec![];
        }
    }
    for i in 0..bones.len() {
        let Some(&parent) = order.get(i) else {
            return vec![];
        };
        order.extend(children[parent as usize].iter().rev().copied());
    }
    order
}

pub(super) fn intervals(keys: &[BoneKey2D], order: &[i64], phase: f64) -> BoneIntervals {
    if !(0.0..=1.).contains(&phase) {
        return Default::default();
    }
    let mut rows = vec![
        BoneInterval2D {
            first: -1,
            last: -1,
            seen: -1
        };
        order.len()
    ];
    for (i, key) in keys.iter().enumerate() {
        let Some(row) = usize::try_from(key.bone).ok().and_then(|i| rows.get_mut(i)) else {
            return Default::default();
        };
        if !(0.0..=1.).contains(&key.phase)
            || !key.angle.is_finite()
            || !key.offset.x.0.is_finite()
            || !key.offset.y.0.is_finite()
            || row.seen >= 0 && keys[row.seen as usize].phase >= key.phase
        {
            return Default::default();
        }
        row.seen = i as i64;
        if key.phase <= phase {
            row.first = row.seen;
        }
        if key.phase >= phase && row.last < 0 {
            row.last = row.seen;
        }
    }
    BoneIntervals { rows }
}

#[cfg(test)]
mod sync_tests {
    use super::*;

    fn mapping(cues: &[(&str, f64, f64)]) -> ClipPhaseMap {
        let mut markers = vec![TimelineMarker {
            clip: "a".into(),
            name: "voice".into(),
            position: 0.1,
        }];
        for &(name, left, right) in cues {
            for (clip, position) in [("b", right), ("a", left)] {
                markers.push(TimelineMarker {
                    clip: clip.into(),
                    name: name.into(),
                    position,
                });
            }
        }
        phase_map(ClipSyncInput {
            source: "a".into(),
            target: "b".into(),
            source_duration: 8.,
            target_duration: 16.,
            markers,
        })
    }

    #[test]
    fn sync_keeps_contact_order_and_wraps_in_both_directions() {
        let plan = mapping(&[("right", 6., 4.), ("left", 2., 12.)]);
        assert!(plan.valid);
        assert_eq!(plan.anchors.len(), 2);
        for (input, output) in [
            (0.25, 0.75),
            (0.5, 0.),
            (0.75, 0.25),
            (1., 0.5),
            (-0.25, 0.25),
            (8.125, 0.625),
        ] {
            assert_eq!(sync_phase(plan.clone(), input), output);
        }
        let uneven = mapping(&[("lift", 0., 0.), ("land", 4., 12.)]);
        assert_eq!(sync_phase(uneven.clone(), 0.25), 0.375);
        assert_eq!(sync_phase(uneven, 0.75), 0.875);
        assert_eq!(sync_phase(mapping(&[("lift", 8., 4.)]), 0.25), 0.5);
        assert_eq!(sync_phase(mapping(&[]), -0.25), 0.75);
    }

    #[test]
    fn sync_rejects_ambiguous_and_non_finite_pairs() {
        for plan in [
            mapping(&[("left", 1., 0.), ("left", 2., 8.)]),
            mapping(&[("lift", 1., 0.), ("land", 2., 16.)]),
            mapping(&[("lift", 1., 0.), ("land", 1., 8.)]),
            mapping(&[("lift", 1., 0.), ("peak", 2., 9.), ("land", 3., 8.)]),
            mapping(&[("bad", f64::NAN, 0.)]),
        ] {
            assert!(!plan.valid);
            assert_eq!(sync_phase(plan, 0.5), 0.5);
        }
        assert_eq!(sync_phase(mapping(&[]), f64::INFINITY), 0.);
    }
}
