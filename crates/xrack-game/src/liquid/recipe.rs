//! Small external liquid scenes. Store the initial condition and timestamped
//! inputs, never an unbounded series of meshes or simulated frames.
use super::*;

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Fill {
    pub from: [u32; 3],
    pub to: [u32; 3],
    pub velocity: V3,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub enum Source {
    Tank {
        domain: Tank,
        fill: Vec<Fill>,
        obstacles: Vec<Object>,
    },
    Shore(Basin),
}
#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Splash {
    pub tick: u32,
    pub at: V3,
    pub radius: f32,
    pub velocity: V3,
    pub volume: f32,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Recipe {
    pub source: Source,
    pub duration: u32,
    pub material: WaterSkin,
    pub splashes: Vec<Splash>,
}
#[derive(Clone)]
pub enum Reservoir {
    Flip(Box<Liquid>),
    Sea(Basin),
}
#[derive(Clone)]
pub struct Playback {
    pub water: Reservoir,
    pub cursor: u32,
    pub metric: f32,
    pub subdivisions: u32,
}
impl Recipe {
    pub fn decode(v: &[u8]) -> Result<Self, String> {
        check(v.len() <= 32 << 20, "Water scene exceeds 32 MiB")?;
        let recipe: Self = serde_json::from_slice(v).map_err(|e| e.to_string())?;
        recipe.start()?;
        Ok(recipe)
    }
    pub fn encode(&self) -> Result<Vec<u8>, String> {
        self.start()?;
        let data = serde_json::to_vec(self).map_err(|e| e.to_string())?;
        check(data.len() <= 32 << 20, "Water scene exceeds 32 MiB")?;
        Ok(data)
    }
    pub fn start(&self) -> Result<Playback, String> {
        check(
            (1..=36000).contains(&self.duration) && self.splashes.len() <= 4096,
            "Invalid water duration or input count",
        )?;
        self.material.validate()?;
        let water = match &self.source {
            Source::Tank {
                domain,
                fill,
                obstacles,
            } => {
                let mut flow = Liquid::new(*domain)?;
                check(
                    obstacles.len() <= 256 && fill.len() <= 4096,
                    "Too many liquid sources or obstacles",
                )?;
                let mut ids = std::collections::BTreeSet::new();
                for b in obstacles {
                    b.validate()?;
                    check(ids.insert(b.id), "Duplicate liquid obstacle")?;
                }
                for region in fill {
                    flow.fill(region.from, region.to, region.velocity)?;
                }
                Reservoir::Flip(Box::new(flow))
            }
            Source::Shore(b) => {
                b.validate()?;
                Reservoir::Sea(b.clone())
            }
        };
        for s in &self.splashes {
            check(
                s.tick < self.duration
                    && s.radius > 0.
                    && finite(s.radius)
                    && finite(s.volume)
                    && s.volume >= 0.
                    && s.velocity.into_iter().chain(s.at).all(finite),
                "Invalid splash input",
            )?;
            if let Reservoir::Sea(b) = &water {
                check(
                    b.cell([s.at[0], s.at[2]]).is_some(),
                    "Splash outside the basin",
                )?;
            } else {
                check(
                    s.volume == 0.,
                    "Use a fill block to add fluid to a particle tank",
                )?;
            }
        }
        Ok(Playback {
            water,
            cursor: 0,
            metric: 0.,
            subdivisions: 0,
        })
    }
}
impl Playback {
    pub fn volume(&self) -> f64 {
        match &self.water {
            Reservoir::Sea(b) => b.volume(),
            Reservoir::Flip(v) => v.volume(),
        }
    }
    pub fn seek(&mut self, asset: &Recipe, tick: u32) -> Result<(), String> {
        check(tick <= asset.duration, "Water time outside clip")?;
        if tick == self.cursor {
            return Ok(());
        }
        // The common single step without an inlet is transactional in each
        // solver. For rewinds, bursts or jumps commit only the completed seek.
        if self.cursor.checked_add(1) == Some(tick)
            && !asset.splashes.iter().any(|p| p.tick == self.cursor)
        {
            return self.run_to(asset, tick);
        }
        let mut next = if tick < self.cursor {
            asset.start()?
        } else {
            self.clone()
        };
        next.run_to(asset, tick)?;
        *self = next;
        Ok(())
    }
    fn run_to(&mut self, asset: &Recipe, tick: u32) -> Result<(), String> {
        while self.cursor < tick {
            let events = asset.splashes.iter().filter(|s| s.tick == self.cursor);
            match (&asset.source, &mut self.water) {
                (Source::Tank { obstacles, .. }, Reservoir::Flip(v)) => {
                    for s in events {
                        v.kick(s.at, s.radius, s.velocity)?;
                    }
                    let scene = obstacles
                        .iter()
                        .copied()
                        .map(|b| b.pose_at(self.cursor as f32 / 60.))
                        .collect::<Result<Vec<_>, _>>()?;
                    let report = v.step(1. / 60., &scene)?;
                    self.metric = report.divergence_after;
                    self.subdivisions = report.substeps;
                }
                (Source::Shore(_), Reservoir::Sea(b)) => {
                    for s in events {
                        b.pulse(
                            [s.at[0], s.at[2]],
                            s.radius,
                            s.volume,
                            [s.velocity[0], s.velocity[2]],
                        )?;
                    }
                    let report = b.step(1. / 60.)?;
                    self.metric = report.fastest;
                    self.subdivisions = report.substeps;
                }
                _ => return Err("Rebuild playback after replacing the water solver".into()),
            }
            self.cursor += 1;
        }
        Ok(())
    }
}
impl Liquid {
    /// A center slice uses the same density reconstruction as a planar tank.
    pub fn section(&self, index: u32, iso: f32) -> Result<Option<crate::art2d::Mesh>, String> {
        let mut t = self.state.tank;
        check(index < t.cells[2], "Outside the liquid slices")?;
        if t.dimensions() == 2 {
            return self.canvas(iso);
        }
        t.cells[2] = 1;
        t.origin[2] += index as f32 * t.spacing;
        let mut v = Self::new(t)?;
        for p in self
            .particles()
            .iter()
            .filter(|p| (t.origin[2]..t.origin[2] + t.spacing).contains(&p.position[2]))
        {
            v.add(*p)?;
        }
        v.canvas(iso)
    }
}
