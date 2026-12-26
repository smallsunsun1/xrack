//! Fixed-rate clock domains for authored hierarchies. Clocks advance once
//! before movement and script evaluation. No accumulated catch-up on resume.
use super::*;
use xrack_ecs::Entity;

#[derive(Default, Clone, Copy, Debug, PartialEq, Eq, Reflect)]
pub enum TimeMode {
    #[default]
    Inherit,
    Always,
    WhenParentPaused,
    Disabled,
}
#[derive(Clone, Copy, Debug, Component, Reflect)]
pub struct TimeDomain {
    pub mode: TimeMode,
    pub paused: bool,
    #[inspect(min = 0, max = 400)]
    pub percent: u16,
}
impl Default for TimeDomain {
    fn default() -> Self {
        Self {
            mode: TimeMode::Inherit,
            paused: false,
            percent: 100,
        }
    }
}
/// Snapshot for custom systems. Absence means the regular world clock.
#[derive(Clone, Copy, Debug, Component, PartialEq, Eq)]
pub struct LocalStep {
    pub tick: u64,
    /// Local fixed steps due on this world pulse. The composed budget is eight.
    pub steps: u8,
    pub advances: bool,
    pub paused: bool,
}
impl LocalStep {
    pub fn count(world: &World, entity: Entity) -> u8 {
        world.get::<Self>(entity).map_or(1, |s| s.steps)
    }
    pub fn active(world: &World, entity: Entity) -> bool {
        world.get::<Self>(entity).is_none_or(|c| c.advances)
    }
    pub fn frame(world: &World, entity: Entity, global: u64) -> u64 {
        world.get::<Self>(entity).map_or(global, |c| c.tick)
    }
}

impl SceneTime {
    pub(super) fn domains(&mut self, world: &mut World, global: u64, advance: bool) {
        let mut roots = Vec::new();
        for (id, _) in world.query::<TimeDomain>() {
            let mut ancestor = world.parent(id);
            while let Some(parent) = ancestor {
                if world.has::<TimeDomain>(parent) {
                    break;
                }
                ancestor = world.parent(parent);
            }
            if ancestor.is_none() {
                roots.push(id);
            }
        }
        if roots.is_empty() && self.clocks.is_empty() && world.query::<LocalStep>().next().is_none()
        {
            return;
        }
        let mut remaining: std::collections::BTreeSet<_> =
            world.query::<LocalStep>().map(|(e, _)| e).collect();
        let mut live = std::collections::BTreeSet::new();
        let base = LocalStep {
            tick: global,
            steps: u8::from(advance),
            advances: advance,
            paused: false,
        };
        let mut todo: Vec<_> = roots.into_iter().map(|e| (e, base)).collect();
        while let Some((e, parent)) = todo.pop() {
            let mut step = parent;
            if let Some(domain) = world.get::<TimeDomain>(e)
                && let Some(placement) = world.get::<Placement>(e)
            {
                let (pulses, blocked) = match domain.mode {
                    TimeMode::Always => (1, false),
                    TimeMode::Disabled => (0, true),
                    TimeMode::WhenParentPaused => (1, !parent.paused),
                    TimeMode::Inherit => (parent.steps, parent.paused),
                };
                live.insert(placement.id);
                let (ticks, phase) = self.clocks.entry(placement.id).or_default();
                let paused = domain.paused || domain.percent == 0 || blocked;
                let rate = if advance && !paused {
                    u16::from(pulses) * domain.percent.min(400)
                } else {
                    0
                };
                let total = u16::from(*phase) + rate;
                *phase = (total % 100) as u8;
                let steps = (total / 100).min(8) as u8;
                *ticks = ticks.saturating_add(u64::from(steps));
                step = LocalStep {
                    tick: *ticks,
                    steps,
                    advances: steps != 0,
                    paused,
                };
            }
            remaining.remove(&e);
            if world.get::<LocalStep>(e) != Some(&step) {
                let _ = world.insert(e, step);
            }
            todo.extend(world.children(e).iter().map(|&child| (child, step)));
        }
        for e in remaining {
            world.remove::<LocalStep>(e);
        }
        self.clocks.retain(|id, _| live.contains(id));
    }
}
