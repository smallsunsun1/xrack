//! Deterministic incremental Delaunay triangulation. Coordinates are integer
//! percentages, so both the orientation and incircle predicates are exact.
use super::{BlendPoint, SpaceSample};
use std::collections::{BTreeMap, BTreeSet};

type P = [i64; 2];
fn orient([x, y]: P, b: P, c: P) -> i64 {
    (b[0] - x) * (c[1] - y) - (b[1] - y) * (c[0] - x)
}
fn inside(a: P, b: P, c: P, p: P) -> bool {
    let [a, b, c] = [a, b, c].map(|q| [q[0] - p[0], q[1] - p[1]]);
    let len = |[x, y]: P| i128::from(x * x + y * y);
    let cross = |u, v| i128::from(orient([0; 2], u, v));
    len(a) * cross(b, c) + len(b) * cross(c, a) + len(c) * cross(a, b) >= 0
}

#[derive(Clone, Debug)]
pub struct Triangulation {
    coords: Vec<P>,
    triangles: Vec<[usize; 3]>,
    hull: Vec<[usize; 2]>,
}

impl Triangulation {
    pub fn build(points: &[BlendPoint]) -> Result<Self, &'static str> {
        let n = points.len();
        if n == 0 || n > xrack_ecs::MAX_LIST_ITEMS {
            return Err("Invalid sample count");
        }
        let mut coords = Vec::new();
        let mut seen = BTreeSet::new();
        for p in points {
            let xy = p.position();
            if p.clip.is_empty() || xy.iter().any(|v| v.abs() > 100) {
                return Err("Missing sample clip or invalid coordinates");
            }
            if !seen.insert(xy) {
                return Err("Sample already exists here");
            }
            coords.push(xy);
        }
        let mut order = (0..n).collect::<Vec<_>>();
        order.sort_by_key(|&i| coords[i]);
        // Large enough for every circumcircle on the bounded integer grid.
        coords.extend([
            [-100_000_000, -100_000_000],
            [100_000_000, -100_000_000],
            [0, 100_000_000],
        ]);
        let mut triangles = vec![[n, n + 1, n + 2]];
        for &i in &order {
            let mut edges = BTreeMap::new();
            triangles.retain(|&[a, b, c]| {
                if !inside(coords[a], coords[b], coords[c], coords[i]) {
                    return true;
                }
                for [s, t] in [[a, b], [b, c], [c, a]] {
                    *edges.entry([s.min(t), s.max(t)]).or_insert(0) += 1;
                }
                false
            });
            for ([a, b], count) in edges {
                if count != 1 {
                    continue;
                }
                let sign = orient(coords[a], coords[b], coords[i]);
                if sign != 0 {
                    triangles.push(if sign > 0 { [a, b, i] } else { [b, a, i] });
                }
            }
        }
        coords.truncate(n);
        triangles.retain(|t| t.iter().all(|&i| i < n));
        let mut border = BTreeSet::new();
        for &[a, b, c] in &triangles {
            for [s, t] in [[a, b], [b, c], [c, a]] {
                let e = [s.min(t), s.max(t)];
                if !border.insert(e) {
                    border.remove(&e);
                }
            }
        }
        let hull = if triangles.is_empty() {
            order.windows(2).map(|w| [w[0], w[1]]).collect()
        } else {
            border.into_iter().collect()
        };
        Ok(Self {
            coords,
            triangles,
            hull,
        })
    }
    pub fn matches(&self, points: &[BlendPoint]) -> bool {
        self.coords
            .iter()
            .copied()
            .eq(points.iter().map(BlendPoint::position))
    }
    pub fn triangles(&self) -> &[[usize; 3]] {
        &self.triangles
    }
    pub fn boundary(&self) -> &[[usize; 2]] {
        &self.hull
    }

    /// Outside the hull use the closest edge, including a line of samples.
    pub fn sample<'a>(&self, points: &'a [BlendPoint], xy: [f64; 2]) -> Option<SpaceSample<'a>> {
        if !self.matches(points) || !xy.iter().all(|v| v.is_finite()) {
            return None;
        }
        let [x, y] = xy.map(|v| v.clamp(-1., 1.) * 100.);
        let at = |i: usize| self.coords[i].map(|n| n as f64);
        let result = |ids: [usize; 3], weights: [f64; 3], position: [f64; 2]| {
            Some(SpaceSample {
                clips: ids.map(|i| points[i].clip.as_str()),
                weights,
                position: position.map(|v| v / 100.),
            })
        };
        for &tri in &self.triangles {
            let [[ax, ay], [bx, by], [cx, cy]] = tri.map(at);
            let det = (bx - ax) * (cy - ay) - (by - ay) * (cx - ax);
            let b = ((x - ax) * (cy - ay) - (y - ay) * (cx - ax)) / det;
            let c = ((bx - ax) * (y - ay) - (by - ay) * (x - ax)) / det;
            let a = 1. - b - c;
            if a >= -1e-10 && b >= -1e-10 && c >= -1e-10 {
                let w = [a, b, c].map(|v| v.max(0.));
                let sum = w.iter().sum::<f64>();
                return result(tri, w.map(|v| v / sum), [x, y]);
            }
        }
        let mut best = f64::INFINITY;
        let mut found = result([0; 3], [1., 0., 0.], at(0));
        for &[a, b] in &self.hull {
            let [ax, ay] = at(a);
            let [bx, by] = at(b);
            let (dx, dy) = (bx - ax, by - ay);
            let t = (((x - ax) * dx + (y - ay) * dy) / (dx * dx + dy * dy)).clamp(0., 1.);
            let (u, v) = (ax + t * dx, ay + t * dy);
            let dist = (x - u).powi(2) + (y - v).powi(2);
            if dist < best {
                best = dist;
                found = result([a, b, b], [1. - t, t, 0.], [u, v]);
            }
        }
        found
    }
}

#[test]
fn arbitrary_samples_interpolate_and_project_without_seams() {
    let mut p = vec![];
    for (x, y) in [
        (-100, -100),
        (100, -100),
        (100, 100),
        (-100, 100),
        (23, -5),
        (0, 30),
        (0, -100),
    ] {
        p.push(BlendPoint {
            clip: p.len().to_string(),
            x,
            y,
        });
    }
    let grid = Triangulation::build(&p).unwrap();
    assert_eq!(grid.triangles.len(), 7);
    for x in -20..=20 {
        for y in -20..=20 {
            let input = [x as f64 / 20., y as f64 / 20.];
            let s = grid.sample(&p, input).unwrap();
            assert!((s.weights.iter().sum::<f64>() - 1.).abs() < 1e-9);
            for (axis, target) in input.into_iter().enumerate() {
                let v = s
                    .clips
                    .into_iter()
                    .zip(s.weights)
                    .map(|(c, w)| p[c.parse::<usize>().unwrap()].position()[axis] as f64 * w / 100.)
                    .sum::<f64>();
                assert!((v - target).abs() < 1e-9);
            }
        }
    }
    p.truncate(2);
    assert!(grid.sample(&p, [0.; 2]).is_none());
    let edge = Triangulation::build(&p)
        .unwrap()
        .sample(&p, [0.2, 0.7])
        .unwrap();
    assert_eq!(edge.position, [0.2, -1.]);
    p.push(p[0].clone());
    assert!(Triangulation::build(&p).is_err());
}
