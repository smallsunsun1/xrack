//! Fixed-step locomotion and action state machine. The renderer samples
//! the outgoing and incoming glTF clips using the same simulation clock.
use crate::graph::{MotionGraph, NodeKind};
mod layers;
mod playback;
mod space;
pub use playback::{MotionCause, MotionPlayback, MotionResult, PlaybackMode};
mod transitions;
use crate::{Plugin, combat::Vitals, transform::GlobalTransform};
pub use layers::{AnimationLayers, LayerMode, LayerSample, LayerTrack};
pub use space::{
    BlendAxis, BlendNode, BlendPoint, BlendSpace, Contribution, SpaceSample, StateBlend,
    StateBlends, Triangulation,
};
use xrack_ecs::{Component, Entity, Reflect, Schedule, Stage, System, World};

#[derive(
    Clone, Copy, Default, Reflect, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize,
)]
#[serde(rename_all = "snake_case")]
pub enum Pose {
    #[default]
    Idle,
    Travel,
    Cast,
    Hurt,
    Fallen,
}
#[derive(Component, Clone, Reflect)]
pub struct Animator {
    #[inspect(label = "Idle")]
    pub idle: String,
    #[inspect(label = "Move")]
    pub travel: String,
    #[inspect(label = "Cast")]
    pub cast: String,
    #[inspect(label = "Hit")]
    pub hurt: String,
    #[inspect(label = "Downed")]
    pub fallen: String,
    #[inspect(label = "Transition frames", max = 500)]
    pub blend_ticks: u32,
    #[inspect(label = "Step interval", max = 500)]
    pub stride_ticks: u32,
    #[inspect(label = "Action marker", max = 500)]
    pub cue_tick: u32,
}
impl Default for Animator {
    fn default() -> Self {
        Self {
            idle: "Idle".into(),
            travel: "Travel".into(),
            cast: "Cast".into(),
            hurt: "Hurt".into(),
            fallen: "Fallen".into(),
            blend_ticks: 5,
            stride_ticks: 12,
            cue_tick: 4,
        }
    }
}
impl Animator {
    pub fn clip(&self, pose: Pose) -> &str {
        match pose {
            Pose::Idle => &self.idle,
            Pose::Travel => &self.travel,
            Pose::Cast => &self.cast,
            Pose::Hurt => &self.hurt,
            Pose::Fallen => &self.fallen,
        }
    }
}
#[derive(Component, Clone, Default, Reflect, Debug, PartialEq)]
pub struct Player {
    pub state: Pose,
    pub node: u32,
    attack_clip: String,
    attack_seconds: f64,
    attack_started: u64,
    pub prior_node: u32,
    fade: u32,
    pub ticks: u32,
    pub previous: Option<Pose>,
    from_ticks: u32,
    last_position: Option<[f64; 3]>,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AnimationEvent {
    Changed {
        entity: Entity,
        from: Pose,
        to: Pose,
    },
    Step(Entity),
    Cue {
        entity: Entity,
        state: Pose,
    },
}
pub struct ClipSample<'a> {
    pub source: &'a str,
    pub source_time: f64,
    pub source_loop: bool,
    pub target: &'a str,
    pub target_time: f64,
    pub target_loop: bool,
    pub blend: f64,
}
fn repeats(pose: Pose) -> bool {
    matches!(pose, Pose::Idle | Pose::Travel)
}
/// Provenance of an actual MotionGraph state entry. A debugger can inspect
/// the edge chosen by the fixed step without replaying guard evaluation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MotionTransition {
    pub entity: Entity,
    pub from: u32,
    pub to: u32,
    pub requested: Pose,
    pub cause: MotionCause,
    pub guard: Option<crate::graph::Guard>,
    pub elapsed: u32,
    pub blend: u32,
}

