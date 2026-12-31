//! Scene-wide quality admission, asynchronous feedback and per-instance
//! inspection. A player belongs to one source but can have multiple views.
use super::{Backend, Player, SlotSample, fx};
use std::collections::{BTreeMap, VecDeque};

#[derive(Clone, Debug)]
pub struct SceneStats {
    pub resource: String,
    pub cameras: Vec<String>,
    pub emitters: std::sync::Arc<[EmitterStats]>,
    pub reason: fx::Admission,
    pub requested: u32,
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
#[derive(Clone, Debug)]
pub struct EmitterStats {
    pub physical: u32,
    pub name: String,
    pub slots: u32,
    pub requested: u32,
    pub channels: Vec<String>,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Diagnosis {
    MissingAsset(String),
    NoInstance,
    NoEvent,
    NotSubscribed,
    OutsideBounds,
    NoCapacity,
    Disabled,
    Culled,
    Reduced,
    Sheet,
    AwaitingSimulation,
    AwaitingReadback,
    Delivered,
    TraceTruncated,
}
#[derive(Default)]
pub struct TraceFilter<'a> {
    pub resource: Option<&'a str>,
    pub camera: Option<&'a str>,
    pub emitter: Option<&'a str>,
    pub channel: Option<&'a str>,
    pub source: Option<fx::Source>,
}
/// One host update, including all views, even if no geometry was visible.
/// Player readback remains tagged with its own committed tick.
#[derive(Clone, Debug)]
pub struct SceneFrame {
    pub trace: Vec<fx::TraceDelivery>,
    pub omitted: u32,
    pub problems: BTreeMap<fx::Source, String>,
    pub serial: u64,
    pub delivery: fx::Delivery,
    pub feedback_events: usize,
    pub elapsed_ms: Option<f32>,
    pub rows: Vec<SceneStats>,
}
impl SceneFrame {
    pub fn matching(&self, query: TraceFilter<'_>) -> Vec<&SceneStats> {
        let has = |value: &str, filter: Option<&str>| {
            filter.is_none_or(|q| value.to_lowercase().contains(&q.to_lowercase()))
        };
        self.rows
            .iter()
            .filter(|row| {
                query.source.is_none_or(|id| id == row.source)
                    && has(&row.resource, query.resource)
                    && query
                        .camera
                        .is_none_or(|_| row.cameras.iter().any(|c| has(c, query.camera)))
                    && (query.emitter.is_none() && query.channel.is_none()
                        || row.emitters.iter().any(|v| {
                            has(&v.name, query.emitter)
                                && query.channel.is_none_or(|_| {
                                    v.channels.iter().any(|c| has(c, query.channel))
                                })
                        }))
            })
            .collect()
    }
    pub fn diagnose(&self, source: fx::Source, channel: &str) -> Diagnosis {
        use Diagnosis::*;
        if let Some(e) = self.problems.get(&source) {
            return MissingAsset(e.clone());
        }
        let Some(row) = self.rows.iter().find(|v| v.source == source) else {
            return NoInstance;
        };
        let mut listeners = row
            .emitters
            .iter()
            .filter(|s| s.channels.iter().any(|c| c == channel))
            .peekable();
        if listeners.peek().is_none() {
            return NotSubscribed;
        }
        let mut heard = false;
        let mut other = false;
        let mut outside = false;
        for item in self.trace.iter().filter(|v| v.channel == channel) {
            if item.receiver.is_some_and(|v| v != source) {
                other = true;
                continue;
            }
            match item.status {
                fx::DeliveryStatus::NoListener => return NotSubscribed,
                fx::DeliveryStatus::OutsideBounds => outside = true,
                fx::DeliveryStatus::Unavailable => return NoInstance,
                fx::DeliveryStatus::Capacity => return NoCapacity,
                fx::DeliveryStatus::Delivered => heard = true,
            }
        }
        if !heard {
            return if self.omitted > 0 {
                TraceTruncated
            } else if outside || other {
                OutsideBounds
            } else {
                NoEvent
            };
        }
        if let Some(choice) = row.allowance {
            match choice.representation {
                fx::Representation::Hidden => return Culled,
                fx::Representation::Sheet => return Sheet,
                _ => {}
            }
        }
        if listeners.all(|v| v.slots == 0) {
            return Disabled;
        }
        if row.reason == fx::Admission::Reduced {
            return Reduced;
        }
        if row.committed < row.target {
            return AwaitingSimulation;
        }
        if row.observed.is_none_or(|v| v.tick < row.committed) {
            return AwaitingReadback;
        }
        Delivered
    }
}
struct Instance {
    resource: String,
    cameras: BTreeMap<String, (f32, f32, bool)>,
    program: std::sync::Arc<fx::Compiled>,
    metadata: std::sync::Arc<[EmitterStats]>,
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
    problems: BTreeMap<fx::Source, String>,
    arrivals: Vec<fx::TraceDelivery>,
    pooled: fx::Delivery,
    omitted: u32,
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
            problems: BTreeMap::new(),
            arrivals: Vec::new(),
            pooled: Default::default(),
            omitted: 0,
        }
    }
    pub fn contains(&self, id: fx::Source) -> bool {
        self.instances.contains_key(&id)
    }
    pub fn players(&self) -> impl Iterator<Item = (fx::Source, &Player)> {
        self.instances.iter().map(|(&id, s)| (id, &s.player))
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
        let program = player.program()?;
        let demand = fx::Demand::new(source, &program);
        let bytes = program.storage_bytes();
        let metadata = Self::describe(&program, program.count);
        if let Some(bus) = bus {
            if bus.program(source).is_some() {
                return Err("Effect source is already bound".into());
            }
            player.bind_bus(bus, source, 16)?;
        }
        self.problems.remove(&source);
        self.instances.insert(
            source,
            Instance {
                program,
                metadata,
                resource: name.into(),
                cameras: BTreeMap::new(),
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
    fn describe(program: &fx::Compiled, slots: u32) -> std::sync::Arc<[EmitterStats]> {
        let counts = program.admissions(slots);
        program
            .emitters
            .iter()
            .zip(counts)
            .map(|(e, n)| EmitterStats {
                name: e.layer.name.clone(),
                physical: e.count,
                requested: e.layer.capacity,
                slots: n,
                channels: program
                    .channels
                    .iter()
                    .filter(|k| {
                        program
                            .signal(&fx::Signal::Channel((*k).clone()))
                            .is_some_and(|mask| {
                                e.links
                                    .iter()
                                    .any(|r| r.from.is_none() && r.mask & mask != 0)
                            })
                    })
                    .cloned()
                    .collect(),
            })
            .collect()
    }
    pub fn resource(&mut self, id: fx::Source, key: &str) -> Result<(), String> {
        if key.is_empty() || key.len() > 1024 {
            return Err("Invalid effect asset key".into());
        }
        self.instances
            .get_mut(&id)
            .ok_or("Unknown effect")?
            .resource = key.to_string();
        Ok(())
    }
    pub fn missing(&mut self, id: fx::Source, error: Option<&str>) {
        if let Some(msg) = error {
            if self.problems.len() < 4096 {
                self.problems.insert(id, msg.chars().take(512).collect());
            }
        } else {
            self.problems.remove(&id);
        }
    }
    /// Replace all views together. A second camera does not spawn another
    /// listener or advance the effect playhead.
    pub fn views(
        &mut self,
        id: fx::Source,
        priority: i32,
        views: &[(&str, f32, f32, bool)],
    ) -> Result<(), String> {
        let mut all = BTreeMap::new();
        if views.len() > 64 {
            return Err("Too many effect views".into());
        }
        let (mut coverage, mut distance) = (0f32, 1e7f32);
        for &(key, area, d, visible) in views {
            if key.is_empty()
                || key.len() > 256
                || !(0.0..=1.).contains(&area)
                || !(0.0..=1e7).contains(&d)
                || all.insert(key.to_owned(), (area, d, visible)).is_some()
            {
                return Err("Invalid or duplicate effect camera".into());
            }
            if visible {
                coverage = coverage.max(area);
                distance = distance.min(d);
            }
        }
        self.visibility(id, priority, coverage, distance, coverage > 0.)?;
        self.instances.get_mut(&id).ok_or("Unknown effect")?.cameras = all;
        Ok(())
    }
    pub(super) fn trace(&mut self, v: fx::TraceDelivery) {
        self.pooled.messages = self.pooled.messages.saturating_add(1);
        if v.status == fx::DeliveryStatus::Delivered {
            self.pooled.delivered = self.pooled.delivered.saturating_add(1);
        } else {
            self.pooled.skipped = self.pooled.skipped.saturating_add(1);
        }
        self.retain_trace(v);
    }
    fn retain_trace(&mut self, v: fx::TraceDelivery) {
        if self.arrivals.len() < 2048 {
            self.arrivals.push(v);
        } else {
            self.omitted = self.omitted.saturating_add(1);
        }
    }
    pub fn detach(&mut self, source: fx::Source, bus: &mut fx::Bus) -> Option<Player> {
        let system = self.instances.remove(&source)?;
        self.problems.remove(&source);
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
        let mut delivery = bus.dispatch();
        let pooled = std::mem::take(&mut self.pooled);
        delivery.batches = delivery
            .batches
            .saturating_add(u32::from(pooled.messages > 0));
        delivery.messages = delivery.messages.saturating_add(pooled.messages);
        delivery.delivered = delivery.delivered.saturating_add(pooled.delivered);
        delivery.skipped = delivery.skipped.saturating_add(pooled.skipped);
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
            if v.allowance
                .is_none_or(|before| before.slots != choice.slots)
            {
                v.metadata = Self::describe(&v.program, choice.slots);
            }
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
                resource: v.resource.clone(),
                cameras: v.cameras.keys().cloned().collect(),
                emitters: v.metadata.clone(),
                reason: plan.reasons[&id],
                requested: v.demand.particles,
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
        for delivery in &bus.spatial.trace {
            self.retain_trace(delivery.clone());
        }
        self.history.push_back(SceneFrame {
            trace: std::mem::take(&mut self.arrivals),
            problems: self.problems.clone(),
            omitted: std::mem::take(&mut self.omitted).saturating_add(bus.spatial.omitted),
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
        self.arrivals.clear();
        self.pooled = Default::default();
        self.omitted = 0;
        for instance in self.instances.values_mut() {
            instance.observed = None;
        }
    }
    pub fn rows(&self, frames_ago: usize) -> &[SceneStats] {
        self.capture(frames_ago).map_or(&[], |p| p.rows.as_slice())
    }
    /// Search instance labels. Use SceneFrame::matching for emitter,
    /// resource, channel, source and camera filters.
    pub fn find(&self, query: &str, frames_ago: usize) -> Vec<&SceneStats> {
        let term = query.to_lowercase();
        self.rows(frames_ago)
            .iter()
            .filter(|r| r.name.to_lowercase().contains(&term))
            .collect()
    }
}
