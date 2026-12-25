//! Presentation-only motion evaluation. Both application hosts share the
//! same clock, clip priorities, additive masks and ground-contact handling.
use super::{
    blend::{self, Grids, SpaceMix},
    constraints::{self, FootLocks, JointRotation, Space},
};
use crate::play::Session;
use std::{collections::BTreeMap, io};
use xrack_ecs::Entity;
use xrack_game::{
    animation::{AnimationLayers, Animator, ClipSample, LayerSample, Player},
    graph::MotionGraph,
    motion::{ControlRig, MotionMatching},
    physics::{Grounding, Rider},
    presentation,
};
use xrack_runtime::MeshAsset3D;

pub struct Playback<'a> {
    pub sample: ClipSample<'a>,
    pub mix: Option<SpaceMix>,
    pub layers: Vec<LayerSample>,
}

impl Playback<'_> {
    pub fn clip(&self) -> presentation::ClipSample {
        if let Some(m) = &self.mix {
            presentation::ClipSample {
                source: m.center.clone(),
                time: m.base_time,
                looping: true,
                target: m.side.clone(),
                target_time: m.side_time,
                target_loop: true,
                blend: m.side_weight,
            }
        } else {
            let s = &self.sample;
            presentation::ClipSample {
                source: s.source.into(),
                time: s.source_time,
                looping: s.source_loop,
                target: s.target.into(),
                target_time: s.target_time,
                target_loop: s.target_loop,
                blend: s.blend,
            }
        }
    }
}

/// A baked attack uses the facing captured at windup. The mesh carries
/// its own root channel, so the extracted movement must be removed once.
pub fn attack_transform(session: &Session, id: u32, mesh: &MeshAsset3D) -> Option<(f64, [f64; 2])> {
    let world = &session.runtime.app.world;
    let e = session.entity(id)?;
    let swing = world.get::<xrack_game::melee::Swing>(e)?;
    let track = world
        .get::<xrack_game::melee::AttackSet>(e)?
        .get(swing.slot)?;
    if mesh.animation_duration(&track.clip) <= 0. {
        return None;
    }
    xrack_game::melee::model_pose(world, e, session.display_alpha())
}

/// A cinematic can key the pose and the clip independently. Cinema wins
/// each keyed channel. Attack root motion only belongs to an actual attack
/// clip. The fixed simulation runs regardless of these presentation choices.
pub struct Performance<'a> {
    pub placement: Option<xrack_game::view::cinematic::PlacementSample>,
    pub motion: Option<Playback<'a>>,
    pub attack: Option<(f64, [f64; 2])>,
}
impl Performance<'_> {
    pub fn facing(&self, fallback: f64) -> (f64, [f64; 2]) {
        if let Some(stage) = self.placement {
            return (stage.yaw, [0.; 2]);
        }
        self.attack.unwrap_or((fallback, [0.; 2]))
    }
}
pub fn project<'a>(
    grids: &mut Grids,
    session: Option<&'a Session>,
    id: u32,
    mesh: &MeshAsset3D,
    track: Option<(&'a xrack_game::view::cinematic::ActorTrack, f64)>,
) -> Performance<'a> {
    let placement = track.and_then(|(t, at)| t.placement(at));
    if let Some(sample) = track.and_then(|(t, at)| t.animation(at)) {
        return Performance {
            placement,
            motion: Some(Playback {
                sample,
                mix: None,
                layers: vec![],
            }),
            attack: None,
        };
    }
    let attack = session
        .filter(|_| placement.is_none())
        .and_then(|s| attack_transform(s, id, mesh));
    let motion = session.and_then(|s| live_playback(grids, s, id, mesh));
    Performance {
        placement,
        motion,
        attack,
    }
}
pub fn sample<'a>(
    grids: &mut Grids,
    session: &'a Session,
    id: u32,
    mesh: &MeshAsset3D,
) -> Performance<'a> {
    project(grids, Some(session), id, mesh, session.cinematic_track(id))
}

pub fn playback<'a>(
    grids: &mut Grids,
    session: &'a Session,
    id: u32,
    mesh: &MeshAsset3D,
) -> Option<Playback<'a>> {
    sample(grids, session, id, mesh).motion
}

fn live_playback<'a>(
    grids: &mut Grids,
    session: &'a Session,
    id: u32,
    mesh: &MeshAsset3D,
) -> Option<Playback<'a>> {
    let world = &session.runtime.app.world;
    let e = session.entity(id)?;
    if let Some(swing) = world.get::<xrack_game::melee::Swing>(e)
        && let Some(track) = world
            .get::<xrack_game::melee::AttackSet>(e)?
            .get(swing.slot)
        && mesh.animation_duration(&track.clip) > 0.
    {
        let frame =
            swing.previous_frame + (swing.frame - swing.previous_frame) * session.display_alpha();
        return Some(Playback {
            sample: ClipSample {
                source: &track.clip,
                source_time: frame / f64::from(track.fps),
                source_loop: false,
                target: "",
                target_time: 0.,
                target_loop: false,
                blend: 0.,
            },
            mix: None,
            layers: vec![],
        });
    }
    let player = world.get::<Player>(e)?;
    let clock = session.runtime.app.time();
    let alpha = session.display_alpha();
    let sample = player.sample_at(
        world.get::<Animator>(e)?,
        world.get::<MotionGraph>(e),
        clock.delta,
        alpha,
    );
    let mix = blend::playback(grids, id, mesh, world, e, clock, session.display_time());
    let overlays = world
        .get::<AnimationLayers>(e)
        .map(|layers| layers.sample_at(player, clock, alpha))
        .unwrap_or_default();
    let layers = blend::layers(mix.as_ref(), overlays);
    Some(Playback {
        sample,
        mix,
        layers,
    })
}

#[derive(Default)]
pub struct RigCache(BTreeMap<Entity, FootLocks>);
impl RigCache {
    pub fn clear(&mut self) {
        self.0.clear();
    }
    pub fn retain_live(&mut self, session: &Session) {
        let world = &session.runtime.app.world;
        self.0
            .retain(|&e, _| world.get::<ControlRig>(e).is_some_and(|r| r.live));
    }
    pub fn solve(
        &mut self,
        session: &Session,
        id: u32,
        mesh: &MeshAsset3D,
        motion: &Playback<'_>,
        space: Space<'_>,
    ) -> io::Result<(Vec<JointRotation>, f64)> {
        let world = &session.runtime.app.world;
        let Some(e) = session.entity(id) else {
            return Ok(Default::default());
        };
        let Some(controls) = world.get::<ControlRig>(e).filter(|r| r.live) else {
            return Ok(Default::default());
        };
        let free = world.has::<Rider>(e) || world.get::<Grounding>(e).is_some_and(|g| !g.grounded);
        let mut partial;
        let controls = if free {
            self.0.remove(&e);
            partial = controls.clone();
            partial.contacts.retain(|c| !c.ground);
            partial.balance_cm = 0;
            &partial
        } else {
            controls
        };
        let contact = world
            .get::<MotionMatching>(e)
            .filter(|lib| !free && !lib.feet.is_empty())
            .map(|lib| {
                (
                    self.0.entry(e).or_default(),
                    lib,
                    session.runtime.app.time().tick,
                )
            });
        constraints::live(
            controls,
            mesh,
            &motion.sample,
            motion.mix.as_ref(),
            &motion.layers,
            space,
            contact,
        )
    }
}
