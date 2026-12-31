//! Interval totals for an entire composition. Counters come from the fixed
//! CPU simulation, including substeps between two stage samples. Nothing
//! here estimates device time from occupancy or reads pixels back.
use super::*;
use effects::stage2d::Observer;
use serde::Serialize;

#[derive(Default, Clone, Debug, Serialize)]
pub(super) struct Load {
    pub now: u32,
    pub peak: u32,
    pub peak_at: u64,
    pub born: u64,
    pub impacts: u64,
    pub sent: u64,
    pub lost: u64,
    pub rejected: u64,
    pub invalid: u64,
    pub first_issue: Option<u64>,
}
impl Load {
    fn count(&mut self, t: u64, n: u32) {
        self.now = n;
        if n > self.peak {
            self.peak = n;
            self.peak_at = t;
        }
    }
    pub fn issues(&self) -> u64 {
        self.lost + self.rejected + self.invalid
    }
    fn push(&mut self, t: u64, v: fx::Statistics) {
        self.count(t, v.alive);
        self.born += u64::from(v.born);
        self.impacts += u64::from(v.collisions);
        self.sent += u64::from(v.events);
        self.rejected += u64::from(v.rejected);
        self.lost += u64::from(v.lost_events);
        self.invalid += u64::from(v.invalid);
        if self.issues() != 0 {
            self.first_issue.get_or_insert(t);
        }
    }
}
#[derive(Serialize)]
pub(super) struct EmitterLoad {
    pub name: String,
    pub capacity: u32,
    pub requested: u32,
    pub load: Load,
}
#[derive(Serialize)]
pub(super) struct Track {
    pub name: String,
    pub path: String,
    pub capacity: u32,
    pub load: Load,
    pub emitters: Vec<EmitterLoad>,
    pub substeps: u64,
    pub received: BTreeMap<String, u64>,
    pub outgoing: BTreeMap<String, u64>,
    pub fallback: BTreeMap<String, u64>,
    pub first_fallback: Option<u64>,
    pub first_trigger: Option<u64>,
}
impl Track {
    fn new(name: String, path: String, p: &fx::Compiled, from: u64) -> Self {
        let baseline = || Load {
            peak_at: from,
            ..Default::default()
        };
        Self {
            name,
            path,
            capacity: p.count,
            load: baseline(),
            substeps: 0,
            emitters: p
                .emitters
                .iter()
                .map(|v| EmitterLoad {
                    name: v.layer.name.clone(),
                    capacity: v.count,
                    requested: v.layer.capacity,
                    load: baseline(),
                })
                .collect(),
            received: Default::default(),
            outgoing: Default::default(),
            fallback: Default::default(),
            first_fallback: None,
            first_trigger: None,
        }
    }
    pub fn problems(&self) -> u64 {
        self.load.issues() + self.fallback.values().sum::<u64>()
    }
    pub fn stop(&self) -> u64 {
        self.load
            .first_issue
            .into_iter()
            .chain(self.first_fallback)
            .min()
            .unwrap_or(self.load.peak_at)
    }
    fn baseline(&mut self, t: u64, c: &fx::Instance) {
        self.load.count(t, c.stats().alive);
        for (row, v) in self.emitters.iter_mut().zip(c.emitter_stats()) {
            row.load.count(t, v.alive);
        }
    }
    fn update(&mut self, t: u64, c: &fx::Instance) {
        self.substeps += 1;
        self.load.push(t, c.stats());
        for (row, v) in self.emitters.iter_mut().zip(c.emitter_stats()) {
            row.load.push(t, *v);
        }
        for event in c.events() {
            let bits = event.signals() >> fx::FIRST_USER;
            if bits == 0 {
                continue;
            }
            for (i, key) in c.program().channels.iter().enumerate() {
                if bits & (1 << i) != 0 {
                    *self.outgoing.entry(key.clone()).or_default() += 1;
                }
            }
        }
    }
}

#[derive(Default, Serialize)]
pub(super) struct Snapshot {
    pub tick: u64,
    pub live: u64,
    pub born: u64,
    pub problems: u64,
    pub signals: u64,
    pub external: usize,
}
#[derive(Default, Serialize)]
pub(super) struct Monitor {
    pub from: u64,
    pub to: u64,
    pub tracks: Vec<Track>,
    pub frames: Vec<Snapshot>,
    #[serde(skip)]
    interval: Snapshot,
}
impl Monitor {
    pub fn total(&self) -> u64 {
        self.tracks.iter().map(Track::problems).sum()
    }
    fn observe(&mut self, t: u64, i: usize, c: &fx::Instance) {
        self.tracks[i].update(t, c);
        let s = c.stats();
        self.interval.problems +=
            u64::from(s.lost_events) + u64::from(s.rejected) + u64::from(s.invalid);
        self.interval.born += u64::from(s.born);
        self.interval.signals += u64::from(s.events);
    }
    fn finish(&mut self, t: u64) {
        let mut frame = std::mem::take(&mut self.interval);
        frame.tick = t;
        frame.live = self.tracks.iter().map(|v| u64::from(v.load.now)).sum();
        self.frames.push(frame);
    }
    pub fn stage(p: &mut effects::stage2d::Production<'_>, from: u32, to: u32) -> Result<Self> {
        let scene = &p.plan.scene;
        let mut result = Self {
            from: from.into(),
            to: to.into(),
            tracks: scene
                .casts
                .iter()
                .zip(&p.plan.skills)
                .map(|(c, s)| Track::new(c.id.clone(), s.key.clone(), &s.program, from.into()))
                .collect(),
            ..Default::default()
        };
        p.inspect_range(from, to, &mut result)?;
        Ok(result)
    }
    pub fn effect(e: &Emitter, from: u64, to: u64) -> Result<Self> {
        let mut result = Self {
            from,
            to,
            tracks: vec![Track::new(e.name(), e.name(), &e.program, from)],
            ..Default::default()
        };
        e.timeline.sample_range(from, to, |tick, clock| {
            if tick == from {
                result.tracks[0].baseline(tick, clock);
            } else {
                result.observe(tick, 0, clock);
            }
            result.finish(tick);
        })?;
        Ok(result)
    }
}
impl Observer for Monitor {
    fn effect(&mut self, tick: u32, cast: usize, clock: &fx::Instance) {
        self.observe(tick.into(), cast, clock);
    }
    fn sample(
        &mut self,
        _: &seq::Plan<'_>,
        frame: &seq::Sample,
        clocks: &[fx::Instance],
    ) -> Result<()> {
        let t = u64::from(frame.tick);
        if t == self.from {
            for (row, clock) in self.tracks.iter_mut().zip(clocks) {
                row.baseline(t, clock);
            }
        } else {
            self.interval.external = frame.triggers.len();
            for event in &frame.triggers {
                let row = self
                    .tracks
                    .get_mut(event.cast)
                    .ok_or("Missing event recipient")?;
                *row.received.entry(event.channel.clone()).or_default() += 1;
                row.first_trigger.get_or_insert(t);
            }
            for input in frame.bindings.iter().filter(|v| v.fallback) {
                let row = self
                    .tracks
                    .get_mut(input.cast)
                    .ok_or("Missing input owner")?;
                *row.fallback.entry(input.field.clone()).or_default() += 1;
                row.first_fallback.get_or_insert(t);
                self.interval.problems += 1;
            }
        }
        self.finish(t);
        Ok(())
    }
}
