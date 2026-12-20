//! Fixed-step gameplay for independent hosts. The editor uses this same
//! Session implementation for ECS, XRack actors, graphs and physics.
use super::play::GameProfile;
use super::{
    assets::Assets,
    dimensions, invalid,
    logic::{self, host::live::Plan},
    materials, motion, play,
};
use std::{collections::BTreeMap, io, rc::Rc, time::Duration};
use xrack_game::{
    animation::{Animator, Player},
    graph::MotionGraph,
    map::WorldMap,
    presentation::{AuthoredPose, ClipSample},
};
use xrack_runtime::{Color, MeshMaterial3D};

pub mod player;

enum Build<'a> {
    Initial,
    Migrate(&'a Simulation),
    Restore(&'a xrack_game::save::SceneSave),
}
/// A frame boundary in a running trial. Actor signal outputs and debugger
/// counters are transient and are deliberately excluded from disk saves.
pub struct Checkpoint {
    scene: Vec<u8>,
    inputs: BTreeMap<u32, i64>,
    outputs: BTreeMap<u32, logic::host::Output>,
    cursor: logic::host::live::DebugCursor,
    ready: Vec<u32>,
}
impl Checkpoint {
    pub fn scene_bytes(&self) -> usize {
        self.scene.len()
    }
}
pub struct Simulation {
    pub session: play::Session,
    source: WorldMap,
    assets: Rc<Assets>,
    cache: motion::Cache,
    materials: BTreeMap<u32, MeshMaterial3D>,
    anchors: BTreeMap<u32, [f64; 3]>,
    poses: BTreeMap<u32, AuthoredPose>,
}
impl Simulation {
    pub fn new(source: WorldMap, assets: Rc<Assets>, debug: bool) -> io::Result<Self> {
        Self::with_health(source, assets, debug, Default::default())
    }
    pub fn with_health(
        source: WorldMap,
        assets: Rc<Assets>,
        debug: bool,
        health: BTreeMap<u32, i64>,
    ) -> io::Result<Self> {
        Self::with_profile(source, assets, debug, health, GameProfile::new()?)
    }
    pub fn with_profile(
        source: WorldMap,
        assets: Rc<Assets>,
        debug: bool,
        health: BTreeMap<u32, i64>,
        profile: GameProfile,
    ) -> io::Result<Self> {
        Self::construct(source, assets, debug, health, Build::Initial, &profile)
    }
    fn construct(
        source: WorldMap,
        assets: Rc<Assets>,
        debug: bool,
        health: BTreeMap<u32, i64>,
        build: Build<'_>,
        profile: &GameProfile,
    ) -> io::Result<Self> {
        source.validate_components(profile)?;
        source.validate_assets(profile, |key| {
            assets.meshes.contains_key(key) || assets.images.contains_key(key)
        })?;
        let mut materials = BTreeMap::new();
        let mut anchors = BTreeMap::new();
        for p in &source.objects {
            let id = p.id;
            let mut at = play::position(&source, p);
            at[1] -= f64::from(play::height(&source, id));
            anchors.insert(id, at);
            if let Some(graph) = materials::effective(&source, id)? {
                let tint = play::visual(&source, id).unwrap_or_default().tint;
                let program = graph.surface_program().map_err(invalid)?;
                materials.insert(
                    id,
                    program.bind(tint, |name| assets.images.get(name).cloned()),
                );
            }
        }
        let plan = Plan::new(debug.then_some(&assets.marks), None);
        let health = play::HostHealth(health);
        let session = match build {
            Build::Initial => profile.start_with_health(&source, plan, health)?,
            Build::Migrate(old) => old.session.migrate(&old.source, &source, plan, health)?,
            Build::Restore(save) => profile.restore_with_health(&source, save, plan, health)?,
        };
        let mut result = Self {
            session,
            source,
            assets,
            cache: Default::default(),
            materials,
            anchors,
            poses: Default::default(),
        };
        result.sample();
        Ok(result)
    }
    /// Validate and stage a replacement without touching the running world.
    pub fn reconfigured(
        &self,
        source: WorldMap,
        assets: Rc<Assets>,
        health: BTreeMap<u32, i64>,
    ) -> io::Result<Self> {
        if self.source.tiles != source.tiles || self.source.tile_size != source.tile_size {
            return Err(invalid("Stop the trial to resize the map"));
        }
        Self::construct(
            source,
            assets,
            true,
            health,
            Build::Migrate(self),
            self.session.profile(),
        )
    }
    pub fn checkpoint(&self) -> io::Result<Checkpoint> {
        let session = &self.session;
        Ok(Checkpoint {
            scene: session.checkpoint(&self.source)?.encode()?,
            inputs: session
                .runtime
                .app
                .world
                .resource::<play::HostHealth>()
                .map(|data| data.0.clone())
                .unwrap_or_default(),
            outputs: session.actors.outputs.clone(),
            cursor: session.actors.monitor.cursor(),
            ready: session.pending_actors(),
        })
    }
    pub fn restored(&self, point: &Checkpoint) -> io::Result<Self> {
        let save = xrack_game::save::SceneSave::decode(&point.scene)?;
        let mut next = Self::construct(
            self.source.clone(),
            self.assets.clone(),
            true,
            point.inputs.clone(),
            Build::Restore(&save),
            self.session.profile(),
        )?;
        next.session.restore_pending(&point.ready);
        next.session.actors.outputs.clone_from(&point.outputs);
        next.session
            .actors
            .apply_motion(&mut next.session.runtime.app.world);
        next.session.actors.monitor.rewind(&point.cursor);
        next.sample();
        Ok(next)
    }
    pub fn set_health(&mut self, health: BTreeMap<u32, i64>) {
        self.session
            .runtime
            .app
            .world
            .insert_resource(play::HostHealth(health));
    }
    pub fn tick(&self) -> u64 {
        self.session.runtime.app.time().tick
    }
    pub fn hit(&self) -> Option<&logic::host::live::Hit> {
        self.session.actors.monitor.hit.as_ref()
    }
    /// Diagnostics for paired clients. Use stable placement order and explicit
    /// scalar fields so native graphics handles and entity slots stay local.
    pub fn pose_digest(&self) -> u64 {
        let mut digest = 0xcbf29ce484222325u64;
        let mut mix = |v: u64| {
            digest = (digest ^ v).wrapping_mul(0x100000001b3);
        };
        mix(self.tick());
        mix(self.assets.identity);
        for (&id, p) in &self.poses {
            mix(id.into());
            for value in p
                .translation
                .into_iter()
                .chain(p.orientation.unwrap_or_default())
            {
                mix(value.to_bits());
            }
            mix(p.scale.unwrap_or(1.).to_bits());
            mix(p.collision_radius.unwrap_or(0.).to_bits());
            mix(p.tint.map_or(0, |v| v.0 as u64));
            if let Some(a) = &p.animation {
                for b in a.source.bytes().chain([0]).chain(a.target.bytes()) {
                    mix(b.into());
                }
                mix(a.time.to_bits());
                mix(a.target_time.to_bits());
                mix(a.blend.to_bits());
            }
        }
        digest
    }
    /// An existing script or its breakpoints can change without rebuilding
    /// colliders, animation cursors or entity handles.
    pub fn logic_only(&self, next: &WorldMap) -> bool {
        let mut normalized = next.clone();
        for point in &next.objects {
            let id = point.id;
            let (Some(new), Some(old)) =
                (next.scene.components(id), self.source.scene.components(id))
            else {
                continue;
            };
            if let (Some(_), Some(prior)) = (new.get(logic::NAME), old.get(logic::NAME)) {
                let mut data = new.clone();
                data.insert(logic::NAME.to_owned(), prior.clone());
                if normalized.set_components(id, data).is_err() {
                    return false;
                }
            }
        }
        normalized == self.source
    }
    pub fn reload_scripts(&mut self, next: WorldMap, assets: Rc<Assets>) -> io::Result<()> {
        if assets.identity != self.assets.identity || !self.logic_only(&next) {
            return Err(invalid("Expected an existing script revision"));
        }
        self.reload(next, assets.marks.clone())?;
        self.assets = assets;
        Ok(())
    }
    pub fn poses(&self) -> &BTreeMap<u32, AuthoredPose> {
        &self.poses
    }
    /// Absolute time avoids fractional drift and losing the remainder of a
    /// host frame when a conditional breakpoint fires between fixed steps.
    pub fn advance_to(&mut self, time: Duration) -> io::Result<()> {
        let delta = self.session.runtime.app.time().delta;
        self.advance_to_tick(time.as_nanos() / delta.as_nanos())
    }
    fn advance_to_tick(&mut self, target: u128) -> io::Result<()> {
        if target > u128::from(self.tick()) + 6000 {
            return Err(invalid("Excessive simulation catch-up"));
        }
        self.session.actors.monitor.hit = None;
        self.session.runtime.app.pause(false);
        while u128::from(self.tick()) < target {
            let prior = self.tick();
            self.session.step().map_err(io::Error::other)?;
            if self.hit().is_some() {
                break;
            }
            if self.tick() == prior {
                return Err(invalid("Simulation did not advance"));
            }
        }
        self.sample();
        Ok(())
    }
    pub fn reload(&mut self, next: WorldMap, marks: logic::SceneMarks) -> io::Result<()> {
        next.validate_components(self.session.profile())?;
        let plan = Plan::new(Some(&marks), None);
        self.session.reload_watching(&self.source, &next, plan)?;
        self.source = next;
        self.sample();
        Ok(())
    }
    fn sample(&mut self) {
        let world = &self.session.runtime.app.world;
        let seconds = self.session.runtime.app.time().delta.as_secs_f64() * self.tick() as f64;
        let units = dimensions(&self.source).2;
        self.poses.clear();
        for p in &self.source.objects {
            let id = p.id;
            let Some(e) = self.session.entity(id) else {
                continue;
            };
            let Some(at) = self.session.position(id) else {
                continue;
            };
            let start = self.anchors[&id];
            let translation =
                std::array::from_fn(|n| (at[n] - start[n]) * if n == 1 { 1. } else { units });
            let record = self.source.scene.components(id);
            let authored = |name: &str| record.is_some_and(|d| d.contains_key(name));
            if record.is_none()
                && p.kind != "actor"
                && !self.assets.meshes.contains_key(&p.kind)
                && translation.iter().all(|v| v.abs() < 1e-6)
            {
                continue;
            }
            let output = self.session.actors.get(id).unwrap_or_default();
            let appearance = output.apply(
                world
                    .get::<play::Appearance>(e)
                    .copied()
                    .unwrap_or_default(),
            );
            let orientation = (authored("Appearance")
                || output.pose.is_some()
                || output.tilt.is_some())
            .then(|| {
                [
                    appearance.pitch.into(),
                    (f64::from(appearance.yaw) + seconds * f64::from(appearance.spin)) % 360.,
                    appearance.roll.into(),
                ]
            });
            let size = (authored("Appearance") || output.pose.is_some())
                .then(|| f64::from(appearance.scale) * 0.01);
            let visual = world.get::<play::Visual>(e);
            let mesh = visual
                .and_then(|v| v.model.key())
                .or_else(|| {
                    self.assets
                        .meshes
                        .contains_key(&p.kind)
                        .then_some(p.kind.as_str())
                })
                .and_then(|key| {
                    self.assets.meshes.get(key).map(|base| {
                        self.cache
                            .model(&self.source, id, key, base, &self.assets.meshes)
                    })
                })
                .unwrap_or_default();
            let animation =
                world
                    .get::<Player>(e)
                    .zip(world.get::<Animator>(e))
                    .map(|(player, config)| {
                        let a = player.sample_graph(
                            config,
                            world.get::<MotionGraph>(e),
                            self.session.runtime.app.time().delta,
                        );
                        ClipSample {
                            source: a.source.into(),
                            time: a.source_time,
                            looping: a.source_loop,
                            target: a.target.into(),
                            target_time: a.target_time,
                            target_loop: a.target_loop,
                            blend: a.blend,
                        }
                    });
            self.poses.insert(
                id,
                AuthoredPose {
                    translation,
                    orientation,
                    scale: size,
                    model: mesh,
                    collision_radius: world.get::<play::Collider>(e).map(|c| c.extent() * units),
                    material: self.materials.get(&id).cloned().unwrap_or_default(),
                    tint: visual
                        .map(|v| Color(u32::from_be_bytes([v.tint[0], v.tint[1], v.tint[2], 255]))),
                    animation,
                },
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use xrack_ecs::Inspection;
    fn map() -> io::Result<WorldMap> {
        let mut map = WorldMap::new([36, 24], [100, 100])?;
        let id = map.place("guard", [2200, 1300])?;
        let mut source = logic::ActorSource::default();
        source.source = source
            .source
            .replace("let angle", "root.drive.emit(1, 0); let angle");
        map.set_components(
            id,
            BTreeMap::from([(logic::NAME.into(), Inspection::collect(&source).stored)]),
        )?;
        let body = map.place("crate", [600, 600])?;
        map.set_components(
            body,
            BTreeMap::from([
                (
                    "Collider".into(),
                    GameProfile::new()?
                        .inspect_fields("Collider", None, None)
                        .map_err(io::Error::other)?
                        .stored,
                ),
                (
                    "Motion".into(),
                    BTreeMap::from([
                        ("gravity".into(), "true".into()),
                        ("height".into(), "3".into()),
                    ]),
                ),
            ]),
        )?;
        Ok(map)
    }
    #[test]
    fn host_health_reaches_the_first_and_subsequent_actor_ticks() -> io::Result<()> {
        let mut sim =
            Simulation::with_health(map()?, Default::default(), false, BTreeMap::from([(1, 40)]))?;
        assert_eq!(sim.poses()[&1].scale, Some(1.25));
        sim.set_health(BTreeMap::from([(1, 73)]));
        sim.advance_to(Duration::from_millis(20))?;
        assert_eq!(sim.poses()[&1].scale, Some(1.));
        Ok(())
    }

    #[test]
    fn topology_and_component_reload_preserve_compatible_state_and_rollback() -> io::Result<()> {
        let mut source = map()?;
        let mut sim = Simulation::new(source.clone(), Default::default(), true)?;
        sim.advance_to(Duration::from_millis(140))?;
        let x = sim.session.position(1);
        let falling = sim.session.position(2);
        let old = sim.checkpoint()?;
        let id = source.place("actor", [100, 200])?;
        source.set_components(
            id,
            BTreeMap::from([
                ("Collider".into(), [("$version".into(), "2".into())].into()),
                ("Animator".into(), Default::default()),
                ("MotionGraph".into(), Default::default()),
                ("MaterialGraph".into(), Default::default()),
            ]),
        )?;
        let mut next = sim.reconfigured(source.clone(), Default::default(), Default::default())?;
        assert_eq!(next.tick(), 7);
        assert_eq!(x, next.session.position(1));
        assert_eq!(falling, next.session.position(2));
        assert!(next.poses()[&id].animation.is_some() && next.poses()[&id].material.valid);
        assert!(next.poses()[&id].collision_radius.is_some());
        assert!(next.restored(&old).is_err());
        let snapshot = next.checkpoint()?;
        next.advance_to(Duration::from_millis(220))?;
        let mut back = next.restored(&snapshot)?;
        assert_eq!(back.tick(), 7);
        assert_eq!(back.session.position(1), x);
        back.advance_to(Duration::from_millis(220))?;
        assert_eq!(back.session.position(1), next.session.position(1));
        let before = back.session.position(2);
        let mut rejected = source.clone();
        rejected.reparent(2, Some(1))?;
        assert!(
            back.reconfigured(rejected, Default::default(), Default::default())
                .is_err()
        );
        assert_eq!(back.session.position(2), before);
        source.set_components(id, Default::default())?;
        let changed = back.reconfigured(source.clone(), Default::default(), Default::default())?;
        assert_eq!(changed.tick(), 11);
        assert_eq!(changed.poses()[&id].collision_radius, None);
        assert!(changed.poses()[&id].animation.is_none() && !changed.poses()[&id].material.valid);
        source.remove(id);
        let next = changed.reconfigured(source, Default::default(), Default::default())?;
        assert!(next.session.entity(id).is_none() && !next.poses().contains_key(&id));
        Ok(())
    }
    #[test]
    fn fixed_clock_matches_studio_actor_and_physics_at_every_host_frame() -> io::Result<()> {
        let source = map()?;
        let mut local = GameProfile::new()?.start(&source, Default::default())?;
        let mut host = Simulation::new(source.clone(), Default::default(), false)?;
        for frame in 1..=20 {
            for _ in 0..if frame % 2 == 1 { 2 } else { 3 } {
                local.step().map_err(io::Error::other)?;
            }
            host.advance_to(Duration::from_millis(frame * 50))?;
            assert_eq!(host.tick(), local.runtime.app.time().tick);
            for id in [1, 2] {
                assert_eq!(host.session.position(id), local.position(id));
            }
            assert_eq!(
                host.poses()[&1].orientation.unwrap()[1],
                f64::from(local.actors.get(1).unwrap().pose.unwrap().0)
            );
        }
        assert_eq!(host.tick(), 50);
        assert!((host.poses()[&1].translation[0] - 100.).abs() < 0.001);
        assert!(host.poses()[&2].translation[1] < 2.);
        assert!(host.poses()[&2].collision_radius.is_some());
        let mut invalid = source;
        invalid.remove(2);
        assert!(host.reload(invalid, Default::default()).is_err());
        assert_eq!(host.tick(), 50);
        host.advance_to(Duration::from_millis(1050))?;
        assert_eq!(host.tick(), 52);
        Ok(())
    }
}
