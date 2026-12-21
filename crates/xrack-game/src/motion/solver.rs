use super::*;
use xrack_runtime::Quaternion3D;

/// Exact weighted nearest-neighbor search. A median split stores one
/// sample at each branch. Equal costs resolve in source order.
pub struct PoseDatabase<const N: usize> {
    rows: Vec<MotionSample<N>>,
    order: Vec<usize>,
}
impl<const N: usize> PoseDatabase<N> {
    pub fn build(rows: Vec<MotionSample<N>>) -> Result<Self, &'static str> {
        if N == 0
            || rows.is_empty()
            || rows.iter().any(|r| {
                r.play.clip.is_empty()
                    || !r.play.time.is_finite()
                    || r.play.time < 0.
                    || !r.features.iter().all(|x| x.is_finite())
            })
        {
            return Err("invalid pose database");
        }
        fn split<const N: usize>(rows: &[MotionSample<N>], indices: &mut [usize], axis: usize) {
            if indices.len() <= 1 {
                return;
            }
            let (a, _, b) = indices.select_nth_unstable_by(indices.len() / 2, |&x, &y| {
                rows[x].features[axis]
                    .total_cmp(&rows[y].features[axis])
                    .then(x.cmp(&y))
            });
            split(rows, a, (axis + 1) % N);
            split(rows, b, (axis + 1) % N);
        }
        let mut order: Vec<_> = (0..rows.len()).collect();
        split(&rows, &mut order, 0);
        Ok(Self { rows, order })
    }
    pub fn find(
        &self,
        desired: [f64; N],
        weights: [f64; N],
        planted: u8,
        continuing: &str,
        switch_cost: f64,
    ) -> Option<(&MeshPlayback, usize)> {
        if !desired.into_iter().all(f64::is_finite)
            || !weights.into_iter().all(|x| x.is_finite() && x >= 0.)
            || !switch_cost.is_finite()
            || switch_cost < 0.
        {
            return None;
        }
        let mut best = (f64::INFINITY, usize::MAX);
        let mut visited = 0;
        let mut pending = vec![(self.order.as_slice(), 0, 0f64)];
        while let Some((part, axis, bound)) = pending.pop() {
            if part.is_empty() || bound > best.0 {
                continue;
            }
            visited += 1;
            let mid = part.len() / 2;
            let idx = part[mid];
            let row = &self.rows[idx];
            let dx = row.features[axis] - desired[axis];
            let split = if weights[axis] == 0. {
                0.
            } else {
                weights[axis] * dx.powi(2)
            };
            if row.contacts & planted == planted {
                let cost = (0..N)
                    .filter(|&i| weights[i] > 0.)
                    .map(|i| weights[i] * (row.features[i] - desired[i]).powi(2))
                    .sum::<f64>()
                    + if continuing.is_empty() || continuing == row.play.clip {
                        0.
                    } else {
                        switch_cost
                    };
                if cost.is_finite() && (cost, idx) < best {
                    best = (cost, idx)
                }
            }
            let (a, b) = (&part[..mid], &part[mid + 1..]);
            let (near, far) = if dx >= 0. { (a, b) } else { (b, a) };
            let axis = (axis + 1) % N;
            pending.push((far, axis, bound.max(split)));
            pending.push((near, axis, bound));
        }
        self.rows.get(best.1).map(|r| (&r.play, visited))
    }
}
fn add(a: Position, b: Position) -> Position {
    std::array::from_fn(|i| a[i] + b[i])
}
fn mul(a: Position, s: f64) -> Position {
    a.map(|x| x * s)
}
fn unit(a: Position) -> Option<Position> {
    let len = norm(a);
    (len > 1e-9 && len.is_finite()).then(|| mul(a, 1. / len))
}
fn dot(a: Position, b: Position) -> f64 {
    (0..3).map(|i| a[i] * b[i]).sum()
}

/// A fixed-length analytic arm/leg solver. The pole selects elbow/knee bend.
/// Both over-extension and excessive folding clamp to the reachable annulus.
pub fn two_bone(
    root: Position,
    target: Position,
    pole: Position,
    lengths: [f64; 2],
) -> Option<[Position; 3]> {
    if ![root, target, pole].into_iter().all(valid)
        || !lengths.iter().all(|&l| (1e-6..=1e6).contains(&l))
    {
        return None;
    }
    let d = sub(target, root);
    let x = unit(d).unwrap_or([1., 0., 0.]);
    let plane = |p| unit(sub(p, mul(x, dot(x, p))));
    let y = plane(sub(pole, root))
        .or_else(|| plane([0., 1., 0.]))
        .or_else(|| plane([0., 0., 1.]))?;
    let [a, b] = lengths;
    let span = norm(d).clamp((a - b).abs(), a + b);
    let reach = if span == 0. {
        0.
    } else {
        ((a - b) * (a + b) + span * span) / (2. * span)
    };
    let bend = (a * a - reach * reach).max(0.).sqrt();
    Some([
        root,
        add(root, add(mul(x, reach), mul(y, bend))),
        add(root, mul(x, span)),
    ])
}

