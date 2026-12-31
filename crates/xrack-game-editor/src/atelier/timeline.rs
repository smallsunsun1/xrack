//! Playback, breakpoints and inspection for a single effect. Commands are
//! keyed by simulation tick and replay identically while seeking in either
//! direction. A bounded cache keeps scrubbing independent of preview frame rate.
use super::{Result, blob, digest, folder, publish, read};
use std::{collections::BTreeMap, path::Path, sync::Arc};
use xrack_game::vfx::*;

pub use xrack_game::vfx::Drive as Command;
#[derive(Clone, Debug)]
pub enum PauseOn {
    Signal {
        source: Option<String>,
        signal: Signal,
    },
    Node {
        stage: Stage,
        group: Option<String>,
        id: u32,
    },
    Greater {
        attribute: String,
        component: usize,
        threshold: f32,
    },
    Overflow,
    Invalid,
}
#[derive(Clone, Debug)]
pub struct Report {
    pub tick: u64,
    pub stats: Statistics,
    pub layer_counts: Vec<(String, u32, u32)>,
    pub selected: Option<Particle>,
    pub custom: BTreeMap<String, V4>,
    pub inputs: BTreeMap<String, V4>,
    pub events: Vec<Event>,
    pub trace: Vec<Trace>,
    pub flow_divergence: Option<[f32; 2]>,
}

pub struct Timeline {
    state: Instance,
    journal: BTreeMap<u64, Vec<Command>>,
    snapshots: BTreeMap<u64, Snapshot>,
    budget: usize,
    bytes: usize,
    interval: u64,
    pub paused: bool,
    pub until: Option<PauseOn>,
    pub stopped: Option<u64>,
}
impl Timeline {
    pub fn new(program: Arc<Compiled>) -> Self {
        let mut state = program.instance();
        if program.count > 0 {
            state.inspect = Some(Inspect::default());
        }
        Self {
            state,
            journal: BTreeMap::new(),
            snapshots: BTreeMap::new(),
            budget: 48 << 20,
            bytes: 0,
            interval: 30,
            paused: true,
            until: None,
            stopped: None,
        }
    }
    pub fn state(&self) -> &Instance {
        &self.state
    }
    pub fn cursor(&self) -> u64 {
        self.state.tick()
    }
    pub fn memory(&self) -> usize {
        self.bytes
    }
    pub fn cache(&mut self, interval: u64, budget: usize) {
        self.interval = interval.max(1);
        self.budget = budget.min(512 << 20);
        self.trim();
    }
    pub fn inspect(&mut self, watch: Option<Inspect>) -> Result<()> {
        if let Some(query) = watch {
            if query.slot >= self.state.program().count as usize {
                return Err("Particle slot outside pool".into());
            }
            if self.state.inspect == watch {
                return Ok(());
            }
        }
        self.state.inspect = watch;
        let cursor = self.cursor();
        if cursor > 0 {
            self.seek(cursor - 1)?;
            self.seek(cursor)?;
        }
        Ok(())
    }
    pub fn schedule(&mut self, tick: u64, cmd: Command) -> Result<()> {
        if tick > u32::MAX as u64 {
            return Err("Input timestamp outside the graph clock".into());
        }
        let mut probe = self.state.program().instance();
        if let Some(items) = self.journal.get(&tick) {
            for item in items {
                item.apply(&mut probe)?;
            }
        }
        cmd.apply(&mut probe)?;
        self.journal.entry(tick).or_default().push(cmd);
        self.snapshots.retain(|&t, _| t <= tick);
        self.bytes = self.snapshots.values().map(Snapshot::bytes).sum();
        let current = self.cursor();
        if tick < current {
            self.seek(tick)?;
            self.seek(current)?;
        }
        Ok(())
    }

