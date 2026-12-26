//! Fixed-step gameplay for independent hosts. The editor uses this same
//! Session implementation for ECS, XRack actors, graphs and physics.
use super::play::GameProfile;
use super::{assets::Assets, dimensions, invalid, materials, motion, play};
use std::{collections::BTreeMap, io, rc::Rc, time::Duration};
use xrack_game::{map::WorldMap, presentation::AuthoredPose};
use xrack_runtime::{Color, MeshMaterial3D};

#[cfg(not(target_arch = "wasm32"))]
use super::logic::{self, host::live::Plan};
#[cfg(not(target_arch = "wasm32"))]
pub mod player;

enum Build<'a> {
    Initial,
    Migrate(&'a Simulation),
    Restore(&'a xrack_game::save::SceneSave),
}
/// A frame boundary in a running trial. Actor signal outputs and debugger
/// counters are transient and are deliberately excluded from disk saves.
#[cfg(not(target_arch = "wasm32"))]
pub struct Checkpoint {
    scene: Vec<u8>,
    inputs: BTreeMap<u32, i64>,
    outputs: BTreeMap<u32, logic::host::Output>,
    cursor: logic::host::live::DebugCursor,
}
#[cfg(not(target_arch = "wasm32"))]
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
    grids: motion::blend::Grids,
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
        crate::board::validate(&source, &assets.images)?;
        source.validate_assets(profile, |key| {
            assets.meshes.contains_key(key)
                || assets.images.contains_key(key)
                || assets.sounds.contains_key(key)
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
        #[cfg(not(target_arch = "wasm32"))]
        let plan = Plan::new(debug.then_some(&assets.marks), None);
        #[cfg(target_arch = "wasm32")]
        let plan = if debug {
            return Err(invalid("Actor debugging requires the Studio host"));
        };
        let health = play::HostHealth(health);
        let mut session = match build {
            Build::Initial => profile.start_with_health(&source, plan, health)?,
            Build::Migrate(old) => old.session.migrate(&old.source, &source, plan, health)?,
            Build::Restore(save) => profile.restore_with_health(&source, save, plan, health)?,
        };
        session.set_sounds(&assets.sounds)?;
        let mut result = Self {
            session,
            source,
            assets,
            cache: Default::default(),
            materials,
            anchors,
            poses: Default::default(),
            grids: Default::default(),
        };
        result.sample();
        Ok(result)
    }
    /// Validate and stage a replacement without touching the running world.
    #[cfg(target_arch = "wasm32")]
    pub fn open_portable(
        source: WorldMap,
        assets: Rc<Assets>,
        profile: &GameProfile,
        scene: &str,
        save: Option<&xrack_game::save::SceneSave>,
    ) -> io::Result<Self> {
        let mut game = Self::construct(
            source,
            assets,
            false,
            Default::default(),
            save.map_or(Build::Initial, Build::Restore),
            profile,
        )?;
        if save.is_none() {
            game.session.enter_level(scene, None)?;
        }
        Ok(game)
    }
    pub fn assets(&self) -> &Assets {
        &self.assets
    }
    pub fn move_to(&mut self, point: [f64; 2]) -> io::Result<()> {
        self.session.direct_ground(&self.source, point, None)
    }
    pub fn source(&self) -> &WorldMap {
        &self.source
    }
    pub fn resample(&mut self) {
        self.sample()
    }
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
    #[cfg(not(target_arch = "wasm32"))]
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
        })
    }
    #[cfg(not(target_arch = "wasm32"))]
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
    #[cfg(not(target_arch = "wasm32"))]
    pub fn hit(&self) -> Option<&logic::host::live::Hit> {
        self.session.actors.monitor.hit.as_ref()
    }
    /// Diagnostics for paired clients. Use stable placement order and explicit
    /// scalar fields so native graphics handles and entity slots stay local.
    #[cfg(not(target_arch = "wasm32"))]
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
            for layer in &p.layers {
                for s in [&layer.clip, &layer.root] {
                    mix(s.len() as u64);
                    for b in s.bytes() {
                        mix(b.into());
                    }
                }
                mix(layer.mode as u64);
                mix(layer.time.to_bits());
                mix(layer.weight.to_bits());
                mix(u64::from(layer.looping));
            }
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
    #[cfg(not(target_arch = "wasm32"))]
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
    #[cfg(not(target_arch = "wasm32"))]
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
        use xrack_game::GameSession;
        let target = u64::try_from(target).map_err(|_| invalid("Simulation tick overflow"))?;
        if target.saturating_sub(self.tick()) > 6000 {
            return Err(invalid("Excessive simulation catch-up"));
        }
        #[cfg(not(target_arch = "wasm32"))]
        {
            self.session.actors.monitor.hit = None;
        }
        self.session.set_paused(false);
        self.session
            .drive_to(target, 6000)
            .map_err(io::Error::other)?;
        self.sample();
        Ok(())
    }
    #[cfg(not(target_arch = "wasm32"))]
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
            let Some(mut at) = self.session.position(id) else {
                continue;
            };
            let start = self.anchors[&id];
            let translate = |at: [f64; 3]| -> [f64; 3] {
                std::array::from_fn(|n| (at[n] - start[n]) * if n == 1 { 1. } else { units })
            };
            let track = self.session.cinematic_track(id);
            let record = self.source.scene.components(id);
            let authored = |name: &str| record.is_some_and(|d| d.contains_key(name));
            if record.is_none()
                && p.kind != "actor"
                && !self.assets.meshes.contains_key(&p.kind)
                && track.is_none()
                && translate(at).iter().all(|v| v.abs() < 1e-6)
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
            let performance =
                motion::compose::project(&mut self.grids, Some(&self.session), id, &mesh, track);
            let mut orientation = orientation;
            let mut size = size;
            if let Some(stage) = performance.placement {
                at = stage.position;
                size = Some(if stage.visible { stage.scale } else { 0. });
                orientation.get_or_insert([0.; 3])[1] = stage.yaw;
            } else if let Some((yaw, [dx, dz])) = performance.attack {
                at[0] -= dx;
                at[2] -= dz;
                orientation.get_or_insert([0.; 3])[1] = yaw;
            }
            let channels = xrack_game::view::cinematic::Channels::sample(track);
            if let Some(yaw) = channels.yaw {
                orientation.get_or_insert([0.; 3])[1] = yaw;
            }
            if size != Some(0.) && channels.scale.is_some() {
                size = channels.scale;
            }
            let tint = visual.map(|v| u32::from_be_bytes([v.tint[0], v.tint[1], v.tint[2], 255]));
            let tint = if channels.rgba.iter().any(Option::is_some) {
                Some(Color(channels.tint(tint.unwrap_or(u32::MAX))))
            } else {
                tint.map(Color)
            };
            let translation = translate(at);
            let motion = performance.motion;
            let animation = motion.as_ref().map(|m| m.clip());
            self.poses.insert(
                id,
                AuthoredPose {
                    translation,
                    orientation,
                    scale: size,
                    model: mesh,
                    collision_radius: world.get::<play::Collider>(e).map(|c| c.extent() * units),
                    material: self.materials.get(&id).cloned().unwrap_or_default(),
                    tint,
                    animation,
                    layers: motion.map(|m| m.layers).unwrap_or_default(),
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

#[cfg(test)]
mod game_ports {
    use super::*;
    use xrack_ecs::Inspection;
    use xrack_game::{
        inventory::{Inventory, Item},
        physics::CharacterMotor,
    };
    #[test]
    fn driver_controls_survive_a_checkpoint_but_not_dismount() -> io::Result<()> {
        use xrack_game::physics::{Cabin, Rider, Seat, Vehicle};
        let mut scene = WorldMap::new([36, 24], [100, 100])?;
        let driver = scene.place("spawn", [1060, 700])?;
        let vehicle = scene.place("actor", [1000, 700])?;
        scene.set_components(
            driver,
            [(
                "CharacterMotor".into(),
                Inspection::collect(&CharacterMotor::default()).stored,
            )]
            .into(),
        )?;
        scene.set_components(
            vehicle,
            [
                (
                    "Vehicle".into(),
                    Inspection::collect(&Vehicle::default()).stored,
                ),
                (
                    "Cabin".into(),
                    Inspection::collect(&Cabin {
                        seats: vec![Seat {
                            exit: [4., 3., 0.],
                            ..Default::default()
                        }],
                    })
                    .stored,
                ),
            ]
            .into(),
        )?;
        let mut game = Simulation::new(scene, Default::default(), false)?;
        game.advance_to(Duration::from_millis(20))?;
        game.session.board_actor(driver, vehicle, 0, 10.)?;
        game.session.drive_actor(driver, 0.6, 0.25, 0.)?;
        game.advance_to(Duration::from_millis(40))?;
        let mut game = game.restored(&game.checkpoint()?)?;
        game.advance_to(Duration::from_millis(60))?;
        let id = game.session.entity(driver).unwrap();
        let car = game.session.entity(vehicle).unwrap();
        let world = &game.session.runtime.app.world;
        assert_eq!(world.get::<Vehicle>(car).unwrap().throttle, 0.6);
        assert!(world.has::<Rider>(id));
        game.session.dismount_actor(driver)?;
        assert!(game.session.drive_actor(driver, 1., 0., 0.).is_err());
        assert!(!game.session.runtime.app.world.has::<Rider>(id));
        Ok(())
    }

    #[test]
    fn motion_phase_and_pressed_cast_restore_at_the_same_fixed_step() -> io::Result<()> {
        use xrack_game::{
            brain::{CastTiming, PendingCast},
            combat::{Attributes, Skill, SkillKind, Vitals},
            motion::{Gait, MotionCursor, MotionMatching, RootPoint},
            rules::{AbilityPolicy, Grant, Tag, Tags},
        };
        let mut scene = WorldMap::new([36, 24], [100, 100])?;
        let actor = scene.place("spawn", [1000, 600])?;
        let buff = Tag::new("status.ready").unwrap();
        let library = MotionMatching {
            feet: vec![3],
            clips: vec![Gait {
                clip: "stand".into(),
                duration_ms: 1000,
                trajectory: vec![RootPoint::default(); 9],
                support: [255, 0],
                ..Default::default()
            }],
        };
        let skill = Skill {
            kind: SkillKind::Shield,
            cost: 10,
            strength: 16,
            ..Default::default()
        };
        let timing = CastTiming {
            windup: 3,
            recovery: 2,
            ..Default::default()
        };
        let policy = AbilityPolicy {
            apply: vec![Grant {
                tag: buff.clone(),
                ticks: 4,
                ..Default::default()
            }],
            ..Default::default()
        };
        scene.set_components(
            actor,
            [
                (
                    "Animator".into(),
                    Inspection::collect(&xrack_game::animation::Animator::default()).stored,
                ),
                (
                    "MotionMatching".into(),
                    Inspection::collect(&library).stored,
                ),
                (
                    "Attributes".into(),
                    Inspection::collect(&Attributes::default()).stored,
                ),
                ("Skill".into(), Inspection::collect(&skill).stored),
                ("AbilityPolicy".into(), Inspection::collect(&policy).stored),
                ("CastTiming".into(), Inspection::collect(&timing).stored),
                (
                    "AnimationLayers".into(),
                    Inspection::collect(&xrack_game::animation::AnimationLayers {
                        tracks: vec![xrack_game::animation::LayerTrack {
                            clip: "gesture".into(),
                            root: "Spine".into(),
                            weight: 75,
                            ..Default::default()
                        }],
                    })
                    .stored,
                ),
            ]
            .into(),
        )?;
        let mut sim = Simulation::new(scene, Default::default(), false)?;
        sim.advance_to(Duration::from_millis(60))?;
        let sample = sim.poses()[&actor].animation.as_ref().unwrap();
        assert_eq!(sample.source, "stand");
        let overlays = &sim.poses()[&actor].layers;
        assert_eq!(overlays.len(), 1);
        assert_eq!(overlays[0].weight, 0.75);
        assert!((overlays[0].time - 0.06).abs() < 1e-6);
        let snapshot = sim.checkpoint()?;
        let mut game = sim.restored(&snapshot)?;
        assert_eq!(&game.poses()[&actor].layers, overlays);
        let mirrored = game.poses()[&actor].animation.as_ref().unwrap();
        assert_eq!(
            (mirrored.source.as_str(), mirrored.time),
            ("stand", sample.time)
        );
        let entity = game.session.entity(actor).unwrap();
        assert_eq!(
            game.session
                .runtime
                .app
                .world
                .get::<MotionCursor>(entity)
                .unwrap()
                .planted,
            1
        );
        game.session.cast()?;
        game.advance_to(Duration::from_millis(80))?;
        assert!(game.session.runtime.app.world.has::<PendingCast>(entity));
        let mut back = game.restored(&game.checkpoint()?)?;
        for current in [&mut game, &mut back] {
            current.advance_to(Duration::from_millis(140))?;
            let hero = current.session.entity(actor).unwrap();
            let world = &current.session.runtime.app.world;
            assert!(!world.has::<PendingCast>(hero));
            assert_eq!(world.get::<Vitals>(hero).unwrap().mana, 90);
            assert_eq!(world.get::<Tags>(hero).unwrap().count(&buff, 7), 1);
            let mut next = current.restored(&current.checkpoint()?)?;
            next.advance_to(Duration::from_millis(220))?;
            let hero = next.session.entity(actor).unwrap();
            assert_eq!(
                next.session
                    .runtime
                    .app
                    .world
                    .get::<Tags>(hero)
                    .unwrap()
                    .count(&buff, 11),
                0
            );
        }
        Ok(())
    }

    #[test]
    fn authored_skill_links_rebind_after_upgrade_and_reject_a_missing_skill() -> io::Result<()> {
        use xrack_ecs::EntityRef;
        use xrack_game::combat::{Attributes, Skill, SkillKind, SkillLink, equipped_skill};
        let mut scene = WorldMap::new([36, 24], [100, 100])?;
        let template = scene.place("camp", [1100, 700])?;
        let actor = scene.place("spawn", [800, 600])?;
        let records = |strength| {
            [
                (
                    "Attributes".into(),
                    Inspection::collect(&Attributes::default()).stored,
                ),
                (
                    "Skill".into(),
                    Inspection::collect(&Skill {
                        strength,
                        kind: SkillKind::Shield,
                        ..Default::default()
                    })
                    .stored,
                ),
            ]
            .into()
        };
        scene.set_components(template, records(16))?;
        scene.set_components(
            actor,
            [
                (
                    "Attributes".into(),
                    Inspection::collect(&Attributes::default()).stored,
                ),
                (
                    "Skill".into(),
                    Inspection::collect(&Skill {
                        cost: 2,
                        ..Default::default()
                    })
                    .stored,
                ),
                (
                    "SkillLink".into(),
                    Inspection::collect(&SkillLink {
                        source: EntityRef::new(template),
                        local_cost: true,
                        ..Default::default()
                    })
                    .stored,
                ),
            ]
            .into(),
        )?;
        let profile = GameProfile::new()?;
        let mut game = profile.start(&scene, Default::default())?;
        game.cast()?;
        xrack_game::GameSession::step_checked(&mut game).map_err(io::Error::other)?;
        let save = game.checkpoint(&scene)?;
        let mut revised = scene.clone();
        revised.set_components(template, records(28))?;
        let upgraded = profile.upgrade_save(&scene, &revised, &save)?;
        let restored = profile.restore(&revised, &upgraded, Default::default())?;
        let hero = restored.entity(actor).unwrap();
        let world = &restored.runtime.app.world;
        let skill = equipped_skill(world, hero).unwrap();
        assert_eq!((skill.strength, skill.cost), (28, 2));
        let live = world.get::<xrack_game::combat::Vitals>(hero).unwrap();
        assert_eq!((live.mana, live.shield.amount), (98, 16));
        revised.set_components(template, Default::default())?;
        assert!(profile.upgrade_save(&scene, &revised, &save).is_err());
        assert!(profile.restore(&scene, &save, Default::default()).is_ok());
        Ok(())
    }

    #[test]
    fn vectors_and_equipment_use_registered_actor_ports_and_survive_a_checkpoint() -> io::Result<()>
    {
        let mut map = WorldMap::new([36, 24], [100, 100])?;
        let id = map.place("actor", [1500, 1200])?;
        let mut actor = logic::ActorSource::default();
        actor.source = actor
            .source
            .replace(
                "public function tick",
                r#"
            callback set-velocity(velocity: vector3d);
            callback read-velocity() -> vector3d;
            callback equip-item(item: int, equipped: bool);
            callback item-count(item: int) -> int;
            public function tick"#,
            )
            .replace(
                "let angle",
                r#"
            let v = Vector3D.new(2.0, 0.0, -1.0);
            root.set-velocity(v);
            let current = root.read-velocity();
            root.set-velocity(current);
            let count = root.item-count(7);
            root.equip-item(7, count > 0);
            let angle"#,
            );
        let mut bag = Inventory::default();
        bag.grant(
            Item {
                id: 7,
                slot: 1,
                power: 5,
                ..Default::default()
            },
            1,
        )
        .unwrap();
        map.set_components(
            id,
            BTreeMap::from([
                (logic::NAME.into(), Inspection::collect(&actor).stored),
                (
                    "CharacterMotor".into(),
                    Inspection::collect(&CharacterMotor::default()).stored,
                ),
                ("Inventory".into(), Inspection::collect(&bag).stored),
            ]),
        )?;
        let mut game = Simulation::new(map, Default::default(), false)?;
        game.advance_to(Duration::from_millis(40))?;
        let restored = game.restored(&game.checkpoint()?)?;
        for world in [&game, &restored] {
            let e = world.session.entity(id).unwrap();
            let ecs = &world.session.runtime.app.world;
            assert_eq!(ecs.get::<Inventory>(e).unwrap().bonuses(), (5, 0));
            assert_eq!(
                ecs.get::<CharacterMotor>(e).unwrap().velocity,
                [2., 0., -1.]
            );
        }
        Ok(())
    }
}