/// FABRIK with a pinned root. Invalid rest lengths leave the caller's pose intact.
pub fn reach(
    points: &mut [Position],
    target: Position,
    iterations: usize,
    tolerance: f64,
) -> Option<f64> {
    if !(2..=256).contains(&points.len())
        || !(1..=64).contains(&iterations)
        || !valid(target)
        || !tolerance.is_finite()
        || tolerance < 0.
        || !points.iter().copied().all(valid)
    {
        return None;
    }
    let root = points[0];
    let lengths = points
        .windows(2)
        .map(|p| norm(sub(p[1], p[0])))
        .collect::<Vec<_>>();
    if lengths.iter().any(|l| *l <= 1e-9) {
        return None;
    }
    let mut result = points.to_vec();
    let n = points.len() - 1;
    let toward = |from, point, index| -> Option<Position> {
        let delta =
            unit(sub(point, from)).or_else(|| unit(sub(points[index + 1], points[index])))?;
        Some(add(from, mul(delta, lengths[index])))
    };
    let far = norm(sub(target, root)) >= lengths.iter().sum::<f64>();
    for _ in 0..iterations {
        if !far {
            result[n] = target;
            for i in (0..n).rev() {
                result[i] = toward(result[i + 1], result[i], i)?;
            }
        }
        result[0] = root;
        for i in 0..n {
            result[i + 1] = toward(result[i], if far { target } else { result[i + 1] }, i)?;
        }
        if far || norm(sub(target, result[n])) <= tolerance {
            break;
        }
    }
    if !result.iter().copied().all(valid) {
        return None;
    }
    points.copy_from_slice(&result);
    Some(norm(sub(target, result[n])))
}

pub struct JointMap {
    pub node: String,
    pub source_rest: Quaternion3D,
    pub destination_rest: Quaternion3D,
    pub basis: Quaternion3D,
}
impl JointMap {
    /// Transfer a local rotation while keeping the destination's bind pose.
    pub fn rotation(&self, pose: Quaternion3D) -> Quaternion3D {
        let delta = self.source_rest.inverse().then(pose);
        let local = self.basis.inverse().then(delta).then(self.basis);
        self.destination_rest.then(local)
    }
    /// Map the animated rotation delta between local bone frames.
    pub fn retarget(&self, pose: Quaternion3D, weight: f64) -> Option<MeshAnimationNodeOverride> {
        if !(0.0..=1.).contains(&weight) || self.node.is_empty() {
            return None;
        }
        MeshAnimationNodeOverride::new(&self.node, None, Some(self.rotation(pose)), None, weight)
    }
}
impl Fabric {
    pub fn collide_sphere(&mut self, center: Position, radius: f64) -> Option<usize> {
        self.collide_capsule(center, center, radius)
    }
    /// A collapsed segment behaves as a sphere. Project along a stable
    /// perpendicular when a simulated point lies exactly on the centerline.
    pub fn collide_capsule(
        &mut self,
        start: Position,
        end: Position,
        radius: f64,
    ) -> Option<usize> {
        if !valid(start) || !valid(end) || !radius.is_finite() || radius <= 0. {
            return None;
        }
        let segment = sub(end, start);
        let square = dot(segment, segment);
        if !square.is_finite() {
            return None;
        }
        let fallback = if square < 1e-18 {
            [0., 1., 0.]
        } else {
            let [x, y, z] = segment;
            unit(if x.abs() > z.abs() {
                [-y, x, 0.]
            } else {
                [0., -z, y]
            })?
        };
        let mut hits = 0;
        for (i, p) in self.points.iter_mut().enumerate() {
            let t = if square < 1e-18 {
                0.
            } else {
                (dot(sub(*p, start), segment) / square).clamp(0., 1.)
            };
            let center = add(start, mul(segment, t));
            let delta = sub(*p, center);
            if self.weights[i] == 0. || norm(delta) >= radius {
                continue;
            }
            let n = unit(delta).unwrap_or(fallback);
            let velocity = sub(*p, self.previous[i]);
            *p = add(center, mul(n, radius));
            // Remove inward normal speed without injecting projection energy.
            self.previous[i] = sub(*p, sub(velocity, mul(n, dot(n, velocity).min(0.))));
            hits += 1;
        }
        Some(hits)
    }
}
/// A joint in the same coordinate frame as the IK target.
#[derive(Clone, Copy)]
pub struct JointFrame {
    pub origin: Position,
    pub rotation: Quaternion3D,
}