struct FrameInput<'a> {
    position: [f64; 3],
    vitals: Option<&'a Vitals>,
    restart: bool,
}
impl Player {
    pub fn sample<'a>(
        &'a self,
        settings: &'a Animator,
        step: std::time::Duration,
    ) -> ClipSample<'a> {
        if !self.attack_clip.is_empty() {
            return ClipSample {
                source: &self.attack_clip,
                source_time: self.attack_seconds,
                source_loop: false,
                target: "",
                target_time: 0.,
                target_loop: false,
                blend: 0.,
            };
        }
        let seconds = step.as_secs_f64();
        if let Some(from) = self.previous.filter(|_| self.ticks < settings.blend_ticks) {
            let t = f64::from(self.ticks) / f64::from(settings.blend_ticks);
            ClipSample {
                source: settings.clip(from),
                source_time: f64::from(self.from_ticks) * seconds,
                source_loop: repeats(from),
                target: settings.clip(self.state),
                target_time: f64::from(self.ticks) * seconds,
                target_loop: repeats(self.state),
                blend: t * t * (3. - 2. * t),
            }
        } else {
            ClipSample {
                source: settings.clip(self.state),
                source_time: f64::from(self.ticks) * seconds,
                source_loop: repeats(self.state),
                target: "",
                target_time: 0.,
                target_loop: false,
                blend: 0.,
            }
        }
    }
    pub fn sample_graph<'a>(
        &'a self,
        settings: &'a Animator,
        graph: Option<&'a MotionGraph>,
        step: std::time::Duration,
    ) -> ClipSample<'a> {
        if !self.attack_clip.is_empty() {
            return self.sample(settings, step);
        }
        let Some(graph) = graph else {
            return self.sample(settings, step);
        };
        let lookup = |id| {
            if let NodeKind::State { clip, repeat, .. } = &graph.graph.node(id)?.kind {
                Some((clip.as_str(), *repeat))
            } else {
                None
            }
        };
        let Some((current, looping)) = lookup(self.node) else {
            return self.sample(settings, step);
        };
        let seconds = step.as_secs_f64();
        let time = f64::from(self.ticks) * seconds;
        if self.previous.is_some()
            && self.ticks < self.fade
            && let Some((old, old_loop)) = lookup(self.prior_node)
        {
            let t = f64::from(self.ticks) / f64::from(self.fade);
            return ClipSample {
                source: old,
                source_time: f64::from(self.from_ticks) * seconds,
                source_loop: old_loop,
                target: current,
                target_time: time,
                target_loop: looping,
                blend: t * t * (3. - 2. * t),
            };
        }
        ClipSample {
            source: current,
            source_time: time,
            source_loop: looping,
            target: "",
            target_time: 0.,
            target_loop: false,
            blend: 0.,
        }
    }
    /// Evaluate at the same sub-frame phase as GlobalTransform. Keep all
    /// event cursors and graph edges on the authoritative fixed clock.
    pub fn sample_at<'a>(
        &'a self,
        settings: &'a Animator,
        graph: Option<&'a MotionGraph>,
        step: std::time::Duration,
        alpha: f64,
    ) -> ClipSample<'a> {
        let mut value = self.sample_graph(settings, graph, step);
        let lag = if alpha.is_finite() {
            1. - alpha.clamp(0., 1.)
        } else {
            0.
        };
        let dt = lag * step.as_secs_f64();
        value.source_time = (value.source_time - dt).max(0.);
        if !value.target.is_empty() {
            value.target_time = (value.target_time - dt).max(0.);
            let length = if graph.and_then(|g| g.graph.node(self.node)).is_some() {
                self.fade
            } else {
                settings.blend_ticks
            };
            let t = (f64::from(self.ticks) - lag).max(0.) / f64::from(length.max(1));
            value.blend = t * t * (3. - 2. * t);
        }
        value
    }
    fn advance(
        &mut self,
        id: Entity,
        settings: &Animator,
        frame: FrameInput<'_>,
        graph: Option<(transitions::View<'_>, Option<transitions::Step<'_>>)>,
        mut emit: impl FnMut(AnimationEvent),
    ) -> Option<MotionTransition> {
        let FrameInput {
            position,
            vitals,
            restart,
        } = frame;
        let moving = self
            .last_position
            .is_some_and(|p| p.iter().zip(position).any(|(a, b)| (a - b).abs() > 1e-7));
        self.last_position = Some(position);
        let next = match vitals {
            Some(v) if !v.alive() => Pose::Fallen,
            Some(_) if !self.attack_clip.is_empty() => Pose::Cast,
            Some(v) if v.hurt > 0 => Pose::Hurt,
            Some(v) if v.casting > 0 => Pose::Cast,
            _ if moving => Pose::Travel,
            _ => Pose::Idle,
        };
        let mut transition = None;
        let mut reset = true;
        let (node, next, blend) = if let Some((graph, directed)) = graph {
            let step = directed.or_else(|| graph.resolve(self.node, next, self.ticks))?;
            let transitions::Step {
                current,
                pose,
                node,
                edge,
                cause,
                ..
            } = step;
            reset = step.reset;
            if self.node != node || self.state != pose || step.restart {
                transition = Some(MotionTransition {
                    entity: id,
                    from: current,
                    to: node,
                    requested: next,
                    cause,
                    elapsed: self.ticks,
                    guard: edge.map(|e| e.guard),
                    blend: edge.map_or(0, |e| e.blend),
                });
            }
            (node, pose, edge.map_or(0, |e| e.blend))
        } else {
            (0, next, settings.blend_ticks)
        };
        if restart || next != self.state || self.node != node || transition.is_some() {
            emit(AnimationEvent::Changed {
                entity: id,
                from: self.state,
                to: next,
            });
            self.prior_node = if self.node == 0 {
                graph.map_or(0, |(g, _)| g.graph.entry)
            } else {
                self.node
            };
            self.node = node;
            self.fade = blend;
            self.previous = (blend > 0).then_some(self.state);
            self.from_ticks = self.ticks;
            if reset {
                self.ticks = 0;
            }
            self.state = next;
        } else {
            self.ticks = self.ticks.saturating_add(1);
            if self.previous.is_some() {
                self.from_ticks = self.from_ticks.saturating_add(1);
                if self.ticks >= self.fade {
                    self.previous = None;
                }
            }
        }
        // Preserving the clock is a silent seek, not a new marker crossing.
        if !reset && transition.is_some() {
            return transition;
        }
        if self.state == Pose::Travel
            && settings.stride_ticks > 0
            && self.ticks > 0
            && self.ticks.is_multiple_of(settings.stride_ticks)
        {
            emit(AnimationEvent::Step(id));
        }
        if self.ticks == settings.cue_tick
            && matches!(self.state, Pose::Cast | Pose::Hurt | Pose::Fallen)
        {
            emit(AnimationEvent::Cue {
                entity: id,
                state: self.state,
            });
        }
        transition
    }
}
pub struct AnimatorPlugin;
impl Plugin for AnimatorPlugin {
    fn build(self, _: &mut World, s: &mut Schedule) {
        let mut plans = transitions::MotionPlans::default();
        s.system(
            "animation.transition",
            &[],
            System::write(move |world, out| {
                plans.refresh(world);
                let actors: Vec<_> = world.ordered::<Animator>().map(|(id, _)| id).collect();
                for id in actors {
                    let pulses = crate::play::LocalStep::count(world, id);
                    for remaining in (1..=pulses).rev() {
                        let Some(position) =
                            world.get::<GlobalTransform>(id).map(|g| g.current.origin())
                        else {
                            continue;
                        };
                        let Some(settings) = world.get::<Animator>(id) else {
                            continue;
                        };
                        let prior = world.get::<Player>(id);
                        let initial = prior.is_none_or(|p| p.last_position.is_none());
                        let mut player = prior.cloned().unwrap_or_default();
                        // The simulation published one final pose for this host frame.
                        // Interpolate its displacement so a second pulse doesn't
                        // incorrectly transition a moving actor back to idle.
                        let mut at = [position.x, position.y, position.z];
                        if remaining > 1
                            && let Some(last) = player.last_position
                        {
                            at = std::array::from_fn(|i| {
                                last[i] + (at[i] - last[i]) / f64::from(remaining)
                            });
                        }
                        let prior_state = player.state;
                        let prior_request =
                            world.get::<MotionPlayback>(id).copied().unwrap_or_default();
                        let mut request = prior_request;
                        let (directed, result) = plans.drive(world, id, &player, &mut request);
                        let active = world.get::<crate::melee::Swing>(id).and_then(|s| {
                            let track = world.get::<crate::melee::AttackSet>(id)?.get(s.slot)?;
                            Some((s, track))
                        });
                        let restart =
                            active.is_some_and(|(s, _)| s.started != player.attack_started);
                        if let Some((s, track)) = active {
                            player.attack_started = s.started;
                            player.attack_clip.clone_from(&track.clip);
                            player.attack_seconds = s.frame / f64::from(track.fps);
                        } else {
                            player.attack_clip.clear();
                        }
                        let view = if active.is_some() {
                            None
                        } else {
                            plans.view(world, id)
                        };
                        let transition = player.advance(
                            id,
                            settings,
                            FrameInput {
                                position: at,
                                vitals: world.get::<Vitals>(id),
                                restart,
                            },
                            view.map(|g| (g, directed)),
                            |event| out.send(event),
                        );
                        // Resolve pose names only on entry. A missing optional state
                        // leaves manual playback intact. A restored player resumes
                        // its phase even when a one-shot has already finished.
                        if let Some(sprite) = world.get::<crate::atlas::Flipbook>(id)
                            && sprite.follow_pose
                            && ((initial && sprite.active.is_empty())
                                || restart
                                || player.state != prior_state
                                || transition.is_some())
                            && let Some(clip) = view
                                .and_then(|view| match &view.graph.node(player.node)?.kind {
                                    NodeKind::State { clip, .. } => sprite.named(clip),
                                    _ => None,
                                })
                                .or_else(|| active.and_then(|(_, t)| sprite.named(&t.clip)))
                                .or_else(|| sprite.named(settings.clip(player.state)))
                        {
                            let name = clip.name.clone();
                            let preserve = !initial && directed.is_some_and(|s| !s.reset);
                            let restart = !initial || directed.is_some_and(|s| s.restart);
                            if let Some(sprite) = world.get_mut::<crate::atlas::Flipbook>(id) {
                                if preserve {
                                    let _ = sprite.switch_preserving_time(&name);
                                } else {
                                    let _ = sprite.play_clip(&name, restart);
                                }
                            }
                        }
                        if let Some(transition) = transition {
                            out.send(transition);
                        }
                        if let Some(event) = result {
                            out.send(event);
                        }
                        if request != prior_request {
                            let _ = world.insert(id, request);
                        }
                        let _ = world.insert(id, player);
                    }
                }
            })
            .in_stage(Stage::PostUpdate),
        );
    }
}
