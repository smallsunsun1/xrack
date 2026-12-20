//! Multi-effector CCD. A pivot rotates its entire subtree, including other
//! effectors. Retain the best complete pose when several targets compete.
use super::solver::{JointFrame, swing};
use super::{Position, norm, sub, valid};
use std::collections::{BTreeMap, BTreeSet};
use xrack_ecs::{Component, Reflect};
use xrack_runtime::{Quaternion3D as Q, scene3d::Vector3D};

#[derive(Clone, Debug, Default, Reflect, Component)]
pub struct ControlRig {
    pub contacts: Vec<ContactGoal>,
    pub drivers: Vec<RotationDriver>,
    pub limits: Vec<RotationLimit>,
    pub live: bool,
    /// Live visual correction along scene up, in centimeters. The motor
    /// remains authoritative for collision, movement and replication.
    #[inspect(min = 0, max = 40)]
    pub balance_cm: u32,
}
#[derive(Clone, Default, Debug, Reflect)]
pub struct ContactGoal {
    /// Signed axis in model space for two-link limbs. Zero uses unconstrained CCD.
    #[inspect(min=-3,max=3)]
    pub pole: i32,
    pub node: u32,
    #[inspect(min = 1, max = 16)]
    pub links: u32,
    pub ground: bool,
    pub target: [f64; 3],
    #[inspect(min=-1000,max=1000)]
    pub offset_cm: i32,
    #[inspect(min = 0, max = 100)]
    pub weight: u32,
}
#[derive(Clone, Debug, Default, Reflect)]
pub struct RotationDriver {
    pub source: u32,
    pub target: u32,
    #[inspect(min = 0, max = 100)]
    pub weight: u32,
}
#[derive(Clone, Debug, Default, Reflect)]
pub struct RotationLimit {
    pub node: u32,
    #[inspect(min = 0, max = 180)]
    pub degrees: u32,
}

impl ControlRig {
    /// Each driven channel has one source. Resolve dependencies before
    /// sampling so the order in which links were authored is irrelevant.
    pub fn driver_order(&self) -> Option<Vec<&RotationDriver>> {
        let mut links = BTreeMap::new();
        for r in &self.drivers {
            if links.insert(r.target, r).is_some() || r.weight > 100 {
                return None;
            }
        }
        let mut out = Vec::new();
        while !links.is_empty() {
            let key = *links
                .iter()
                .find(|(_, d)| !links.contains_key(&d.source))?
                .0;
            out.push(links.remove(&key)?);
        }
        Some(out)
    }
}

#[derive(Clone, Copy)]
pub struct Effector {
    pub tip: usize,
    pub depth: usize,
    pub target: Position,
    pub weight: f64,
}
pub struct BodyPose {
    pub local: Vec<Q>,
    pub changed: BTreeSet<usize>,
    pub residual: f64,
}
fn rotate(q: Q, p: Position) -> Position {
    let v = q.rotate(Vector3D::new(p[0], p[1], p[2]));
    [v.x, v.y, v.z]
}
fn add(a: Position, b: Position) -> Position {
    std::array::from_fn(|i| a[i] + b[i])
}
pub fn clamp_rotation(rest: Q, current: Q, degrees: f64) -> Q {
    let delta = current.then(rest.inverse());
    let angle = 2. * delta.w().abs().clamp(0., 1.).acos().to_degrees();
    if angle <= degrees || angle < 1e-7 {
        current
    } else {
        rest.slerp(current, degrees / angle)
    }
}

