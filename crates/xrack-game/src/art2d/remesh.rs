//! Preserve edited weights and shape deltas when changing the triangles of
//! one bind pose. New pixels outside the old silhouette keep automatic weights.
use super::*;

#[derive(Clone, Copy)]
struct Sample {
    indices: [usize; 3],
    bary: [f32; 3],
}
impl Sample {
    fn influences(self, source: &Skin) -> Influences {
        let mut sums = BTreeMap::new();
        for (i, gain) in self.indices.into_iter().zip(self.bary) {
            let vertex = source.weights[i];
            for (joint, w) in vertex.joints.into_iter().zip(vertex.weight) {
                if w > 0. && gain > 0. {
                    *sums.entry(joint).or_insert(0.) += w * gain;
                }
            }
        }
        let mut ranked = sums.into_iter().collect::<Vec<_>>();
        ranked.sort_by(|a, b| b.1.total_cmp(&a.1).then(a.0.cmp(&b.0)));
        let total: f32 = ranked.iter().take(4).map(|p| p.1).sum();
        let mut out = Influences::default();
        for (i, (joint, weight)) in ranked.into_iter().take(4).enumerate() {
            out.joints[i] = joint;
            out.weight[i] = weight / total;
        }
        out
    }
    fn displacement(self, values: &[Point]) -> Point {
        self.indices
            .into_iter()
            .zip(self.bary)
            .fold([0.; 2], |sum, (i, t)| add(sum, mul(values[i], t)))
    }
}

fn bounds(vertices: &[Point]) -> [Point; 2] {
    let mut lo = vertices[0];
    let mut hi = lo;
    for v in vertices.iter().skip(1) {
        for i in 0..2 {
            lo[i] = lo[i].min(v[i]);
            hi[i] = hi[i].max(v[i]);
        }
    }
    [lo, hi]
}

fn project(source: &Mesh, target: &[Point]) -> Vec<Option<Sample>> {
    let [lo, hi] = bounds(target);
    let side = ((target.len() as f32).sqrt() as usize).clamp(1, 256);
    let bin = |p: Point| -> [usize; 2] {
        std::array::from_fn(|i| {
            let t = (p[i] - lo[i]) / (hi[i] - lo[i]).max(1e-6);
            ((t * side as f32) as usize).min(side - 1)
        })
    };
    let mut rows = vec![BTreeMap::<usize, Vec<usize>>::new(); side];
    for (i, &v) in target.iter().enumerate() {
        let [x, y] = bin(v);
        rows[y].entry(x).or_default().push(i);
    }
    let mut result = vec![None; target.len()];
    let mut remaining = target.len();
    // Match the picker on overlapping triangles. Consume each destination
    // at most once so the weights and morphs share the same surface.
    for &face in source.indices.as_chunks::<3>().0.iter().rev() {
        if remaining == 0 {
            break;
        }
        let indices = face.map(|i| i as usize);
        let vertices = indices.map(|i| source.points[i]);
        let [a, b, c] = vertices;
        let transform = Transform {
            x: sub(b, a),
            y: sub(c, a),
            offset: a,
        };
        let Some(inverse) = transform.inverse() else {
            continue;
        };
        let [[x0, y0], [x1, y1]] = bounds(&vertices).map(bin);
        for row in &mut rows[y0..=y1] {
            for ids in row.range_mut(x0..=x1).map(|(_, v)| v) {
                ids.retain(|&i| {
                    let [x, y] = inverse.vector(sub(target[i], a));
                    if x < -1e-5 || y < -1e-5 || x + y > 1.00001 {
                        return true;
                    }
                    let mut bary = [1. - x - y, x, y].map(|v| v.max(0.));
                    let sum = bary.iter().sum::<f32>();
                    for v in &mut bary {
                        *v /= sum;
                    }
                    result[i] = Some(Sample { indices, bary });
                    remaining -= 1;
                    false
                });
            }
        }
    }
    result
}

impl Skin {
    /// Both meshes must use the same local pixel basis. The hierarchy and
    /// motion bank survive even when the new silhouette has holes.
    pub fn remesh(&self, mesh: Mesh, softness: f32) -> Result<Self> {
        self.validate()?;
        let mut result = Self::bind(mesh, self.joints.clone(), softness)?;
        let samples = project(&self.mesh, &result.mesh.points);
        for (weights, sample) in result.weights.iter_mut().zip(&samples) {
            if let Some(s) = sample {
                *weights = s.influences(self);
            }
        }
        result.shapes = self
            .shapes
            .iter()
            .map(|shape| Morph {
                name: shape.name.clone(),
                delta: samples
                    .iter()
                    .map(|s| s.map_or([0.; 2], |v| v.displacement(&shape.delta)))
                    .collect(),
            })
            .collect();
        result.motion = self.motion.clone();
        result.validate()?;
        Ok(result)
    }
}
