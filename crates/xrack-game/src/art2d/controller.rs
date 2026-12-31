//! Deterministic state transitions, blend spaces and notifications. A cursor
//! belongs to one actor. Rendering additional views never advances it.
use super::*;
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum CueKind {
    Sound,
    Effect,
    Hit,
    Foot,
    Signal,
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Cue {
    pub kind: CueKind,
    pub name: String,
    pub at_ms: u32,
    pub joint: Option<u16>,
}
/// Identifies which controller emitted a notification, even when a single
/// clip is shared by several regions with different bone masks.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum CueTrack {
    Clip,
    Region(String),
    Overlay(u16),
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FiredCue {
    pub track: CueTrack,
    pub at_ms: u64,
    pub clip: String,
    pub cue: Cue,
}
impl FiredCue {
    /// Joint-local markers follow the source branch. Markers without an
    /// anchor remain global, so an action can still publish a sound cue.
    pub fn applies_to(&self, skin: &Skin) -> bool {
        let graph = &skin.motion.graph;
        let mask = match &self.track {
            CueTrack::Clip => None,
            CueTrack::Region(k) => {
                let Some(r) = graph.regions.get(k) else {
                    return false;
                };
                if !r.graph.states.values().any(|s| {
                    s.sync.as_ref() == Some(&self.clip)
                        || s.points.iter().any(|p| p.clip == self.clip)
                }) {
                    return false;
                }
                r.root
            }
            CueTrack::Overlay(i) => {
                let Some(o) = graph.overlays.get(usize::from(*i)) else {
                    return false;
                };
                if o.clip != self.clip || o.synchronized {
                    return false;
                }
                Some(o.root)
            }
        };
        mask.is_none_or(|r| self.cue.joint.is_none_or(|j| skin.in_branch(r, j)))
    }
}
impl RigClip {
    /// The interval is (after, until]. Pass None to include frame zero.
    pub fn events(&self, after: Option<u64>, until: u64) -> Result<Vec<(u64, &Cue)>> {
        self.events_with_repeat(after, until, self.looping)
    }
    pub(crate) fn events_with_repeat(
        &self,
        after: Option<u64>,
        until: u64,
        repeat: bool,
    ) -> Result<Vec<(u64, &Cue)>> {
        let mut out = vec![];
        require(self.duration_ms > 0, "Invalid motion duration")?;
        if self.cues.is_empty() || after.is_some_and(|a| a >= until) {
            return Ok(out);
        }
        let period = u64::from(self.duration_ms);
        let first = after.map_or(0, |a| a + 1);
        let last = if repeat { until } else { until.min(period - 1) };
        if first > last {
            return Ok(out);
        }
        require(
            (last / period - first / period).saturating_mul(self.cues.len() as u64) <= 65536,
            "Too many motion events. Advance a shorter interval.",
        )?;
        for n in first / period..=last / period {
            for c in &self.cues {
                let Some(at) = (n * period).checked_add(u64::from(c.at_ms)) else {
                    continue;
                };
                if (first..=last).contains(&at) {
                    require(out.len() < 65536, "Motion event budget exceeded")?;
                    out.push((at, c));
                }
            }
        }
        Ok(out)
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BlendPoint {
    pub at: f32,
    #[serde(default)]
    pub y: f32,
    pub clip: String,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MotionState {
    pub parameter: String,
    /// An empty vertical axis denotes a scalar blend line.
    #[serde(default)]
    pub vertical: String,
    /// A reference clip owns the phase and cue stream across direction changes.
    #[serde(default)]
    pub sync: Option<String>,
    pub points: Vec<BlendPoint>,
}
impl MotionState {
    pub fn single(clip: &str) -> Self {
        Self {
            parameter: String::new(),
            vertical: String::new(),
            sync: None,
            points: vec![BlendPoint {
                at: 0.,
                y: 0.,
                clip: clip.into(),
            }],
        }
    }
    pub fn grid(&self) -> Result<Vec<crate::animation::BlendPoint>> {
        self.points
            .iter()
            .map(|p| {
                require(
                    [p.at, p.y].iter().all(|v| (-1.0..=1.0).contains(v)),
                    "Blend point outside the normalized square",
                )?;
                Ok(crate::animation::BlendPoint {
                    x: (100. * p.at).round() as i32,
                    y: (100. * p.y).round() as i32,
                    clip: p.clip.clone(),
                })
            })
            .collect()
    }
    pub fn samples(&self, parameters: &BTreeMap<String, f32>) -> Result<Vec<(String, f32)>> {
        require(
            !self.points.is_empty() && parameters.values().all(|v| v.is_finite()),
            "Invalid blend input",
        )?;
        let mut result: Vec<(String, f32)> = vec![];
        let mut push = |name: &str, weight: f32| {
            if weight > 0. {
                if let Some((_, n)) = result.iter_mut().find(|(k, _)| k == name) {
                    *n += weight;
                } else {
                    result.push((name.to_owned(), weight))
                }
            }
        };
        if self.vertical.is_empty() {
            let (a, b, t) = self.pair(parameters);
            push(a, 1. - t);
            push(b, t);
        } else {
            let p = self.grid()?;
            let xy = [&self.parameter, &self.vertical]
                .map(|k| f64::from(parameters.get(k).copied().unwrap_or_default()));
            let weights = crate::animation::Triangulation::build(&p)?
                .sample(&p, xy)
                .ok_or("Invalid rig blend space")?;
            for (name, weight) in weights.clips.into_iter().zip(weights.weights) {
                push(name, weight as f32);
            }
        }
        require(!result.is_empty(), "Empty rig blend")?;
        Ok(result)
    }
    fn pair(&self, parameters: &BTreeMap<String, f32>) -> (&str, &str, f32) {
        let value = parameters.get(&self.parameter).copied().unwrap_or(0.);
        let i = self.points.partition_point(|p| p.at < value);
        let l = &self.points[i.saturating_sub(1)];
        let r = &self.points[i.min(self.points.len() - 1)];
        let t = if r.at > l.at {
            (value - l.at) / (r.at - l.at)
        } else {
            0.
        };
        (&l.clip, &r.clip, t.clamp(0., 1.))
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Gate {
    Above(String, f32),
    Below(String, f32),
    Finished,
    After(u32),
    All(Vec<Gate>),
    Any(Vec<Gate>),
}
impl Gate {
    pub(crate) fn open(&self, values: &BTreeMap<String, f32>, age: u64) -> bool {
        self.due(values, age.min(u64::from(u32::MAX)) as u32, 0)
            .is_some_and(|when| when <= age)
    }
    pub(crate) fn valid(&self, depth: u32) -> bool {
        if depth > 8 {
            return false;
        }
        match self {
            Self::Above(k, v) | Self::Below(k, v) => {
                !k.trim().is_empty() && k.len() <= 128 && v.is_finite()
            }
            Self::All(g) | Self::Any(g) => {
                !g.is_empty() && g.len() <= 32 && g.iter().all(|v| v.valid(depth + 1))
            }
            _ => true,
        }
    }
    fn due(&self, values: &BTreeMap<String, f32>, duration: u32, prior: u64) -> Option<u64> {
        match self {
            Self::Above(k, v) => (values.get(k).copied().unwrap_or_default() > *v).then_some(0),
            Self::Below(k, v) => (values.get(k).copied().unwrap_or_default() < *v).then_some(0),
            Self::Finished => Some(u64::from(duration)),
            Self::After(ms) => Some(u64::from(*ms).saturating_sub(prior)),
            Self::All(g) => g
                .iter()
                .try_fold(0, |v, t| Some(v.max(t.due(values, duration, prior)?))),
            Self::Any(g) => g
                .iter()
                .filter_map(|t| t.due(values, duration, prior))
                .min(),
        }
    }
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Interrupt {
    #[default]
    Open,
    HigherPriority,
    Locked,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MotionOverlay {
    pub clip: String,
    pub root: u16,
    pub parameter: String,
    pub mode: MixMode,
    /// Follow locomotion phase without replaying duplicate contact cues.
    pub synchronized: bool,
    /// Empty applies the action in every state. Leaving the listed states
    /// cancels the local action clock, including a pending hit or sound.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub states: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Transition {
    pub from: String,
    pub to: String,
    pub gate: Gate,
    pub fade_ms: u32,
    pub minimum_ms: u32,
    #[serde(default)]
    pub priority: i32,
    #[serde(default)]
    pub interrupt: Interrupt,
    #[serde(default)]
    pub curve: Ease,
}
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct MotionGraph {
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub groups: BTreeMap<String, StateGroup>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub regions: BTreeMap<String, MotionRegion>,
    pub entry: String,
    pub states: BTreeMap<String, MotionState>,
    pub transitions: Vec<Transition>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub overlays: Vec<MotionOverlay>,
}
impl MotionGraph {
    pub fn validate(&self, bank: &MotionBank) -> Result<()> {
        self.validate_groups(bank)?;
        require(
            if self.states.is_empty() {
                self.entry.is_empty()
            } else {
                self.contains_node(&self.entry)
            },
            "Missing controller entry",
        )?;
        require(
            self.states.len() <= 512 && self.transitions.len() <= 4096,
            "State graph too large",
        )?;
        for (k, s) in &self.states {
            require(
                !k.trim().is_empty()
                    && k.len() <= 128
                    && !s.points.is_empty()
                    && s.points.len() <= 128
                    && (s.points.len() == 1 || !s.parameter.trim().is_empty())
                    && s.sync
                        .as_ref()
                        .is_none_or(|k| bank.clips.get(k).is_some_and(|clip| clip.duration_ms > 0))
                    && (if s.vertical.is_empty() {
                        s.points.windows(2).all(|w| w[0].at < w[1].at)
                            && s.points.iter().all(|p| p.y == 0.)
                    } else {
                        s.vertical != s.parameter
                            && !s.parameter.trim().is_empty()
                            && !s.vertical.trim().is_empty()
                            && crate::animation::Triangulation::build(&s.grid()?).is_ok()
                    })
                    && s.points.iter().all(|v| {
                        v.at.is_finite()
                            && bank.clips.get(&v.clip).is_some_and(|c| c.duration_ms > 0)
                    }),
                "Choose valid clips with increasing line positions or distinct normalized space samples",
            )?;
        }
        require(
            self.overlays.len() <= 32
                && self.overlays.iter().all(|v| {
                    !v.parameter.trim().is_empty()
                        && v.states.len() <= 512
                        && v.states.iter().all(|k| self.contains_node(k))
                        && bank.clips.get(&v.clip).is_some_and(|c| c.duration_ms > 0)
                }),
            "Invalid masked motion layer",
        )?;
        for t in &self.transitions {
            require(
                t.from != t.to
                    && self.contains_node(&t.from)
                    && self.contains_node(&t.to)
                    && t.gate.valid(0),
                "Invalid motion transition",
            )?;
        }
        Ok(())
    }
    pub fn rename_clip(&mut self, before: &str, after: &str) {
        for region in self.regions.values_mut() {
            region.graph.rename_clip(before, after);
        }
        for layer in &mut self.overlays {
            if layer.clip == before {
                layer.clip = after.to_string();
            }
        }
        for s in self.states.values_mut() {
            if s.sync.as_deref() == Some(before) {
                s.sync = Some(after.to_owned());
            }
            for p in &mut s.points {
                if p.clip == before {
                    p.clip = after.to_owned();
                }
            }
        }
    }
}
#[derive(Clone, Debug)]
struct Contribution {
    clip: String,
    offset: u64,
    weight: f32,
    duration: u32,
    period: u32,
}
impl Contribution {
    fn time(&self) -> u64 {
        (u128::from(self.offset) * u128::from(self.duration) / u128::from(self.period))
            .min(u128::from(u64::MAX)) as u64
    }
}
#[derive(Clone, Debug)]
struct Fade {
    sources: Vec<Contribution>,
    span: u32,
    priority: i32,
    interrupt: Interrupt,
    curve: Ease,
}
impl Fade {
    fn can_start(&self, tr: &Transition) -> u64 {
        match self.interrupt {
            Interrupt::Open => 0,
            Interrupt::HigherPriority if tr.priority > self.priority => 0,
            _ => u64::from(self.span),
        }
    }
    fn remaining(&self, elapsed: u64) -> f32 {
        if elapsed >= u64::from(self.span) {
            return 0.;
        }
        let t = elapsed as f32 / self.span as f32;
        1. - match self.curve {
            Ease::Linear => t,
            Ease::Hold => 0.,
            Ease::Smooth => t * t * (3. - 2. * t),
        }
    }
}
#[derive(Clone, Debug, Default)]
pub struct Animator {
    group_start: BTreeMap<String, u64>,
    regions: BTreeMap<String, Animator>,
    state: String,
    elapsed: u64,
    origin: u64,
    started: bool,
    fade: Option<Fade>,
    tracks: BTreeMap<usize, u64>,
    pub parameters: BTreeMap<String, f32>,
}

/// A committed state-machine edge. Keep the index into the authored graph
/// so diagnostics can recover the exact gate, even for parallel edges.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TransitionHit {
    pub edge: u16,
    pub at_ms: u64,
    pub exit_ms: u64,
    pub interrupted: bool,
}
pub struct AnimationFrame {
    pub regions: BTreeMap<String, RegionSample>,
    pub transitions: Vec<TransitionHit>,
    pub play: RigPlayback,
    pub events: Vec<FiredCue>,
    pub state: String,
    pub elapsed: u64,
}
impl Animator {
    pub fn state(&self) -> &str {
        &self.state
    }
    pub fn reset(&mut self) {
        *self = Self {
            parameters: std::mem::take(&mut self.parameters),
            ..Self::default()
        };
    }

    /// Gameplay callers with a skeleton should use this entry point so a
    /// partial animation layer cannot trigger an unrelated joint marker.
    pub fn advance_rig(&mut self, skin: &Skin, delta_ms: u32) -> Result<AnimationFrame> {
        let mut f = self.advance(&skin.motion, delta_ms)?;
        f.events.retain(|e| e.applies_to(skin));
        Ok(f)
    }
    /// Returns all track events. A motion bank alone has no joint hierarchy.
    pub fn advance(&mut self, bank: &MotionBank, delta_ms: u32) -> Result<AnimationFrame> {
        bank.graph.validate(bank)?;
        require(
            !bank.graph.states.is_empty() && self.parameters.values().all(|v| v.is_finite()),
            "Invalid animation graph or controls",
        )?;
        let mut next = self.clone();
        let mut frame = next.run(bank, &bank.graph, delta_ms)?;
        next.regions
            .retain(|key, _| bank.graph.regions.contains_key(key));
        for (name, region) in &bank.graph.regions {
            let cursor = next.regions.entry(name.clone()).or_default();
            cursor.parameters.clone_from(&next.parameters);
            let mut sub = cursor.run(bank, &region.graph, delta_ms)?;
            let weight = region.weight(&next.parameters);
            region.mix(sub.play, weight, &mut frame.play)?;
            if weight > 0. {
                require(
                    frame.events.len() + sub.events.len() <= 65536,
                    "Too many parallel controller notifications",
                )?;
                for q in &mut sub.events {
                    q.track = CueTrack::Region(name.clone());
                }
                frame.events.append(&mut sub.events);
            }
            frame.regions.insert(
                name.clone(),
                RegionSample {
                    state: sub.state,
                    elapsed_ms: sub.elapsed,
                    transitions: sub.transitions,
                    weight,
                },
            );
        }
        next.overlays(bank, delta_ms, &mut frame)?;
        *self = next;
        Ok(frame)
    }
    fn pose(
        &self,
        bank: &MotionBank,
        samples: &[(String, f32)],
        at: u64,
        reference: Option<&str>,
    ) -> Result<Vec<Contribution>> {
        let old = self.fade.as_ref().map_or(0., |f| f.remaining(at));
        let mut result = Vec::new();
        for (clip, weight) in samples {
            let duration = bank.clips[clip].duration_ms;
            let period = reference.map_or(duration, |k| bank.clips[k].duration_ms);
            result.push(Contribution {
                clip: clip.clone(),
                offset: at,
                weight: *weight * (1. - old),
                duration,
                period,
            });
        }
        if old > 0.
            && let Some(f) = &self.fade
        {
            for s in &f.sources {
                require(
                    bank.clips.contains_key(&s.clip),
                    "Missing source in active transition",
                )?;
                result.push(Contribution {
                    weight: s.weight * old,
                    offset: s.offset.saturating_add(at),
                    ..s.clone()
                });
            }
        }
        result.retain(|v| v.weight > 1e-7);
        require(
            !result.is_empty() && result.len() <= 512,
            "Excessive overlapping motion fades",
        )?;
        Ok(result)
    }

    fn overlays(
        &mut self,
        bank: &MotionBank,
        delta: u32,
        frame: &mut AnimationFrame,
    ) -> Result<()> {
        let now = self.origin.saturating_add(frame.elapsed);
        let state = &bank.graph.states[&self.state];
        for (i, layer) in bank.graph.overlays.iter().enumerate() {
            let weight = self
                .parameters
                .get(&layer.parameter)
                .copied()
                .unwrap_or_default()
                .clamp(0., 1.);
            if weight <= 0.
                || (!layer.states.is_empty()
                    && !layer
                        .states
                        .iter()
                        .any(|k| bank.graph.matches(k, &self.state)))
            {
                self.tracks.remove(&i);
                continue;
            }
            let clip = &bank.clips[&layer.clip];
            let time = if layer.synchronized {
                let period = state.sync.as_ref().map_or_else(
                    || bank.clips[&state.points[0].clip].duration_ms,
                    |n| bank.clips[n].duration_ms,
                );
                (u128::from(frame.elapsed) * u128::from(clip.duration_ms) / u128::from(period))
                    .min(u128::from(u64::MAX)) as u64
            } else {
                let previous = self.tracks.get(&i).copied();
                let next = previous
                    .unwrap_or_default()
                    .checked_add(u64::from(delta))
                    .ok_or("Layer clock overflow")?;
                for (time, cue) in clip.events(previous, next)? {
                    require(frame.events.len() < 65536, "Too many layer notifications")?;
                    frame.events.push(FiredCue {
                        track: CueTrack::Overlay(i as u16),
                        at_ms: now.saturating_sub(next - time),
                        clip: layer.clip.clone(),
                        cue: cue.clone(),
                    });
                }
                self.tracks.insert(i, next);
                next
            };
            frame.play.layers.push(MotionLayer {
                clip: layer.clip.clone(),
                time_ms: time,
                weight,
                root: Some(layer.root),
                mode: layer.mode,
            });
        }
        frame.events.sort_by_key(|e| e.at_ms);
        Ok(())
    }
    fn enter(&mut self, g: &MotionGraph, node: &str) -> Result<()> {
        let name = g.leaf(node).ok_or("Missing state group entry")?;
        let path = g.path(name);
        self.group_start
            .retain(|key, _| path.contains(&key.as_str()));
        let mut reset = false;
        for parent in path.into_iter().take_while(|p| *p != name) {
            reset |= parent == node;
            if reset {
                self.group_start.insert(parent.into(), self.origin);
            } else {
                self.group_start.entry(parent.into()).or_insert(self.origin);
            }
        }
        self.state = name.to_owned();
        Ok(())
    }
    fn run(&mut self, bank: &MotionBank, g: &MotionGraph, delta_ms: u32) -> Result<AnimationFrame> {
        if self.state.is_empty() {
            self.enter(g, &g.entry)?;
        }
        let mut left = u64::from(delta_ms);
        let mut transitions = Vec::new();
        let mut events = vec![];
        for _ in 0..128 {
            let s = g
                .states
                .get(&self.state)
                .ok_or("Active state no longer exists")?;
            let samples = s.samples(&self.parameters)?;
            let dominant = samples
                .iter()
                .max_by(|a, b| a.1.total_cmp(&b.1))
                .ok_or("Empty animation state")?;
            let clip = s.sync.as_deref().unwrap_or(&dominant.0);
            let duration = bank.clips[clip].duration_ms;
            let end = self
                .elapsed
                .checked_add(left)
                .ok_or("Animation clock overflow")?;
            let path = g.path(&self.state);
            let pending = g
                .transitions
                .iter()
                .enumerate()
                .filter_map(|(edge, tr)| {
                    let distance = path.iter().rev().position(|s| *s == tr.from)?;
                    if g.leaf(&tr.to)? == self.state {
                        return None;
                    }
                    let prior = self
                        .group_start
                        .get(&tr.from)
                        .map_or(0, |origin| self.origin.saturating_sub(*origin));
                    let due = tr.gate.due(&self.parameters, duration, prior)?;
                    let allowed = self.fade.as_ref().map_or(0, |f| f.can_start(tr));
                    let at = self
                        .elapsed
                        .max(due)
                        .max(u64::from(tr.minimum_ms).saturating_sub(prior))
                        .max(allowed);
                    (at <= end).then_some((at, edge, tr, distance))
                })
                .min_by_key(|(at, _, t, distance)| (*at, std::cmp::Reverse(t.priority), *distance));
            let at = pending.map_or(end, |p| p.0);
            if at > self.elapsed || pending.is_none() {
                for (time, cue) in
                    bank.clips[clip].events(self.started.then_some(self.elapsed), at)?
                {
                    require(events.len() < 65536, "Too many animation notifications")?;
                    events.push(FiredCue {
                        track: CueTrack::Clip,
                        at_ms: self.origin.saturating_add(time),
                        clip: clip.to_owned(),
                        cue: cue.clone(),
                    });
                }
            }
            self.elapsed = at;
            self.started = true;
            let pose = self.pose(bank, &samples, at, s.sync.as_deref())?;
            let Some((_, edge, tr, _)) = pending else {
                if self.fade.as_ref().is_some_and(|f| f.remaining(at) == 0.) {
                    self.fade = None;
                }
                let first = &pose[0];
                let mut play = RigPlayback {
                    clip: Some(first.clip.clone()),
                    time_ms: Some(first.time()),
                    ..Default::default()
                };
                let mut accumulated = first.weight;
                for v in &pose[1..] {
                    accumulated += v.weight;
                    play.layers.push(MotionLayer {
                        clip: v.clip.clone(),
                        time_ms: v.time(),
                        weight: v.weight / accumulated,
                        root: None,
                        mode: MixMode::CrossFade,
                    });
                }
                return Ok(AnimationFrame {
                    regions: BTreeMap::new(),
                    transitions,
                    play,
                    events,
                    state: self.state.clone(),
                    elapsed: at,
                });
            };

            transitions.push(TransitionHit {
                edge: edge as u16,
                at_ms: self
                    .origin
                    .checked_add(at)
                    .ok_or("Animation time overflow")?,
                exit_ms: at,
                interrupted: self.fade.as_ref().is_some_and(|f| f.remaining(at) > 0.),
            });
            // Preserve the exact mixture on an interrupted fade. The old
            // clips continue at their sampled phase without firing cues.
            self.fade = (tr.fade_ms > 0).then_some(Fade {
                sources: pose,
                span: tr.fade_ms,
                priority: tr.priority,
                interrupt: tr.interrupt,
                curve: tr.curve,
            });

            self.started = false;
            left = end - at;
            self.elapsed = 0;
            self.origin = self
                .origin
                .checked_add(at)
                .ok_or("Animation time overflow")?;
            self.enter(g, &tr.to)?;
        }
        Err("Cyclic or excessive transitions in one frame".into())
    }
}

/// Fixed-clock input recording shared by rig preview and game replays.
/// Each key is the input of the step ending at that tick.
#[derive(Clone, Default, Debug, PartialEq, Serialize, Deserialize)]
pub struct MotionInputs {
    pub changes: BTreeMap<u64, BTreeMap<String, f32>>,
}

impl MotionInputs {
    pub fn validate(&self) -> Result<()> {
        require(
            self.changes.len() <= 65536
                && self.changes.values().all(|values| {
                    values.len() <= 256
                        && values
                            .iter()
                            .all(|(k, v)| !k.is_empty() && k.len() <= 256 && v.is_finite())
                }),
            "Invalid motion input recording",
        )
    }
}

/// Seek on the same stepping boundary as the player. Never apply the last
/// observed controls to frames before they were entered.
#[derive(Clone, Default)]
pub struct MotionReplay {
    inputs: MotionInputs,
    player: Animator,
    cursor: Option<u64>,
    last: Option<FiredCue>,
    frequency: u32,
}
impl MotionReplay {
    pub fn inputs(&self) -> &MotionInputs {
        &self.inputs
    }
    pub fn replace(&mut self, inputs: MotionInputs) -> Result<()> {
        inputs.validate()?;
        self.inputs = inputs;
        self.rewind();
        Ok(())
    }
    pub fn record(&mut self, tick: u64, values: BTreeMap<String, f32>) -> Result<()> {
        require(
            values.len() <= 256
                && values
                    .iter()
                    .all(|(k, v)| !k.is_empty() && k.len() <= 256 && v.is_finite()),
            "Invalid animation inputs",
        )?;
        require(
            self.inputs.changes.len() < 65536 || self.inputs.changes.contains_key(&tick),
            "Motion recording is full",
        )?;
        self.inputs.changes.insert(tick, values);
        if self.cursor.is_some_and(|c| tick <= c) {
            self.rewind();
        }
        Ok(())
    }
    pub fn rewind(&mut self) {
        self.player = Default::default();
        self.cursor = None;
        self.last = None;
    }
    pub fn last_cue(&self) -> Option<&FiredCue> {
        self.last.as_ref()
    }
    pub fn values(&self) -> &BTreeMap<String, f32> {
        &self.player.parameters
    }
    /// Return only the notifications in one simulation interval. A rig
    /// reappearing after an exposure gap still needs its earlier poses.
    pub(crate) fn step_sample(
        &mut self,
        skin: &Skin,
        tick: u64,
        hz: u32,
    ) -> Result<AnimationFrame> {
        if tick == 0 {
            let mut initial = self.clone().sample_rig(skin, 0, hz)?;
            initial.events.clear();
            return Ok(initial);
        }
        let mut first = Vec::new();
        if self.cursor != Some(tick - 1) {
            let previous = self.sample_rig(skin, tick - 1, hz)?;
            if tick == 1 {
                first = previous.events;
            }
        }
        let mut frame = self.sample_rig(skin, tick, hz)?;
        if !first.is_empty() {
            first.append(&mut frame.events);
            frame.events = first;
        }
        Ok(frame)
    }
    pub fn sample(&mut self, bank: &MotionBank, tick: u64, hz: u32) -> Result<AnimationFrame> {
        self.sample_inner(bank, None, tick, hz)
    }
    pub fn sample_rig(&mut self, skin: &Skin, tick: u64, hz: u32) -> Result<AnimationFrame> {
        self.sample_inner(&skin.motion, Some(skin), tick, hz)
    }
    fn sample_inner(
        &mut self,
        bank: &MotionBank,
        skin: Option<&Skin>,
        tick: u64,
        hz: u32,
    ) -> Result<AnimationFrame> {
        require(
            (1..=1000).contains(&hz) && tick <= u64::from(u32::MAX),
            "Invalid motion clock",
        )?;
        let restore = self
            .cursor
            .is_some_and(|v| tick < v || self.frequency != hz);
        let mut actor = if restore {
            Animator::default()
        } else {
            self.player.clone()
        };
        let mut cursor = if restore { None } else { self.cursor };
        let mut latest = if restore { None } else { self.last.clone() };
        let mut events = Vec::new();
        let mut transitions = vec![];
        let mut parallel = BTreeMap::<String, Vec<TransitionHit>>::new();
        let mut hits = 0;
        let at = |i: u64| i * 1000 / u64::from(hz);
        let mut frame = loop {
            let next = cursor.map_or(0, |v| v + 1);
            let end = if next > tick {
                tick
            } else if let Some(values) = self.inputs.changes.get(&next) {
                actor.parameters = values.clone();
                next
            } else if !bank.graph.overlays.is_empty() {
                // A masked action can stop and restart during a state change.
                next
            } else {
                // Collapse only intervals with identical parameters. Bound the
                // work for transitions and notifications within one advance.
                let limit = tick.min(next + u64::from(hz) - 1);
                self.inputs
                    .changes
                    .range(next..=limit)
                    .next()
                    .map_or(limit, |(&k, _)| k - 1)
            };
            let dt = (at(end) - at(cursor.unwrap_or(0))) as u32;
            let mut frame = if let Some(rig) = skin {
                actor.advance_rig(rig, dt)?
            } else {
                actor.advance(bank, dt)?
            };
            if let Some(last) = frame.events.last() {
                latest = Some(last.clone());
            }
            if !restore {
                require(
                    events.len() + frame.events.len() <= 65536,
                    "Too many motion events during replay",
                )?;
                events.append(&mut frame.events);
                require(
                    transitions.len() + frame.transitions.len() <= 65536,
                    "Too many controller transitions during replay",
                )?;
                transitions.append(&mut frame.transitions);
                for (name, r) in &mut frame.regions {
                    hits += r.transitions.len();
                    require(
                        hits <= 65536,
                        "Too many parallel region transitions during replay",
                    )?;
                    parallel
                        .entry(name.clone())
                        .or_default()
                        .append(&mut r.transitions);
                }
            }
            cursor = Some(end);
            if end == tick {
                break frame;
            }
        };
        frame.events = events;
        frame.transitions = transitions;
        for (name, r) in &mut frame.regions {
            r.transitions = parallel.remove(name).unwrap_or_default();
        }
        self.player = actor;
        self.cursor = Some(tick);
        self.frequency = hz;
        self.last = latest;
        Ok(frame)
    }
}
