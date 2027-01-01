//! The editor owns only authoring data. Each preview has its own ECS and physics world.
mod audio;
mod bootstrap;
mod campaign;
mod tick;
pub use xrack_game::play::validate_bodies;
mod casting;
pub use xrack_game::play::SkillStatus;
pub mod hud;
mod views;
pub use views::PlayerView;
mod commands;
mod controls;
mod recording;
pub use xrack_game::GameplayCommand;

pub mod sync;
mod trees;
#[cfg(not(target_arch = "wasm32"))]
use super::dimensions;
use super::{invalid, logic};
pub use audio::{AudioMode, validate_audio};
#[cfg(not(target_arch = "wasm32"))]
use logic::host::live::Plan;
#[cfg(target_arch = "wasm32")]
pub type Plan = ();
pub use recording::{ActionReplay, ReplayMode};
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum HudAction {
    Navigate(xrack_game::campaign::Destination),
    Pause(bool),
    Pace(xrack_game::play::Pacing),
    Save,
    Load,
    Buy(i64),
    Equip(i64, bool),
    Choose(bool),
    Cast,
    CastSlot(u32, Option<u32>),
    Input(String, bool),
    Setting(String, i64),
    Bind(String, String, String),
}

use std::path::Path;
use std::{collections::BTreeMap, io};
#[cfg(test)]
use xrack_ecs::{AssetRef, Component, EditError, Schedule};
use xrack_ecs::{Reflect, Registry, Resource, World};
#[cfg(any(feature = "bazel_headless", target_arch = "wasm32"))]
use xrack_game::GameApp;
pub use xrack_game::play::{TreeHandle, TreeSpawner};
use xrack_game::{
    FixedTime,
    activity::{Facts, Started},
    brain::{Brain, CastOrder},
    map::{ObjectLayer, Placement, WorldMap},
    navigation::TopDownController,
    physics::PhysicsBridge,
    save::SceneSave,
    spawn::SpawnPool,
    squad::SquadGoal,
    transform::{GlobalTransform, LocalTransform},
};
#[cfg(test)]
use xrack_game::{
    Plugin,
    abilities::{AbilityControl, SkillSet},
    activity::ActorTimer,
    animation::Animator,
    atlas::Flipbook,
    combat::{Attributes, Skill, Vitals},
    delivery::{Afflictions, Flights},
    melee::Swing,
    physics::CharacterMotor,
};
// Existing hosts keep the same import paths. The ECS types have one owner.
#[cfg(feature = "desktop")]
pub(crate) use xrack_game::play::pivot;
use xrack_game::play::{self as scene_play, Behavior, Cursor, Destination, Ready};
pub use xrack_game::play::{
    Appearance, Collider, Drive, Geometry, JointLink, Motion, Patrol, RouteMode, STEP, SceneLight,
    SessionStats, TICKS_PER_SECOND, Visual, Waypoint, appearance, collider, height, patrol,
    position, read, visual, walk_step,
};
#[cfg(not(target_arch = "wasm32"))]
use xrack_game::spawn::Spawned;
mod registry;
pub use xrack_game::GameModule;
#[cfg(test)]
mod lifecycle_tests;
#[cfg(test)]
mod resource_tests;
#[cfg(test)]
mod trial_tests;