    /// Graph edits keep the user's simulation inputs. A renamed parameter
    /// or channel that would invalidate replay must be resolved explicitly.
    pub fn inherit(&mut self, from: &Timeline) -> Result<()> {
        let p = from.state.program();
        let dest = self.state.program();
        let mut journal = from.journal.clone();
        for records in journal.values_mut() {
            for action in records {
                if let Drive::Trigger(event) = action {
                    let signal = [Signal::Birth, Signal::Death, Signal::Collision]
                        .into_iter()
                        .chain(p.channels.iter().cloned().map(Signal::Channel))
                        .find(|s| p.signal(s) == Some(event.signals()))
                        .ok_or("Cannot remap a compound external event")?;
                    *event = event.routed(p, dest, &signal)?;
                }
            }
        }
        let mut next = Timeline::new(dest.clone());
        for (t, commands) in journal {
            for cmd in commands {
                next.schedule(t, cmd)?;
            }
        }
        self.journal = next.journal;
        self.snapshots.clear();
        self.bytes = 0;
        Ok(())
    }
    pub fn lights(&self, limit: usize) -> Vec<SceneLamp> {
        let at = self.cursor();
        let mut track = LightTrack::new(self.state.program());
        for (&tick, actions) in self.journal.range(track.first_tick(at)..at) {
            for event in actions {
                if let Command::Trigger(e) = event {
                    track.record(tick, e);
                }
            }
        }
        track.sample(at, limit)
    }
    pub fn inputs(&self, tick: u64) -> &[Command] {
        self.journal.get(&tick).map_or(&[], Vec::as_slice)
    }
    fn trim(&mut self) {
        while self.bytes > self.budget {
            if let Some((_, old)) = self.snapshots.pop_first() {
                self.bytes -= old.bytes();
            } else {
                break;
            }
        }
    }
    fn store(&mut self, frame: Snapshot) {
        let size = frame.bytes();
        if size > self.budget {
            return;
        }
        self.bytes += size;
        if let Some(old) = self.snapshots.insert(frame.tick, frame) {
            self.bytes -= old.bytes();
        }
        self.trim();
    }
    fn run_one(&mut self) -> Result<()> {
        let t = self.cursor();
        if let Some(commands) = self.journal.get(&t) {
            for item in commands {
                item.apply(&mut self.state)?;
            }
        }
        self.state.step();
        if self.budget > 0 && self.cursor().is_multiple_of(self.interval) {
            self.store(self.state.checkpoint()?);
        }
        Ok(())
    }
    fn matches(&self) -> bool {
        let stats = self.state.stats();
        let p = self.state.program();
        match &self.until {
            None => false,
            Some(PauseOn::Invalid) => stats.invalid != 0,
            Some(PauseOn::Overflow) => stats.rejected > 0 || stats.lost_events > 0,
            Some(PauseOn::Node { stage, group, id }) => self
                .state
                .traces()
                .iter()
                .any(|t| t.stage == *stage && t.node == *id && t.group == *group),
            Some(PauseOn::Greater {
                attribute,
                component,
                threshold,
            }) => self
                .selected()
                .filter(|v| v.alive())
                .and_then(|v| v.attribute(p, attribute))
                .is_some_and(|v| v.get(*component).is_some_and(|x| x > threshold)),
            Some(PauseOn::Signal { source, signal }) => p.signal(signal).is_some_and(|mask| {
                self.state.events().iter().any(|event| {
                    event.signals() & mask != 0
                        && source
                            .as_ref()
                            .is_none_or(|k| p.emitter(k) == Some(event.particle.tag[0] as usize))
                })
            }),
        }
    }
    fn selected(&self) -> Option<&Particle> {
        self.state
            .inspect
            .and_then(|v| self.state.particles().get(v.slot))
    }
    pub fn report(&self) -> Report {
        let p = self.state.program();
        let selected = self.selected().copied();
        let mut layer_counts = Vec::new();
        for e in &p.emitters {
            let live = self.state.particles()[e.start as usize..(e.start + e.count) as usize]
                .iter()
                .filter(|p| p.alive())
                .count();
            layer_counts.push((e.layer.name.clone(), live as u32, e.count));
        }
        let custom = p
            .attributes
            .iter()
            .filter_map(|k| Some((k.clone(), selected?.attribute(p, k)?)))
            .collect();
        let inputs = p
            .parameters
            .iter()
            .zip(self.state.uniforms())
            .map(|((k, _), v)| (k.clone(), *v))
            .collect();
        Report {
            tick: self.cursor(),
            stats: self.state.stats(),
            layer_counts,
            selected,
            custom,
            inputs,
            events: self.state.events().to_vec(),
            trace: self.state.traces().to_vec(),
            flow_divergence: self.state.flow().map(|s| [s.before, s.after]),
        }
    }
    pub fn step(&mut self) -> Result<()> {
        self.stopped = None;
        self.run_one()?;
        if self.matches() {
            self.stopped = Some(self.cursor());
            self.paused = true;
        }
        Ok(())
    }
    pub fn play(&mut self, steps: u32) -> Result<u32> {
        let mut ran = 0;
        while !self.paused && ran < steps {
            self.step()?;
            ran += 1;
        }
        Ok(ran)
    }
    pub fn seek(&mut self, tick: u64) -> Result<()> {
        if tick > u32::MAX as u64 {
            return Err("Timestamp exceeds the effect clock".into());
        }
        if tick == self.cursor() {
            return Ok(());
        }
        self.stopped = None;
        // Use a strictly earlier frame so inspection still sees the last
        // evaluated nodes at the destination.
        let prior = self.snapshots.range(..tick).next_back();
        if let Some((&at, frame)) =
            prior.filter(|(k, _)| self.cursor() > tick || **k > self.cursor())
        {
            self.state.restore(frame)?;
            debug_assert_eq!(self.cursor(), at);
        } else if self.cursor() > tick {
            let query = self.state.inspect;
            self.state = self.state.program().instance();
            self.state.inspect = query;
        }
        while self.cursor() < tick {
            self.run_one()?;
        }
        Ok(())
    }
    /// Run a journal independently. Breakpoints, the selected particle,
    /// checkpoints and the live cursor are not changed by an inspection.
    pub fn sample_range(
        &self,
        from: u64,
        to: u64,
        mut visit: impl FnMut(u64, &Instance),
    ) -> Result<()> {
        if to < from || to > u64::from(u32::MAX) {
            return Err("Invalid timeline interval".into());
        }
        let mut clock = self.state.program().instance();
        if let Some((_, snapshot)) = self.snapshots.range(..=from).next_back() {
            clock.restore(snapshot)?;
        }
        loop {
            let t = clock.tick();
            if t >= from {
                visit(t, &clock);
            }
            if t == to {
                break;
            }
            if let Some(records) = self.journal.get(&t) {
                for cmd in records {
                    cmd.apply(&mut clock)?;
                }
            }
            clock.step();
        }
        Ok(())
    }
    pub fn export(&mut self, file: &Path, last: u64, stride: u64) -> Result<Archive> {
        if stride == 0 || last > u32::MAX as u64 || last / stride >= 65535 {
            return Err("Invalid simulation bake range".into());
        }
        let before = self.cursor();
        let paused = self.paused;
        let stopped = self.stopped;
        let result = self.write_archive(file, last, stride);
        self.seek(before)?;
        self.paused = paused;
        self.stopped = stopped;
        result
    }
    fn write_archive(&mut self, file: &Path, last: u64, stride: u64) -> Result<Archive> {
        let mut archive = Archive {
            specification: blob(folder(file), "xrspec", &self.state.program().specification)?,
            source_key: self.state.program().source_key,
            profile: self.state.program().capacities,
            journal: self
                .journal
                .range(..last)
                .map(|(&t, cmds)| (t, cmds.clone()))
                .collect(),
            signature: self.state.program().signature,
            ticks: BTreeMap::new(),
        };
        let mut tick = 0;
        loop {
            self.seek(tick)?;
            let bytes = self.state.checkpoint()?.encode()?;
            archive
                .ticks
                .insert(tick, blob(folder(file), "xrstate", &bytes)?);
            if tick == last {
                break;
            }
            tick = tick.saturating_add(stride).min(last);
        }
        let data = serde_json::to_vec(&archive).map_err(|e| e.to_string())?;
        Archive::decode(self.state.program(), &data)?;
        publish(file, &data)?;
        Ok(archive)
    }
    pub fn load(&mut self, file: &Path, tick: u64) -> Result<()> {
        let bytes = read(file, 16 << 20)?;
        let archive = Archive::decode(self.state.program(), &bytes)?;
        let spec = read(&folder(file).join(&archive.specification), 32 << 20)?;
        if spec.as_slice() != self.state.program().specification.as_ref() {
            return Err("Mismatched simulation specification".into());
        }
        let frame = archive
            .frame(self.state.program(), tick, |name| {
                let bytes = read(&folder(file).join(name), 128 << 20)?;
                if format!("{}.xrstate", digest(&bytes)) != name {
                    return Err("Damaged simulation cache".into());
                }
                Ok(bytes)
            })?
            .ok_or("No cached frame for that tick")?;
        self.state.restore(&frame)?;
        self.journal = archive.journal;
        self.snapshots.clear();
        self.bytes = 0;
        self.store(frame);
        self.seek(tick)
    }
}