/// Match a complete bipartite set by unambiguous labels. Exact pairs win,
/// then namespace, exporter prefix and side aliases may fill unused slots.
pub fn match_joint_names(source: &[(u32, String)], target: &[(u32, String)]) -> Vec<(u32, u32)> {
    fn canonical(name: &str, aliases: bool) -> String {
        let raw = name.trim().to_lowercase();
        if !aliases {
            return raw;
        }
        let leaf = raw.rsplit([':', '|']).next().unwrap_or_default();
        let mut text = leaf.replace(['_', '.', '-', ' '], "");
        for prefix in ["mixamorig", "bip001", "bip01", "jbip", "def"] {
            if let Some(s) = text.strip_prefix(prefix) {
                text = s.to_owned();
                break;
            }
        }
        let joints = [
            ("upperarm", "upperarm"),
            ("arm", "upperarm"),
            ("forearm", "lowerarm"),
            ("lowerarm", "lowerarm"),
            ("hand", "hand"),
            ("upleg", "thigh"),
            ("thigh", "thigh"),
            ("upperleg", "thigh"),
            ("leg", "calf"),
            ("lowerleg", "calf"),
            ("calf", "calf"),
            ("foot", "foot"),
            ("toe", "toe"),
            ("toebase", "toe"),
            ("shoulder", "clavicle"),
            ("clavicle", "clavicle"),
        ];
        for (side, marker) in [("left", "l"), ("right", "r")] {
            for prefix in [side, marker] {
                if let Some(stem) = text
                    .strip_prefix(prefix)
                    .or_else(|| text.strip_suffix(prefix))
                    && let Some((_, part)) = joints.iter().find(|(name, _)| *name == stem)
                {
                    return format!("{side}:{part}");
                }
            }
        }
        if text == "hips" {
            "pelvis".into()
        } else {
            text
        }
    }
    let index = |set: &[(u32, String)], aliases| {
        let mut out = BTreeMap::new();
        for (id, name) in set {
            let key = canonical(name, aliases);
            if key.is_empty() || key.starts_with('#') {
                continue;
            }
            out.entry(key)
                .and_modify(|id| *id = None)
                .or_insert(Some(*id));
        }
        out
    };
    let mut taken = BTreeSet::new();
    let mut result = BTreeMap::new();
    for aliases in [false, true] {
        let src = index(source, aliases);
        for (name, to) in index(target, aliases) {
            if let Some(to) = to
                && !result.contains_key(&to)
                && let Some(&Some(from)) = src.get(&name)
                && taken.insert(from)
            {
                result.insert(to, from);
            }
        }
    }
    target
        .iter()
        .filter_map(|(dst, _)| result.remove(dst).map(|src| (src, *dst)))
        .collect()
}
#[test]
fn joint_mapping_keeps_sides_separate_and_skips_ambiguous_aliases() {
    let src = [
        (1, "mixamorig:LeftArm".into()),
        (2, "rightArm".into()),
        (3, "Hips".into()),
        (4, "Hand.L".into()),
        (5, "leftHand".into()),
    ];
    let dst = [
        (10, "upperarm_r".into()),
        (11, "DEF-upper_arm.L".into()),
        (12, "Pelvis".into()),
        (13, "hand_l".into()),
    ];
    assert_eq!(
        match_joint_names(&src, &dst),
        vec![(2, 10), (1, 11), (3, 12)]
    );
}