type Factory = fn(GameProfile) -> io::Result<GameProfile>;
#[derive(Clone)]
pub struct GameProfile {
    portable: std::collections::BTreeSet<String>,
    settings: Option<(
        std::sync::Arc<xrack_game::campaign::GameSettings>,
        xrack_game::scenes::SceneCatalog,
    )>,
    sounds: std::sync::Arc<crate::assets::Sounds>,
    #[cfg(feature = "desktop")]
    pub(crate) preview_rays: bool,
    #[cfg(feature = "desktop")]
    pub(crate) templates: &'static [crate::desktop::ProjectTemplate],
    #[cfg(feature = "desktop")]
    pub(crate) starters: Vec<crate::desktop::ProjectStarter>,
    #[cfg(feature = "desktop")]
    pub(crate) mobile: BTreeMap<&'static str, (&'static str, &'static str)>,
    native: xrack_game::GameModules<PhysicsBridge>,
    available: BTreeMap<&'static str, (u32, Factory)>,
}
impl std::ops::Deref for GameProfile {
    type Target = Registry;
    fn deref(&self) -> &Registry {
        self.native.registry()
    }
}
impl GameProfile {
    pub fn components(&self) -> &xrack_game::components::ComponentPlan {
        self.native.components()
    }
    pub fn new() -> io::Result<Self> {
        Ok(Self {
            #[cfg(feature = "desktop")]
            preview_rays: matches!(
                std::env::var("XRACK_RAY_TRACING").as_deref(),
                Ok("auto" | "query" | "compute" | "1")
            ),
            #[cfg(feature = "desktop")]
            templates: &[],
            #[cfg(feature = "desktop")]
            starters: vec![],
            #[cfg(feature = "desktop")]
            mobile: BTreeMap::new(),
            sounds: Default::default(),
            native: registry::builtin_modules()?,
            portable: ["Inventory".to_owned(), "QuestLog".to_owned()].into(),
            settings: None,
            available: BTreeMap::new(),
        })
    }

    /// Default for the editor's project view. A temporary preview preset
    /// must never be serialized into game data or change exported players.
    #[cfg(feature = "desktop")]
    pub fn with_preview_rays(mut self, enabled: bool) -> Self {
        self.preview_rays = enabled;
        self
    }
    #[cfg(feature = "desktop")]
    pub(crate) fn registry_mut(&mut self) -> &mut Registry {
        self.native.registry_mut()
    }
    /// Only trusted, compiled-in modules can be selected by project data.
    pub fn allow<M: GameModule>(mut self) -> io::Result<Self> {
        if self
            .available
            .insert(M::ID, (M::VERSION, Self::with::<M>))
            .is_some()
        {
            return Err(invalid("Duplicate native module identifier"));
        }
        Ok(self)
    }
    /// Supply optional immutable audio assets for direct sessions.
    pub fn bind_sounds(&mut self, sounds: &crate::assets::Sounds) -> io::Result<()> {
        crate::assets::validate_bank(sounds)?;
        self.sounds = std::sync::Arc::new(sounds.clone());
        Ok(())
    }
    pub fn resolve(self, catalog: &xrack_game::scenes::SceneCatalog) -> io::Result<Self> {
        if self.available.is_empty() || self.modules() == catalog.modules() {
            self.validate_catalog(catalog)?;
            return Ok(self);
        }
        let mut profile = Self::new()?;
        profile.available = self.available;
        profile.portable = self.portable;
        profile.sounds = self.sounds;
        #[cfg(feature = "desktop")]
        {
            profile.templates = self.templates;
            profile.starters = self.starters;
            profile.mobile = self.mobile;
        }
        for module in catalog.modules() {
            let Some(&(version, create)) = profile.available.get(module.id.as_str()) else {
                return Err(io::Error::other(format!(
                    "Missing game module {}@{}. Open with a compatible host.",
                    module.id, module.version
                )));
            };
            if version != module.version {
                return Err(io::Error::other(format!(
                    "Module {} requires version {}, host provides {}",
                    module.id, module.version, version
                )));
            }
            profile = create(profile)?;
        }
        profile.validate_catalog(catalog)?;
        Ok(profile)
    }
    pub fn declarations(&self, scene: &str) -> io::Result<Vec<xrack_game::map::GeneratedObject>> {
        self.native
            .declarations(scene)?
            .ok_or_else(|| invalid("No native generator for this scene"))
    }
    pub fn with<M: GameModule>(self) -> io::Result<Self> {
        self.configured(M::default)
    }
    pub fn configured<M: GameModule>(
        mut self,
        make: impl Fn() -> M + Send + Sync + 'static,
    ) -> io::Result<Self> {
        self.native = self.native.configured(make)?;
        if self.resource_schema().contains::<SessionStats>()
            || self.resource_schema().contains::<Facts>()
        {
            return Err(invalid("Built-in session resources are already persisted"));
        }
        Ok(self)
    }
    pub fn resource_schema(&self) -> &xrack_game::save::ResourceSchema {
        self.native.resources()
    }
    pub fn modules(&self) -> &[xrack_game::scenes::ModuleRequirement] {
        self.native.requirements()
    }
    pub fn optional_modules(&self) -> BTreeMap<String, u32> {
        self.available
            .iter()
            .map(|(id, (version, _))| ((*id).to_owned(), *version))
            .collect()
    }
    pub fn validate_catalog(&self, catalog: &xrack_game::scenes::SceneCatalog) -> io::Result<()> {
        if !catalog.modules().is_empty() && catalog.modules() != self.modules() {
            let describe = |modules: &[xrack_game::scenes::ModuleRequirement]| {
                modules
                    .iter()
                    .map(|m| format!("{}@{}", m.id, m.version))
                    .collect::<Vec<_>>()
                    .join(", ")
            };
            return Err(io::Error::other(format!(
                "Required game modules [{}], loaded [{}]. Choose a matching project host.",
                describe(catalog.modules()),
                describe(self.modules())
            )));
        }
        Ok(())
    }
    pub fn start(&self, map: &WorldMap, plan: Plan) -> io::Result<Session> {
        self.start_with_health(map, plan, HostHealth::default())
    }

