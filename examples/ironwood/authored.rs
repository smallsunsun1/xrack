//! Fixed-step adapter for native matches, previews, recordings and servers.
use crate::{
    balance,
    battle::{Battle, Pos},
    link::Event,
    maps,
    skirmish::Side,
};
use std::{collections::BTreeMap, io, rc::Rc, time::Duration};
use xrack_ecs::Entity;
use xrack_game::{map::WorldMap, presentation::AuthoredPose};
use xrack_game_editor::{Simulation, assets::Assets};

pub(crate) fn authoring_origins(game: &Battle, map: &xrack_game::map::WorldMap) -> Origins {
    // Resolve authoring identities once at spawn. A replacement spawned
    // later on the same spot must not inherit a stale write-back handle.
    let mut origins = BTreeMap::new();
    let bodies = game.bodies();
    for object in &map.objects {
        let Some(kind) = maps::unit(&object.kind) else {
            continue;
        };
        for side in Side::ALL {
            let pos = side.position(maps::position(object));
            if let Some(body) = bodies
                .iter()
                .find(|b| b.kind == side.unit(kind) && b.pos.dist(pos) < 0.001)
            {
                origins.insert(body.id, (object.id, side));
            }
        }
    }

    origins
}
pub(crate) type Origins = BTreeMap<Entity, (u32, Side)>;
pub type Poses = BTreeMap<u32, AuthoredPose>;

pub(crate) fn health(game: &Battle, origins: &Origins) -> BTreeMap<u32, i64> {
    origins
        .iter()
        .filter(|(_, (_, s))| *s == Side::West)
        .map(|(&key, &(id, _))| (id, game.unit(key).map_or(0, |u| i64::from(u.hp.max(0)))))
        .collect()
}

pub(crate) fn move_units(
    game: &mut Battle,
    origins: &Origins,
    previous_poses: &mut BTreeMap<Entity, AuthoredPose>,
    poses: &Poses,
) {
    previous_poses.retain(|key, _| game.world.contains(*key) && origins.contains_key(key));
    for (&key, &(id, side)) in origins {
        let Some(unit) = game.unit(key) else { continue };
        let kind = unit.kind;
        let old = previous_poses.get(&key);
        let next = poses.get(&id);
        let radius = next.and_then(|p| p.collision_radius);
        if radius != old.and_then(|p| p.collision_radius)
            && let Some(unit) = game.world.get_mut::<crate::battle::Unit>(key)
        {
            unit.radius = radius.map_or_else(|| kind.radius(), |r| (r / 100.).clamp(0.1, 4.));
        }
        let Some(pose) = next else {
            previous_poses.remove(&key);
            continue;
        };
        let previous = old.map(|p| p.translation).unwrap_or_default();
        let dx = pose.translation[0] - previous[0];
        let dz = pose.translation[2] - previous[2];
        if kind.mobile()
            && (dx != 0. || dz != 0.)
            && let Some(position) = game.world.get::<Pos>(key).copied()
        {
            let offset = side.position(Pos(dx / 100., dz / 100.));
            let at = Pos(position.0 + offset.0, position.1 + offset.1).clamp();
            if game.surface.land(at, 0.)
                && let Some(pos) = game.world.get_mut::<Pos>(key)
            {
                *pos = at;
            }
        }
        previous_poses.insert(key, pose.clone());
    }
}

pub fn start_simulation(
    map: &WorldMap,
    assets: Rc<Assets>,
    debug: bool,
    hp: BTreeMap<u32, i64>,
) -> io::Result<Option<Simulation>> {
    let projection = xrack_game_editor::ipc::author::checkout(map, &[balance::NAME])?;
    if !debug && !maps::needs_host(&projection, |name| assets.meshes.contains_key(name)) {
        return Ok(None);
    }
    Simulation::with_health(projection, assets, debug, hp).map(Some)
}

pub(crate) struct Runner {
    pub runtime: Simulation,
    origins: Origins,
    pub applied: BTreeMap<Entity, AuthoredPose>,
    assets: Rc<Assets>,
}

impl Runner {
    pub fn new(game: &mut Battle, assets: Rc<Assets>) -> io::Result<Option<Self>> {
        let Some(scenario) = game.scenario.as_ref() else {
            return Ok(None);
        };
        let map = scenario.map();
        let origins = authoring_origins(game, map);
        let Some(runtime) = start_simulation(map, assets.clone(), false, health(game, &origins))?
        else {
            return Ok(None);
        };
        let mut applied = BTreeMap::new();
        move_units(game, &origins, &mut applied, runtime.poses());
        Ok(Some(Self {
            runtime,
            origins,
            applied,
            assets,
        }))
    }
    pub fn advance(&mut self, game: &mut Battle) -> io::Result<()> {
        if game.paused || game.setup || !game.result.is_empty() {
            return Ok(());
        }
        self.runtime.set_health(health(game, &self.origins));
        self.runtime
            .advance_to(Duration::from_millis((u64::from(game.tick) + 1) * 50))?;
        move_units(game, &self.origins, &mut self.applied, self.runtime.poses());
        Ok(())
    }
}

impl crate::duel::TurnHook for Runner {
    fn before_step(&mut self, battle: &mut Battle) -> io::Result<()> {
        self.advance(battle)
    }
}

/// Borrow the optional script host for exactly one network turn.
pub(crate) fn turn_hook(runner: &mut Option<Runner>) -> Option<&mut dyn crate::duel::TurnHook> {
    runner.as_mut().map(|r| r as &mut dyn crate::duel::TurnHook)
}

/// Commands that replace the battle must also rebuild placement bindings.
pub(crate) fn event(
    game: &mut Battle,
    runner: &mut Option<Runner>,
    event: Event,
) -> io::Result<()> {
    if let Some(r) = runner.as_mut()
        && event == Event::Step
    {
        r.advance(game)?;
    }
    let previous = game.world.revision();
    event.apply(game);
    if let Some(r) = runner.as_ref()
        && !previous.same_world(game.world.revision())
    {
        *runner = Runner::new(game, r.assets.clone())?;
    }
    Ok(())
}

/// Use one immutable snapshot for recording and rendering even when a
/// model is reimported while the match is running.
pub(crate) fn project_assets(
    doc: &xrack_game_editor::ProjectDocument,
    record: bool,
) -> io::Result<(Rc<Assets>, Option<std::fs::File>)> {
    use std::io::Seek;
    use xrack_game_editor::ipc::pack;
    if record && let Some(root) = doc.workspace.as_deref() {
        let mut file = pack::snapshot(root)?;
        let assets = pack::read_snapshot(&mut file)?;
        file.rewind()?;
        return Ok((Rc::new(assets), Some(file)));
    }
    Ok((doc.assets()?, None))
}

pub(crate) fn restore(path: &std::path::Path) -> io::Result<(Battle, Option<Runner>)> {
    let (mut game, mut tape) = crate::project_tape::Tape::open(path)?;
    let mut runner = Runner::new(&mut game, tape.assets.clone())?;
    while let Some(next) = tape.next_event()? {
        event(&mut game, &mut runner, next)?;
    }
    Ok((game, runner))
}
