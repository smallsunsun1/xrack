//! Free-surface liquid simulation in metres and seconds. A depth of one
//! selects a planar tank of unit thickness. The particle set carries mass,
//! face velocities carry momentum, and the host owns the fixed clock.
use crate::vfx::{V3, add, check, cross, dot, finite, scale, sub, unit};
use serde::{Deserialize, Serialize};
use xrack_runtime::{PhysicsWorld3D, Vector3D};
mod faces;
mod recipe;
pub use recipe::{Fill, Playback, Recipe, Reservoir, Source, Splash};
mod shallow;
mod shapes;
mod solids;
mod surface;
#[cfg(test)]
mod tests;
use faces::Grid;
pub use shallow::{Basin, Shore, WaterCell};
pub use solids::{Object, Reaction, Shape};
pub use surface::WaterSkin;

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Tank {
    pub origin: V3,
    pub cells: [u32; 3],
    pub spacing: f32,
    pub density: f32,
    pub gravity: V3,
    pub flip: f32,
    pub iterations: u32,
    pub radius: f32,
    pub damping: f32,
}
impl Default for Tank {
    fn default() -> Self {
        Self {
            origin: [0.; 3],
            cells: [48, 24, 1],
            spacing: 0.1,
            density: 1000.,
            gravity: [0., -9.81, 0.],
            flip: 0.94,
            iterations: 24,
            radius: 0.18,
            damping: 0.04,
        }
    }
}
impl Tank {
    pub fn validate(self) -> Result<(), String> {
        let n = self
            .cells
            .into_iter()
            .fold(1u64, |acc, x| acc.saturating_mul(x.into()));
        check(
            n <= 524288
                && (3..=512).contains(&self.cells[0])
                && (3..=512).contains(&self.cells[1])
                && (1..=256).contains(&self.cells[2])
                && self.origin.into_iter().all(finite)
                && self.gravity.iter().all(|g| g.abs() <= 1000.)
                && (0.005..=100.).contains(&self.spacing)
                && (0.01..=100000.).contains(&self.density)
                && (0.0..=1.).contains(&self.flip)
                && (2..=120).contains(&self.iterations)
                && (0.02..=0.45).contains(&self.radius)
                && (0.0..=20.).contains(&self.damping),
            "Invalid liquid domain",
        )
    }
    pub fn dimensions(&self) -> usize {
        if self.cells[2] == 1 { 2 } else { 3 }
    }
    pub fn max(&self) -> V3 {
        add(self.origin, self.cells.map(|v| v as f32 * self.spacing))
    }
    pub fn cell_volume(&self) -> f32 {
        self.spacing.powi(self.dimensions() as i32)
    }
    pub fn particle_mass(&self) -> f32 {
        self.density * self.cell_volume() / (1 << self.dimensions()) as f32
    }
    fn clamp(&self, p: &mut Particle) {
        let margin = self.radius * self.spacing;
        let high = self.max();
        for (k, &end) in high.iter().enumerate().take(self.dimensions()) {
            if p.position[k] < self.origin[k] + margin {
                p.position[k] = self.origin[k] + margin;
                p.velocity[k] = p.velocity[k].max(0.);
            } else if p.position[k] > end - margin {
                p.position[k] = end - margin;
                p.velocity[k] = p.velocity[k].min(0.);
            }
        }
        if self.dimensions() == 2 {
            p.position[2] = self.origin[2] + self.spacing * 0.5;
            p.velocity[2] = 0.;
        }
    }
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Particle {
    pub position: V3,
    pub velocity: V3,
    pub foam: f32,
}
#[derive(Clone, Debug)]
pub struct Report {
    pub substeps: u32,
    pub divergence_before: f32,
    pub divergence_after: f32,
    pub occupied: usize,
    pub reactions: Vec<Reaction>,
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct State {
    pub tank: Tank,
    pub particles: Vec<Particle>,
    pub tick: u64,
}
#[derive(Clone)]
pub struct Liquid {
    state: State,
    grid: Grid,
}
fn magnitude(v: V3) -> f32 {
    dot(v, v).sqrt()
}
impl Liquid {
    pub fn new(tank: Tank) -> Result<Self, String> {
        tank.validate()?;
        Ok(Self {
            state: State {
                tank,
                particles: vec![],
                tick: 0,
            },
            grid: Grid::new(tank),
        })
    }
    pub fn restore(input: State) -> Result<Self, String> {
        let mut layer = Self::new(input.tank)?;
        check(
            input.particles.len() <= 1_048_576,
            "Too many liquid particles",
        )?;
        for p in &input.particles {
            check(
                p.position.into_iter().chain(p.velocity).all(finite)
                    && (0.0..=1.).contains(&p.foam)
                    && (0..3).all(|i| {
                        p.position[i] >= input.tank.origin[i]
                            && p.position[i] <= input.tank.max()[i]
                    }),
                "Invalid liquid checkpoint",
            )?;
        }
        layer.state = input;
        Ok(layer)
    }
    pub fn state(&self) -> &State {
        &self.state
    }
    pub fn particles(&self) -> &[Particle] {
        &self.state.particles
    }
    pub fn volume(&self) -> f64 {
        self.state.particles.len() as f64 * f64::from(self.state.tank.cell_volume())
            / (1 << self.state.tank.dimensions()) as f64
    }
    pub fn add(&mut self, mut p: Particle) -> Result<(), String> {
        check(
            p.position.into_iter().chain(p.velocity).all(finite)
                && (0.0..=1.).contains(&p.foam)
                && self.particles().len() < 1_048_576,
            "Invalid particle or liquid capacity",
        )?;
        self.state.tank.clamp(&mut p);
        self.state.particles.push(p);
        Ok(())
    }
    /// Stratified seeds, two per active axis. Bounds are half open cell indices.
    pub fn fill(&mut self, lo: [u32; 3], hi: [u32; 3], velocity: V3) -> Result<usize, String> {
        let t = self.state.tank;
        check(
            (0..3).all(|k| lo[k] < hi[k] && hi[k] <= t.cells[k])
                && velocity.into_iter().all(finite),
            "Invalid fluid fill",
        )?;
        let per = 1 << t.dimensions();
        let n = (0..3).map(|k| (hi[k] - lo[k]) as usize).product::<usize>() * per;
        check(n + self.particles().len() <= 1_048_576, "Too much liquid")?;
        for z in lo[2]..hi[2] {
            for y in lo[1]..hi[1] {
                for x in lo[0]..hi[0] {
                    for i in 0..per {
                        let position = std::array::from_fn(|k| {
                            t.origin[k]
                                + t.spacing
                                    * ([x, y, z][k] as f32 + 0.25 + ((i >> k) & 1) as f32 * 0.5)
                        });
                        self.add(Particle {
                            position,
                            velocity,
                            foam: 0.,
                        })?;
                    }
                }
            }
        }
        Ok(n)
    }
    pub fn kick(&mut self, center: V3, radius: f32, delta: V3) -> Result<usize, String> {
        check(
            center.into_iter().chain(delta).all(finite) && finite(radius) && radius > 0.,
            "Invalid liquid impulse",
        )?;
        let mut n = 0;
        for p in &mut self.state.particles {
            let t = 1. - magnitude(sub(p.position, center)) / radius;
            if t > 0. {
                p.velocity = add(p.velocity, scale(delta, t));
                p.foam = (p.foam + t).min(1.);
                n += 1;
            }
        }
        Ok(n)
    }
    /// One host tick. Velocity controls CFL subdivision. The output includes
    /// pressure loads and momentum from direct particle contacts.
    pub fn step(&mut self, seconds: f32, bodies: &[Object]) -> Result<Report, String> {
        let t = self.state.tank;
        check(
            (1e-6..=0.25).contains(&seconds) && bodies.len() <= 256 && self.state.tick < u64::MAX,
            "Invalid liquid step",
        )?;
        let mut seen = std::collections::BTreeSet::new();
        let mut speed = self
            .particles()
            .iter()
            .map(|p| magnitude(p.velocity))
            .fold(0., f32::max);
        for b in bodies {
            b.validate()?;
            b.pose_at(seconds)?;
            check(seen.insert(b.id), "Repeated obstacle ID")?;
            speed = speed.max(magnitude(b.velocity) + magnitude(b.spin) * b.extent());
        }
        let steps = (((speed + magnitude(t.gravity) * seconds) * seconds / (t.spacing * 0.48))
            .ceil() as u32)
            .max(1);
        check(steps <= 64, "Liquid step too large for grid spacing")?;
        let dt = seconds / steps as f32;
        let mut out = Report {
            substeps: steps,
            divergence_before: 0.,
            divergence_after: 0.,
            occupied: 0,
            reactions: bodies.iter().map(Reaction::new).collect(),
        };
        let mut moving = bodies.to_vec();
        for substep in 0..steps {
            for (k, body) in moving.iter_mut().enumerate() {
                *body = bodies[k].pose_at(dt * substep as f32)?;
            }
            self.grid.deposit(&self.state.particles, &moving);
            self.grid.project(&moving, dt, &mut out);
            self.grid
                .transfer(&mut self.state.particles, &moving, dt, &mut out);
        }
        self.state.tick += 1;
        Ok(out)
    }
    /// Synchronize with the same Rapier world as fracture shards. Apply
    /// reactions before the caller steps the world once.
    pub fn coupled(
        &mut self,
        world: &PhysicsWorld3D,
        objects: &[(i64, Shape)],
        dt: f32,
    ) -> Result<Report, String> {
        let bodies = objects
            .iter()
            .map(|(i, shape)| Object::sample(world, *i, *shape))
            .collect::<Result<Vec<_>, _>>()?;
        let report = self.step(dt, &bodies)?;
        for response in &report.reactions {
            if world.is_dynamic(response.body) {
                response.apply(world)?;
            }
        }
        Ok(report)
    }
}
