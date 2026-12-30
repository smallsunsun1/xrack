//! Staggered MAC faces. Deposit with linear splats, project the divergence
//! at liquid cells and interpolate the velocity increment for FLIP.
use super::*;
const WALL: i16 = -2;
const OPEN: i16 = -1;

#[derive(Clone)]
pub(super) struct Grid {
    tank: Tank,
    stride: [usize; 3],
    velocity: Vec<V3>,
    before: Vec<V3>,
    mass: Vec<V3>,
    blocked: Vec<[i16; 3]>,
    active: Vec<usize>,
    cells: Vec<bool>,
    pressure: Vec<f32>,
}
impl Grid {
    pub(super) fn new(tank: Tank) -> Self {
        let [x, y, z] = tank.cells.map(|v| v as usize + 1);
        let n = x * y * z;
        Self {
            tank,
            stride: [1, x, x * y],
            velocity: vec![[0.; 3]; n],
            before: vec![[0.; 3]; n],
            mass: vec![[0.; 3]; n],
            blocked: vec![[OPEN; 3]; n],
            active: vec![],
            cells: vec![false; n],
            pressure: vec![0.; n],
        }
    }
    fn coords(&self, i: usize) -> [usize; 3] {
        [
            i % self.stride[1],
            (i % self.stride[2]) / self.stride[1],
            i / self.stride[2],
        ]
    }
    fn center(&self, i: usize) -> V3 {
        let p = self.coords(i);
        std::array::from_fn(|k| self.tank.origin[k] + (p[k] as f32 + 0.5) * self.tank.spacing)
    }
    fn face(&self, i: usize, axis: usize) -> V3 {
        let mut p = self.center(i);
        p[axis] -= 0.5 * self.tank.spacing;
        p
    }
    fn spans(&self, p: V3, axis: usize) -> [(usize, f32); 8] {
        let dim = self.tank.dimensions();
        let mut base = [0usize; 3];
        let mut end = base;
        let mut f = [0.; 3];
        for k in 0..dim {
            let limit = (self.tank.cells[k] as usize) - usize::from(k != axis);
            let t = ((p[k] - self.tank.origin[k]) / self.tank.spacing
                - if k == axis { 0. } else { 0.5 })
            .clamp(0., limit as f32);
            base[k] = t.floor() as usize;
            end[k] = (base[k] + 1).min(limit);
            f[k] = t - base[k] as f32;
        }
        std::array::from_fn(|bits| {
            let mut i = 0;
            let mut w = 1.;
            for k in 0..dim {
                if bits & (1 << k) == 0 {
                    i += base[k] * self.stride[k];
                    w *= 1. - f[k];
                } else {
                    i += end[k] * self.stride[k];
                    w *= f[k];
                }
            }
            (i, w)
        })
    }
    pub(super) fn deposit(&mut self, particles: &[Particle], bodies: &[Object]) {
        self.active.clear();
        self.velocity.fill([0.; 3]);
        self.mass.fill([0.; 3]);
        self.blocked.fill([OPEN; 3]);
        self.cells.fill(false);
        self.pressure.fill(0.);
        let dims = self.tank.dimensions();
        for particle in particles {
            let mut cell = 0;
            for k in 0..dims {
                let v = (particle.position[k] - self.tank.origin[k]) / self.tank.spacing;
                cell += (v.floor() as usize).min(self.tank.cells[k] as usize - 1) * self.stride[k];
                for &(i, w) in &self.spans(particle.position, k)[..1 << dims] {
                    self.velocity[i][k] += w * particle.velocity[k];
                    self.mass[i][k] += w;
                }
            }
            if !self.cells[cell] {
                self.cells[cell] = true;
                self.active.push(cell);
            }
        }
        self.active.sort_unstable();
        for i in 0..self.velocity.len() {
            let p = self.coords(i);
            for (k, &u) in p.iter().enumerate().take(dims) {
                if self.mass[i][k] > 1e-9 {
                    self.velocity[i][k] /= self.mass[i][k];
                }
                if u == 0 || u == self.tank.cells[k] as usize {
                    self.blocked[i][k] = WALL;
                }
            }
        }
        self.before.copy_from_slice(&self.velocity);
        // Limit each obstacle query to its broad phase, including face centers.
        for (id, b) in bodies.iter().enumerate() {
            let radius = b.extent();
            let mut lo = [0; 3];
            let mut hi = [0; 3];
            for k in 0..dims {
                let x = b.center[k] - self.tank.origin[k];
                lo[k] = ((x - radius) / self.tank.spacing - 1.).max(0.) as usize;
                hi[k] = (((x + radius) / self.tank.spacing + 1.) as usize)
                    .min(self.tank.cells[k] as usize);
            }
            for z in lo[2]..=hi[2] {
                for y in lo[1]..=hi[1] {
                    for x in lo[0]..=hi[0] {
                        let i = x + y * self.stride[1] + z * self.stride[2];
                        for k in 0..dims {
                            if self.blocked[i][k] != OPEN {
                                continue;
                            }
                            if b.distance(self.face(i, k), dims).0 <= 0. {
                                self.blocked[i][k] = id as i16;
                            }
                        }
                    }
                }
            }
        }
    }
    fn div(&self, i: usize) -> f32 {
        (0..self.tank.dimensions())
            .map(|k| self.velocity[i + self.stride[k]][k] - self.velocity[i][k])
            .sum()
    }
    fn error(&self) -> f32 {
        (self
            .active
            .iter()
            .map(|&i| self.div(i).powi(2))
            .sum::<f32>()
            / self.active.len().max(1) as f32)
            .sqrt()
            / self.tank.spacing
    }
    pub(super) fn project(&mut self, bodies: &[Object], dt: f32, out: &mut Report) {
        let dims = self.tank.dimensions();
        for i in 0..self.velocity.len() {
            for axis in 0..dims {
                let obstacle = self.blocked[i][axis];
                self.velocity[i][axis] = if obstacle == WALL {
                    0.
                } else if obstacle >= 0 {
                    bodies[obstacle as usize].speed(self.face(i, axis))[axis]
                } else if self.mass[i][axis] > 1e-9 {
                    (self.velocity[i][axis] + self.tank.gravity[axis] * dt)
                        / (1. + dt * self.tank.damping)
                } else {
                    0.
                };
            }
        }
        out.occupied = self.active.len();
        out.divergence_before = out.divergence_before.max(self.error());
        // Free surfaces have atmospheric pressure. Fixed and moving faces
        // have a prescribed normal flux and stay out of the diagonal.
        for pass in 0..self.tank.iterations {
            for j in 0..self.active.len() {
                let i = self.active[if pass & 1 == 0 {
                    j
                } else {
                    self.active.len() - 1 - j
                }];
                let mut n = 0;
                for k in 0..dims {
                    n += u32::from(self.blocked[i][k] == OPEN)
                        + u32::from(self.blocked[i + self.stride[k]][k] == OPEN);
                }
                if n == 0 {
                    continue;
                }
                let d = -self.div(i) / n as f32;
                self.pressure[i] += d;
                for axis in 0..dims {
                    let next = i + self.stride[axis];
                    if self.blocked[i][axis] == OPEN {
                        self.velocity[i][axis] -= d;
                    }
                    if self.blocked[next][axis] == OPEN {
                        self.velocity[next][axis] += d;
                    }
                }
            }
        }
        out.divergence_after = out.divergence_after.max(self.error());
        let mass = self.tank.density * self.tank.cell_volume();
        for &i in &self.active {
            for axis in 0..dims {
                for (j, sign) in [(i, -1.), (i + self.stride[axis], 1.)] {
                    let owner = self.blocked[j][axis];
                    if owner >= 0 && self.pressure[i] > 0. {
                        let k = owner as usize;
                        let mut impulse = [0.; 3];
                        impulse[axis] = sign * mass * self.pressure[i];
                        out.reactions[k].push(&bodies[k], self.face(j, axis), impulse);
                    }
                }
            }
        }
    }
    fn gather(&self, p: V3) -> (V3, V3) {
        let mut now = [0.; 3];
        let mut change = [0.; 3];
        let dims = self.tank.dimensions();
        for k in 0..dims {
            let mut total = 0.;
            for &(i, w) in &self.spans(p, k)[..1 << dims] {
                if self.mass[i][k] <= 1e-9 && self.blocked[i][k] == OPEN {
                    continue;
                }
                total += w;
                now[k] += self.velocity[i][k] * w;
                change[k] += (self.velocity[i][k] - self.before[i][k]) * w;
            }
            if total > 0. {
                now[k] /= total;
                change[k] /= total;
            }
        }
        (now, change)
    }
    pub(super) fn transfer(
        &self,
        particles: &mut [Particle],
        bodies: &[Object],
        dt: f32,
        out: &mut Report,
    ) {
        let t = self.tank;
        let radius = t.radius * t.spacing;
        for p in particles {
            let (pic, increment) = self.gather(p.position);
            let flip = add(p.velocity, increment);
            p.velocity = add(scale(pic, 1. - t.flip), scale(flip, t.flip));
            let middle = add(p.position, scale(pic, dt * 0.5));
            let v = self.gather(middle).0;
            p.position = add(p.position, scale(v, dt));
            p.foam = (p.foam * (-dt * 2.).exp() + magnitude(sub(pic, flip)) * dt).clamp(0., 1.);
            t.clamp(p);
            for (i, b) in bodies.iter().enumerate() {
                let (d, n) = b.distance(p.position, t.dimensions());
                if d >= radius {
                    continue;
                }
                p.position = add(p.position, scale(n, radius - d));
                let vn = dot(sub(p.velocity, b.speed(p.position)), n);
                if vn < 0. {
                    p.velocity = sub(p.velocity, scale(n, vn));
                    out.reactions[i].push(b, p.position, scale(n, t.particle_mass() * vn));
                    p.foam = (p.foam - vn * 0.15).clamp(0., 1.);
                }
            }
            t.clamp(p);
        }
    }
}
