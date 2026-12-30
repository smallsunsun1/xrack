//! Typed fan-out between gameplay and visual simulation. No component is
//! created for each particle. GPU completions are never a gameplay clock.
use super::*;
use std::collections::VecDeque;
use xrack_ecs::{EventReader, Resource, World};

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq)]
pub struct Event {
    pub particle: Particle,
}
impl Event {
    pub fn external(program: &Compiled, signal: &Signal, position: V3) -> Result<Self, String> {
        let mask = program.signal(signal).ok_or("Undeclared event channel")?;
        check(position.into_iter().all(finite), "Invalid event origin")?;
        let mut p = Particle::default();
        p.status[1] = mask;
        p.tag[0] = u32::MAX;
        p.data[COLOR] = [1.; 4];
        p.data[POS] = v4(position, 0.);
        p.data[CONTACT] = v4(position, 1.);
        Ok(Self { particle: p })
    }
    pub fn with_motion(mut self, velocity: V3, normal: V3, impact: f32) -> Self {
        self.particle.data[VEL] = v4(velocity, 0.);
        self.particle.data[HIT] = v4(unit(normal), impact);
        self
    }
    pub fn signals(&self) -> u32 {
        self.particle.status[1]
    }
    /// Validate before queuing. A malformed message must not remain in
    /// the journal and poison every later view that replays this tick.
    pub fn valid_input(&self, graph: &EffectGraph) -> bool {
        let p = &self.particle;
        p.tag[0] == u32::MAX
            && p.valid()
            && p.tag[2] <= MAX_DEPTH
            && self.channels_valid(&graph.channels, &graph.attributes, &graph.payloads)
    }
    pub fn valid(&self, program: &Compiled) -> bool {
        let p = &self.particle;
        p.valid()
            && p.tag[2] <= MAX_DEPTH
            && (p.tag[0] == u32::MAX || (p.tag[0] as usize) < program.emitters.len())
            && self.channels_valid(&program.channels, &program.attributes, &program.payloads)
    }
    pub fn matches(&self, source: Option<u32>, mask: u32) -> bool {
        self.particle.tag[0] == source.unwrap_or(u32::MAX) && self.signals() & mask != 0
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Source(pub u64);

#[derive(Clone, Copy, Debug)]
pub struct EffectInput {
    pub target: Source,
    pub event: Event,
}
#[derive(Clone, Copy, Debug)]
pub struct EffectOutput {
    pub source: Source,
    pub tick: u64,
    pub event: Event,
}

#[derive(Clone, Debug)]
pub struct EventFilter {
    pub from: Source,
    pub source_emitter: Option<u32>,
    pub mask: u32,
    pub target: Source,
    pub signal: Signal,
}
impl EventFilter {
    pub fn route(
        &self,
        e: EffectOutput,
        source: &Compiled,
        program: &Compiled,
    ) -> Result<Option<EffectInput>, String> {
        if e.source != self.from
            || e.event.signals() & self.mask == 0
            || e.event.particle.tag[2] >= MAX_DEPTH
            || self
                .source_emitter
                .is_some_and(|i| i != e.event.particle.tag[0])
        {
            return Ok(None);
        }
        let event = e.event.routed(source, program, &self.signal)?;
        Ok(Some(EffectInput {
            target: self.target,
            event,
        }))
    }
}

/// CPU instances, or one bounded inbox per GPU instance. Messages delivered
/// by a GPU readback are stamped with their producing tick before publication.
#[derive(Default, Resource)]
pub struct Bus {
    pub spatial: Spatial,
    local: BTreeMap<Source, Instance>,
    remote: BTreeMap<Source, (std::sync::Arc<Compiled>, VecDeque<Event>)>,
    completed: VecDeque<EffectOutput>,
    last_gpu: BTreeMap<Source, u64>,
    pub links: Vec<EventFilter>,
    pub rejected: u64,
    pub skipped: u64,
}
impl Bus {
    pub fn insert(&mut self, id: Source, instance: Instance) {
        self.remove(id);
        self.local.insert(id, instance);
    }
    pub fn bind_gpu(&mut self, id: Source, program: std::sync::Arc<Compiled>) {
        self.remove(id);
        self.remote.insert(id, (program, VecDeque::new()));
    }
    pub fn remove(&mut self, id: Source) {
        self.spatial.forget(id);
        self.local.remove(&id);
        self.remote.remove(&id);
        self.last_gpu.remove(&id);
        self.completed.retain(|e| e.source != id);
    }
    pub fn get(&self, id: Source) -> Option<&Instance> {
        self.local.get(&id)
    }
    pub fn get_mut(&mut self, id: Source) -> Option<&mut Instance> {
        self.local.get_mut(&id)
    }
    pub fn program(&self, id: Source) -> Option<&Compiled> {
        self.local
            .get(&id)
            .map(|i| i.program().as_ref())
            .or_else(|| self.remote.get(&id).map(|v| v.0.as_ref()))
    }
    pub fn drain_gpu(&mut self, id: Source) -> Vec<Event> {
        self.remote
            .get_mut(&id)
            .map(|r| r.1.drain(..).collect())
            .unwrap_or_default()
    }
    /// Consume only entries accepted by the player. A failed upload leaves
    /// the first rejected command and all later commands queued for retry.
    pub fn flush_gpu(
        &mut self,
        id: Source,
        mut send: impl FnMut(Event) -> Result<(), String>,
    ) -> Result<usize, String> {
        let (_, inbox) = self
            .remote
            .get_mut(&id)
            .ok_or("Unknown GPU effect binding")?;
        let mut count = 0;
        while let Some(&event) = inbox.front() {
            send(event)?;
            inbox.pop_front();
            count += 1;
        }
        Ok(count)
    }
    /// Reset only the feedback watermark on a deliberate playhead rewind.
    pub fn rewind_gpu(&mut self, id: Source) {
        self.last_gpu.remove(&id);
        self.completed.retain(|v| v.source != id);
    }
    pub fn publish_gpu(&mut self, source: Source, tick: u64, events: &[Event]) {
        let Some((program, _)) = self.remote.get(&source) else {
            self.rejected += events.len() as u64;
            return;
        };
        if self.last_gpu.get(&source).is_some_and(|&last| tick <= last) {
            self.skipped += events.len() as u64;
            return;
        }
        self.last_gpu.insert(source, tick);
        for &event in events {
            if event.particle.tag[0] == u32::MAX
                || self.completed.len() >= MAX_EVENTS as usize
                || !event.valid(program)
            {
                self.rejected += 1;
                continue;
            }
            self.completed.push_back(EffectOutput {
                source,
                tick,
                event,
            });
        }
    }
    pub fn send(&mut self, input: EffectInput) -> bool {
        let event = input.event;
        let mut accepted = false;
        if event.particle.tag[0] == u32::MAX {
            if let Some(instance) = self.local.get_mut(&input.target) {
                accepted = instance.feed(event)
            } else if let Some((program, inbox)) = self.remote.get_mut(&input.target)
                && event.valid(program)
                && inbox.len() < program.event_capacity as usize
            {
                inbox.push_back(event);
                accepted = true;
            }
        }
        if !accepted {
            self.rejected += 1;
        }
        accepted
    }
    pub fn advance(&mut self, seconds: f64) -> Result<Vec<EffectOutput>, String> {
        check(
            seconds.is_finite() && (0.0..=60.).contains(&seconds),
            "Invalid simulation delta",
        )?;
        // Coalesce coincident clocks before routing. A receiver can only read
        // signals from an earlier boundary, independent of instance ordering.
        // A scene director may already have flushed the spatial inputs
        // before collecting player feedback. Keep its delivery accounting.
        if self.spatial.pending() != 0 {
            self.dispatch();
        }
        let mut output: Vec<_> = self.completed.drain(..).collect();
        self.route(&output);
        let mut due = std::collections::BTreeSet::new();
        for (&id, system) in &mut self.local {
            system.accrue(seconds)?;
            if let Some(at) = system.deadline() {
                due.insert((at, id, 0u32));
            }
        }
        let mut stop = None;
        while let Some(&(at, _, _)) = due.first() {
            if stop.is_some_and(|limit| at >= limit) {
                break;
            }
            let start = output.len();
            while let Some(&next) = due.first().filter(|v| v.0 == at) {
                due.remove(&next);
                let (_, id, spent) = next;
                let system = self.local.get_mut(&id).ok_or("Missing effect source")?;
                let tick = system.commit_due();
                self.skipped += u64::from(tick.stats.lost_events);
                for event in tick.events {
                    if output.len() < MAX_EVENTS as usize {
                        output.push(EffectOutput {
                            source: id,
                            tick: tick.index,
                            event,
                        });
                    } else {
                        self.skipped += 1;
                    }
                }
                if let Some(after) = system.deadline() {
                    if spent + 1 < MAX_STEPS_PER_FRAME {
                        due.insert((after, id, spent + 1));
                    } else {
                        // Do not allow slower receivers to overtake a stalled source.
                        stop = Some(stop.map_or(after, |last: i64| last.min(after)));
                    }
                }
            }
            self.route(&output[start..]);
        }
        Ok(output)
    }
    fn route(&mut self, output: &[EffectOutput]) {
        for &event in output {
            for i in 0..self.links.len() {
                let link = &self.links[i];
                if event.source != link.from {
                    continue;
                }
                let Some((source, target)) =
                    self.program(event.source).zip(self.program(link.target))
                else {
                    self.rejected += 1;
                    continue;
                };
                match link.route(event, source, target) {
                    Ok(Some(input)) => {
                        self.send(input);
                    }
                    Err(_) => self.rejected += 1,
                    Ok(None) => {}
                }
            }
        }
    }
}
pub struct EffectPlugin;
impl crate::Plugin for EffectPlugin {
    fn build(self, w: &mut World, s: &mut xrack_ecs::Schedule) {
        use xrack_ecs::{Stage, System};
        if w.resource::<Bus>().is_none() {
            w.insert_resource(Bus::default());
        }
        let mut input = EventReader::<EffectInput>::default();
        let mut cues = EventReader::<crate::effects::FeedbackEvent>::default();
        s.system(
            "effects.simulate",
            &[],
            System::write(move |world, out| {
                let Some(time) = world.resource::<crate::FixedTime>().copied() else {
                    return;
                };
                let commands: Vec<_> = input.read(world).copied().collect();
                let feedback: Vec<_> = cues
                    .read(world)
                    .filter(|m| m.cue.particles != 0)
                    .copied()
                    .collect();
                let Some(bus) = world.resource_mut::<Bus>() else {
                    return;
                };
                for command in commands {
                    bus.send(command);
                }
                for msg in feedback {
                    let target = Source(u64::from(msg.cue.particles));
                    if let Some(input) = bus.program(target).and_then(|prog| {
                        Event::external(prog, &Signal::Birth, msg.position.map(|v| v as f32)).ok()
                    }) {
                        bus.send(EffectInput {
                            target,
                            event: input,
                        });
                    }
                }
                if let Ok(events) = bus.advance(time.delta.as_secs_f64()) {
                    for event in events {
                        out.send(event);
                    }
                }
            })
            .in_stage(Stage::PostUpdate),
        );
    }
}
