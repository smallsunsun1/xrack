//! Compare the authored and installed motion libraries on two independent
//! fixed-step sessions. Compare stable placement IDs, never ECS handles.
use super::{Editor, invalid};
use crate::{motion, play};
use serde::Serialize;
use std::{collections::BTreeMap, io};
use xrack_game::{
    GameSession,
    animation::{
        AnimationEvent, MotionCause, MotionPlayback, MotionResult, MotionTransition, Player, Pose,
    },
    graph::Guard,
    map::{Placement, WorldMap},
};
use xrack_runtime::{MeshAsset3D, scene3d::MeshAnimationBlend};

#[derive(Default, Serialize)]
pub(super) struct Comparison {
    actors: usize,
    steps: u32,
    poses: usize,
    joint_samples: usize,
    events: usize,
}

fn members(map: &WorldMap) -> impl Iterator<Item = &Placement> {
    map.objects.iter().filter(|p| {
        map.scene
            .components(p.id)
            .is_some_and(|c| c.contains_key("MotionSource") || c.contains_key("MotionPlayback"))
    })
}

pub(super) fn linked(map: &WorldMap) -> bool {
    members(map).next().is_some()
}

struct Trial {
    session: play::Session,
    models: BTreeMap<u32, MeshAsset3D>,
    grids: motion::blend::Grids,
}

#[derive(PartialEq, Eq)]
enum Event {
    State(Pose, Pose),
    Cue(Pose),
    Step,
    Transition(u32, u32, Pose, Option<Guard>, u32, u32, MotionCause),
    Arrived(u32, bool),
    Rejected(u32),
    Group(Option<u32>, String, i64),
}

impl Trial {
    fn open(editor: &Editor, index: usize, name: &str) -> io::Result<Self> {
        let (_, map) = editor
            .documents()
            .nth(index)
            .filter(|_| editor.levels.catalog.names()[index] == name)
            .ok_or_else(|| invalid("Motion source scene no longer matches the installation"))?;
        let mut cache = motion::Cache::default();
        let models = members(map)
            .map(|p| {
                let v = play::visual(map, p.id);
                let key = v.as_ref().and_then(|v| v.model.key()).unwrap_or(&p.kind);
                let model = editor
                    .assets
                    .get(key)
                    .map(|asset| cache.model(map, p.id, key, asset, &editor.assets));
                (p.id, model.unwrap_or_default())
            })
            .collect();
        Ok(Self {
            session: editor
                .inspector
                .profile()
                .start_level(name, map, Default::default())?,
            models,
            grids: Default::default(),
        })
    }

    fn events(&self) -> Vec<(u32, Event)> {
        let world = &self.session.runtime.app.world;
        let mut events = Vec::new();
        let mut push = |entity, event| {
            if let Some(p) = world.get::<Placement>(entity)
                && self.models.contains_key(&p.id)
            {
                events.push((p.id, event));
            }
        };
        for &e in world.current_events::<AnimationEvent>() {
            match e {
                AnimationEvent::Changed { entity, from, to } => {
                    push(entity, Event::State(from, to))
                }
                AnimationEvent::Cue { entity, state } => push(entity, Event::Cue(state)),
                AnimationEvent::Step(entity) => push(entity, Event::Step),
            }
        }
        for e in world.current_events::<MotionTransition>() {
            push(
                e.entity,
                Event::Transition(
                    e.from,
                    e.to,
                    e.requested,
                    e.guard,
                    e.elapsed,
                    e.blend,
                    e.cause,
                ),
            );
        }
        for &result in world.current_events::<MotionResult>() {
            match result {
                MotionResult::Arrived {
                    entity,
                    target,
                    teleported,
                } => push(entity, Event::Arrived(target, teleported)),
                MotionResult::Rejected { entity, target } => push(entity, Event::Rejected(target)),
            }
        }
        for message in world.current_events::<xrack_game::groups::GroupMessage>() {
            let origin = world.get::<Placement>(message.sender).map(|p| p.id);
            push(
                message.recipient,
                Event::Group(origin, message.group.clone(), message.value),
            );
        }
        events
    }

    fn pose(
        &mut self,
        id: u32,
    ) -> io::Result<Option<(Player, MeshAnimationBlend, Option<MotionPlayback>)>> {
        let Some(entity) = self.session.entity(id) else {
            return Ok(None);
        };
        let state = self
            .session
            .runtime
            .app
            .world
            .get::<Player>(entity)
            .ok_or_else(|| invalid("Missing linked animation player"))?;
        let sample =
            motion::compose::playback(&mut self.grids, &self.session, id, &self.models[&id])
                .ok_or_else(|| invalid("Missing linked animation sample"))?;
        let blend =
            motion::constraints::mesh_blend(&sample.sample, sample.mix.as_ref(), &sample.layers);
        Ok(Some((
            state.clone(),
            blend,
            self.session
                .runtime
                .app
                .world
                .get::<MotionPlayback>(entity)
                .copied(),
        )))
    }
}

pub(super) fn compare(
    source: &Editor,
    installed: &Editor,
    index: usize,
    name: &str,
    ticks: u32,
) -> io::Result<Comparison> {
    let mut a = Trial::open(source, index, name)?;
    let mut b = Trial::open(installed, index, name)?;
    if !a.models.keys().eq(b.models.keys()) {
        return Err(invalid("Motion library membership changed during export"));
    }
    let ids = a.models.keys().copied().collect::<Vec<_>>();
    let mut report = Comparison {
        actors: ids.len(),
        steps: ticks,
        ..Default::default()
    };
    for tick in 1..=report.steps {
        a.session.step_checked().map_err(io::Error::other)?;
        b.session.step_checked().map_err(io::Error::other)?;
        let events = a.events();
        if events != b.events() {
            return Err(io::Error::other(format!(
                "Motion events diverged at tick {tick}"
            )));
        }
        report.events += events.len();
        for &id in &ids {
            let left = a.pose(id)?;
            let right = b.pose(id)?;
            let error =
                || io::Error::other(format!("Object {id} animation diverged at tick {tick}"));
            if left != right {
                return Err(error());
            }
            let Some((_, blend, _)) = left else { continue };
            report.poses += 1;
            match (motion::rig(&a.models[&id]), motion::rig(&b.models[&id])) {
                (None, None) => {}
                (Some(authored), Some(exported)) => {
                    let pose = authored.sampled_transforms(&blend);
                    if pose != exported.sampled_transforms(&blend) {
                        return Err(error());
                    }
                    report.joint_samples += pose.iter().flatten().count();
                }
                _ => return Err(error()),
            }
        }
    }
    Ok(report)
}
