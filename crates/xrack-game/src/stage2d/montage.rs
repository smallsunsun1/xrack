//! Authored animation sections on independent slots. Time, branching and
//! notifications belong to the fixed clock. Rendering sees frozen layers.
use super::*;
use crate::art2d as art;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Branch {
    pub gate: art::Gate,
    pub to: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Section {
    pub clip: String,
    pub root: Option<String>,
    pub mode: art::MixMode,
    /// Fixed steps on the stage clock. Trim and speed affect clip time only.
    pub ticks: u32,
    pub trim_ms: u32,
    pub speed: f32,
    pub looping: bool,
    pub fade_in: u32,
    pub fade_out: u32,
    /// Block equal or lower priority replacements during this window.
    pub lock_ticks: u32,
    /// First successful test wins. Then follow next, or exit the slot.
    pub branches: Vec<Branch>,
    pub next: Option<String>,
}
impl Default for Section {
    fn default() -> Self {
        Self {
            clip: String::new(),
            root: None,
            mode: art::MixMode::CrossFade,
            ticks: 30,
            trim_ms: 0,
            speed: 1.,
            looping: false,
            fade_in: 0,
            fade_out: 0,
            lock_ticks: 0,
            branches: vec![],
            next: None,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Montage {
    pub slot: String,
    pub entry: String,
    #[serde(default)]
    pub priority: i16,
    pub sections: BTreeMap<String, Section>,
}
impl Montage {
    pub(super) fn valid(&self) -> bool {
        name(&self.slot)
            && self.sections.contains_key(&self.entry)
            && self.sections.len() <= 128
            && self.sections.iter().all(|(key, s)| {
                name(key)
                    && name(&s.clip)
                    && s.root.as_deref().is_none_or(name)
                    && (1..=36000).contains(&s.ticks)
                    && (0.01..=16.).contains(&s.speed)
                    && s.fade_in <= s.ticks
                    && s.fade_out <= 3600
                    && s.lock_ticks <= s.ticks
                    && s.branches.len() <= 32
                    && s.branches
                        .iter()
                        .all(|b| b.gate.valid(0) && self.sections.contains_key(&b.to))
                    && s.next
                        .as_ref()
                        .is_none_or(|v| self.sections.contains_key(v))
            })
    }
    pub(super) fn preflight(
        &self,
        actor: &Actor,
        books: &BTreeMap<String, art::Book>,
        rigs: &BTreeMap<(String, String), art::Skin>,
    ) -> Result<()> {
        for (id, s) in &self.sections {
            let motion = Animation {
                clip: s.clip.clone(),
                root: s.root.clone(),
                ..Default::default()
            };
            let clip = motion.resolve(actor, books, rigs, 0, 0)?;
            yes(
                s.trim_ms < clip.duration_ms,
                &format!("{} / {}: trim beyond clip end", self.slot, id),
            )?;
        }
        Ok(())
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PlayingSection {
    pub cast: usize,
    pub marker: usize,
    pub name: String,
    pub start: u32,
    pub priority: i16,
    pub section: Section,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Release {
    source: PlayingSection,
    start: u32,
    span: u32,
    strength: f32,
    held: bool,
}
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Slot {
    pub active: Option<PlayingSection>,
    fading: Vec<Release>,
}
fn ramp(step: u32, span: u32) -> f32 {
    if span == 0 {
        1.
    } else {
        (step as f32 / span as f32).clamp(0., 1.)
    }
}
impl PlayingSection {
    fn definition<'a>(&self, plan: &'a Plan, actor: &str, slot: &str) -> Result<&'a Montage> {
        let marker = plan
            .skills
            .get(self.cast)
            .and_then(|s| s.script.cues.get(self.marker))
            .ok_or("Missing montage marker")?;
        let Action::Montage(m) = &marker.action else {
            return Err("Expected montage marker".into());
        };
        let owner = &plan.scene.casts[self.cast];
        yes(
            owner.actor.as_deref() == Some(actor)
                && owner.start + marker.tick <= self.start
                && m.slot == slot
                && self.priority == m.priority
                && m.sections.get(&self.name) == Some(&self.section),
            "Recorded montage has changed",
        )?;
        Ok(m)
    }
    fn event(&self, owner: &str, slot: &str, tick: u32, phase: AnimationPhase) -> AnimationEvent {
        AnimationEvent {
            actor: owner.into(),
            cast: self.cast,
            clip: self.section.clip.clone(),
            tick,
            phase,
            slot: Some(slot.into()),
            section: Some(self.name.clone()),
        }
    }
    fn weight(&self, tick: u32) -> f32 {
        ramp(tick.saturating_sub(self.start), self.section.fade_in)
    }
    fn age(&self, tick: u32) -> u64 {
        millis(tick).saturating_sub(millis(self.start))
    }
    fn time(&self, tick: u32) -> u64 {
        u64::from(self.section.trim_ms)
            + (self.age(tick) as f64 * f64::from(self.section.speed)).floor() as u64
    }
    fn track<'a>(&self, skin: &'a art::Skin) -> Option<(&'a art::RigClip, Option<u16>)> {
        let root = match self.section.root.as_ref() {
            Some(k) => Some(skin.joints.iter().position(|j| j.name == *k)? as u16),
            None => None,
        };
        Some((skin.motion.clips.get(&self.section.clip)?, root))
    }
    fn layer(&self, play: &mut art::RigPlayback, skin: &art::Skin, tick: u32, weight: f32) {
        let Some((clip, root)) = self.track(skin) else {
            return;
        };
        let age = self.time(tick);
        let duration = u64::from(clip.duration_ms).max(1);
        let time_ms = if self.section.looping {
            age % duration
        } else {
            age.min(duration - u64::from(clip.looping))
        };
        if weight > 0. {
            play.layers.push(art::MotionLayer {
                clip: self.section.clip.clone(),
                root,
                weight,
                time_ms,
                mode: self.section.mode,
            });
        }
    }
    fn next<'a>(&self, m: &'a Montage, actor: &Actor, tick: u32) -> Option<&'a String> {
        let params = actor
            .controller
            .as_ref()
            .and_then(|v| v.changes.range(..=u64::from(tick)).next_back());
        let empty = BTreeMap::new();
        let values = params.map_or(&empty, |(_, p)| p);
        let section = &m.sections[&self.name];
        let age = self.age(tick);
        section
            .branches
            .iter()
            .find(|b| b.gate.open(values, age))
            .map(|b| &b.to)
            .or(section.next.as_ref())
    }
}
impl Release {
    fn weight(&self, tick: u32) -> f32 {
        if self.held {
            self.strength
        } else {
            self.strength * (1. - ramp(tick.saturating_sub(self.start), self.span))
        }
    }
}
impl Slot {
    pub(super) fn pose(&self, play: &mut art::RigPlayback, skin: &art::Skin, tick: u32) {
        for f in &self.fading {
            f.source.layer(play, skin, tick, f.weight(tick));
        }
        if let Some(q) = &self.active {
            q.layer(play, skin, tick, q.weight(tick));
        }
    }
    pub fn layers(&self) -> usize {
        self.fading.len() + usize::from(self.active.is_some())
    }
    fn fade(&mut self, tick: u32, span: u32, next: Option<&Section>) -> Result<()> {
        if span == 0 {
            self.fading.clear();
            self.active = None;
            return Ok(());
        }
        let hold = |prior: &Section| {
            next.is_some_and(|n| n.mode == art::MixMode::CrossFade && n.root == prior.root)
        };
        for old in &mut self.fading {
            old.strength = old.weight(tick);
            old.held = hold(&old.source.section);
            old.start = tick;
            old.span = span;
        }
        self.fading.retain(|f| f.strength > 0.);
        if let Some(old) = self.active.take() {
            let strength = old.weight(tick);
            if strength > 0. {
                yes(
                    self.fading.len() < 32,
                    "Too many overlapping sections in one animation slot",
                )?;
                self.fading.push(Release {
                    strength,
                    held: hold(&old.section),
                    source: old,
                    start: tick,
                    span,
                });
            }
        }
        Ok(())
    }
    pub(super) fn validate(&self, plan: &Plan, actor: &str, slot: &str, tick: u32) -> Result<()> {
        yes(
            self.layers() > 0 && self.fading.len() <= 32,
            "Invalid slot history",
        )?;
        if let Some(q) = &self.active {
            q.definition(plan, actor, slot)?;
            yes(
                q.start <= tick && tick - q.start < q.section.ticks,
                "Invalid active section time",
            )?;
        }
        for f in &self.fading {
            f.source.definition(plan, actor, slot)?;
            yes(
                f.source.start <= f.start
                    && f.start <= tick
                    && f.span <= 36000
                    && tick - f.start < f.span
                    && (0.0..=1.).contains(&f.strength)
                    && (!f.held || self.active.is_some()),
                "Invalid montage release",
            )?;
        }
        Ok(())
    }
}

impl Sample {
    pub(super) fn change_montage(
        &mut self,
        plan: &Plan,
        cast: usize,
        marker: usize,
        action: &Action,
    ) -> Result<()> {
        let actor = plan.scene.casts[cast]
            .actor
            .as_deref()
            .ok_or("Montage requires an actor")?;
        let now = self.tick;
        match action {
            Action::Montage(m) => {
                let slots = self.montages.entry(actor.into()).or_default();
                yes(
                    slots.contains_key(&m.slot) || slots.len() < 32,
                    "Too many animation slots on actor",
                )?;
                let slot = slots.entry(m.slot.clone()).or_default();
                if let Some(current) = &slot.active {
                    if m.priority < current.priority
                        || (m.priority == current.priority
                            && now - current.start < current.section.lock_ticks)
                    {
                        return Ok(());
                    }
                    self.motion_events.push(current.event(
                        actor,
                        &m.slot,
                        now,
                        AnimationPhase::Interrupted,
                    ));
                }
                let section = m.sections[&m.entry].clone();
                slot.fade(now, section.fade_in, Some(&section))?;
                let start = PlayingSection {
                    cast,
                    marker,
                    name: m.entry.clone(),
                    start: now,
                    priority: m.priority,
                    section,
                };
                self.motion_events
                    .push(start.event(actor, &m.slot, now, AnimationPhase::Start));
                slot.active = Some(start);
            }
            Action::StopSlot {
                slot: key,
                fade_ticks,
            } => {
                if let Some(slot) = self
                    .montages
                    .get_mut(actor)
                    .and_then(|slots| slots.get_mut(key))
                {
                    if let Some(q) = &slot.active {
                        self.motion_events.push(q.event(
                            actor,
                            key,
                            now,
                            if *fade_ticks == 0 {
                                AnimationPhase::Complete
                            } else {
                                AnimationPhase::BlendOut
                            },
                        ));
                    }
                    slot.fade(now, *fade_ticks, None)?;
                }
            }
            _ => return Err("Expected a montage".into()),
        }
        self.poses.remove(actor);
        Ok(())
    }

    /// Return just the sections that own the elapsed interval. At a boundary
    /// a new pose is visible immediately, but its frame-zero cues fire on
    /// the first forward step, never both here and on the following step.
    pub(super) fn advance_montages(
        &mut self,
        plan: &Plan,
    ) -> Result<BTreeMap<String, Vec<(String, PlayingSection)>>> {
        let tick = self.tick;
        let mut intervals = BTreeMap::<String, Vec<(String, PlayingSection)>>::new();
        for (owner, slots) in &mut self.montages {
            let actor = plan
                .scene
                .actors
                .iter()
                .find(|a| a.id == *owner)
                .ok_or("Lost montage owner")?;
            for (key, slot) in &mut *slots {
                let last = slot.fading.last().map(|r| r.source.clone());
                slot.fading.retain(|r| tick - r.start < r.span);
                if slot.fading.is_empty() && slot.active.is_none() {
                    if let Some(end) = last {
                        self.motion_events.push(end.event(
                            owner,
                            key,
                            tick,
                            AnimationPhase::Complete,
                        ));
                    }
                    continue;
                }
                let Some(q) = slot.active.clone() else {
                    continue;
                };
                intervals
                    .entry(owner.clone())
                    .or_default()
                    .push((key.clone(), q.clone()));
                if tick - q.start < q.section.ticks {
                    continue;
                }
                let montage = q.definition(plan, owner, key)?;
                if let Some(to) = q.next(montage, actor, tick) {
                    let next = PlayingSection {
                        name: to.clone(),
                        section: montage.sections[to].clone(),
                        start: tick,
                        ..q.clone()
                    };
                    slot.fade(tick, next.section.fade_in, Some(&next.section))?;
                    self.motion_events
                        .push(q.event(owner, key, tick, AnimationPhase::Complete));
                    self.motion_events
                        .push(next.event(owner, key, tick, AnimationPhase::Start));
                    slot.active = Some(next);
                } else {
                    slot.fade(tick, q.section.fade_out, None)?;
                    self.motion_events.push(q.event(
                        owner,
                        key,
                        tick,
                        if slot.fading.is_empty() {
                            AnimationPhase::Complete
                        } else {
                            AnimationPhase::BlendOut
                        },
                    ));
                }
            }
            slots.retain(|_, s| s.layers() != 0);
        }
        self.montages.retain(|_, v| !v.is_empty());
        Ok(intervals)
    }

    pub(super) fn slot_cues(
        &mut self,
        actor: &Actor,
        part: &str,
        rig: &art::Skin,
        slots: &[(String, PlayingSection)],
        from: usize,
    ) -> Result<()> {
        let now = self.tick;
        for (slot, q) in slots {
            let Some((clip, root)) = q.track(rig) else {
                continue;
            };
            // Additive gestures leave movement notifications intact.
            if q.section.mode != art::MixMode::Additive {
                let mut tail = self.motion_cues.split_off(from);
                tail.retain(|cue| {
                    root.is_some_and(|r| cue.marker.cue.joint.is_none_or(|j| !rig.in_branch(r, j)))
                });
                self.motion_cues.append(&mut tail);
            }
            let after = if now - 1 == q.start {
                u64::from(q.section.trim_ms).checked_sub(1)
            } else {
                Some(q.time(now - 1))
            };
            for (at, cue) in clip.events_with_repeat(after, q.time(now), q.section.looping)? {
                if let (Some(mask), Some(j)) = (root, cue.joint)
                    && !rig.in_branch(mask, j)
                {
                    continue;
                }
                let delta = at.saturating_sub(u64::from(q.section.trim_ms));
                let time =
                    millis(q.start) + (delta as f64 / f64::from(q.section.speed)).ceil() as u64;
                yes(
                    self.motion_cues.len() < 65536,
                    "Too many montage cues in one step",
                )?;
                self.motion_cues.push(MotionCue {
                    actor: actor.id.clone(),
                    part: part.into(),
                    cast: Some(q.cast),
                    tick: now,
                    slot: Some(slot.clone()),
                    section: Some(q.name.clone()),
                    marker: art::FiredCue {
                        track: art::CueTrack::Clip,
                        clip: q.section.clip.clone(),
                        cue: cue.clone(),
                        at_ms: time.clamp(millis(now - 1), millis(now)),
                    },
                });
            }
        }
        Ok(())
    }
    pub(super) fn validate_slots(&self, plan: &Plan) -> Result<()> {
        for (owner, slots) in &self.montages {
            yes(
                !slots.is_empty() && slots.len() <= 32,
                "Invalid animation slot count",
            )?;
            for (name, slot) in slots {
                slot.validate(plan, owner, name, self.tick)?;
            }
        }
        Ok(())
    }
}

pub(super) fn valid_marker(
    plan: &Plan,
    cast: Option<usize>,
    slot: &Option<String>,
    section: &Option<String>,
    clip: &str,
    tick: u32,
) -> bool {
    match(slot,section){
        (None,None)=>true,
        (Some(key),Some(id))=>cast.and_then(|i|plan.skills.get(i).zip(plan.scene.casts.get(i)))
            .is_some_and(|(skill,owner)|skill.script.cues.iter().any(|cue|owner.start+cue.tick<=tick
            &&matches!(&cue.action, Action::Montage(m) if m.slot==*key&&m.sections.get(id).is_some_and(|s|s.clip==clip)))),
        _=>false,
    }
}
