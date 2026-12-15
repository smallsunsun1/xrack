//! Fixed-tick objectives. The caller supplies the sole eligible team after
//! checking presence, line of sight, contested areas and other game rules.
use xrack_ecs::Component;

#[derive(Component, Clone, Copy, Debug, PartialEq, Eq)]
pub struct ControlPoint<T> {
    pub owner: Option<T>,
    pub capturing: Option<T>,
    pub held: u32,
    captured: bool,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Capture<T> {
    pub previous: Option<T>,
    pub owner: T,
    pub first: bool,
}

impl<T> Default for ControlPoint<T> {
    fn default() -> Self {
        Self {
            owner: None,
            capturing: None,
            held: 0,
            captured: false,
        }
    }
}
impl<T: Copy + Eq> ControlPoint<T> {
    /// None interrupts progress. A new claimant starts at one tick.
    pub fn advance(&mut self, claimant: Option<T>, duration: u32) -> Option<Capture<T>> {
        let claimant = claimant.filter(|&team| self.owner != Some(team));
        if claimant != self.capturing {
            self.held = 0;
            self.capturing = claimant;
        }
        let owner = claimant?;
        self.held = self.held.saturating_add(1);
        if self.held < duration.max(1) {
            return None;
        }
        self.capturing = None;
        self.held = 0;
        let previous = self.owner.replace(owner);
        let first = !std::mem::replace(&mut self.captured, true) && previous.is_none();
        Some(Capture {
            previous,
            owner,
            first,
        })
    }
}

/// Ordered scenarios consist of simultaneous, independently latched goals.
/// The host validates the identifiers and derives progress from simulation
/// events. A completed goal can pay its reward only once.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Mission {
    pub objective: String,
    pub target: u32,
    pub gold: u32,
}
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Campaign {
    progress: Vec<u32>,
}
impl Campaign {
    pub fn new(count: usize) -> Self {
        Self {
            progress: vec![0; count],
        }
    }
    pub fn progress(&self) -> &[u32] {
        &self.progress
    }
    /// Credit one stage. Excess progress does not transfer to the next one.
    pub fn advance(
        &mut self,
        plan: &[Mission],
        measure: impl FnOnce(&Mission, u32) -> u32,
    ) -> Option<u32> {
        let index = self.current(plan)?;
        let goal = &plan[index];
        let n = measure(goal, self.progress[index]).min(goal.target);
        self.progress[index] = n;
        (n == goal.target).then_some(goal.gold)
    }
    pub fn current(&self, plan: &[Mission]) -> Option<usize> {
        if self.progress.len() != plan.len() {
            return None;
        }
        self.progress
            .iter()
            .zip(plan)
            .position(|(&n, goal)| n < goal.target)
    }
    pub fn complete(&self, plan: &[Mission]) -> bool {
        !plan.is_empty() && plan.len() == self.progress.len() && self.current(plan).is_none()
    }
}
