//! Deterministic state transitions, blend lines and notifications. A cursor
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
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FiredCue {
    pub at_ms: u64,
    pub clip: String,
    pub cue: Cue,
}
impl RigClip {
    /// The interval is (after, until]. Pass None to include frame zero.
    pub fn events(&self, after: Option<u64>, until: u64) -> Result<Vec<(u64, &Cue)>> {
        let mut out = vec![];
        require(self.duration_ms > 0, "Invalid motion duration")?;
        if self.cues.is_empty() || after.is_some_and(|a| a >= until) {
            return Ok(out);
        }
        let period = u64::from(self.duration_ms);
        let first = after.map_or(0, |a| a + 1);
        let last = if self.looping {
            until
        } else {
            until.min(period - 1)
        };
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
    pub clip: String,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MotionState {
    pub parameter: String,
    pub points: Vec<BlendPoint>,
}
impl MotionState {
    pub fn single(clip: &str) -> Self {
        Self {
            parameter: String::new(),
            points: vec![BlendPoint {
                at: 0.,
                clip: clip.into(),
            }],
        }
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
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Transition {
    pub from: String,
    pub to: String,
    pub gate: Gate,
    pub fade_ms: u32,
    pub minimum_ms: u32,
}
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct MotionGraph {
    pub entry: String,
    pub states: BTreeMap<String, MotionState>,
    pub transitions: Vec<Transition>,
}
impl MotionGraph {
    pub fn validate(&self, bank: &MotionBank) -> Result<()> {
        require(
            if self.states.is_empty() {
                self.entry.is_empty()
            } else {
                self.states.contains_key(&self.entry)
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
                    && s.points.windows(2).all(|w| w[0].at < w[1].at)
                    && s.points.iter().all(|v| {
                        v.at.is_finite()
                            && bank.clips.get(&v.clip).is_some_and(|c| c.duration_ms > 0)
                    }),
                "Invalid blend line: choose existing clips and increasing parameter values",
            )?;
        }
        for t in &self.transitions {
            require(
                t.from != t.to
                    && self.states.contains_key(&t.from)
                    && self.states.contains_key(&t.to)
                    && match &t.gate {
                        Gate::Above(k, v) | Gate::Below(k, v) => {
                            !k.trim().is_empty() && v.is_finite()
                        }
                        _ => true,
                    },
                "Invalid motion transition",
            )?;
        }
        Ok(())
    }
    pub fn rename_clip(&mut self, before: &str, after: &str) {
        for s in self.states.values_mut() {
            for p in &mut s.points {
                if p.clip == before {
                    p.clip = after.to_owned();
                }
            }
        }
    }
}
#[derive(Clone, Debug, Default)]
pub struct Animator {
    state: String,
    elapsed: u64,
    origin: u64,
    started: bool,
    fade: Option<(String, u64, u32)>,
    pub parameters: BTreeMap<String, f32>,
}
pub struct AnimationFrame {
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
    pub fn advance(&mut self, bank: &MotionBank, delta_ms: u32) -> Result<AnimationFrame> {
        bank.graph.validate(bank)?;
        require(
            !bank.graph.states.is_empty() && self.parameters.values().all(|v| v.is_finite()),
            "Invalid animation graph or controls",
        )?;
        let mut next = self.clone();
        let frame = next.run(bank, delta_ms)?;
        *self = next;
        Ok(frame)
    }
    fn run(&mut self, bank: &MotionBank, delta_ms: u32) -> Result<AnimationFrame> {
        let g = &bank.graph;
        if self.state.is_empty() {
            self.state = g.entry.clone();
        }
        let mut left = u64::from(delta_ms);
        let mut events = vec![];
        for _ in 0..128 {
            let s = g
                .states
                .get(&self.state)
                .ok_or("Active state no longer exists")?;
            let (l, r, t) = s.pair(&self.parameters);
            let clip = if t > 0.5 { r } else { l };
            let duration = bank.clips[clip].duration_ms;
            let end = self
                .elapsed
                .checked_add(left)
                .ok_or("Animation clock overflow")?;
            let pending = g
                .transitions
                .iter()
                .filter(|tr| tr.from == self.state)
                .filter_map(|tr| {
                    let due = match &tr.gate {
                        Gate::Finished => duration,
                        Gate::After(ms) => *ms,
                        Gate::Above(k, v) if self.parameters.get(k).copied().unwrap_or(0.) > *v => {
                            0
                        }
                        Gate::Below(k, v) if self.parameters.get(k).copied().unwrap_or(0.) < *v => {
                            0
                        }
                        _ => return None,
                    };
                    Some((self.elapsed.max(u64::from(due.max(tr.minimum_ms))), tr))
                })
                .filter(|(when, _)| *when <= end)
                .min_by_key(|p| p.0);
            let at = pending.map_or(end, |p| p.0);
            if at > self.elapsed || pending.is_none() {
                for (time, cue) in
                    bank.clips[clip].events(self.started.then_some(self.elapsed), at)?
                {
                    require(events.len() < 65536, "Too many animation notifications")?;
                    events.push(FiredCue {
                        at_ms: self.origin.saturating_add(time),
                        clip: clip.to_owned(),
                        cue: cue.clone(),
                    });
                }
            }
            self.elapsed = at;
            self.started = true;
            let Some((_, tr)) = pending else {
                let mut play = RigPlayback {
                    clip: Some(l.to_owned()),
                    time_ms: Some(at),
                    ..Default::default()
                };
                let layer = |name: &str, time, weight| MotionLayer {
                    clip: name.into(),
                    time_ms: time,
                    weight,
                    root: None,
                    mode: MixMode::CrossFade,
                };
                if t > 0. {
                    play.layers.push(layer(r, at, t));
                }
                if let Some((before, offset, span)) = &self.fade {
                    if at < u64::from(*span) {
                        let old = g
                            .states
                            .get(before)
                            .ok_or("Previous state no longer exists")?;
                        let (a, b, f) = old.pair(&self.parameters);
                        let remain = 1. - at as f32 / *span as f32;
                        let w = remain * f;
                        if w < 1. {
                            play.layers.push(layer(
                                a,
                                offset.saturating_add(at),
                                remaining_weight(remain, f, w),
                            ));
                        }
                        if w > 0. {
                            play.layers.push(layer(b, offset.saturating_add(at), w));
                        }
                    } else {
                        self.fade = None;
                    }
                }
                return Ok(AnimationFrame {
                    play,
                    events,
                    state: self.state.clone(),
                    elapsed: at,
                });
            };
            self.fade = (tr.fade_ms > 0).then(|| (self.state.clone(), at, tr.fade_ms));
            self.state = tr.to.clone();
            self.started = false;
            left = end - at;
            self.elapsed = 0;
            self.origin = self
                .origin
                .checked_add(at)
                .ok_or("Animation time overflow")?;
        }
        Err("Cyclic or excessive transitions in one frame".into())
    }
}
// Recover the contribution of the first source after the second source is mixed.
fn remaining_weight(old: f32, t: f32, second: f32) -> f32 {
    (old * (1. - t) / (1. - second)).clamp(0., 1.)
}