    pub fn restore(&self, map: &WorldMap, save: &SceneSave, plan: Plan) -> io::Result<Session> {
        self.restore_with_health(map, save, plan, HostHealth::default())
    }

    /// Reuse the editor's live migration rules on an explicit pair
    /// of levels. A game-specific importer must resolve removed identities or
    /// a runtime roster that differs from its authored level.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn upgrade_save(
        &self,
        previous: &WorldMap,
        next: &WorldMap,
        checkpoint: &SceneSave,
    ) -> io::Result<SceneSave> {
        let prior = self.restore(previous, checkpoint, Plan::default())?;
        if previous == next {
            return prior.checkpoint(next);
        }
        scene_play::validate_upgrade(&prior.scene, previous, next, self, || {
            self.effective_map(previous)
        })?;
        let migrated = prior.migrate(previous, next, Plan::default(), HostHealth::default())?;
        let result = migrated.checkpoint(next)?;
        let check = self.restore(next, &result, Plan::default())?;
        if check.checkpoint(next)?.state_digest()? != result.state_digest()? {
            return Err(invalid("Upgraded save changed during restoration"));
        }
        Ok(result)
    }

    pub fn load(&self, map: &WorldMap, path: &Path, plan: Plan) -> io::Result<Session> {
        self.restore(map, &SceneSave::read(path)?, plan)
    }

    fn effective_map<'a>(&self, map: &'a WorldMap) -> io::Result<std::borrow::Cow<'a, WorldMap>> {
        match &self.settings {
            Some((settings, _)) => xrack_game::campaign::catalog::materialize_scene(
                map,
                &settings.resources,
                TICKS_PER_SECOND,
            ),
            None => Ok(std::borrow::Cow::Borrowed(map)),
        }
    }
    pub(crate) fn start_with_health(
        &self,
        map: &WorldMap,
        plan: Plan,
        health: HostHealth,
    ) -> io::Result<Session> {
        super::materials::validate(map)?;
        let effective = self.effective_map(map)?;
        let (mut world, layer) = effective.instantiate_world(self)?;
        world.insert_resource(health);
        Session::build(&effective, world, layer, self, None, plan, None)
    }
    pub(crate) fn restore_with_health(
        &self,
        source: &WorldMap,
        save: &SceneSave,
        plan: Plan,
        health: HostHealth,
    ) -> io::Result<Session> {
        let mut data = scene_play::restore_scene(source, save, &self.native)?;
        data.world.insert_resource(health);
        let mut session = Session::build(
            &data.map,
            data.world,
            data.layer,
            self,
            Some((data.time, &data.resources)),
            plan,
            None,
        )?;
        // Capturing live rows (e.g. animated yaw) into the authoring defaults
        // on restore changes the next digest even with identical ECS state.
        if let Some(original) = save.captured_layout()? {
            original.validate_components(self)?;
            session.scene = original;
        }
        session.systems.restore_orders(
            &mut session.runtime.app,
            &session.scene,
            &session.layer,
            save,
        )?;
        session.resume_campaign(save.progress())?;
        Ok(session)
    }
}

