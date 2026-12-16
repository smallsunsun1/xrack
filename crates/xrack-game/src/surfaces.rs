//! CPU reference solvers for dynamic surface patches and indirect lighting.
//! Local probes contain linear RGB energy. Callers choose refresh cadence.
use crate::terrain::{Surface, Terrain, surface_mesh};
use std::io;
use xrack_runtime::{MeshAsset3D, scene3d::MeshVertex};
fn error() -> io::Error {
    io::Error::new(io::ErrorKind::InvalidInput, "invalid grid parameters")
}
pub struct WavePatch {
    size: [usize; 2],
    spacing: f32,
    level: Vec<f32>,
    velocity: Vec<f32>,
    solid: Vec<bool>,
}
impl WavePatch {
    pub fn new([w, h]: [usize; 2], spacing: f32) -> io::Result<Self> {
        let n = w.checked_mul(h).ok_or_else(error)?;
        if w < 3 || h < 3 || n > 131072 || !(0.001..=1000.).contains(&spacing) {
            return Err(error());
        }
        Ok(Self {
            size: [w, h],
            spacing,
            level: vec![0.; n],
            velocity: vec![0.; n],
            solid: vec![false; n],
        })
    }
    fn index(&self, [x, z]: [usize; 2]) -> Option<usize> {
        (x < self.size[0] && z < self.size[1]).then(|| x + z * self.size[0])
    }
    pub fn block(&mut self, p: [usize; 2], solid: bool) -> bool {
        let Some(i) = self.index(p) else { return false };
        self.solid[i] = solid;
        self.velocity[i] = 0.;
        self.level[i] = 0.;
        true
    }
    pub fn disturb(&mut self, p: [usize; 2], speed: f32) -> bool {
        let Some(i) = self.index(p) else { return false };
        if self.solid[i] || !speed.is_finite() {
            return false;
        }
        self.velocity[i] = (self.velocity[i] + speed).clamp(-100., 100.);
        true
    }
    pub fn height(&self, p: [usize; 2]) -> Option<f32> {
        self.index(p).map(|i| self.level[i])
    }
    /// Reflective shores. Reject a step outside the finite difference stability bound.
    pub fn advance(&mut self, dt: f32, wave_speed: f32, drag: f32) -> bool {
        if !(dt > 0.
            && dt <= 1.
            && wave_speed >= 0.
            && wave_speed * dt / self.spacing <= 0.7
            && drag.is_finite()
            && drag >= 0.)
        {
            return false;
        }
        let [w, h] = self.size;
        let damping = (-drag * dt).exp();
        let k = (wave_speed / self.spacing).powi(2) * dt;
        if !k.is_finite() {
            return false;
        }
        for z in 0..h {
            for x in 0..w {
                let i = z * w + x;
                if self.solid[i] {
                    continue;
                }
                let deltas = [
                    i - usize::from(x > 0),
                    i + usize::from(x + 1 < w),
                    i - w * usize::from(z > 0),
                    i + w * usize::from(z + 1 < h),
                ];
                let lap = deltas
                    .iter()
                    .filter(|&&j| !self.solid[j])
                    .map(|&j| self.level[j] - self.level[i])
                    .sum::<f32>();
                self.velocity[i] = (self.velocity[i] + k * lap) * damping;
            }
        }
        for (d, v) in self.level.iter_mut().zip(&self.velocity) {
            *d += v * dt;
        }
        true
    }
    /// A camera-local mesh suitable for direct Model3D mesh-asset binding.
    pub fn mesh(&self, mut paint: impl FnMut([f32; 3]) -> [f32; 3]) -> io::Result<MeshAsset3D> {
        let [w, h] = self.size;
        let vertex = |x: usize, z: usize| {
            let y = |i, j| self.level[j * w + i];
            let dx = y(x.saturating_sub(1), z) - y((x + 1).min(w - 1), z);
            let dz = y(x, z.saturating_sub(1)) - y(x, (z + 1).min(h - 1));
            let dy = self.spacing * 2.;
            let length = dx.hypot(dy).hypot(dz);
            MeshVertex {
                position: [x as f32 * self.spacing, y(x, z), z as f32 * self.spacing],
                normal: [dx / length, dy / length, dz / length],
                uv: [x as f32 / (w - 1) as f32, z as f32 / (h - 1) as f32],
                uv1: [0.; 2],
                color: [1.; 4],
            }
        };
        let mut vertices = Vec::with_capacity((w - 1) * (h - 1) * 6);
        for z in 0..h - 1 {
            for x in 0..w - 1 {
                if self.solid[x + z * w] {
                    continue;
                }
                let corners = [
                    vertex(x, z),
                    vertex(x + 1, z),
                    vertex(x, z + 1),
                    vertex(x + 1, z + 1),
                ]
                .map(|mut v| {
                    let [r, g, b] = paint(v.position).map(|channel| channel.clamp(0., 1.));
                    v.color = [r, g, b, 1.];
                    v
                });
                vertices.extend([0, 2, 1, 1, 2, 3].map(|i| corners[i]));
            }
        }
        if vertices.is_empty() {
            return Err(error());
        }
        surface_mesh(vertices, None)
    }
}

