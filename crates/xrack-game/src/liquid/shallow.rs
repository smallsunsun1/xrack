//! Conservative shallow-water equations on a variable bed. Hydrostatic
//! reconstruction balances bed slopes at rest. Solids reflect normal flux.
use super::*;
use crate::art2d::Point;
#[derive(Clone, Copy, Debug, PartialEq, Default, Serialize, Deserialize)]
pub struct WaterCell {
    pub bed: f32,
    pub depth: f32,
    pub momentum: Point,
    pub wall: bool,
}
impl WaterCell {
    pub fn level(self) -> f32 {
        self.bed + self.depth
    }
    pub fn velocity(self) -> Point {
        if self.depth < 1e-6 || self.wall {
            [0.; 2]
        } else {
            self.momentum.map(|q| q / self.depth)
        }
    }
    fn reflect(mut self, i: usize) -> Self {
        self.momentum[i] *= -1.;
        self
    }
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Basin {
    pub origin: Point,
    pub spacing: f32,
    pub size: [u32; 2],
    pub gravity: f32,
    pub friction: f32,
    pub cells: Vec<WaterCell>,
}
#[derive(Default, Clone, Copy, Debug)]
pub struct Shore {
    pub substeps: u32,
    pub wet_cells: usize,
    pub volume: f64,
    pub fastest: f32,
}
impl Basin {
    pub fn lake(
        size: [u32; 2],
        spacing: f32,
        level: f32,
        mut terrain: impl FnMut(u32, u32) -> f32,
    ) -> Result<Self, String> {
        check(
            size.into_iter().all(|n| (1..=1024).contains(&n)) && finite(level),
            "Invalid basin extent",
        )?;
        let mut cells = Vec::with_capacity((size[0] * size[1]) as usize);
        for y in 0..size[1] {
            for x in 0..size[0] {
                let bed = terrain(x, y);
                cells.push(WaterCell {
                    bed,
                    depth: (level - bed).max(0.),
                    ..Default::default()
                });
            }
        }
        let tank = Self {
            size,
            cells,
            spacing,
            gravity: 9.81,
            friction: 0.075,
            origin: [0.; 2],
        };
        tank.validate()?;
        Ok(tank)
    }
    pub fn validate(&self) -> Result<(), String> {
        check(
            self.size.into_iter().all(|n| (1..=1024).contains(&n))
                && self.origin.into_iter().all(finite)
                && (self.size[0] * self.size[1]) as usize == self.cells.len()
                && (0.005..=1000.).contains(&self.spacing)
                && (0.0001..=100.).contains(&self.gravity)
                && (0.0..=1000.).contains(&self.friction)
                && self.cells.iter().all(|c| {
                    finite(c.bed)
                        && c.depth >= 0.
                        && finite(c.depth)
                        && c.momentum.into_iter().all(finite)
                        && (!c.wall || c.depth == 0.)
                }),
            "Invalid shallow-water domain",
        )
    }
    pub fn volume(&self) -> f64 {
        self.cells.iter().map(|c| c.depth as f64).sum::<f64>() * (self.spacing as f64).powi(2)
    }
    pub fn cell(&self, p: Point) -> Option<usize> {
        let idx: [f32; 2] =
            std::array::from_fn(|i| ((p[i] - self.origin[i]) / self.spacing).floor());
        if (0..2).any(|i| !idx[i].is_finite() || idx[i] < 0. || idx[i] >= self.size[i] as f32) {
            return None;
        }
        let i = idx[0] as usize + idx[1] as usize * self.size[0] as usize;
        (i < self.cells.len()).then_some(i)
    }
    pub fn pulse(
        &mut self,
        p: Point,
        radius: f32,
        volume: f32,
        impulse: Point,
    ) -> Result<(), String> {
        self.validate()?;
        check(
            radius > 0.
                && finite(radius)
                && p.into_iter().chain(impulse).all(finite)
                && finite(volume)
                && volume >= 0.,
            "Invalid inlet",
        )?;
        let mut weights = vec![];
        let mut total = 0.;
        for (i, c) in self.cells.iter().enumerate() {
            if c.wall {
                continue;
            }
            let a = self.center(i);
            let t = (crate::math2d::length([p[0] - a[0], p[1] - a[1]]) / radius).min(1.);
            if t < 1. {
                let w = (1. - t * t).powi(2);
                weights.push((i, w));
                total += w;
            }
        }
        check(total > 0., "Inlet misses the basin")?;
        for (i, w) in weights {
            let gain = w / total / (self.spacing * self.spacing);
            let c = &mut self.cells[i];
            c.depth += gain * volume;
            if c.depth > 0. {
                for (k, q) in c.momentum.iter_mut().enumerate() {
                    *q += impulse[k] * gain;
                }
            }
        }
        Ok(())
    }
    pub fn center(&self, i: usize) -> Point {
        let w = self.size[0].max(1) as usize;
        std::array::from_fn(|k| self.origin[k] + ([i % w, i / w][k] as f32 + 0.5) * self.spacing)
    }
    fn face(
        &self,
        deltas: &mut [[f32; 3]],
        axis: usize,
        left: Option<usize>,
        right: Option<usize>,
    ) {
        let take = |cell: Option<usize>| cell.filter(|&i| !self.cells[i].wall);
        let (l, r) = (take(left), take(right));
        let (a, b) = match (l, r) {
            (None, None) => return,
            (None, Some(j)) => (self.cells[j].reflect(axis), self.cells[j]),
            (Some(i), None) => (self.cells[i], self.cells[i].reflect(axis)),
            (Some(i), Some(j)) => (self.cells[i], self.cells[j]),
        };
        let z = a.bed.max(b.bed);
        let g = self.gravity;
        let flux = |cell: WaterCell| {
            let h = (cell.level() - z).max(0.);
            let speed = cell.velocity();
            let un = speed[axis];
            let q = [h, h * speed[0], h * speed[1]];
            let mut f = q.map(|x| x * un);
            f[axis + 1] += 0.5 * g * h * h;
            (
                q,
                f,
                un.abs() + (g * h).sqrt(),
                0.5 * g * (cell.depth * cell.depth - h * h),
            )
        };
        let (qa, fa, sa, ba) = flux(a);
        let (qb, fb, sb, bb) = flux(b);
        let wave = sa.max(sb);
        for k in 0..3 {
            let f = 0.5 * (fa[k] + fb[k] - wave * (qb[k] - qa[k]));
            if let Some(i) = l {
                deltas[i][k] -= f + if k == axis + 1 { ba } else { 0. };
            }
            if let Some(i) = r {
                deltas[i][k] += f + if k == axis + 1 { bb } else { 0. };
            }
        }
    }
    pub fn step(&mut self, seconds: f32) -> Result<Shore, String> {
        self.validate()?;
        check(
            (1e-6..=1.).contains(&seconds),
            "Invalid shallow-water timestep",
        )?;
        let old = self.cells.clone();
        let mut out = Shore::default();
        let mut remaining = seconds;
        let mut deltas = vec![[0.; 3]; self.cells.len()];
        while remaining > 1e-8 {
            let speed = self
                .cells
                .iter()
                .map(|c| {
                    let [x, z] = c.velocity();
                    x.abs().max(z.abs()) + (self.gravity * c.depth).sqrt()
                })
                .fold(0., f32::max);
            if out.substeps >= 512 || !speed.is_finite() {
                self.cells = old;
                return Err("Shallow-water CFL limit exceeded".into());
            }
            out.fastest = out.fastest.max(speed);
            let dt = remaining.min(0.22 * self.spacing / speed.max(0.00001));
            deltas.fill([0.; 3]);
            let [w, h] = self.size.map(|v| v as usize);
            for z in 0..h {
                for x in 0..w {
                    let i = x + w * z;
                    if x == 0 {
                        self.face(&mut deltas, 0, None, Some(i));
                    }
                    if z == 0 {
                        self.face(&mut deltas, 1, None, Some(i));
                    }
                    self.face(&mut deltas, 0, Some(i), (x + 1 < w).then_some(i + 1));
                    self.face(&mut deltas, 1, Some(i), (z + 1 < h).then_some(i + w));
                }
            }
            let gain = dt / self.spacing;
            for (c, d) in self.cells.iter_mut().zip(&deltas) {
                c.depth = (c.depth + gain * d[0]).max(0.);
                c.momentum = if c.depth < 1e-6 {
                    [0.; 2]
                } else {
                    std::array::from_fn(|i| {
                        (c.momentum[i] + gain * d[i + 1]) / (1. + self.friction * dt)
                    })
                };
            }
            remaining -= dt;
            out.substeps += 1;
        }
        if let Err(error) = self.validate() {
            self.cells = old;
            return Err(error);
        }
        out.wet_cells = self.cells.iter().filter(|c| c.depth > 1e-6).count();
        out.volume = self.volume();
        Ok(out)
    }
    /// Archimedes lift and horizontal drag, with equal and opposite wake
    /// momentum returned to wet cells under the sphere.
    pub fn floating_ball(
        &mut self,
        body: Object,
        rho: f32,
        drag: f32,
        dt: f32,
    ) -> Result<Reaction, String> {
        self.validate()?;
        body.validate()?;
        let Shape::Ball { radius } = body.shape else {
            return Err("Expected a spherical float".into());
        };
        check(
            finite(rho)
                && rho > 0.
                && (0.0..=1.).contains(&drag)
                && (0.000001..=0.25).contains(&dt),
            "Invalid shallow-water coupling",
        )?;
        let mut reaction = Reaction::new(&body);
        let area = self.spacing * self.spacing;
        for i in 0..self.cells.len() {
            let [x, z] = self.center(i);
            let c = &mut self.cells[i];
            if c.depth <= 1e-6 {
                continue;
            }
            let q = radius * radius - (x - body.center[0]).powi(2) - (z - body.center[2]).powi(2);
            if q <= 0. {
                continue;
            }
            let half = q.sqrt();
            let depth = c.level().min(body.center[1] + half) - c.bed.max(body.center[1] - half);
            if depth <= 0. {
                continue;
            }
            let mass = depth * area * rho;
            let contact = [x, c.level(), z];
            let v = body.speed(contact);
            let u = c.velocity();
            let force = [
                (u[0] - v[0]) * mass * drag * dt,
                mass * self.gravity * dt,
                (u[1] - v[2]) * mass * drag * dt,
            ];
            reaction.push(&body, contact, force);
            c.momentum[0] -= force[0] / (rho * area);
            c.momentum[1] -= force[2] / (rho * area);
        }
        Ok(reaction)
    }
}