#[cfg(any(feature = "bazel_headless", target_arch = "wasm32"))]
pub struct FixedRuntime {
    pub app: GameApp<PhysicsBridge>,
}

pub struct Session {
    campaign: Option<xrack_game::campaign::Campaign>,
    display_alpha: f64,
    trial: recording::Trial,
    audio: audio::Playback,
    profile: GameProfile,
    pub transitions: std::collections::VecDeque<Entry>,

    boom: Option<xrack_game::physics::CameraSample>,
    previous_boom: Option<xrack_game::physics::CameraSample>,
    seat_cameras: BTreeMap<
        u32,
        (
            Option<xrack_game::physics::CameraSample>,
            xrack_game::physics::CameraSample,
        ),
    >,
    pub transient_marks: logic::SceneMarks,
    pub actors: logic::host::Actors,
    #[cfg(not(target_arch = "wasm32"))]
    pub preview_dir: Option<std::sync::Arc<tempfile::TempDir>>,
    pub pool: SpawnPool,

    #[cfg(any(feature = "bazel_headless", target_arch = "wasm32"))]
    pub runtime: FixedRuntime,
    #[cfg(not(any(feature = "bazel_headless", target_arch = "wasm32")))]
    pub runtime: xrack::engine::GameRuntime<PhysicsBridge>,
    #[cfg(not(any(feature = "bazel_headless", target_arch = "wasm32")))]
    pub sample: Option<xrack::engine::FrameSample>,
    layer: ObjectLayer,
    systems: scene_play::SceneSystems,
    pub scene: WorldMap,
    pub(crate) runtime_registry: Registry,
    pub live: bool,
    pub log: std::collections::VecDeque<String>,
    pivots: BTreeMap<u32, f64>,
}
/// Optional host-owned health readings by stable authoring ID. Values are
/// read-only to actor code and never become scene component defaults.
#[derive(Resource, Default)]
pub struct HostHealth(pub BTreeMap<u32, i64>);