pub(super) fn swing(from: Position, to: Position) -> Option<Quaternion3D> {
    let cross =
        |[x, y, z]: Position, [a, b, c]: Position| [y * c - z * b, z * a - x * c, x * b - y * a];
    let a = unit(from)?;
    let b = unit(to)?;
    let [x, y, z] = cross(a, b);
    let w = 1. + dot(a, b).clamp(-1., 1.);
    if w < 1e-12 {
        let [x, y, z] = unit(cross(a, [1., 0., 0.])).or_else(|| unit(cross(a, [0., 1., 0.])))?;
        return Some(Quaternion3D::new(x, y, z, 0.));
    }
    Some(Quaternion3D::new(x, y, z, w))
}

/// Aim a chain with uniform positive scale. Returns local rotations for
/// every joint except the end effector and the remaining distance to target.
/// A two-segment chain uses the pole. Longer chains use their initial bend.
pub fn solve_chain(
    chain: &[JointFrame],
    parent: Quaternion3D,
    target: Position,
    pole: Position,
) -> Option<(Vec<Quaternion3D>, f64)> {
    if !(3..=256).contains(&chain.len()) || !valid(pole) {
        return None;
    }
    let mut solved = chain.iter().map(|f| f.origin).collect::<Vec<_>>();
    let error = if let [a, b, c] = chain {
        let points = two_bone(
            a.origin,
            target,
            pole,
            [norm(sub(b.origin, a.origin)), norm(sub(c.origin, b.origin))],
        )?;
        solved.copy_from_slice(&points);
        norm(sub(points[2], target))
    } else {
        reach(&mut solved, target, 32, 1e-6)?
    };
    let mut local = Vec::with_capacity(chain.len() - 1);
    let mut parent = parent;
    for (old, new) in chain.windows(2).zip(solved.windows(2)) {
        let delta = swing(sub(old[1].origin, old[0].origin), sub(new[1], new[0]))?;
        let world = old[0].rotation.then(delta);
        local.push(world.then(parent.inverse()));
        parent = world;
    }
    Some((local, error))
}

#[test]
fn solved_local_rotations_reconstruct_targets_in_a_rotated_parent() {
    let q = Quaternion3D::from_axis_angle(Vector3D::new(0., 0., 1.), 90.);
    let points =
        [[0., 0., 0.], [0., 1., 0.], [0., 2., 0.], [0., 3., 0.]].map(|origin| JointFrame {
            origin,
            rotation: q,
        });
    for (count, target) in [(3, [1., 1., 0.]), (4, [1.5, 1.5, 0.]), (3, [0., -4., 0.])] {
        let (rotations, error) = solve_chain(&points[..count], q, target, [0., 0., 1.]).unwrap();
        let mut parent = q;
        let mut tip = [0.; 3];
        for local in rotations {
            parent = local.then(parent);
            let d = parent.rotate(Vector3D::new(1., 0., 0.));
            tip = add(tip, [d.x, d.y, d.z]);
        }
        assert!((norm(sub(tip, target)) - error).abs() < 1e-6);
        assert!(error < 1e-4 || target[1] < 0.);
    }
    assert!(solve_chain(&[points[0]; 3], q, [1., 0., 0.], [0., 1., 0.]).is_none());
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn nearest_matches_brute_force_with_contact_and_transition_cost() {
        let samples = (0..2048)
            .map(|i| MotionSample {
                play: MeshPlayback {
                    clip: format!("clip{}", i % 3),
                    time: i as f64,
                    looping: true,
                },
                features: [i as f64, (i % 7) as f64],
                contacts: (i % 4) as u8,
            })
            .collect::<Vec<_>>();
        let index = PoseDatabase::build(samples.clone()).unwrap();
        for goal in [[0., 1.], [14.5, 4.], [800., 9.], [4000., -1.]] {
            let ans = index.find(goal, [2., 1.], 1, "clip1", 2.).unwrap();
            assert_eq!(
                ans.0.time,
                closest(&samples, goal, [2., 1.], 1, "clip1", 2.)
                    .unwrap()
                    .time
            );
            assert!(ans.1 < samples.len());
        }
    }
    #[test]
    fn limbs_preserve_lengths() {
        for target in [[0., 0., 0.], [1., -2., 0.], [16., 1., 2.]] {
            let pose = two_bone([0.; 3], target, [0., 0., 1.], [2., 1.]).unwrap();
            assert!((norm(pose[1]) - 2.).abs() < 1e-6);
            assert!((norm(sub(pose[2], pose[1])) - 1.).abs() < 1e-6);
        }
        let mut pose = [[0.; 3], [1., 0., 0.], [1., 1., 0.], [2., 1., 0.]];
        assert!(reach(&mut pose, [0., 2., 0.], 40, 0.0001).unwrap() < 0.001);
        assert_eq!(pose[0], [0.; 3]);
    }
}
