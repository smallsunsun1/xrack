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

use xrack_ecs::{Entity, Reflect, Schedule, Stage, System};

/// An ordered chain credited from committed ECS events. Only the objective
/// that was current at the start of a tick receives credit that tick.
#[derive(Reflect, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Objective {
    #[default]
    Defeat,
    Cast,
    Collect(#[inspect(min = 1)] u32),
}

#[derive(Reflect, Clone, Debug)]
pub struct QuestStage {
    pub objective: Objective,
    #[inspect(min = 1)]
    pub target: u32,
    /// Empty means no reward. Named facts can advance dialogue or a cutscene.
    pub fact: String,
    pub award: i64,
}
impl Default for QuestStage {
    fn default() -> Self {
        Self {
            objective: Objective::Defeat,
            target: 1,
            fact: String::new(),
            award: 0,
        }
    }
}

#[derive(Component, Reflect, Clone, Debug, Default)]
pub struct QuestLog {
    pub stages: Vec<QuestStage>,
    pub stage: u32,
    pub progress: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct QuestAdvanced {
    pub actor: Entity,
    pub completed: u32,
    pub finished: bool,
}

impl QuestLog {
    pub fn valid(&self) -> bool {
        self.stages.len() <= 256
            && self.stages.iter().all(|s| {
                s.target > 0
                    && s.objective != Objective::Collect(0)
                    && (s.award == 0 || !s.fact.trim().is_empty())
            })
            && (self.stage as usize) <= self.stages.len()
            && self
                .stages
                .get(self.stage as usize)
                .map_or(self.progress == 0, |s| self.progress < s.target)
    }
}

pub(crate) fn install_quests(schedule: &mut Schedule) {
    use crate::{
        activity::Facts,
        combat::{CombatEvent, SkillActivation},
        inventory::LootEvent,
    };
    schedule.system(
        "activity.quests",
        &[],
        System::write(|world, out| {
            if world.query::<QuestLog>().next().is_none() {
                return;
            }
            let mut credits = Vec::new();
            for &event in world.current_events::<CombatEvent>() {
                if let CombatEvent::Defeated { source, .. } = event {
                    credits.push((source, Objective::Defeat, 1u32));
                }
            }
            for event in world.current_events::<SkillActivation>() {
                credits.push((event.source, Objective::Cast, 1));
            }
            for drop in world
                .current_events::<LootEvent>()
                .iter()
                .filter(|e| e.result.is_ok())
            {
                credits.push((drop.recipient, Objective::Collect(drop.item.id), drop.count));
            }
            let mut rewarded = std::collections::BTreeSet::new();
            for (actor, objective, amount) in credits {
                if rewarded.contains(&actor) {
                    continue;
                }
                let Some(log) = world.get_mut::<QuestLog>(actor) else {
                    continue;
                };
                let Some(stage) = log.stages.get(log.stage as usize) else {
                    continue;
                };
                if stage.objective != objective || !log.valid() {
                    continue;
                }
                log.progress = log.progress.saturating_add(amount).min(stage.target);
                if log.progress != stage.target {
                    continue;
                }
                let (name, amount) = (stage.fact.clone(), stage.award);
                let completed = log.stage;
                log.stage += 1;
                log.progress = 0;
                let finished = log.stage as usize == log.stages.len();
                if amount != 0
                    && let Some(facts) = world.resource_mut::<Facts>()
                {
                    facts.set(&name, facts.value(&name).saturating_add(amount));
                }
                rewarded.insert(actor);
                out.send(QuestAdvanced {
                    actor,
                    completed,
                    finished,
                });
            }
        })
        .in_stage(Stage::PostUpdate),
    );
}