/// Find the smallest translation along scene up that puts every target
/// within reach. If the intervals do not overlap, minimize the weighted
/// squared reach deficit. The skeleton stays rigid and feet keep their goals.
pub fn balance_offset(
    frames: &[JointFrame],
    parents: &[Option<usize>],
    goals: &[Effector],
    up: Position,
    limit: f64,
) -> Option<f64> {
    if !valid(up)
        || (norm(up) - 1.).abs() > 1e-5
        || !limit.is_finite()
        || limit < 0.
        || frames.len() != parents.len()
        || goals.len() > 16
    {
        return None;
    }
    let dot = |p: Position| p[0] * up[0] + p[1] * up[1] + p[2] * up[2];
    let mut intervals = vec![];
    for g in goals {
        if !(1..=16).contains(&g.depth) || !(0.0..=1.).contains(&g.weight) || !valid(g.target) {
            return None;
        }
        if g.weight == 0. {
            continue;
        }
        let mut id = g.tip;
        let mut reach = 0.;
        for _ in 0..g.depth {
            let parent = (*parents.get(id)?)?;
            if parent >= id {
                return None;
            }
            reach += norm(sub(frames[id].origin, frames[parent].origin));
            id = parent;
        }
        let d = sub(g.target, frames[id].origin);
        let y = dot(d);
        let flat = sub(d, up.map(|v| v * y));
        if !reach.is_finite() || !valid(d) {
            return None;
        }
        let h = (reach * reach - norm(flat).powi(2)).max(0.).sqrt();
        intervals.push((y - h, y + h, g.weight));
    }
    let derivative = |v: f64| {
        intervals
            .iter()
            .map(|&(min, max, w)| (v - v.clamp(min, max)) * w)
            .sum::<f64>()
    };
    if derivative(0.) == 0. {
        return Some(0.);
    }
    let (mut lo, mut hi) = (-limit, limit);
    for _ in 0..32 {
        let mid = (lo + hi) * 0.5;
        let slope = derivative(mid);
        if slope < 0. || (slope == 0. && mid < 0.) {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    Some((lo + hi) * 0.5)
}

#[test]
fn balanced_rig_limits_displacement_and_compromises_between_feet() {
    let frames = [[0., 0., 0.], [0., -1., 0.], [0., 1., 0.]].map(|origin| JointFrame {
        origin,
        rotation: Q::IDENTITY,
    });
    let a = Effector {
        target: [0., -1.2, 0.],
        depth: 1,
        weight: 1.,
        tip: 1,
    };
    let b = Effector {
        target: [0., 1.4, 0.],
        tip: 2,
        ..a
    };
    let balance = |goals: &[Effector], limit| {
        balance_offset(
            &frames,
            &[None, Some(0), Some(0)],
            goals,
            [0., 1., 0.],
            limit,
        )
    };
    assert!((balance(&[a], 0.3).unwrap() + 0.2).abs() < 1e-6);
    assert!((balance(&[a], 0.1).unwrap() + 0.1).abs() < 1e-6);
    assert!((balance(&[a, b], 1.).unwrap() - 0.1).abs() < 1e-6);
    assert_eq!(balance(&[], 1.), Some(0.));
    assert_eq!(balance(&[Effector { tip: 99, ..a }], 1.), None);
}

/// Parents precede children. Limits are cones around the supplied local
/// reference orientations, in degrees. The root position remains fixed.
pub fn solve_body(
    frames: &[JointFrame],
    parents: &[Option<usize>],
    goals: &[Effector],
    limits: &BTreeMap<usize, (Q, f64)>,
) -> Option<BodyPose> {
    solve_body_with_poles(frames, parents, goals, limits, &BTreeMap::new())
}

/// Seed a two-link chain with its analytic bend before the coupled solver
/// handles joint limits and corrections from other effectors.
pub fn solve_body_with_poles(
    frames: &[JointFrame],
    parents: &[Option<usize>],
    goals: &[Effector],
    limits: &BTreeMap<usize, (Q, f64)>,
    poles: &BTreeMap<usize, Position>,
) -> Option<BodyPose> {
    let n = frames.len();
    if !(1..=512).contains(&n)
        || parents.len() != n
        || goals.len() > 16
        || frames.iter().any(|f| !valid(f.origin))
        || parents
            .iter()
            .enumerate()
            .any(|(i, p)| p.is_some_and(|v| v >= i))
        || limits
            .iter()
            .any(|(&i, (_, v))| i >= n || !(0.0..=180.).contains(v))
    {
        return None;
    }
    let mut joints = frames.to_vec();
    let mut local = frames
        .iter()
        .enumerate()
        .map(|(i, j)| {
            parents[i].map_or(j.rotation, |p| {
                j.rotation.then(frames[p].rotation.inverse())
            })
        })
        .collect::<Vec<_>>();
    let mut active = BTreeSet::new();
    let mut chains = Vec::new();
    let mut tips = BTreeSet::new();
    for g in goals {
        if g.tip >= n
            || !(1..=16).contains(&g.depth)
            || !valid(g.target)
            || !(0.0..=1.).contains(&g.weight)
            || !tips.insert(g.tip)
        {
            return None;
        }
        let mut i = g.tip;
        let mut chain = Vec::new();
        for _ in 0..g.depth {
            let parent = parents[i]?;
            if norm(sub(frames[i].origin, frames[parent].origin)) < 1e-7 {
                return None;
            }
            if g.weight > 0. {
                active.insert(parent);
                chain.push(parent);
            }
            i = parent;
        }
        chains.push(chain);
    }
    active.extend(limits.keys().copied());
    let mut descendants = BTreeMap::new();
    for &pivot in &active {
        let mut mask = vec![false; n];
        mask[pivot] = true;
        let mut ids = Vec::new();
        for i in pivot + 1..n {
            if parents[i].is_some_and(|j| mask[j]) {
                mask[i] = true;
                ids.push(i);
            }
        }
        descendants.insert(pivot, ids);
    }
    let turn = |joints: &mut [JointFrame], local: &mut [Q], i: usize, q: Q| {
        let old = joints[i];
        let mut q = q;
        if let Some(&(rest, degrees)) = limits.get(&i) {
            q = clamp_rotation(rest, q, degrees);
        }
        local[i] = q;
        let rot = parents[i].map_or(q, |p| q.then(joints[p].rotation));
        let delta = old.rotation.inverse().then(rot);
        joints[i].rotation = rot;
        for &child in &descendants[&i] {
            let f = &mut joints[child];
            f.origin = add(old.origin, rotate(delta, sub(f.origin, old.origin)));
            f.rotation = f.rotation.then(delta);
        }
    };
    for &i in limits.keys() {
        let q = local[i];
        turn(&mut joints, &mut local, i, q);
    }
    if poles.keys().any(|tip| !tips.contains(tip)) {
        return None;
    }
    for (g, chain) in goals.iter().zip(&chains) {
        let Some(&direction) = poles.get(&g.tip) else {
            continue;
        };
        if g.depth != 2 || !valid(direction) || norm(direction) < 1e-8 {
            return None;
        }
        if g.weight == 0. {
            continue;
        }
        let (mid, base) = (chain[0], chain[1]);
        let origin = joints[base].origin;
        let lengths = [
            norm(sub(joints[mid].origin, origin)),
            norm(sub(joints[g.tip].origin, joints[mid].origin)),
        ];
        let [_, elbow, end] = super::two_bone(origin, g.target, add(origin, direction), lengths)?;
        for (i, child, goal) in [(base, mid, elbow), (mid, g.tip, end)] {
            let pivot = joints[i];
            let delta = swing(
                sub(joints[child].origin, pivot.origin),
                sub(goal, pivot.origin),
            )?;
            let rotation = pivot.rotation.then(Q::IDENTITY.slerp(delta, g.weight));
            let q = parents[i].map_or(rotation, |p| rotation.then(joints[p].rotation.inverse()));
            turn(&mut joints, &mut local, i, q);
        }
    }
    let error = |j: &[JointFrame]| {
        goals
            .iter()
            .map(|g| norm(sub(j[g.tip].origin, g.target)).powi(2) * g.weight)
            .sum::<f64>()
    };
    let mut best = error(&joints);
    let mut solved = local.clone();
    for pass in 0..24 {
        if best < 1e-10 {
            break;
        }
        for k in 0..goals.len() {
            let index = if pass % 2 == 0 {
                k
            } else {
                goals.len() - 1 - k
            };
            let g = goals[index];
            for &i in &chains[index] {
                let p = joints[i];
                let Some(delta) =
                    swing(sub(joints[g.tip].origin, p.origin), sub(g.target, p.origin))
                else {
                    continue;
                };
                let step = Q::IDENTITY.slerp(delta, 0.8 * g.weight);
                let next = p.rotation.then(step);
                let q = parents[i].map_or(next, |k| next.then(joints[k].rotation.inverse()));
                turn(&mut joints, &mut local, i, q);
            }
        }
        let e = error(&joints);
        if e < best {
            solved.copy_from_slice(&local);
            best = e;
        }
    }
    Some(BodyPose {
        local: solved,
        changed: active,
        residual: best.sqrt(),
    })
}

#[test]
fn branching_constraints_keep_a_pinned_root_and_respect_limits() {
    let positions = [
        [0., 0., 0.],
        [-1., 0., 0.],
        [-2., 0., 0.],
        [1., 0., 0.],
        [2., 0., 0.],
    ];
    let joints = positions.map(|origin| JointFrame {
        origin,
        rotation: Q::IDENTITY,
    });
    let parents = [None, Some(0), Some(1), Some(0), Some(3)];
    let goals = [
        Effector {
            tip: 2,
            depth: 2,
            target: [-1., -1., 0.],
            weight: 1.,
        },
        Effector {
            tip: 4,
            depth: 2,
            target: [1., -1., 0.],
            weight: 1.,
        },
    ];
    let result = solve_body(&joints, &parents, &goals, &BTreeMap::new()).unwrap();
    assert!(result.residual < 0.001, "{}", result.residual);
    let limits = [(0, (Q::IDENTITY, 0.)), (1, (Q::IDENTITY, 10.))].into();
    let result = solve_body(&joints, &parents, &goals, &limits).unwrap();
    assert!(result.residual > 0.8);
    assert!(2. * result.local[1].w().abs().acos().to_degrees() <= 10.0001);
    assert!(solve_body(&joints, &parents, &[goals[0], goals[0]], &limits).is_none());
    let mut rig = ControlRig::default();
    for (source, target) in [(2, 3), (1, 2)] {
        rig.drivers.push(RotationDriver {
            source,
            target,
            weight: 100,
        });
    }
    assert_eq!(rig.driver_order().unwrap()[0].source, 1);
    rig.drivers.push(RotationDriver {
        source: 3,
        target: 1,
        weight: 100,
    });
    assert!(rig.driver_order().is_none());
}

#[test]
fn pole_selects_the_elbow_side_on_a_straight_chain() {
    let frames = [0., 1., 2.].map(|x| JointFrame {
        origin: [x, 0., 0.],
        rotation: Q::IDENTITY,
    });
    let goals = [Effector {
        tip: 2,
        depth: 2,
        target: [1., 0., 0.],
        weight: 1.,
    }];
    for sign in [-1., 1.] {
        let solution = solve_body_with_poles(
            &frames,
            &[None, Some(0), Some(1)],
            &goals,
            &BTreeMap::new(),
            &BTreeMap::from([(2, [0., sign, 0.])]),
        )
        .unwrap();
        let elbow = rotate(solution.local[0], [1., 0., 0.]);
        assert!(elbow[1] * sign > 0.85);
        assert!(solution.residual < 1e-6);
    }
}
