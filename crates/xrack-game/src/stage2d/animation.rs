//! Animation overlays run above a continuously ticking locomotion controller.
//! The fixed clock owns release and interruption. A draw or a seek cannot
//! deliver new gameplay callbacks.
use super::*;
use crate::art2d as art;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum EndMode {
    /// Follow the clip's own looping flag. A one-shot returns to locomotion.
    #[default]
    Auto,
    Return,
    Hold,
    Loop,
}
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Animation {
    pub clip: String,
    pub end: EndMode,
    pub fade_in_ms: u32,
    pub fade_out_ms: u32,
    pub root: Option<String>,
    pub priority: i16,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ActiveClip {
    pub animation: Animation,
    pub cast: usize,
    pub start: u32,
    pub duration_ms: u32,
    pub end: EndMode,
    release: Option<(u32, u32, f32)>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum AnimationPhase {
    Start,
    Interrupted,
    BlendOut,
    Complete,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct AnimationEvent {
    pub slot: Option<String>,
    pub section: Option<String>,
    pub actor: String,
    pub cast: usize,
    pub clip: String,
    pub tick: u32,
    pub phase: AnimationPhase,
}
/// One rig marker delivered on a forward step. The cast is absent for
/// movement and the actor's own clip. Frame zero is delivered with step one.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MotionCue {
    pub slot: Option<String>,
    pub section: Option<String>,
    pub actor: String,
    pub part: String,
    pub cast: Option<usize>,
    pub tick: u32,
    pub marker: art::FiredCue,
}

impl MotionCue {
    pub(super) fn validate(&self, plan: &Plan, tick: u32) -> Result<()> {
        let actor = plan
            .scene
            .actors
            .iter()
            .find(|a| a.id == self.actor)
            .ok_or("Missing marker owner")?;
        let part = plan
            .rigs
            .get(&(actor.atlas.clone(), self.part.clone()))
            .ok_or("Missing marker rig")?;
        let clip = part
            .motion
            .clips
            .get(&self.marker.clip)
            .ok_or("Missing marker clip")?;
        yes(
            tick > 0
                && self.tick == tick
                && self.marker.at_ms <= millis(tick)
                && self.marker.at_ms >= millis(tick - 1)
                && clip.cues.contains(&self.marker.cue)
                && self.marker.applies_to(part)
                && (self.cast.is_none() || matches!(self.marker.track, art::CueTrack::Clip))
                && montage::valid_marker(
                    plan,
                    self.cast,
                    &self.slot,
                    &self.section,
                    &self.marker.clip,
                    tick,
                )
                && self.cast.is_none_or(|i| {
                    plan.scene.casts.get(i).and_then(|c| c.actor.as_ref()) == Some(&self.actor)
                }),
            "Invalid animation marker",
        )
    }
}

impl Animation {
    pub(super) fn valid(&self) -> bool {
        name(&self.clip)
            && self.root.as_ref().is_none_or(|v| name(v))
            && self.fade_in_ms <= 60000
            && self.fade_out_ms <= 60000
    }
    pub(super) fn resolve(
        &self,
        actor: &Actor,
        books: &BTreeMap<String, art::Book>,
        rigs: &BTreeMap<(String, String), art::Skin>,
        cast: usize,
        start: u32,
    ) -> Result<ActiveClip> {
        let book = &books[&actor.atlas];
        let clip = book
            .rigs
            .keys()
            .filter_map(|part| rigs.get(&(actor.atlas.clone(), part.clone())))
            .filter(|rig| {
                self.root
                    .as_ref()
                    .is_none_or(|root| rig.joints.iter().any(|j| j.name == *root))
            })
            .find_map(|rig| rig.motion.clips.get(&self.clip))
            .ok_or_else(|| {
                format!(
                    "{}: unknown motion or joint mask for '{}'",
                    actor.id, self.clip
                )
            })?;
        let end = match self.end {
            EndMode::Auto if clip.looping => EndMode::Loop,
            EndMode::Auto => EndMode::Return,
            other => other,
        };
        Ok(ActiveClip {
            animation: self.clone(),
            cast,
            start,
            duration_ms: clip.duration_ms,
            end,
            release: None,
        })
    }
}
impl ActiveClip {
    fn track<'a>(&self, rig: &'a art::Skin) -> Option<(&'a art::RigClip, Option<u16>)> {
        let clip = rig.motion.clips.get(&self.animation.clip)?;
        let root = match &self.animation.root {
            Some(name) => Some(rig.joints.iter().position(|j| j.name == *name)? as u16),
            None => None,
        };
        Some((clip, root))
    }
    fn event(&self, actor: &str, tick: u32, phase: AnimationPhase) -> AnimationEvent {
        AnimationEvent {
            actor: actor.into(),
            slot: None,
            section: None,
            cast: self.cast,
            clip: self.animation.clip.clone(),
            tick,
            phase,
        }
    }
    fn elapsed(&self, tick: u32) -> u64 {
        millis(tick.saturating_sub(self.start))
    }
    fn finished(&self, tick: u32) -> bool {
        if let Some((start, span, _)) = self.release {
            return millis(tick.saturating_sub(start)) >= u64::from(span);
        }
        self.end == EndMode::Return && self.elapsed(tick) >= u64::from(self.duration_ms)
    }
    fn fading(&self, tick: u32) -> bool {
        self.release.is_some()
            || (self.end == EndMode::Return
                && self.animation.fade_out_ms > 0
                && self.elapsed(tick) + u64::from(self.animation.fade_out_ms)
                    >= u64::from(self.duration_ms))
    }
    fn weight(&self, tick: u32) -> f32 {
        let ramp = |n: u64, d: u32| {
            if d == 0 {
                1.
            } else {
                (n as f32 / d as f32).clamp(0., 1.)
            }
        };
        if let Some((start, span, w)) = self.release {
            return w * (1. - ramp(millis(tick.saturating_sub(start)), span));
        }
        let age = self.elapsed(tick);
        let fade_in = ramp(age, self.animation.fade_in_ms);
        if self.end == EndMode::Return {
            return fade_in.min(ramp(
                u64::from(self.duration_ms).saturating_sub(age),
                self.animation.fade_out_ms,
            ));
        }
        fade_in
    }
    pub(super) fn validate(&self, plan: &Plan, actor: &Actor, tick: u32) -> Result<()> {
        let bound = plan
            .scene
            .casts
            .get(self.cast)
            .ok_or("Unknown motion owner")?;
        yes(
            bound.actor.as_ref() == Some(&actor.id)
                && self.start >= bound.start
                && self.start <= tick
                && !self.finished(tick)
                && self.animation.valid()
                && self.release.is_none_or(|(s, d, w)| {
                    s >= self.start && s <= tick && d <= 60000 && (0.0..=1.).contains(&w)
                }),
            "Invalid recorded clip",
        )?;
        let def = self
            .animation
            .resolve(actor, &plan.books, &plan.rigs, self.cast, self.start)?;
        yes(
            def.duration_ms == self.duration_ms && def.end == self.end,
            "Clip metadata changed",
        )
    }
}
impl Sample {
    pub(super) fn override_motion(
        &mut self,
        plan: &Plan,
        cast: usize,
        action: &Action,
    ) -> Result<()> {
        let id = plan.scene.casts[cast]
            .actor
            .as_deref()
            .ok_or("Attach an actor for an animation")?;
        let actor = plan
            .scene
            .actors
            .iter()
            .find(|a| a.id == id)
            .ok_or("No motion owner")?;
        let t = self.tick;
        match action {
            Action::Animate(a) => {
                if let Some(current) = self.clips.get(id) {
                    if a.priority < current.animation.priority && !current.fading(t) {
                        return Ok(());
                    }
                    self.motion_events
                        .push(current.event(id, t, AnimationPhase::Interrupted));
                }
                let clip = a.resolve(actor, &plan.books, &plan.rigs, cast, t)?;
                self.motion_events
                    .push(clip.event(id, t, AnimationPhase::Start));
                if clip.fading(t) {
                    self.motion_events
                        .push(clip.event(id, t, AnimationPhase::BlendOut));
                }
                self.clips.insert(id.to_string(), clip);
            }
            Action::Resume { fade_ms } => {
                if let Some(current) = self.clips.get_mut(id) {
                    if *fade_ms == 0 {
                        self.motion_events
                            .push(current.event(id, t, AnimationPhase::Complete));
                        self.clips.remove(id);
                    } else if !current.fading(t) {
                        self.motion_events
                            .push(current.event(id, t, AnimationPhase::BlendOut));
                        current.release = Some((t, *fade_ms, current.weight(t)));
                    }
                }
            }
            _ => return Err("Expected motion cue".into()),
        }
        self.poses.remove(id);
        Ok(())
    }
    pub(super) fn collect_cues(
        &mut self,
        actor: &Actor,
        part: &str,
        rig: &art::Skin,
        mut base: Vec<art::FiredCue>,
    ) -> Result<()> {
        let now = self.tick;
        if now == 0 {
            return Ok(());
        }
        let previous = now - 1;
        let mut push = |cast, marker| -> Result<()> {
            yes(
                self.motion_cues.len() < 65536,
                "Too many animation markers in one step",
            )?;
            self.motion_cues.push(MotionCue {
                slot: None,
                section: None,
                actor: actor.id.clone(),
                part: part.into(),
                tick: now,
                cast,
                marker,
            });
            Ok(())
        };
        let active = self
            .clips
            .get(&actor.id)
            .filter(|a| a.release.is_none())
            .and_then(|a| a.track(rig).map(|(clip, root)| (a, clip, root)));
        if let Some((action, clip, root)) = active {
            // A partial action leaves notifications on unaffected joints
            // (e.g. footsteps under an upper-body attack) in locomotion.
            base.retain(|f| {
                root.is_some_and(|mask| f.cue.joint.is_none_or(|j| !rig.in_branch(mask, j)))
            });
            let after = (previous > action.start).then(|| action.elapsed(previous));
            let until = action.elapsed(now);
            for (offset, cue) in
                clip.events_with_repeat(after, until, action.end == EndMode::Loop)?
            {
                if let (Some(mask), Some(joint)) = (root, cue.joint)
                    && !rig.in_branch(mask, joint)
                {
                    continue;
                }
                push(
                    Some(action.cast),
                    art::FiredCue {
                        track: art::CueTrack::Clip,
                        at_ms: millis(action.start) + offset,
                        clip: action.animation.clip.clone(),
                        cue: cue.clone(),
                    },
                )?;
            }
        }
        for marker in base {
            push(None, marker)?;
        }
        Ok(())
    }
    pub(super) fn finish_motions(&mut self) {
        let t = self.tick;
        self.clips.retain(|name, clip| {
            if clip.fading(t) && !clip.fading(t.saturating_sub(1)) {
                self.motion_events
                    .push(clip.event(name, t, AnimationPhase::BlendOut));
            }
            if clip.finished(t) {
                self.motion_events
                    .push(clip.event(name, t, AnimationPhase::Complete));
                false
            } else {
                true
            }
        });
    }
}

impl Actor {
    pub fn motion(&self, rig: &art::Skin, part: &str, sample: &Sample) -> Result<art::RigPlayback> {
        let mut play =
            if let Some(control) = sample.controllers.get(&self.id).and_then(|v| v.get(part)) {
                control.play.clone()
            } else if let Some(clip) = &self.clip
                && rig.motion.clips.contains_key(clip)
            {
                art::RigPlayback {
                    clip: Some(clip.clone()),
                    time_ms: Some(millis(sample.tick)),
                    ..Default::default()
                }
            } else {
                art::RigPlayback::default()
            };
        if let Some(active) = sample.clips.get(&self.id)
            && !active.finished(sample.tick)
            && let Some((clip, root)) = active.track(rig)
        {
            let duration = u64::from(clip.duration_ms).max(1);
            let age = active.elapsed(sample.tick);
            let time_ms = if active.end == EndMode::Loop {
                age % duration
            } else {
                age.min(duration - u64::from(clip.looping))
            };
            play.layers.push(art::MotionLayer {
                clip: active.animation.clip.clone(),
                time_ms,
                weight: active.weight(sample.tick),
                root,
                mode: art::MixMode::CrossFade,
            });
        }
        if let Some(slots) = sample.montages.get(&self.id) {
            for slot in slots.values() {
                slot.pose(&mut play, rig, sample.tick);
            }
        }
        Ok(play)
    }
}

impl Actor {
    /// Transforms after the same constraints and secondary motion used by
    /// sockets. The part origin and actor world matrix are applied by callers.
    pub fn posed<'a>(
        &self,
        rig: &art::Skin,
        part: &str,
        sample: &'a Sample,
    ) -> Result<std::borrow::Cow<'a, [Transform]>> {
        if let Some(pose) = sample.poses.get(&self.id).and_then(|p| p.get(part)) {
            yes(pose.len() == rig.joints.len(), "Incomplete joint pose")?;
            return Ok(std::borrow::Cow::Borrowed(pose));
        }
        let play = self.motion(rig, part, sample)?;
        let animation = rig.animate(&play, millis(sample.tick))?;
        let mut rest = rig.rest();
        for (bone, d) in rest.iter_mut().zip(animation.deltas) {
            *bone = d.transform().then(*bone);
        }
        let pose = rig.pose(&rig.constrained(&rest, &Default::default())?)?;
        Ok(std::borrow::Cow::Owned(pose.world))
    }
}
