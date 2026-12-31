//! The host binds the fixed-tick simulation, effects, water and mounted art.
//! Playback of render extensions has no authority over the combat clock.
use crate::{art::*, assets::Shelf, auto, effects, fx, game::*, paint, view};
use std::{cell::RefCell, rc::Rc};
use xrack::game::liquid::{Basin, Object, Shape};
use xrack_runtime::{PhysicsWorld3D, Point3D, Vector3D};

const MAIN: fx::Source = fx::Source(1);
pub struct Harbor {
    pub tier: fx::DeviceTier,
    pub policy: fx::RegionPolicy,
    pub shelf: Shelf,
    pub run: Run,
    pub stage: Rc<RefCell<view::Stage>>,
    pub player: effects::Player,
    pub scene: effects::Director,
    pub graph: fx::Bus,
    pub ocean: Basin,
    pub scraps: Vec<Debris>,
    pub quiet: bool,
    pub stats: bool,
    pub emitter: usize,
    pub inspector: crate::inspection::Inspector,
    pub regions: effects::RegionPool,
    pub regional: Vec<fx::RegionMessage>,
    pub inspected: fx::Source,
    pub tape: Vec<effects::SceneFrame>,
    frame_back: usize,
    pub gi: bool,
    pub guided: bool,
    intermission: u16,
    pub keys: Keys,
    pub scene_tick: u64,
    pub reloads: u32,
    pub splash_count: u32,
    pub history: Vec<Point>,
    pub outfit_changes: u32,
    pub frozen: Option<Pose>,
    pub damage: Vec<(Point, u32, bool)>,
    pub sound_index: i64,
    spring: ChainSpring,
    next: u64,
    physics: PhysicsWorld3D,
    terrain: Option<i64>,
    pub inputs: u64,
    pub navigation: Option<xrack::game::navigation::NavGrid>,
}
fn physics() -> PhysicsWorld3D {
    PhysicsWorld3D::new(Vector3D::new(0., 7.2, 0.), 1. / 60.)
}
impl Harbor {
    #[cfg(test)]
    pub fn load() -> Result<Self> {
        Self::open(&crate::assets::Source::locate()?, fx::DeviceTier::Desktop)
    }
    pub fn open(source: &crate::assets::Source, tier: fx::DeviceTier) -> Result<Self> {
        let (shelf, mut art, mut graph) = Shelf::load(source)?;
        let class = fx::EffectType::decode(&source.read("skill.xrfxtype")?)?;
        // Share one listener per active cell for footsteps and ambient motes.
        // The combat player retains its separate, authoritative event stream.
        let is_regional = |key: &str| matches!(key, "Smoke" | "Firefly");
        let mut local = graph.clone();
        local.emitters.retain(|e| is_regional(&e.name));
        local.links.retain(|e| is_regional(&e.target));
        graph.emitters.retain(|e| !is_regional(&e.name));
        graph.links.retain(|e| !is_regional(&e.target));
        let policy = class.policy(tier, false);
        let limits = class.limits(tier, false);
        graph = class.variant(&graph, tier, false);
        art.effect_light_limit = usize::from(policy.lights);
        let regions = effects::RegionPool::new(
            fx::Source(16),
            "currents.xrvfx",
            local,
            Default::default(),
            class,
            tier,
            false,
        )?;

        let run = Run::begin(0, &shelf.levels[0])?;
        let ocean = shelf.ocean.clone();
        let stage = Rc::new(RefCell::new(view::Stage::new(art, Camera::new(SCREEN))));
        let mut bus = fx::Bus::default();
        let mut scene =
            effects::Director::new(fx::Governor::new(policy.slots, limits.volume_cells, 12.)?);
        for (key, schema) in &graph.payloads {
            bus.spatial.declare(key, schema.clone(), 320.)?;
        }
        let names = graph.channels.clone();
        let player = effects::Player::new(graph, Default::default(), limits)?;
        player.light_limit(usize::from(policy.lights));
        stage.borrow_mut().art.effects.push(player.clone());
        scene.attach(MAIN, "Tide and combat", player.clone(), Some(&mut bus))?;
        scene.resource(MAIN, "currents.xrvfx")?;
        scene.views(MAIN, 100, &[("Harbor", 1., 0., true)])?;
        for name in &names {
            bus.subscribe(
                MAIN,
                name,
                fx::Bounds {
                    min: [-256., -256., -1.],
                    max: [5500., 950., 1.],
                },
            )?;
        }
        let mut state = Self {
            tier,
            policy,
            shelf,
            run,
            stage,
            player,
            scene,
            graph: bus,
            ocean,
            scraps: vec![],
            quiet: false,
            stats: false,
            emitter: 0,
            inspector: Default::default(),
            regions,
            regional: vec![],
            inspected: MAIN,
            tape: vec![],
            frame_back: 0,
            gi: false,
            guided: false,
            intermission: 0,
            keys: Default::default(),
            scene_tick: 0,
            reloads: 0,
            splash_count: 0,
            history: vec![],
            outfit_changes: 0,
            frozen: None,
            damage: vec![],
            sound_index: 0,
            spring: Default::default(),
            next: 400_000,
            physics: physics(),
            terrain: None,
            inputs: 0,
            navigation: None,
        };
        state.rebuild()?;
        Ok(state)
    }
    pub fn level(&self) -> &Chapter {
        &self.shelf.levels[self.run.level]
    }
    fn rebuild(&mut self) -> Result<()> {
        let level = self.level();
        let frame = level.index.contacts(
            &self.run.map,
            [[0.; 2], [level.width, 720.]],
            self.run.ticks * 1000 / 60,
        )?;
        let navigation = frame.navigation(12., 0.)?;
        let field = frame.particles(8., 32.)?;
        self.player.environment(field, Default::default())?;
        self.navigation = Some(navigation);
        let boundary = frame.collisions;
        if let Some(id) = self.terrain.take() {
            self.physics.remove(id);
        }
        if !boundary.edges().is_empty() {
            let id = self.physics.add_body(
                Point3D::default(),
                Vector3D::default(),
                boundary.walls(0.01, 2., 10.)?,
                0.,
                0.6,
                0.24,
            );
            if id == 0 {
                return Err("No pier collision".into());
            }
            self.terrain = Some(id);
        }
        Ok(())
    }
    fn reset_transient(&mut self) -> Result<()> {
        self.regions.clear(&mut self.scene, &mut self.graph);
        self.stage.borrow_mut().art.effects.truncate(1);
        self.regional.clear();
        self.inspected = MAIN;
        self.inspector = Default::default();
        self.emitter = 0;
        self.intermission = 0;
        self.sound_index = 0;
        self.scraps.clear();
        self.damage.clear();
        self.player.reset();
        self.graph.rewind_gpu(MAIN);
        self.scene.clear_history();
        self.tape.clear();
        self.frame_back = 0;
        self.keys = Default::default();
        self.frozen = None;
        self.spring.reset();
        self.history.clear();
        self.scene_tick = 0;
        self.scene.watch(MAIN, self.stats.then_some(0))
    }
    pub fn enter(&mut self, level: usize, carry: bool) -> Result<()> {
        let chapter = self.shelf.levels.get(level).ok_or("Missing chapter")?;
        let mut run = if carry {
            self.run.next(level, chapter)?
        } else {
            Run::begin(level, chapter)?
        };
        run.jade = self.run.jade;
        run.mode = Mode::Active;
        self.run = run;
        self.reset_transient()?;
        self.ocean = self.shelf.ocean.clone();
        self.physics = physics();
        self.terrain = None;
        self.rebuild()
    }
    pub fn capture(&self) -> Option<&effects::SceneFrame> {
        self.tape
            .get(self.frame_back)
            .or_else(|| self.scene.capture(0))
    }
    fn examine(&mut self, op: &str) {
        if op == "meter-live" {
            self.tape.clear();
            self.frame_back = 0;
            return;
        }
        if self.tape.is_empty() {
            self.tape = (0..self.scene.history_limit.min(120))
                .map_while(|i| self.scene.capture(i).cloned())
                .collect();
            self.frame_back = 0;
        }
        if op == "meter-back" {
            self.frame_back = (self.frame_back + 1).min(self.tape.len().saturating_sub(1));
        } else if op == "meter-forward" {
            self.frame_back = self.frame_back.saturating_sub(1);
        }
    }
    pub fn command(&mut self, op: &str) -> Result<()> {
        if self.run.mode == Mode::Active && matches!(op, "jump" | "rush" | "wave" | "attack") {
            self.guided = false;
        }
        match op {
            "idle" if self.run.mode == Mode::Arrival => {
                self.run.ticks = self.run.ticks.wrapping_add(1);
            }
            "idle" if self.guided && self.run.mode == Mode::Clear => {
                self.intermission += 1;
                if self.intermission >= 90 {
                    self.command("accept")?;
                }
            }
            "pause" => match self.run.mode {
                Mode::Active => {
                    self.run.mode = Mode::Paused;
                    self.keys = Keys::default();
                }
                Mode::Paused => self.run.mode = Mode::Active,
                _ => {}
            },
            "menu" => {
                self.guided = false;
                self.enter(0, false)?;
                self.run.mode = Mode::Arrival;
            }
            "accept" | "guide" => match self.run.mode {
                Mode::Arrival | Mode::Won => {
                    self.guided = op == "guide";
                    self.enter(0, false)?;
                }
                Mode::Paused => self.run.mode = Mode::Active,
                Mode::Lost => {
                    self.run.respawn();
                    self.reset_transient()?;
                }
                Mode::Clear => self.enter(self.run.level + 1, true)?,
                _ => {}
            },
            "reset" if matches!(self.run.mode, Mode::Active | Mode::Lost | Mode::Paused) => {
                self.guided = false;
                self.reloads += 1;
                self.run.respawn();
                self.reset_transient()?;
            }
            "chapter" => {
                self.guided = false;
                let chapter = self.run.level;
                self.enter(chapter, true)?;
            }
            "stats" => {
                self.stats = !self.stats;
                self.inspector = Default::default();
                self.examine("meter-live");
                if self.scene.contains(self.inspected) {
                    self.scene.watch(self.inspected, None)?;
                }
                self.inspected = MAIN;
                self.emitter = 0;
                self.scene.watch(MAIN, self.stats.then_some(0))?;
            }
            _ if op.starts_with("filter-") || op.starts_with("observe/") => {
                self.inspect_command(op)?
            }
            "emitter-next" | "emitter-prev" => {
                let rows = self
                    .capture()
                    .map(|frame| self.inspector.keys(frame))
                    .unwrap_or_else(|| {
                        self.graph
                            .program(MAIN)
                            .map(|p| (0..p.emitters.len()).map(|i| (MAIN, i)).collect())
                            .unwrap_or_default()
                    });
                if !rows.is_empty() {
                    let n = rows.len();
                    let forward = op == "emitter-next";
                    let i = rows
                        .iter()
                        .position(|key| *key == (self.inspected, self.emitter))
                        .map_or(if forward { 0 } else { n - 1 }, |i| {
                            (i + if forward { 1 } else { n - 1 }) % n
                        });
                    self.observe(rows[i].0, rows[i].1)?;
                }
            }
            "emitter-event" => {
                self.examine("meter-hold");
                if let Some(index) = self.tape.iter().position(|f| {
                    f.rows
                        .iter()
                        .find(|v| v.source == self.inspected)
                        .and_then(|v| v.emitters.get(self.emitter))
                        .is_some_and(|e| {
                            f.trace.iter().any(|t| {
                                t.receiver == Some(self.inspected)
                                    && t.channel == self.inspector.channel(e)
                            })
                        })
                }) {
                    self.frame_back = index;
                }
            }
            "meter-back" | "meter-forward" | "meter-hold" | "meter-live" => self.examine(op),
            "outfit" => {
                self.run.jade = !self.run.jade;
                self.outfit_changes += 1;
            }
            "gi" => self.gi = !self.gi,
            "quiet" => self.quiet = !self.quiet,
            "jump" if self.run.mode == Mode::Active => self.keys.jump = true,
            "rush" if self.run.mode == Mode::Active => self.keys.rush = true,
            "wave" if self.run.mode == Mode::Active => self.keys.wave = true,
            "attack" if self.run.mode == Mode::Active => self.keys.strike = true,
            "manual" => self.guided = false,
            "reset" | "idle" => {}
            "jump" | "rush" | "wave" | "attack" => {}
            _ => return Err(format!("Unknown Tidelight action {op}")),
        }
        Ok(())
    }
    fn send(&mut self, channel: &str, at: Point) -> Result<()> {
        let mut values = fx::Payload::new();
        if channel == "impact" {
            let p = &self.run.player;
            let actor = Transform::trs([p.at[0], p.at[1] - 54.], 0., [0.113 * p.face, 0.113]);
            let socket = self
                .frozen
                .as_ref()
                .and_then(|pose| pose.world.get(6))
                .map_or(p.at, |h| actor.map(h.offset));
            let t = self.scene_tick * 1000 / 60;
            let surface = self.run.map.landing(
                1,
                Feet::at([at[0], at[1] - 48.], [at[0], at[1] + 100.], 0.),
                t,
                t,
            )?;
            let normal = surface.map_or([0., -1.], |s| s.normal);
            values.insert(
                "weapon".into(),
                fx::Datum::Point([socket[0], socket[1], 0.]),
            );
            values.insert(
                "faceNormal".into(),
                fx::Datum::Direction([normal[0], normal[1], 0.]),
            );
            values.insert(
                "surfaceId".into(),
                fx::Datum::Integer(surface.map_or(0, |s| {
                    self.run
                        .map
                        .palette
                        .get(&s.tile)
                        .and_then(|t| t.properties.get("xr_surface_id"))
                        .and_then(|v| v.as_i64())
                        .and_then(|v| i32::try_from(v).ok())
                        .unwrap_or(s.tile as i32)
                })),
            );
        }
        let p = fx::Message {
            point: [at[0], at[1], 0.],
            values,
        };
        if matches!(channel, "step" | "light") {
            self.regional.push(fx::RegionMessage {
                sequence: self.inputs,
                channel: channel.into(),
                message: p,
            });
        } else {
            self.graph.spatial.publish(channel, vec![p])?;
        }
        self.inputs += 1;
        Ok(())
    }
    fn burst(&mut self, at: Point, deck: bool) -> Result<()> {
        let (set, name, w, h) = if deck {
            (&self.shelf.ground, "floor0-1", 96., 63.)
        } else {
            (&self.shelf.props, "crate", 55., 53.)
        };
        let frame = &set.atlas.frames[name];
        let mesh = set.atlas.mesh(name).ok_or("Missing fragment frame")?;
        let world = Transform::trs(at, 0., [w / frame.size[0] as f32, h / frame.size[1] as f32]);
        let impulse = Burst {
            origin: at,
            pieces: if deck { 5 } else { 9 },
            seed: self.next as u32,
            speed: if deck { 90. } else { 178. },
            inherited: [0., if deck { 18. } else { -153. }],
            ..Default::default()
        };
        let pieces = impulse.split(&mesh, world)?;
        let settings = DebrisSettings {
            ttl: 1.3,
            damping: 1.2,
            layer: 2,
            mask: 1,
            ..Default::default()
        };
        let material = Material {
            sheet: Some(set.first + frame.page),
            ..Default::default()
        };
        self.scraps.push(Debris::attach(
            &self.physics,
            pieces,
            settings,
            self.next,
            material,
        )?);
        self.next += 128;
        Ok(())
    }
    fn splash(&mut self, p: Point, weight: f32) -> Result<()> {
        let x = self.to_sea(p[0]);
        self.ocean.pulse(
            [x, 0.55],
            0.52,
            weight * 0.17,
            [0.06 * weight, 0.12 * weight],
        )?;
        self.splash_count += 1;
        self.send("splash", [p[0], SEA])
    }
    pub fn to_sea(&self, x: f32) -> f32 {
        (x / self.level().width).clamp(0., 0.999) * self.ocean.size[0] as f32 * self.ocean.spacing
    }
    fn physics_step(&mut self) -> Result<()> {
        if !self.physics.step() {
            return Err("Cannot step fragments".into());
        }
        let width = self.level().width;
        let xscale = self.ocean.size[0] as f32 * self.ocean.spacing / width;
        let mut water = vec![];
        for debris in &mut self.scraps {
            debris.collect(1. / 60., 0.01)?;
            for (draw, &id) in debris.draws().iter().zip(debris.handles()) {
                let [x, y] = draw.transform.offset;
                if !(SEA - 14.0..SEA + 46.).contains(&y) {
                    continue;
                }
                let v = self.physics.velocity(id);
                let mut float = Object::fixed(
                    id,
                    [x * xscale, 0.68 + (SEA - y) * 0.01, 0.56],
                    Shape::Ball { radius: 0.18 },
                );
                float.velocity = [v.x as f32, -v.y as f32, 0.];
                let reaction = self.ocean.floating_ball(float, 42., 0.72, 1. / 60.)?;
                if reaction.contacts != 0 {
                    let [a, b, _] = reaction.impulse;
                    self.physics
                        .apply_impulse(id, Vector3D::new(a.into(), (-b).into(), 0.));
                    if v.y > 1.7 && y < SEA + 2. {
                        water.push([x, y]);
                    }
                }
            }
        }
        for point in water.into_iter().take(2) {
            self.splash(point, 0.12)?;
        }
        self.scraps.retain(|s| !s.draws().is_empty());
        self.ocean.step(1. / 60.)?;
        Ok(())
    }
    fn pose(&mut self) -> Result<()> {
        let p = &self.run.player;
        let body = if self.run.jade { "ceramic" } else { "hull" };
        let skin = self.shelf.pilot.rigs.get(body).ok_or("Missing rig")?;
        let sample = skin.animate(&p.play, self.run.ticks * 1000 / 60)?;
        let mut local = skin.rest();
        for (j, k) in local.iter_mut().zip(sample.deltas) {
            *j = k.transform().then(*j);
        }
        if self.run.jade {
            local[1].x = local[1].x.map(|v| v * 0.83);
            local[1].y = local[1].y.map(|v| v * 0.83);
        }
        self.frozen =
            Some(
                self.spring
                    .constrained_pose(skin, &local, &Default::default(), &[], 1. / 60.)?,
            );
        Ok(())
    }
    pub fn step(&mut self, mut keys: Keys) -> Result<()> {
        self.sound_index = 0;
        if self.run.mode != Mode::Active {
            return Ok(());
        }
        if self.guided {
            keys = auto::controls(&self.run, self.level());
        }
        let level = &self.shelf.levels[self.run.level];
        self.run
            .step(level, &self.shelf.pilot.rigs["hull"].motion, keys)?;
        self.scene_tick += 1;
        self.pose()?;
        self.sound_index = self.run.sound.map_or(0, |s| s as i64);
        self.history.push(self.run.player.at);
        if self.history.len() > 10 {
            self.history.remove(0);
        }
        let mut changed = false;
        let events = std::mem::take(&mut self.run.events);
        for item in events {
            match item {
                Event::Puff(name, p) => {
                    self.send(name, p)?;
                    if name == "impact" {
                        self.damage.push((p, 16, self.run.heavy));
                    }
                }
                Event::Debris(p, deck) => {
                    changed |= deck;
                    self.burst(p, deck)?;
                }
                Event::Water(p, amount) => self.splash(p, amount)?,
                Event::Sound(_) => {}
            }
        }
        if changed {
            self.rebuild()?;
        }
        for v in &mut self.damage {
            v.1 = v.1.saturating_sub(1);
        }
        self.damage.retain(|v| v.1 > 0);
        self.physics_step()?;
        let x = self.run.scroll;
        let view = fx::Observer {
            name: "Harbor".into(),
            eye: [x + 640., 360., 0.],
            bounds: fx::Bounds {
                min: [x - 96., -120., -1.],
                max: [x + 1376., 820., 1.],
            },
        };
        self.regions.step(
            self.scene_tick,
            &self.regional,
            &[view],
            &mut self.scene,
            &mut self.graph,
        )?;
        self.regional.clear();
        if !self.scene.contains(self.inspected) && self.tape.is_empty() {
            self.observe(MAIN, 0)?;
        }
        self.stage.borrow_mut().art.effects =
            self.scene.players().map(|(_, p)| p.clone()).collect();
        self.scene.frame(&mut self.graph, None)?;
        self.graph.advance(0.)?;
        self.player.seek(self.scene_tick)?;
        if self.scene_tick.is_multiple_of(120) {
            self.player.compact();
        }
        Ok(())
    }
    pub fn update(&mut self, axis: f32, jump: bool, attack: bool, down: bool) -> Result<()> {
        if axis != 0. || jump || attack || down {
            self.guided = false;
        }
        self.keys.x = axis;
        self.keys.held = jump || self.keys.jump;
        self.keys.strike |= attack;
        self.keys.drop = down;
        let controls = std::mem::take(&mut self.keys);
        self.step(controls)
    }
    pub fn draw(&self) -> Result<()> {
        let mut stage = self.stage.borrow_mut();
        paint::frame(self, &mut stage)?;
        self.player.camera(Some(stage.camera))
    }
}
