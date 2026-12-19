//! Stable links between placements, mirrored combatants and presentation.
//! A link is assigned only on spawn and copied explicitly when forking a world.
use super::{Battle, Figure, Playtest, Pos, PublishedFigures, maps, skirmish::Side};
use std::{collections::BTreeMap, io};
use xrack_ecs::Entity;
use xrack_game::{map::WorldMap, presentation::AuthoredPose};

pub use crate::authored::Poses;
pub(crate) use crate::authored::{Origins, health};
pub(crate) fn apply(
    game: &mut Battle,
    origins: &Origins,
    rows: &mut PublishedFigures,
    poses: &Poses,
) {
    crate::authored::move_units(game, origins, &mut rows.authored, poses);
    present(game, rows, poses);
}
pub(crate) fn present(game: &Battle, rows: &mut PublishedFigures, poses: &Poses) {
    rows.props.clear();
    if let Some(scenario) = &game.scenario {
        for p in &scenario.map().objects {
            let Some(pose) = poses.get(&p.id) else {
                continue;
            };
            if !maps::is_actor(&p.kind)
                && (maps::unit(&p.kind).is_some() || !pose.model.is_loaded())
            {
                continue;
            }
            let base = maps::position(p);
            let [pitch, yaw, roll] = pose.orientation.unwrap_or_default();
            let size = pose.scale.unwrap_or(1.);
            for side in Side::ALL {
                let at = side.position(Pos(
                    base.0 + pose.translation[0] / 100.,
                    base.1 + pose.translation[2] / 100.,
                ));
                let mut row = Figure {
                    x: at.0,
                    z: at.1,
                    altitude: game.surface.height(at) + pose.translation[1],
                    size,
                    pitch,
                    roll,
                    yaw: yaw + if side == Side::East { 180. } else { 0. },
                    custom_mesh: pose.model.is_loaded(),
                    model: pose.model.clone(),
                    surface: pose.material.clone(),
                    tinted: pose.tint.is_some(),
                    tint: pose.tint.unwrap_or_default(),
                    ..Default::default()
                };
                if let Some(a) = &pose.animation {
                    row.clip = a.source.clone();
                    row.phase = a.time;
                    row.once_only = !a.looping;
                    row.next_clip = a.target.clone();
                    row.next_phase = a.target_time;
                    row.next_loop = a.target_loop;
                    row.blend = a.blend;
                }
                rows.props.push(row);
            }
        }
    }
}

pub struct TrialState {
    game: Battle,
    origins: Origins,
    authored: BTreeMap<Entity, AuthoredPose>,
    props: Vec<Figure>,
}
impl TrialState {
    fn copy(game: &Battle, origins: &Origins, rows: Option<&PublishedFigures>) -> Self {
        let (next, ids) = game.fork();
        let mapped = origins
            .iter()
            .map(|(key, &value)| (ids.get(key).copied().unwrap_or(*key), value))
            .collect();
        let authored = rows
            .iter()
            .flat_map(|r| r.authored.iter())
            .filter_map(|(key, p)| Some((*ids.get(key)?, p.clone())))
            .collect();
        Self {
            game: next,
            origins: mapped,
            authored,
            props: rows.map_or_else(Vec::new, |r| r.props.clone()),
        }
    }
}
impl Playtest {
    pub fn snapshot(&self) -> TrialState {
        TrialState::copy(
            &self.game.borrow(),
            &self.origins,
            self.published.borrow().as_ref(),
        )
    }
    pub fn restore(&mut self, source: &TrialState) {
        let (game, ids) = source.game.fork();
        self.origins = source
            .origins
            .iter()
            .map(|(key, &v)| (ids.get(key).copied().unwrap_or(*key), v))
            .collect();
        let authored = source
            .authored
            .iter()
            .filter_map(|(key, p)| Some((*ids.get(key)?, p.clone())))
            .collect();
        *self.game.borrow_mut() = game;
        *self.published.borrow_mut() = Some(PublishedFigures {
            authored,
            props: source.props.clone(),
            ..Default::default()
        });
    }
    pub fn live_point(&self, source: &WorldMap, id: u32, poses: &Poses) -> Option<[u32; 2]> {
        let game = self.game.borrow();
        let p = source.objects.iter().find(|p| p.id == id)?;
        if maps::unit(&p.kind).is_some() {
            let (key, _) = self.origins.iter().find(|(_, v)| **v == (id, Side::West))?;
            return game.world.get::<Pos>(*key).copied().map(maps::pixel);
        }
        let pose = poses.get(&id)?;
        let at = maps::position(p);
        Some(maps::pixel(Pos(
            at.0 + pose.translation[0] / 100.,
            at.1 + pose.translation[2] / 100.,
        )))
    }

    /// Check every rule before replacing native bindings. Camp and mission
    /// state belongs to an entire match and requires a new trial.
    pub fn reconcile(&mut self, old: &WorldMap, next: &WorldMap) -> io::Result<()> {
        let scenario = maps::Scenario::new(next.clone())?;
        let before: BTreeMap<_, _> = old.objects.iter().map(|p| (p.id, p)).collect();
        let after: BTreeMap<_, _> = next.objects.iter().map(|p| (p.id, p)).collect();
        let fixed =
            |kind: &str| !maps::is_actor(kind) && !maps::unit(kind).is_some_and(|k| k.resource());
        if old.scene.terrain != next.scene.terrain
            || old.scene.abilities != next.scene.abilities
            || old.scene.missions != next.scene.missions
            || old.objects.iter().any(|p| {
                fixed(&p.kind)
                    && after.get(&p.id).is_none_or(|q| {
                        q.kind != p.kind || (q.at != p.at && maps::unit(&p.kind).is_none())
                    })
            })
            || next
                .objects
                .iter()
                .any(|p| fixed(&p.kind) && before.get(&p.id).is_none_or(|q| q.kind != p.kind))
        {
            return Err(io::Error::other(
                "Restart to replace match rules, terrain, required units or objectives",
            ));
        }
        let mut game = self.game.borrow_mut();
        self.origins.retain(|entity, (id, side)| {
            let Some(p) = after
                .get(id)
                .filter(|p| before.get(id).is_some_and(|q| q.kind == p.kind))
            else {
                game.world.despawn(*entity);
                return false;
            };
            if before.get(id).is_some_and(|q| q.at != p.at)
                && let Some(pos) = game.world.get_mut::<Pos>(*entity)
            {
                *pos = side.position(maps::position(p));
                if let Some(rows) = self.published.borrow_mut().as_mut() {
                    if rows
                        .authored
                        .remove(entity)
                        .and_then(|p| p.collision_radius)
                        .is_some()
                        && let Some(unit) = game.world.get_mut::<crate::battle::Unit>(*entity)
                    {
                        unit.radius = unit.kind.radius();
                    }
                }
            }
            true
        });
        for p in &next.objects {
            if before.get(&p.id).is_some_and(|q| q.kind == p.kind) {
                continue;
            }
            if let Some(kind) = maps::unit(&p.kind) {
                for side in Side::ALL {
                    let id = game.spawn(side.unit(kind), side.position(maps::position(p)));
                    self.origins.insert(id, (p.id, side));
                }
            }
        }
        game.scenario = Some(scenario);
        Ok(())
    }
}

impl crate::authored::Runner {
    pub(crate) fn present(&self, game: &Battle, rows: &mut PublishedFigures) {
        rows.authored.clone_from(&self.applied);
        present(game, rows, self.runtime.poses());
    }
}