impl Session {
    /// The authoring profile stays fixed for the lifetime of this world.
    pub fn profile(&self) -> &GameProfile {
        &self.profile
    }
    pub fn save(&self, source: &WorldMap, path: &Path) -> io::Result<()> {
        self.checkpoint(source)?.write(path)
    }
    pub fn checkpoint(&self, source: &WorldMap) -> io::Result<SceneSave> {
        let mut save = self.systems.checkpoint(
            source,
            &self.scene,
            &self.layer,
            &self.runtime.app,
            &self.runtime_registry,
            self.profile.resource_schema(),
        )?;
        save.set_progress(self.capture_progress()?);
        Ok(save)
    }
    pub fn fork(&self, source: &WorldMap) -> io::Result<Self> {
        self.profile
            .restore(source, &self.checkpoint(source)?, Plan::default())
    }
    /// Rebuild physics and scheduling against a detached roster. Carry only
    /// records whose authored inputs and placement identities still match.
    pub(crate) fn migrate(
        &self,
        old: &WorldMap,
        next: &WorldMap,
        plan: Plan,
        health: HostHealth,
    ) -> io::Result<Self> {
        self.runtime
            .app
            .ensure_committed()
            .map_err(io::Error::other)?;
        super::materials::validate(next)?;
        // Compare resolved defaults on both sides. Otherwise an unrelated edit
        // can reset live health or leave a new placement without its skill.
        let old = self.profile.effective_map(old)?;
        let next = self.profile.effective_map(next)?;
        let (mut world, layer) = next.instantiate_world(&self.profile)?;
        world.insert_resource(health);
        let previous = &self.runtime.app.world;
        if let Some(stats) = previous.resource::<SessionStats>() {
            world.insert_resource(stats.clone());
        }
        if let Some(facts) = previous.resource::<Facts>() {
            world.insert_resource(facts.clone());
        }
        let resources = self.profile.resource_schema().capture(previous)?;
        let mut migrated = Self::build(
            &next,
            world,
            layer,
            &self.profile,
            Some((self.runtime.app.time(), &resources)),
            plan,
            Some((self, &old)),
        )?;
        migrated.campaign = self.campaign.clone();
        Ok(migrated)
    }
    pub fn spawn(&mut self, prototype: u32) -> io::Result<u32> {
        self.with_roster(|r| r.spawn(prototype))
    }
    pub fn prototype(&self, id: u32) -> Option<u32> {
        scene_play::prototype(&self.runtime.app.world, &self.layer, id)
    }

