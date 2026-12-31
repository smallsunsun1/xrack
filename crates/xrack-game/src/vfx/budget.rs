//! Admission control for multiple effects. A smaller allowance gates new
//! births without killing existing particles, resetting trails or dropping
//! their final signals. Size the physical pools in Limits at load time.
use super::*;
use std::cmp::Reverse;

#[derive(Clone, Copy, Debug)]
pub struct Demand {
    pub source: Source,
    pub priority: i32,
    pub distance: f32,
    pub coverage: f32,
    pub visible: bool,
    /// Reserve for feedback and game interactions before decorative work.
    pub interactive: bool,
    pub baked: bool,
    pub particles: u32,
    pub cells: usize,
}
impl Demand {
    pub fn new(source: Source, program: &Compiled) -> Self {
        Self {
            source,
            priority: 0,
            distance: 0.,
            coverage: 1.,
            visible: true,
            interactive: false,
            baked: false,
            particles: program.count,
            cells: program.flow.as_ref().map_or(0, |f| f.cells),
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Representation {
    Live,
    Sheet,
    Hidden,
}
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Allowance {
    pub representation: Representation,
    pub slots: u32,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Admission {
    Required,
    Visible,
    Reduced,
    OutsideView,
    VolumeBudget,
    ParticleBudget,
}
#[derive(Clone, Debug)]
pub struct Allocation {
    pub reasons: BTreeMap<Source, Admission>,
    pub choices: BTreeMap<Source, Allowance>,
    pub particles: u64,
    pub cells: u64,
    /// Mandatory effects can exceed the decorative budget. Surface this to
    /// the inspector rather than silently replacing collision producers.
    pub excess: [u64; 2],
}
pub struct Governor {
    pub particles: u32,
    pub volume_cells: usize,
    pub target_ms: f32,
    smooth: Option<f32>,
    bad: u8,
    good: u8,
    cooldown: u8,
    level: u8,
}
impl Governor {
    pub fn new(particles: u32, volume_cells: usize, target_ms: f32) -> Result<Self, String> {
        check(
            (1.0..=250.).contains(&target_ms),
            "Invalid effect frame budget",
        )?;
        Ok(Self {
            particles,
            volume_cells,
            target_ms,
            smooth: None,
            bad: 0,
            good: 0,
            cooldown: 0,
            level: 4,
        })
    }
    pub fn fraction(&self) -> f32 {
        self.level as f32 / 4.
    }
    /// Advance from the host's last completed GPU measurement. A missing
    /// measurement leaves the previous level in force.
    pub fn observe(&mut self, elapsed_ms: Option<f32>) -> Result<(), String> {
        let Some(ms) = elapsed_ms else { return Ok(()) };
        check(
            ms.is_finite() && ms >= 0. && self.target_ms > 0. && self.target_ms.is_finite(),
            "Invalid effect timing",
        )?;
        let ratio = ms / self.target_ms;
        let smoothed = self.smooth.map_or(ratio, |old| old + (ratio - old) * 0.2);
        self.smooth = Some(smoothed);
        if self.cooldown != 0 {
            self.cooldown -= 1;
            return Ok(());
        }
        self.bad = if smoothed > 1.06 {
            self.bad.saturating_add(1)
        } else {
            0
        };
        self.good = if smoothed < 0.82 {
            self.good.saturating_add(1)
        } else {
            0
        };
        if self.bad >= 6 || self.good >= 60 {
            self.level = if self.bad >= 6 {
                self.level.saturating_sub(1).max(1)
            } else {
                (self.level + 1).min(4)
            };
            self.good = 0;
            self.bad = 0;
            self.cooldown = 18;
        }
        Ok(())
    }
    pub fn assign(&self, requests: &[Demand]) -> Result<Allocation, String> {
        let mut ranked = requests.to_vec();
        for r in &ranked {
            check(
                (0.0..=1.).contains(&r.coverage)
                    && finite(r.distance)
                    && r.distance >= 0.
                    && r.particles <= MAX_PARTICLES
                    && r.cells <= 2_097_152,
                "Invalid effect demand",
            )?;
        }
        ranked.sort_by(|a, b| {
            b.interactive
                .cmp(&a.interactive)
                .then(b.priority.cmp(&a.priority))
                .then_with(|| {
                    (b.coverage / (1. + b.distance)).total_cmp(&(a.coverage / (1. + a.distance)))
                })
                .then(a.source.cmp(&b.source))
        });
        let max_slots = u64::from(self.particles) * u64::from(self.level) / 4;
        let max_cells = (self.volume_cells as u64).saturating_mul(u64::from(self.level)) / 4;
        let (mut particles, mut cells) = (0u64, 0u64);
        let mut choices = BTreeMap::new();
        let mut reasons = BTreeMap::new();
        for item in ranked {
            let need = item.cells as u64;
            let free = max_slots.saturating_sub(particles);
            let requested = u64::from(item.particles);
            let slots = if item.interactive {
                requested
            } else {
                requested.min(free)
            };
            let fallback = if item.baked {
                Representation::Sheet
            } else {
                Representation::Hidden
            };
            let (representation, reason) = if item.interactive {
                (Representation::Live, Admission::Required)
            } else if !item.visible || item.coverage == 0. {
                (Representation::Hidden, Admission::OutsideView)
            } else if need > max_cells.saturating_sub(cells) {
                (fallback, Admission::VolumeBudget)
            } else if slots == 0 && need == 0 || item.baked && slots * 4 < requested {
                (fallback, Admission::ParticleBudget)
            } else if slots < requested {
                (Representation::Live, Admission::Reduced)
            } else {
                (Representation::Live, Admission::Visible)
            };
            reasons.insert(item.source, reason);
            let admitted = if representation == Representation::Live {
                particles += slots;
                cells += need;
                slots as u32
            } else {
                0
            };
            check(
                choices
                    .insert(
                        item.source,
                        Allowance {
                            slots: admitted,
                            representation,
                        },
                    )
                    .is_none(),
                "Duplicate effect source in budget",
            )?;
        }
        Ok(Allocation {
            reasons,
            choices,
            particles,
            cells,
            excess: [
                particles.saturating_sub(max_slots),
                cells.saturating_sub(max_cells),
            ],
        })
    }
}
impl Compiled {
    pub fn admissions(&self, mut slots: u32) -> Vec<u32> {
        let mut rank = (0..self.emitters.len()).collect::<Vec<_>>();
        rank.sort_by_key(|&i| Reverse(self.emitters[i].layer.priority));
        let mut result = vec![0; rank.len()];
        for i in rank {
            result[i] = slots.min(self.emitters[i].count);
            slots -= result[i];
        }
        result
    }
    /// Approximate committed storage without compiled shaders, imported
    /// textures and per-frame staging.
    pub fn storage_bytes(&self) -> u64 {
        u64::from(self.count) * (EVENT_WORDS as u64 * 4 + 16)
            + u64::from(self.event_capacity) * EVENT_WORDS as u64 * 4
            + self.trail_points as u64 * 16
            + self.flow.as_ref().map_or(0, |f| {
                f.cells as u64
                    * (32 * 2 + 8 + 8 + 24 + if f.medium.confinement > 0. { 16 } else { 0 })
            })
    }
}
