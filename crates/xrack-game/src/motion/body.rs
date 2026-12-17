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
}
#[derive(Clone, Default, Debug, Reflect)]
pub struct ContactGoal {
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

/// Parents precede children. Limits are cones around the supplied local
/// reference orientations, in degrees. The root position remains fixed.
pub fn solve_body(
    frames: &[JointFrame],
    parents: &[Option<usize>],
    goals: &[Effector],
    limits: &BTreeMap<usize, (Q, f64)>,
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
