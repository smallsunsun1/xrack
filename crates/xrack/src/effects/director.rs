//! Scene-wide quality admission, asynchronous feedback and per-instance
//! inspection. A player belongs to one source but can have multiple views.
use super::{Backend, Player, SlotSample, fx};
use std::collections::{BTreeMap, VecDeque};

#[derive(Clone, Debug)]
pub struct SceneStats {
    pub source: fx::Source,
    pub name: String,
    pub backend: Option<Backend>,
    pub target: u64,
    pub committed: u64,
    pub bytes: u64,
    pub allowance: Option<fx::Allowance>,
    pub dropped: usize,
    pub observed: Option<SlotSample>,
}
/// One host update, including all views, even if no geometry was visible.
/// Player readback remains tagged with its own committed tick.
#[derive(Clone, Debug)]
pub struct SceneFrame {
    pub serial: u64,
    pub delivery: fx::Delivery,
    pub feedback_events: usize,
    pub elapsed_ms: Option<f32>,
    pub rows: Vec<SceneStats>,
}
struct Instance {
    player: Player,
    name: String,
    game: bool,
    bytes: u64,
    demand: fx::Demand,
    observed: Option<SlotSample>,
    allowance: Option<fx::Allowance>,
}
pub struct Director {
    pub governor: fx::Governor,
    instances: BTreeMap<fx::Source, Instance>,
    frame: u64,
    history: VecDeque<SceneFrame>,
    watches: BTreeMap<fx::Source, u32>,
    pub history_limit: usize,
}
impl Director {
    pub fn new(governor: fx::Governor) -> Self {
        Self {
            governor,
            instances: Default::default(),
            frame: 0,
            history: Default::default(),
            watches: Default::default(),
            history_limit: 120,
        }
    }
    pub fn attach(
        &mut self,
        source: fx::Source,
        name: &str,
        player: Player,
        bus: Option<&mut fx::Bus>,
    ) -> Result<(), String> {
        if self.instances.contains_key(&source)
            || name.trim().is_empty()
            || self.instances.len() >= 4096
            || self
                .instances
                .values()
                .any(|v| v.player.shares_clock(&player))
        {
            return Err("A scene source must own a unique player and name".into());
        }
        let game = bus.is_some();
        let (demand, bytes) = player.demand(source)?;
        if let Some(bus) = bus {
            if bus.program(source).is_some() {
                return Err("Effect source is already bound".into());
            }
            player.bind_bus(bus, source, 16)?;
        }
        self.instances.insert(
            source,
            Instance {
                player,
                name: name.to_owned(),
                demand,
                game,
                bytes,
                observed: None,
                allowance: None,
            },
        );
        Ok(())
    }
    pub fn detach(&mut self, source: fx::Source, bus: &mut fx::Bus) -> Option<Player> {
        let system = self.instances.remove(&source)?;
        self.watches.remove(&source);
        if system.game {
            bus.remove(source);
            system.player.feedback(0);
        }
        Some(system.player)
    }
    pub fn visibility(
        &mut self,
        source: fx::Source,
        priority: i32,
        coverage: f32,
        distance: f32,
        visible: bool,
    ) -> Result<(), String> {
        if !(0.0..=1.).contains(&coverage) || !distance.is_finite() || distance < 0. {
            return Err("Invalid scene visibility".into());
        }
        let d = &mut self
            .instances
            .get_mut(&source)
            .ok_or("Unknown effect")?
            .demand;
        d.priority = priority;
        d.coverage = coverage;
        d.distance = distance;
        d.visible = visible;
        Ok(())
    }
    pub fn watch(&mut self, source: fx::Source, slot: Option<u32>) -> Result<(), String> {
        let s = self.instances.get_mut(&source).ok_or("Unknown effect")?;
        if let Some(index) = slot {
            if index >= s.demand.particles {
                return Err("Particle slot out of range".into());
            }
            self.watches.insert(source, index);
        } else {
            self.watches.remove(&source);
        }
        s.observed = None;
        Ok(())
    }
    /// Call once on the game clock. The feedback stream remains asynchronous
    /// and each target tick is committed only once by its first active view.
    pub fn frame(
        &mut self,
        bus: &mut fx::Bus,
        elapsed_ms: Option<f32>,
    ) -> Result<fx::Allocation, String> {
        self.governor.observe(elapsed_ms)?;
        let delivery = bus.dispatch();
        let mut feedback_events = 0;
        for (&id, v) in &mut self.instances {
            if v.game {
                feedback_events += v.player.exchange(bus, id)?;
            }
            let (live, baked) = v.player.requirements();
            v.demand.interactive = live || v.game;
            v.demand.baked = baked;
        }
        let plan = self.governor.assign(
            &self
                .instances
                .values()
                .map(|v| v.demand)
                .collect::<Vec<_>>(),
        )?;
        let mut rows = vec![];
        for (&id, v) in &mut self.instances {
            let choice = plan.choices[&id];
            v.player.apply_budget(Some(choice))?;
            v.allowance = Some(choice);
            let watch = self.watches.get(&id).copied();
            if v.player.backend().is_none()
                || v.observed.is_some_and(|s| s.tick > v.player.target())
            {
                v.observed = None;
            }
            if let Some(observed) = v.player.sample_slot(watch)?
                && observed.slot == watch
                && observed.tick <= v.player.target()
            {
                v.observed = Some(observed);
            }
            rows.push(SceneStats {
                source: id,
                name: v.name.clone(),
                backend: v.player.backend(),
                target: v.player.target(),
                committed: v.player.simulated(),
                bytes: v.bytes,
                allowance: v.allowance,
                dropped: v.player.dropped_captures(),
                observed: v.observed,
            });
        }
        self.frame = self.frame.saturating_add(1);
        self.history.push_back(SceneFrame {
            serial: self.frame,
            delivery,
            feedback_events,
            elapsed_ms,
            rows,
        });
        let limit = self
            .history_limit
            .clamp(1, 1024)
            .min(65536 / self.instances.len().max(1));
        while self.history.len() > limit {
            self.history.pop_front();
        }
        Ok(plan)
    }
    /// Zero selects the newest committed update. Clone a frame to pin a
    /// read-only inspection without stopping the live game.
    pub fn capture(&self, frames_ago: usize) -> Option<&SceneFrame> {
        self.history.iter().rev().nth(frames_ago)
    }
    pub fn clear_history(&mut self) {
        self.history.clear();
        for instance in self.instances.values_mut() {
            instance.observed = None;
        }
    }
    pub fn rows(&self, frames_ago: usize) -> &[SceneStats] {
        self.capture(frames_ago).map_or(&[], |p| p.rows.as_slice())
    }
    pub fn find(&self, query: &str, frames_ago: usize) -> Vec<&SceneStats> {
        let term = query.to_lowercase();
        self.rows(frames_ago)
            .iter()
            .filter(|r| r.name.to_lowercase().contains(&term))
            .collect()
    }
}
