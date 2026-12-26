//! Shared scene construction. The adapter supplies optional script and
//! migration information before component activation, without a compiler.
use super::bodies::{configure_actor, configure_joint};
use super::*;
use crate::{
    GameModules,
    components::Activation,
    graph::{Domain, Graph},
};
use xrack_ecs::Entity;

pub trait ActorSetup {
    fn scripted(&self, _: &World, _: Entity) -> bool {
        false
    }
    fn upgrading(&self) -> bool {
        false
    }
    fn transfer(&self, _: &mut World, _: &ObjectLayer, _: Entity, _: u32) -> io::Result<bool> {
        Ok(false)
    }
}
impl ActorSetup for () {}

pub struct SceneWorld {
    // Keep the exact spawn schema, including module-defined components.
    pub(super) modules: std::sync::Arc<GameModules<PhysicsBridge>>,
    pub(super) trial: replay::Trial,
    pub app: GameApp<PhysicsBridge>,
    pub pool: crate::spawn::SpawnPool,
    pub scene: WorldMap,
    pub layer: ObjectLayer,
    pub pivots: BTreeMap<u32, f64>,
    pub systems: SceneSystems,
}
impl SceneWorld {
    pub fn start(map: &WorldMap, modules: &GameModules<PhysicsBridge>) -> io::Result<Self> {
        let (world, layer) = map.instantiate_world(modules.registry())?;
        let mut scene = Self::assemble(map, world, layer, modules, None, ())?;
        scene.start_events(true)?;
        SceneSystems::prepare_pursuit(&scene.scene, &mut scene.app.world)?;
        Ok(scene)
    }
    pub fn assemble(
        map: &WorldMap,
        mut world: World,
        layer: ObjectLayer,
        reg: &GameModules<PhysicsBridge>,
        restore: Option<(FixedTime, &xrack_ecs::ComponentData)>,
        adapter: impl ActorSetup,
    ) -> io::Result<Self> {
        if let Some(film) = &map.scene.cinematic {
            for (&id, actor) in &film.actors {
                for field in actor.fields.values() {
                    let data = map
                        .scene
                        .components(id)
                        .and_then(|d| d.get(&field.component))
                        .ok_or_else(|| invalid("Missing timeline component"))?;
                    field.validate_fields(reg.registry(), data)?;
                }
            }
        }
        let phase = if adapter.upgrading() {
            Activation::Upgrade
        } else if restore.is_some() {
            Activation::Restore
        } else {
            Activation::Start
        };
        let mut pending_ready = Vec::new();
        let pivots: BTreeMap<_, _> = map
            .objects
            .iter()
            .map(|p| (p.id, pivot(map, p.id)))
            .collect();
        let poses = map.scene_matrices(|key| pivots[&key])?;
        for &key in pivots.keys() {
            let e = layer
                .entity(key)
                .ok_or_else(|| invalid("Entity not found"))?;

            let local = poses.local(key)?;
            let scripted = adapter.scripted(&world, e);
            configure_actor(
                &mut world,
                map,
                e,
                key,
                local,
                phase == Activation::Restore,
                scripted,
            )?;
            if adapter.transfer(&mut world, &layer, e, key)? {
                pending_ready.push(Ready(e, key));
            }
            activate_actor(reg, &mut world, e, key, phase)?;
        }
        let (w, h, scale) = dimensions(map);
        let ground = Body::new(
            BodyMode::Fixed,
            Shape::Box(Vector3D::new(w / scale, 1., h / scale)),
        );
        let base = crate::physics::GroundSurface::entity(&mut world);
        world
            .insert(base, ground)
            .map_err(|_| invalid("Invalid map ground"))?;
        let height = if let Some(terrain) = &map.scene.terrain {
            let surface = terrain.collision_shape([w / scale, h / scale])?;
            world
                .insert(
                    base,
                    crate::physics::Colliders(std::sync::Arc::from([surface])),
                )
                .map_err(|_| invalid("Invalid terrain collider"))?;
            0.
        } else {
            -0.5
        };
        world
            .insert(base, LocalTransform::at(0., height, 0.))
            .map_err(|_| invalid("Invalid ground pose"))?;
        let host =
            PhysicsBridge::new(Vector3D::new(0., -9.81, 0.), STEP).map_err(io::Error::other)?;
        let mut app = GameApp::assembling(
            restore.map(|(time, _)| time).unwrap_or(FixedTime {
                tick: 0,
                delta: STEP,
            }),
            host,
            world,
            crate::lifecycle::Lifecycle::load(),
        )
        .map_err(io::Error::other)?;
        if app.world.resource::<SessionStats>().is_none() {
            app.world.insert_resource(SessionStats::default());
        }
        app.pause(restore.is_some());
        if app.world.query::<Junction>().next().is_some()
            || app.world.query::<Traveler>().next().is_some()
        {
            let roads = LaneGraph::bake(&app.world, 24 * 60 * 50)?;
            app.world.insert_resource(roads);
            app.add_plugin(TransitPlugin).map_err(io::Error::other)?;
        }
        crate::physics::assign_spaces(&mut app.world).map_err(io::Error::other)?;
        crate::Systems::Gameplay.install_with(
            &mut app,
            AuthoredSystems {
                map,
                reg,
                resources: restore.map(|(_, records)| records),
            },
        )?;
        app.schedule.validate().map_err(io::Error::other)?;
        let time = app.time();
        match_poses(&mut app.world, time).map_err(invalid)?;
        for &key in pivots.keys() {
            let entity = layer
                .entity(key)
                .ok_or_else(|| invalid("Joint body not attached"))?;
            configure_joint(&mut app.world, &layer, entity)?;
        }
        let fallback = crate::audio::AudioMix::default();
        let mix = app
            .world
            .join::<crate::audio::AudioMix, Placement>()
            .min_by_key(|(_, _, p)| p.id)
            .map_or(&fallback, |(_, mix, _)| mix);
        for (_, source) in app.world.query::<crate::audio::SoundSource>() {
            mix.input_bus(source).map_err(invalid)?;
        }
        let scene = map.capture_world_components(reg.registry(), &app.world, &layer)?;

        sync::validate(&app.world, &layer)?;
        crate::navigation::traversal::validate(&app.world)?;
        app.lifecycle.publish(app.paused());
        let mut groups = crate::groups::GroupIndex::default();
        groups
            .rebuild(&mut app.world, &scene, &layer)
            .map_err(|error| groups::explain_index_error(&app.world, error))?;

        if restore.is_none()
            && let Some(film) = &scene.scene.cinematic
            && film.autoplay
        {
            film.apply_fields(reg.registry(), &mut app.world, |id| layer.entity(id), 0.)?;
        }
        roster::refresh_handles(&mut app.world);
        Ok(Self {
            modules: std::sync::Arc::new(reg.clone()),
            trial: Default::default(),
            app,
            pool: crate::spawn::SpawnPool::new(128),
            scene,
            layer,
            pivots,
            systems: SceneSystems {
                groups,
                pending_ready,
                ..Default::default()
            },
        })
    }
    pub fn start_events(&mut self, ready: bool) -> io::Result<()> {
        let app = &mut self.app;
        let frame = app.time().tick;
        if ready {
            let initial: Vec<_> = app
                .world
                .join::<Appearance, Placement>()
                .map(|(e, _, p)| Ready(e, p.id))
                .collect();
            for event in initial {
                app.world.send(event);
            }
        }
        {
            scene_cues(&mut app.world, &self.scene, &self.layer, frame, true)?;
        }
        Ok(())
    }
}
pub fn check_graph(id: u32, graph: &Graph, domain: Domain) -> std::io::Result<()> {
    graph.validate_detailed(domain).map_err(|error| {
        let name = match domain {
            Domain::Motion => "MotionGraph",
            Domain::Behavior => "DecisionGraph",
            Domain::Material => "MaterialGraph",
        };
        invalid(&format!("object #{id}: {name}.graph.{error}"))
    })
}
pub fn activate_actor(
    profile: &GameModules<PhysicsBridge>,
    world: &mut World,
    e: xrack_ecs::Entity,
    key: u32,
    phase: crate::components::Activation,
) -> io::Result<()> {
    profile.components().activate(world, e, phase)?;
    if let Some(track) = world.get::<crate::effects::CueTrack>(e)
        && (!track.valid()
            || track.markers.iter().any(|marker| {
                marker.node != 0
                    && !world.get::<crate::graph::MotionGraph>(e).is_some_and(|g| {
                        g.graph
                            .node(marker.node)
                            .is_some_and(|n| matches!(n.kind, crate::graph::NodeKind::State { .. }))
                    })
            }))
    {
        return Err(invalid("Invalid, duplicate or unbound animation marker"));
    }
    if let Some(set) = world.get::<AttackSet>(e) {
        set.validate()?;
        let skills = world
            .get::<SkillSet>(e)
            .ok_or_else(|| invalid("Attack tracks require skill slots"))?;
        for track in &set.tracks {
            if track.slot as usize > skills.additional.len()
                || (!track.combo_next.is_empty() && skills.slot(&track.combo_next).is_none())
            {
                return Err(invalid("Attack track has a missing skill or combo target"));
            }
        }
    }
    if let Some(g) = world.get::<crate::graph::DecisionGraph>(e) {
        check_graph(key, &g.graph, crate::graph::Domain::Behavior)?;
    }
    if let Some(g) = world.get::<crate::graph::MaterialGraph>(e) {
        check_graph(key, &g.graph, crate::graph::Domain::Material)?;
    }
    if let Some(g) = world.get::<crate::graph::MotionGraph>(e) {
        check_graph(key, &g.graph, crate::graph::Domain::Motion)?;
    }
    Ok(())
}

struct AuthoredSystems<'a> {
    map: &'a WorldMap,
    reg: &'a GameModules<PhysicsBridge>,
    resources: Option<&'a xrack_ecs::ComponentData>,
}
impl crate::modules::SystemHooks<PhysicsBridge> for AuthoredSystems<'_> {
    fn controls(&mut self, app: &mut GameApp<PhysicsBridge>) -> io::Result<()> {
        platform::install(app, self.map)?;
        crate::physics::validate_seats(&app.world).map_err(io::Error::other)
    }
    fn movement(&mut self, app: &mut GameApp<PhysicsBridge>) -> io::Result<()> {
        app.add_plugin(Movement).map_err(io::Error::other)?;
        Ok(())
    }
    fn before_detection(&mut self, app: &mut GameApp<PhysicsBridge>) -> io::Result<()> {
        self.reg.install(app)?;
        if let Some(records) = self.resources {
            self.reg.resources().restore(&mut app.world, records)?;
        }
        app.propagate();
        crate::physics::validate_planar_bodies(&app.world).map_err(io::Error::other)
    }
}