    /// Promote a pooled instance into an independent authoring draft. Use
    /// only the authoring registry. Spawn handles, physics bodies, runtime
    /// counters and transient components must never enter prefab defaults.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn keep_spawn(
        &self,
        draft: &WorldMap,
        id: u32,
        prefab: Option<String>,
    ) -> io::Result<(WorldMap, u32)> {
        self.runtime
            .app
            .ensure_committed()
            .map_err(io::Error::other)?;
        let profile = &self.profile;
        let Some(prototype) = self.prototype(id) else {
            return Err(invalid("Select a spawned copy"));
        };
        if !self.runtime.app.paused() || self.preview_dir.is_some() {
            return Err(invalid("Pause normal simulation before keeping an object"));
        }
        let original = draft
            .objects
            .iter()
            .find(|p| p.id == prototype)
            .ok_or_else(|| invalid("Prototype is not in the draft"))?;
        let entity = self
            .entity(id)
            .ok_or_else(|| invalid("Missing runtime object"))?;
        let mut data = profile
            .capture_checked(&self.runtime.app.world, entity)
            .map_err(io::Error::other)?;
        let [x, _, z] = self
            .position(id)
            .ok_or_else(|| invalid("Missing world position"))?;
        let (width, height, scale) = dimensions(draft);
        let at = [
            (x * scale + width / 2.).round(),
            (z * scale + height / 2.).round(),
        ];
        if !(0.0..width).contains(&at[0]) || !(0.0..height).contains(&at[1]) {
            return Err(invalid("Move the object inside the scene first"));
        }
        if self.scene.scene.parent_id(id).is_some() {
            return Err(invalid("Keep the root of the spawned hierarchy"));
        }
        if self
            .scene
            .objects
            .iter()
            .any(|o| self.scene.scene.parent_id(o.id) == Some(id))
        {
            return self.keep_tree(draft, id, prototype, at.map(|v| v as u32), prefab);
        }
        let mut next = draft.clone();
        let key = next.place(&original.kind, at.map(|v| v as u32))?;
        for (name, fields) in &mut data {
            let inspected = profile
                .inspect_fields(name, Some(fields), None)
                .map_err(io::Error::other)?;
            for (path, property, value) in inspected.iter() {
                if property.kind != xrack_ecs::FieldKind::Entity || value == "0" {
                    continue;
                }
                let target = value.parse::<u32>().map_err(io::Error::other)?;
                if target == id {
                    fields.insert(path.to_string(), key.to_string());
                } else if !draft.objects.iter().any(|o| o.id == target) {
                    return Err(invalid("Object still references a runtime-only entity"));
                }
            }
        }
        next.set_components(key, data)?;
        next.validate_references(profile)?;
        if let Some(name) = prefab {
            next.capture_registered(name, &[key], profile)?;
        }
        Ok((next, key))
    }
    /// Resolve simultaneous prompts by stable authored identity.
    pub fn pending_choice(&self) -> Option<(u32, u32, &str, &str, &str)> {
        scene_play::pending_choice(&self.runtime.app.world)
    }
    pub fn current_dialogue(&self) -> Option<(u32, u32, &str, &str, &str)> {
        scene_play::current_dialogue(&self.runtime.app.world)
    }
    pub fn choose_dialogue(&mut self, id: u32, beat: u32, accept: bool) -> io::Result<()> {
        self.issue(GameplayCommand::Choice {
            actor: id,
            beat,
            accept,
        })
    }
    pub fn retire(&mut self, id: u32) -> io::Result<u32> {
        self.with_roster(|r| r.retire(id))
    }
    pub fn direct(
        &mut self,
        map: &WorldMap,
        view: Option<xrack_game::view::OrbitRig>,
        [px, py]: [f64; 2],
    ) -> io::Result<()> {
        self.direct_actor(map, view, [px, py], None)
    }
    pub fn direct_actor(
        &mut self,
        map: &WorldMap,
        view: Option<xrack_game::view::OrbitRig>,
        [px, py]: [f64; 2],
        actor: Option<u32>,
    ) -> io::Result<()> {
        let target = if let Some(rig) = view {
            crate::scenery::pick_view_ground(map, rig, [px, py])?
        } else {
            [(px - 360.) / 20., (py - 240.) / 20.]
        };
        self.direct_ground(map, target, actor)
    }
    pub fn direct_ground(
        &mut self,
        map: &WorldMap,
        target: [f64; 2],
        actor: Option<u32>,
    ) -> io::Result<()> {
        let e = self.ground_actor(map, target, actor)?;
        self.order_ground(e, target)
    }
    fn ground_actor(
        &self,
        map: &WorldMap,
        target: [f64; 2],
        actor: Option<u32>,
    ) -> io::Result<xrack_ecs::Entity> {
        scene_play::ground_actor(&self.runtime.app.world, &self.layer, map, target, actor)
    }
    fn order_ground(&mut self, e: xrack_ecs::Entity, target: [f64; 2]) -> io::Result<()> {
        let actor = self
            .runtime
            .app
            .world
            .get::<Placement>(e)
            .ok_or_else(|| invalid("Missing scene ID"))?
            .id;
        self.issue(GameplayCommand::Move {
            actor,
            point: target,
        })
    }
    pub fn entity(&self, id: u32) -> Option<xrack_ecs::Entity> {
        self.layer.entity(id)
    }
    pub fn hero(&self) -> Option<xrack_ecs::Entity> {
        self.scene
            .objects
            .iter()
            .find(|o| o.kind == "spawn")
            .and_then(|p| self.entity(p.id))
    }
    /// Seat and input commands use authored placement IDs, including after load.
    pub fn board_actor(
        &mut self,
        actor: u32,
        vehicle: u32,
        seat: u32,
        reach: f64,
    ) -> io::Result<()> {
        let e = self
            .entity(actor)
            .ok_or_else(|| invalid("Missing passenger"))?;
        let car = self
            .entity(vehicle)
            .ok_or_else(|| invalid("Missing vehicle"))?;
        let app = &mut self.runtime.app;
        app.host
            .board(&mut app.world, e, car, seat, reach)
            .map_err(io::Error::other)?;
        app.world.remove::<Destination>(e);
        app.world.remove::<SquadGoal>(e);
        app.world.remove::<CastOrder>(e);
        Ok(())
    }
    pub fn drive_actor(
        &mut self,
        actor: u32,
        throttle: f64,
        steering: f64,
        brake: f64,
    ) -> io::Result<()> {
        let id = self
            .entity(actor)
            .ok_or_else(|| invalid("Missing driver"))?;
        PhysicsBridge::drive(&mut self.runtime.app.world, id, throttle, steering, brake)
            .map_err(io::Error::other)
    }
    pub fn dismount_actor(&mut self, actor: u32) -> io::Result<()> {
        let id = self
            .entity(actor)
            .ok_or_else(|| invalid("Missing passenger"))?;
        let app = &mut self.runtime.app;
        app.host
            .dismount(&mut app.world, id)
            .map_err(io::Error::other)
    }
    /// Replace authored logic only. Preserve transient commands, combat,
    /// animation cursors, body bindings, current tick and the live roster.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn reload_logic(&mut self, source: &WorldMap, next: &WorldMap) -> io::Result<()> {
        self.reload_watching(source, next, self.actors.monitor.plan.clone())
    }
    /// Validate a new graph and its breakpoint plan on detached actor
    /// instances before the live ECS accepts any replacement records.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn reload_watching(
        &mut self,
        source: &WorldMap,
        next: &WorldMap,
        plan: Plan,
    ) -> io::Result<()> {
        self.runtime
            .app
            .ensure_committed()
            .map_err(io::Error::other)?;
        let reg = &self.profile;
        const KEYS: &[&str] = &[
            logic::NAME,
            "Skill",
            "Brain",
            "DecisionGraph",
            "Animator",
            "MotionGraph",
            "BlendSpace",
            "StateBlends",
            "ControlRig",
            "StatSheet",
            "EffectChain",
            "Behavior",
            "Attributes",
        ];
        let mut baseline = next.clone();
        let mut live = self.scene.clone();
        let mut updates = Vec::new();
        for object in &source.objects {
            let id = object.id;
            let old = source.scene.components(id).cloned().unwrap_or_default();
            let mut candidate = next.scene.components(id).cloned().unwrap_or_default();
            let mut current = live.scene.components(id).cloned().unwrap_or_default();
            let mut patch = xrack_ecs::ComponentData::new();
            let actor = self
                .entity(id)
                .ok_or_else(|| invalid("Missing live entity"))?;
            for &name in KEYS {
                if candidate.get(name) == old.get(name) {
                    continue;
                }
                let (Some(record), Some(prior)) = (candidate.get(name).cloned(), old.get(name))
                else {
                    return Err(invalid(
                        "Reload after stopping play to add or remove components",
                    ));
                };
                reg.inspect_live(&self.runtime.app.world, actor, name)
                    .map_err(io::Error::other)?;
                current.insert(name.to_owned(), record.clone());
                patch.insert(name.to_owned(), record);
                candidate.insert(name.to_owned(), prior.clone());
            }
            if !patch.is_empty() {
                live.set_components(id, current)?;
                baseline.set_components(id, candidate)?;
                super::nodes::validate(&live, id, "DecisionGraph")?;
                super::nodes::validate(&live, id, "MotionGraph")?;
                updates.push((actor, patch));
            }
        }
        if &baseline != source {
            return Err(invalid("Hierarchy, Model or map changed. Stop play first"));
        }
        // A runtime copy has a placement absent from the authoring map.
        // Stage its shared source in the same batch as the prototype, while
        // preserving the runtime identity and all unrelated components.
        for (entity, spawn, placement) in self.runtime.app.world.join::<Spawned, Placement>() {
            let script = |map: &WorldMap| {
                map.scene
                    .components(spawn.prototype)
                    .and_then(|c| c.get(logic::NAME))
                    .cloned()
            };
            let (Some(old), Some(new)) = (script(source), script(next)) else {
                continue;
            };
            if old == new
                || old.get("shared").is_none_or(String::is_empty)
                || old.get("shared") != new.get("shared")
            {
                continue;
            }
            let Some(mut current) = live.scene.components(placement.id).cloned() else {
                continue;
            };
            let Some(copy) = current.get_mut(logic::NAME) else {
                continue;
            };
            if copy.get("shared") != old.get("shared") {
                continue;
            }
            let text = new
                .get("source")
                .ok_or_else(|| invalid("Missing shared actor source"))?;
            copy.insert("source".into(), text.clone());
            updates.push((
                entity,
                BTreeMap::from([(logic::NAME.to_owned(), copy.clone())]),
            ));
            live.set_components(placement.id, current)?;
        }
        live.validate_references(reg)?;
        let mut actors = logic::host::Actors::load(&live, reg)?;
        actors.monitor.configure(plan, &live, reg)?;
        let mut storage = actors.reload(
            &self.runtime.app.world,
            self.runtime.app.time().tick,
            reg,
            &live,
            &self.layer,
        )?;
        self.runtime_registry
            .apply_batch(
                &mut self.runtime.app.world,
                updates.iter().map(|(id, data)| (*id, data)),
            )
            .map_err(io::Error::other)?;
        storage.apply(&mut self.runtime.app.world);
        actors.apply_motion(&mut self.runtime.app.world);
        self.actors = actors;
        self.scene = live;
        Ok(())
    }
    pub fn inspect(&self, id: u32, name: &str) -> Option<xrack_ecs::Inspection> {
        self.runtime_registry
            .inspect_live(&self.runtime.app.world, self.layer.entity(id)?, name)
            .ok()
    }
    pub fn editable(&self, id: u32, name: &str, path: &str) -> bool {
        if self.runtime.app.failed() {
            return false;
        }
        let Some(entity) = self.layer.entity(id) else {
            return false;
        };
        match name {
            "NetworkSync"
            | "Groups"
            | "MotionPlayback"
            | "TreeSpawner"
            | "ActorInputs"
            | "MotionSource"
            | xrack_game::scene::TRANSFORM
            | logic::NAME
            | "Retarget"
            | "ClipEdits"
            | "RootMotion"
            | "MotionMatching"
            | "Collider"
            | "InputActions"
            | "TopDownController"
            | "JointLink"
            | "RigidBody2D"
            | "Joint2D"
            | "DecisionGraph"
            | "MotionGraph"
            | "StateBlends" => false,
            "Brain" if self.runtime.app.world.has::<Destination>(entity) => false,
            "Attributes" if matches!(path, "health" | "mana") => false,
            "Motion" => {
                path == "speed"
                    && !self.runtime.app.world.has::<Cursor>(entity)
                    && !self.runtime.app.world.has::<Behavior>(entity)
                    && !self.runtime.app.world.has::<Brain>(entity)
                    && !self.runtime.app.world.has::<TopDownController>(entity)
                    && !self.runtime.app.world.has::<Destination>(entity)
                    && !self.runtime.app.world.has::<SquadGoal>(entity)
                    && !self
                        .runtime
                        .app
                        .world
                        .get::<Motion>(entity)
                        .is_some_and(|m| m.gravity)
            }
            "Patrol" => self.runtime.app.world.has::<Cursor>(entity),
            _ => true,
        }
    }
    pub fn world_pose(&self, id: u32) -> Option<xrack_runtime::scene3d::Transform3D> {
        scene_play::world_pose(&self.runtime.app.world, &self.layer, &self.pivots, id)
    }
    pub fn position(&self, id: u32) -> Option<[f64; 3]> {
        let p = self.world_pose(id)?.origin();
        Some([p.x, p.y, p.z])
    }
}

#[derive(Clone, Copy)]
pub struct Entry {
    pub tick: u64,
    pub id: u32,
    pub event: xrack_game::animation::MotionTransition,
}

impl Session {
    pub fn transition(&self, id: u32, cursor: Option<u64>) -> Option<Entry> {
        self.transitions
            .iter()
            .rev()
            .find(|row| {
                row.id == id
                    && cursor.is_none_or(|n| n == row.tick)
                    && self.entity(id) == Some(row.event.entity)
            })
            .copied()
    }
}
