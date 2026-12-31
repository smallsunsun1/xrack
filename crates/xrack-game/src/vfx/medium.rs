//! Fixed-step smoke and combustion in the effect's coordinate system. Pressure
//! uses a backward divergence and forward pressure gradient on a uniform grid.
//! The same source, boundary and coupling tables are used by the GPU solver.
use super::*;

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Injection {
    pub center: V3,
    pub radius: f32,
    /// Per-second rates. Supply one tick's worth of rate for a one-shot puff.
    pub acceleration: V3,
    pub density: f32,
    pub heat: f32,
    pub fuel: f32,
}
impl Injection {
    pub fn validate(&self) -> Result<(), String> {
        check(
            self.center.into_iter().chain(self.acceleration).all(finite)
                && self.radius >= 1e-6
                && finite(self.radius)
                && [self.density, self.heat, self.fuel]
                    .iter()
                    .all(|x| (0.0..=1e5).contains(x)),
            "Invalid fluid injection",
        )
    }
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Jet {
    pub injection: Injection,
    /// A vec4 parameter translates the source in xyz and scales rates by w.
    pub driver: Option<String>,
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Coupling {
    pub density: f32,
    pub heat: f32,
    pub fuel: f32,
    pub momentum: f32,
    /// Rate at which the current flow entrains the particle.
    pub drag: f32,
}
/// Local point light or cone in the coordinates of the simulation.
/// A vec4 driver translates xyz and multiplies the intensity by w.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct VolumeLight {
    pub position: V3,
    pub color: V3,
    pub range: f32,
    pub intensity: f32,
    pub direction: V3,
    /// Half angle. 180 degrees emits in all directions.
    pub cone_degrees: f32,
    pub shadows: bool,
    pub driver: Option<String>,
}
impl Default for VolumeLight {
    fn default() -> Self {
        Self {
            position: [0.; 3],
            color: [1.; 3],
            range: 2.,
            intensity: 1.,
            direction: [0., 1., 0.],
            cone_degrees: 180.,
            shadows: true,
            driver: None,
        }
    }
}
impl VolumeLight {
    fn valid(&self) -> bool {
        self.position.into_iter().chain(self.direction).all(finite)
            && self.color.into_iter().all(|v| (0.0..=65504.).contains(&v))
            && (0.001..=1e5).contains(&self.range)
            && (0.0..=4096.).contains(&self.intensity)
            && (0.1..=180.).contains(&self.cone_degrees)
            && (self.cone_degrees == 180. || dot(self.direction, self.direction) > 1e-8)
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Optics {
    /// Additional soft edge width as a fraction of each grid extent.
    pub feather: f32,
    /// Approximate diffuse fill under self-shadowing and weight of the backward phase lobe.
    pub secondary: f32,
    pub backward: f32,
    /// Blend artist colors with the chromaticity of a thermal radiator.
    pub thermal: f32,
    pub kelvin: [f32; 2],
    /// Stationary subpixel ray-start jitter. No temporal history is required.
    pub jitter: f32,
    pub smoke: V3,
    /// Linear RGB at the edge of the combustion zone and at peak heat.
    pub flame: V3,
    pub core: V3,
    pub core_heat: f32,
    pub flame_extinction: f32,
    /// Optical turbulence adds smaller eddies than the pressure grid resolves.
    pub detail: f32,
    pub detail_frequency: f32,
    pub extinction: f32,
    pub exposure: f32,
    pub phase: f32,
    pub steps: u32,
    pub light_steps: u32,
}
impl Default for Optics {
    fn default() -> Self {
        Self {
            feather: 0.,
            secondary: 0.,
            backward: 0.,
            thermal: 0.,
            kelvin: [1100., 3600.],
            jitter: 0.,
            smoke: [0.35, 0.4, 0.48],
            flame: [2.7, 0.42, 0.07],
            core: [2.6, 1.7, 0.66],
            core_heat: 1.8,
            flame_extinction: 1.65,
            detail: 0.,
            detail_frequency: 4.,
            extinction: 1.2,
            exposure: 1.,
            phase: 0.35,
            steps: 64,
            light_steps: 6,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Medium {
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub lights: Vec<VolumeLight>,
    pub transport: Transport,
    pub grid: Grid,
    pub jets: Vec<Jet>,
    pub emitters: BTreeMap<String, Coupling>,
    pub iterations: u32,
    pub wind: V3,
    pub buoyancy: V3,
    pub dissipation: f32,
    pub cooling: f32,
    pub drag: f32,
    pub ignition: f32,
    pub reaction: f32,
    pub heat_yield: f32,
    pub soot_yield: f32,
    pub speed_limit: f32,
    /// Vorticity confinement restores eddies dissipated by backtracing.
    pub confinement: f32,
    /// Buoyant turbulent acceleration per unit heat and spatial wave number.
    pub turbulence: f32,
    pub wave_number: f32,
    pub optics: Optics,
}
impl Default for Medium {
    fn default() -> Self {
        Self {
            transport: Transport::default(),
            lights: Vec::new(),
            grid: Grid {
                size: [32; 3],
                step: [0.125; 3],
                origin: [-1.9375; 3],
            },
            jets: vec![],
            emitters: BTreeMap::new(),
            iterations: 16,
            wind: [0.; 3],
            buoyancy: [0., 2., 0.],
            dissipation: 0.35,
            cooling: 1.2,
            drag: 0.12,
            ignition: 0.4,
            reaction: 2.,
            heat_yield: 1.25,
            soot_yield: 0.5,
            speed_limit: 25.,
            confinement: 0.,
            turbulence: 0.,
            wave_number: 5.,
            optics: Optics::default(),
        }
    }
}
#[derive(Clone, Debug)]
pub struct FlowPlan {
    pub light_drivers: Vec<Option<usize>>,
    pub medium: Medium,
    pub channels: Vec<Coupling>,
    pub drivers: Vec<Option<usize>>,
    pub cells: usize,
}
impl Medium {
    pub(super) fn prepare(&self, asset: &EffectGraph, limits: Limits) -> Result<FlowPlan, String> {
        self.grid.count()?;
        let o = self.optics;
        check(
            self.grid.size[0] >= 2
                && self.transport.valid()
                && (0.0..=0.5).contains(&o.feather)
                && self.lights.len() <= 8
                && self.lights.iter().all(VolumeLight::valid)
                && [o.secondary, o.backward, o.thermal, o.jitter]
                    .into_iter()
                    .all(|x| (0.0..=1.).contains(&x))
                && o.kelvin[0] <= o.kelvin[1]
                && o.kelvin.into_iter().all(|x| (800.0..=12000.).contains(&x))
                && self.grid.size[1] >= 2
                && self.jets.len() <= 32
                && (1..=80).contains(&self.iterations)
                && (0.0..=50.).contains(&self.confinement)
                && (0.0..=1e6).contains(&self.turbulence)
                && (0.001..=512.).contains(&self.wave_number)
                && self.wind.into_iter().chain(self.buoyancy).all(finite)
                && [
                    self.dissipation,
                    self.cooling,
                    self.drag,
                    self.ignition,
                    self.reaction,
                    self.heat_yield,
                    self.soot_yield,
                    o.extinction,
                    o.flame_extinction,
                    o.exposure,
                ]
                .iter()
                .all(|x| (0.0..=4096.).contains(x))
                && (0.001..=4096.).contains(&o.core_heat)
                && (0.0..=1.).contains(&o.detail)
                && (0.001..=256.).contains(&o.detail_frequency)
                && o.smoke
                    .into_iter()
                    .chain(o.flame)
                    .chain(o.core)
                    .all(|x| (0.0..=65504.).contains(&x))
                && (0.001..=1e5).contains(&self.speed_limit)
                && o.phase.abs() <= 0.95
                && (1..=256).contains(&o.steps)
                && o.light_steps <= 32,
            "Invalid volume, fluid dynamics or optical settings",
        )?;
        let mut channels = vec![Coupling::default(); asset.emitters.len()];
        for (name, &c) in &self.emitters {
            let n = asset
                .emitters
                .iter()
                .position(|e| &e.name == name)
                .ok_or_else(|| format!("Unknown fluid emitter '{name}'"))?;
            check(
                [c.density, c.heat, c.fuel, c.drag, c.momentum]
                    .iter()
                    .all(|x| (0.0..=1e4).contains(x)),
                "Invalid particle coupling",
            )?;
            channels[n] = c;
        }
        let mut drivers = Vec::new();
        for jet in &self.jets {
            jet.injection.validate()?;
            let driver = jet
                .driver
                .as_ref()
                .map(|key| {
                    asset
                        .parameters
                        .keys()
                        .position(|n| n == key)
                        .ok_or_else(|| format!("Unknown volume parameter '{key}'"))
                })
                .transpose()?;
            drivers.push(driver);
        }

        let light_drivers = self
            .lights
            .iter()
            .map(|v| {
                v.driver
                    .as_ref()
                    .map(|key| {
                        asset
                            .parameters
                            .keys()
                            .position(|n| n == key)
                            .ok_or_else(|| format!("Unknown volume light parameter '{key}'"))
                    })
                    .transpose()
            })
            .collect::<Result<Vec<_>, _>>()?;
        let mut medium = self.clone();
        let min = if self.grid.size[2] == 1 {
            [2, 2, 1]
        } else {
            [2, 2, 2]
        };
        let grid = &mut medium.grid;
        while grid.count()? > limits.volume_cells {
            let i = (0..3)
                .filter(|&i| grid.size[i] > min[i])
                .max_by_key(|&i| grid.size[i])
                .ok_or("Device budget cannot fit the volume")?;
            let next = grid.size[i].div_ceil(2).max(min[i]);
            let step = grid.step[i] * (grid.size[i] as f32 / next as f32);
            grid.origin[i] += 0.5 * (step - grid.step[i]);
            grid.step[i] = step;
            grid.size[i] = next;
        }
        if limits.quality <= Quality::Medium {
            medium.transport.substeps = medium.transport.substeps.min(2);
            medium.iterations = medium.iterations.min(10);
            medium.optics.steps = medium.optics.steps.min(40);
            medium.optics.light_steps = medium.optics.light_steps.min(3);
        }
        if limits.quality == Quality::Low {
            medium.transport.substeps = 1;
            medium.transport.method = Advection::Euler;
            medium.optics.steps = medium.optics.steps.min(20);
            medium.optics.light_steps = 0;
            medium.optics.detail = 0.;
        }
        let cells = grid.count()?;
        Ok(FlowPlan {
            light_drivers,
            medium,
            drivers,
            channels,
            cells,
        })
    }
}
impl FlowPlan {
    pub fn sources(&self, uniforms: &[V4], extra: &[Injection]) -> Vec<Injection> {
        let mut jets = Vec::with_capacity(self.drivers.len() + extra.len());
        for (jet, driver) in self.medium.jets.iter().zip(&self.drivers) {
            let mut v = jet.injection;
            if let Some(p) = driver.and_then(|i| uniforms.get(i)) {
                let gain = p[3].clamp(0., 1000.);
                v.center = add(v.center, [p[0], p[1], p[2]]);
                v.acceleration = scale(v.acceleration, gain);
                v.density *= gain;
                v.heat *= gain;
                v.fuel *= gain;
            }
            jets.push(v);
        }
        jets.extend_from_slice(extra);
        jets
    }
    pub fn obstacles(&self, scene: &Scene) -> Vec<u32> {
        if scene.shapes.is_empty() {
            return vec![0; self.cells];
        }
        (0..self.cells)
            .map(|i| u32::from(scene.distance(self.medium.grid.point(i)) <= 0.))
            .collect()
    }
}
#[derive(Serialize, Deserialize, Default, Clone, Copy, Debug, PartialEq)]
pub struct Voxel {
    /// Fuel consumed during the most recent substep.
    pub burn: f32,
    pub velocity: V3,
    pub density: f32,
    pub heat: f32,
    pub fuel: f32,
}
impl Voxel {
    pub fn words(self) -> [u32; 8] {
        let [x, y, z] = self.velocity;
        [x, y, z, self.density, self.heat, self.fuel, self.burn, 0.].map(f32::to_bits)
    }
    pub fn from_words(words: [u32; 8]) -> Self {
        let [x, y, z, density, heat, fuel, burn, _] = words.map(f32::from_bits);
        Self {
            velocity: [x, y, z],
            burn,
            density,
            heat,
            fuel,
        }
    }
    pub(super) fn accumulate(&mut self, v: Self, w: f32) {
        self.velocity = add(self.velocity, scale(v.velocity, w));
        self.density += v.density * w;
        self.heat += v.heat * w;
        self.fuel += v.fuel * w;
    }
    fn transport(&mut self, m: &Medium, dt: f32) {
        let consumed = if self.heat > m.ignition {
            self.fuel.min(dt * m.reaction * (self.heat - m.ignition))
        } else {
            0.
        };
        self.burn = consumed.min(4096.);
        self.fuel = (self.fuel - consumed).clamp(0., 4096.);
        self.heat =
            ((self.heat + consumed * m.heat_yield) / (1. + dt * m.cooling)).clamp(0., 4096.);
        self.density =
            ((self.density + consumed * m.soot_yield) / (1. + dt * m.dissipation)).clamp(0., 4096.);
        self.velocity = scale(
            add(
                self.velocity,
                scale(add(m.wind, scale(m.buoyancy, self.heat)), dt),
            ),
            1. / (1. + dt * m.drag),
        );
        self.velocity = self
            .velocity
            .map(|v| v.clamp(-m.speed_limit, m.speed_limit));
    }
}

/// Neighbour indices along one axis. Missing and solid cells have no open
/// face. Backward divergence reads the neighbour's positive-face velocity.
pub(super) fn side(
    g: &Grid,
    solid: &[u32],
    i: usize,
    axis: usize,
    positive: bool,
) -> Option<usize> {
    let step = match axis {
        0 => 1,
        1 => g.size[0] as usize,
        _ => (g.size[0] * g.size[1]) as usize,
    };
    let span = g.size[axis] as usize;
    let k = (i / step) % span;
    if (positive && k + 1 == span) || (!positive && k == 0) {
        return None;
    }
    let j = if positive { i + step } else { i - step };
    (solid[j] == 0).then_some(j)
}
fn divergence(g: &Grid, solid: &[u32], cells: &[Voxel], i: usize) -> f32 {
    if solid[i] != 0 {
        return 0.;
    }
    let mut value = 0.;
    for axis in 0..3 {
        let here = cells[i].velocity[axis];
        let prev = side(g, solid, i, axis, false).map_or(0., |j| cells[j].velocity[axis]);
        value += (here - prev) / g.step[axis];
    }
    value
}
pub(super) fn sample(g: &Grid, cells: &[Voxel], p: V3) -> Voxel {
    let mut value = Voxel::default();
    for (i, w) in g.corners(p) {
        value.accumulate(cells[i], w);
    }
    value
}
pub(super) fn cell(g: &Grid, p: V3) -> Option<usize> {
    let mut id = 0;
    for i in (0..3).rev() {
        let k = ((p[i] - g.origin[i]) / g.step[i] + 0.5).floor();
        if k < 0. || k >= g.size[i] as f32 {
            return None;
        }
        id = id * g.size[i] as usize + k as usize;
    }
    Some(id)
}

/// CPU reference and offline baker. The projection scratch is kept outside
/// snapshots because each tick starts with zero pressure.
#[derive(Clone)]
pub struct Flow {
    pub(super) cells: Vec<Voxel>,
    pub(super) solid: Vec<u32>,
    pub(super) queued: Vec<Injection>,
    scratch: Vec<Voxel>,
    pub(super) predicted: Vec<Voxel>,
    deposits: Vec<[i32; 6]>,
    pressure: [Vec<f32>; 2],
    divergence: Vec<f32>,
    vortex: Vec<V4>,
    pub before: f32,
    pub after: f32,
}
impl Flow {
    pub(super) fn new(plan: &FlowPlan, scene: &Scene) -> Self {
        let n = plan.cells;
        Self {
            cells: vec![Voxel::default(); n],
            solid: plan.obstacles(scene),
            queued: vec![],
            scratch: vec![Voxel::default(); n],
            predicted: if plan.medium.transport.method == Advection::MacCormack {
                vec![Voxel::default(); n]
            } else {
                vec![]
            },
            deposits: vec![[0; 6]; n],
            pressure: [vec![0.; n], vec![0.; n]],
            divergence: vec![0.; n],
            vortex: if plan.medium.confinement > 0. {
                vec![[0.; 4]; n]
            } else {
                vec![]
            },
            before: 0.,
            after: 0.,
        }
    }
    pub fn voxels(&self) -> &[Voxel] {
        &self.cells
    }
    pub fn solid(&self) -> &[u32] {
        &self.solid
    }
    pub(super) fn reset(&mut self) {
        self.cells.fill(Voxel::default());
        self.queued.clear();
        self.before = 0.;
        self.after = 0.;
    }
    pub(super) fn scene(&mut self, plan: &FlowPlan, scene: &Scene) {
        self.solid = plan.obstacles(scene);
    }
    pub(super) fn inject(&mut self, v: Injection) -> Result<(), String> {
        v.validate()?;
        check(
            self.queued.len() < 32,
            "One tick accepts at most 32 external fluid injections",
        )?;
        self.queued.push(v);
        Ok(())
    }
    fn couple(&mut self, plan: &FlowPlan, particles: &mut [Particle], dt: f32) {
        self.deposits.fill([0; 6]);
        let g = &plan.medium.grid;
        for p in particles.iter_mut().filter(|p| p.alive()) {
            let pos = p.position();
            let Some(i) = cell(g, pos) else { continue };
            if self.solid[i] != 0 {
                continue;
            }
            let c = plan.channels[p.tag[0] as usize];
            let v = p.velocity();
            let [x, y, z] = scale(v, c.momentum);
            for (d, value) in self.deposits[i]
                .iter_mut()
                .zip([x, y, z, c.density, c.heat, c.fuel])
            {
                // Bounds keep signed accumulation safe at MAX_PARTICLES.
                *d += (value * dt * 128.).clamp(-2047., 2047.) as i32;
            }
            if c.drag > 0. {
                let vel = sample(g, &self.cells, pos).velocity;
                let advected = add(v, scale(sub(vel, v), (dt * c.drag).min(1.)));
                p.data[VEL] = v4(advected, p.data[VEL][3]);
            }
        }
    }
    fn rotation(&mut self, g: &Grid) {
        for (i, entry) in self.vortex.iter_mut().enumerate() {
            let derivative = |axis: usize| {
                let v = |forward| {
                    self.cells[side(g, &self.solid, i, axis, forward).unwrap_or(i)].velocity
                };
                scale(sub(v(true), v(false)), 0.5 / g.step[axis])
            };
            let x = derivative(0);
            let y = derivative(1);
            let z = derivative(2);
            let omega = [y[2] - z[1], z[0] - x[2], x[1] - y[0]];
            *entry = v4(omega, dot(omega, omega).sqrt());
        }
    }
    fn confine(&self, g: &Grid, i: usize) -> V3 {
        let grad = std::array::from_fn(|axis| {
            let magnitude =
                |positive| self.vortex[side(g, &self.solid, i, axis, positive).unwrap_or(i)][3];
            (magnitude(true) - magnitude(false)) * 0.5 / g.step[axis]
        });
        // Regularize nearly uniform vorticity to avoid unstable normalization.
        let n = scale(grad, 1. / (dot(grad, grad) + 1e-4).sqrt());
        cross(n, xyz(self.vortex[i]))
    }
    fn advect(&mut self, m: &Medium, dt: f32, sources: &[Injection], time: f32) {
        if m.transport.method == Advection::MacCormack {
            self.predict(&m.grid, dt);
        }
        if m.confinement > 0. {
            self.rotation(&m.grid);
        }
        let g = &m.grid;
        for i in 0..self.cells.len() {
            if self.solid[i] != 0 {
                self.scratch[i] = Voxel::default();
                continue;
            }
            let p = g.point(i);
            let mut v = self.carried(g, i, dt, m.transport);
            let [x, y, z, d, h, f] =
                self.deposits[i].map(|q| q as f32 / (128. * m.transport.substeps as f32));
            v.velocity = add(v.velocity, [x, y, z]);
            v.density += d;
            v.heat += h;
            v.fuel += f;
            for jet in sources {
                let delta = sub(p, jet.center);
                let gain = (1. - dot(delta, delta) / (jet.radius * jet.radius)).max(0.);
                let rate = gain * gain * dt;
                v.density += rate * jet.density;
                v.heat += rate * jet.heat;
                v.fuel += rate * jet.fuel;
                v.velocity = add(v.velocity, scale(jet.acceleration, rate));
            }
            if m.turbulence > 0. {
                let at = scale(p, m.wave_number);
                let spin = curl(v4(at, time * 3.8));
                let fine = curl(v4(scale(at, 2.07), time * 5.7));
                let factor = (v.heat * 0.7 + v.density * 0.4).min(1.);
                v.velocity = add(
                    v.velocity,
                    scale(add(spin, scale(fine, 0.42)), m.turbulence * dt * factor),
                );
            }
            if m.confinement > 0. {
                let h = g.step[0].min(g.step[1]).min(g.step[2]);
                v.velocity = add(
                    v.velocity,
                    scale(self.confine(g, i), m.confinement * h * dt),
                );
            }
            v.transport(m, dt);
            v.edge(g, i, dt * m.transport.edge_loss);
            for axis in 0..3 {
                if side(g, &self.solid, i, axis, true).is_none() {
                    v.velocity[axis] = 0.;
                }
            }
            self.scratch[i] = v;
        }
    }
    fn project(&mut self, m: &Medium, dt: f32) {
        let g = &m.grid;
        let inv = g.step.map(|h| 1. / (h * h));
        self.pressure[0].fill(0.);
        for (i, d) in self.divergence.iter_mut().enumerate() {
            *d = divergence(g, &self.solid, &self.scratch, i)
                - m.transport.expansion * self.scratch[i].burn / dt;
        }
        self.before = self.divergence.iter().map(|v| v * v).sum::<f32>().sqrt();
        for step in 0..m.iterations as usize {
            let next = 1 - step % 2;
            for i in 0..self.cells.len() {
                if self.solid[i] != 0 {
                    continue;
                }
                let mut sum = -self.divergence[i];
                let mut w = 0.;
                for (axis, &weight) in inv.iter().enumerate() {
                    for positive in [false, true] {
                        if let Some(k) = side(g, &self.solid, i, axis, positive) {
                            sum += self.pressure[step % 2][k] * weight;
                            w += weight;
                        }
                    }
                }
                let old = self.pressure[step % 2][i];
                // Weighted Jacobi damps alternating checkerboard pressure.
                self.pressure[next][i] = if w > 0. {
                    0.25 * old + 0.75 * (sum / w)
                } else {
                    0.
                };
            }
        }
        let pressure = &self.pressure[m.iterations as usize % 2];
        for (i, v) in self.scratch.iter_mut().enumerate() {
            if self.solid[i] != 0 {
                continue;
            }
            for axis in 0..3 {
                if let Some(k) = side(g, &self.solid, i, axis, true) {
                    let gradient = (pressure[k] - pressure[i]) / g.step[axis];
                    v.velocity[axis] =
                        (v.velocity[axis] - gradient).clamp(-m.speed_limit, m.speed_limit);
                }
            }
        }
        std::mem::swap(&mut self.cells, &mut self.scratch);
        self.after = (0..self.cells.len())
            .map(|i| {
                (divergence(g, &self.solid, &self.cells, i)
                    - m.transport.expansion * self.cells[i].burn / dt)
                    .powi(2)
            })
            .sum::<f32>()
            .sqrt();
    }
    pub(super) fn step(
        &mut self,
        plan: &FlowPlan,
        dt: f32,
        values: &[V4],
        particles: &mut [Particle],
        tick: u64,
    ) {
        self.couple(plan, particles, dt);
        let sources = plan.sources(values, &self.queued);
        self.queued.clear();
        let steps = plan.medium.transport.substeps;
        let delta = dt / steps as f32;
        for step in 0..steps {
            self.advect(
                &plan.medium,
                delta,
                &sources,
                (tick % 1_000_000) as f32 * dt + step as f32 * delta,
            );
            self.project(&plan.medium, delta);
        }
    }
}