/// Diffuse radiance on a uniform 3D lattice. Opaque cells block transport.
pub struct Probes {
    size: [usize; 3],
    incoming: Vec<[f32; 3]>,
    energy: Vec<[f32; 3]>,
    bounce: Vec<f32>,
}
impl Probes {
    pub fn new(size: [usize; 3]) -> io::Result<Self> {
        let n = size
            .into_iter()
            .try_fold(1usize, usize::checked_mul)
            .ok_or_else(error)?;
        if !(1..=1_048_576).contains(&n) {
            return Err(error());
        }
        Ok(Self {
            size,
            incoming: vec![[0.; 3]; n],
            energy: vec![[0.; 3]; n],
            bounce: vec![0.75; n],
        })
    }
    fn index(&self, [x, y, z]: [usize; 3]) -> usize {
        x + self.size[0] * (y + z * self.size[1])
    }
    pub fn inject(&mut self, p: [usize; 3], direct: [f32; 3], reflectance: f32) -> bool {
        if (0..3).any(|i| p[i] >= self.size[i])
            || !(0.0..=1.).contains(&reflectance)
            || !direct.iter().all(|v| (0.0..=1e6).contains(v))
        {
            return false;
        }
        let i = self.index(p);
        self.incoming[i] = direct;
        self.bounce[i] = reflectance;
        true
    }
    /// Rebuild from the current emitters. Each iteration adds one diffuse bounce.
    pub fn solve(&mut self, bounces: u8) {
        self.energy.copy_from_slice(&self.incoming);
        let mut next = self.energy.clone();
        let [w, h, d] = self.size;
        for _ in 0..bounces {
            for z in 0..d {
                for y in 0..h {
                    for x in 0..w {
                        let i = self.index([x, y, z]);
                        next[i] = self.incoming[i];
                        for (pos, extent, stride) in [(x, w, 1), (y, h, w), (z, d, w * h)] {
                            for j in [
                                (pos > 0).then(|| i - stride),
                                (pos + 1 < extent).then_some(i + stride),
                            ]
                            .into_iter()
                            .flatten()
                            {
                                for (out, energy) in next[i].iter_mut().zip(self.energy[j]) {
                                    *out += energy * self.bounce[i] / 6.;
                                }
                            }
                        }
                    }
                }
            }
            std::mem::swap(&mut self.energy, &mut next);
        }
    }
    pub fn sample(&self, at: [f32; 3]) -> Option<[f32; 3]> {
        if !at.iter().all(|v| v.is_finite()) {
            return None;
        }
        let p: [f32; 3] = std::array::from_fn(|i| at[i].clamp(0., (self.size[i] - 1) as f32));
        let mut result = [0.; 3];
        for corner in 0..8 {
            let mut weight = 1.;
            let cell = std::array::from_fn(|i| {
                let k = (corner >> i) & 1;
                weight *= if k == 1 {
                    p[i].fract()
                } else {
                    1. - p[i].fract()
                };
                (p[i] as usize + k).min(self.size[i] - 1)
            });
            let v = self.energy[self.index(cell)];
            for i in 0..3 {
                result[i] += v[i] * weight;
            }
        }
        Some(result)
    }
}

/// Stable vegetation placement. Decreasing the budget keeps a prefix;
/// independent hash samples keep rejected terrain from shifting later plants.
pub fn scatter(ground: &Terrain, seed: u64, samples: u32, limit: usize) -> Vec<[f64; 3]> {
    let [w, h] = ground.size().map(|n| ground.spacing() * n as f64);
    let random = |key: u64| {
        let mut v = seed.wrapping_add(key.wrapping_add(1).wrapping_mul(0x9e3779b97f4a7c15));
        v = (v ^ (v >> 30)).wrapping_mul(0xbf58476d1ce4e5b9);
        v = (v ^ (v >> 27)).wrapping_mul(0x94d049bb133111eb);
        ((v ^ (v >> 31)) >> 11) as f64 / 9007199254740992.
    };
    (0..u64::from(samples))
        .filter_map(|i| {
            let p = [(random(i * 2) - 0.5) * w, (random(i * 2 + 1) - 0.5) * h];
            (ground.surface(p) == Surface::Grass).then(|| [p[0], ground.elevation(p), p[1]])
        })
        .take(limit)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn wave_and_dynamic_indirect_light() -> io::Result<()> {
        let mut patch = WavePatch::new([6, 6], 1.)?;
        patch.block([3, 2], true);
        assert!(!patch.disturb([3, 2], 1.));
        assert!(patch.disturb([2, 2], 1.));
        assert!(!patch.advance(0.5, 4., 0.1));
        for _ in 0..3 {
            assert!(patch.advance(0.1, 2., 0.1));
        }
        assert!(patch.height([2, 1]) > Some(0.));
        assert_eq!(patch.height([3, 2]), Some(0.));
        let mut grid = Probes::new([6, 1, 6])?;
        assert!(grid.inject([0, 0, 0], [1., 0., 0.], 1.));
        grid.solve(2);
        assert!(grid.sample([1., 0., 1.]).unwrap()[0] > 0.);
        let mesh = patch.mesh(|p| grid.sample(p).unwrap())?;
        assert!(mesh.is_loaded());
        grid.inject([1, 0, 0], [0.; 3], 0.);
        grid.inject([0, 0, 1], [0.; 3], 0.);
        grid.solve(3);
        assert_eq!(grid.sample([1., 0., 1.]), Some([0.; 3]));
        Ok(())
    }
}
