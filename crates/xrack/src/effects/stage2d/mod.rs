//! Render an external stage on the same art and particle layers as a game.
//! Loading is transactional: callers replace an existing production only
//! after all books, effects, references and optional recordings validate.
use super::{Assets, Picture, Player, Vertex, art as view};
use crate::game::{art2d::*, stage2d as data, vfx};
use std::{
    cell::RefCell,
    collections::{BTreeMap, BTreeSet},
    rc::Rc,
    sync::Arc,
};
mod paint;

/// A read-only listener sees every effect substep, even when an effect
/// runs faster than the 60 Hz stage. The initial sample is a baseline.
pub trait Observer {
    fn effect(&mut self, _tick: u32, _cast: usize, _clock: &vfx::Instance) {}
    fn sample(
        &mut self,
        plan: &data::Plan<'_>,
        frame: &data::Sample,
        clocks: &[vfx::Instance],
    ) -> Result<()>;
}

pub struct Production<'a> {
    pub plan: data::Plan<'a>,
    pub stage: Rc<RefCell<view::Stage>>,
    pub players: Vec<Player>,
    pub frame: data::Sample,
    pub sounds: Vec<String>,
    pub motion_events: Vec<data::AnimationEvent>,
    pub motion_cues: Vec<data::MotionCue>,
    pub quality: vfx::DeviceTier,
    pub navigation: Option<crate::game::navigation::NavGrid>,
    pub terrain: Option<ContactFrame>,
    recording: Option<Arc<data::Take>>,
    simulation: Option<data::Playback>,
    map: Option<WorldMap>,
    loaded: BTreeMap<String, view::Mounted>,
    background: Option<u32>,
    light_pages: BTreeMap<String, Vec<u8>>,
    removed: BTreeSet<(i32, Cell)>,
    effect_clocks: Vec<vfx::Instance>,
    light_history: Vec<vfx::LightTrack>,
}
impl<'a> Production<'a> {
    pub fn open(
        scene: data::Scene,
        tier: vfx::DeviceTier,
        read: impl FnMut(&str) -> Result<Vec<u8>> + 'a,
    ) -> Result<Self> {
        let pages = scene.geometry.clone();
        let input = Rc::new(RefCell::new(read));
        let source = input.clone();
        Self::load(
            scene,
            tier,
            move |key| source.borrow_mut()(key),
            |key| {
                let page = pages.get(key).ok_or_else(|| {
                    format!("Export '{key}' from Atelier before opening the stage in the player")
                })?;
                let bytes = input.borrow_mut()(&page.file)?;
                if !crate::game::asset_id::matches(&page.file, &bytes) {
                    return Err(format!("Damaged mesh payload for '{key}'"));
                }
                let source =
                    xrack_assets::native::Source::new(bytes.len() as u64, move |at, count| {
                        let start = usize::try_from(at).map_err(std::io::Error::other)?;
                        let end = start
                            .checked_add(count)
                            .ok_or_else(|| std::io::Error::other("Mesh range overflow"))?;
                        bytes
                            .get(start..end)
                            .map(<[u8]>::to_vec)
                            .ok_or_else(|| std::io::Error::other("Truncated mesh record"))
                    });
                let pack = xrack_assets::native::Pack::from_source(source, page.interface)
                    .map_err(|e| e.to_string())?;
                let model = pack
                    .mesh("particles")
                    .ok_or("Missing cooked particle mesh")?;
                Ok(Self::vertices(&model))
            },
        )
    }
    pub fn vertices(model: &crate::runtime::scene3d::MeshAsset) -> Vec<Vertex> {
        let mut vertices = Vec::new();
        for geometry in model.geometry_meshes() {
            for (section, _) in geometry.triangle_sections() {
                vertices.extend(geometry.vertices()[section].iter().map(|v| Vertex {
                    position: v.position,
                    normal: v.normal,
                    uv: v.uv,
                }));
            }
        }
        vertices
    }
    pub fn load(
        scene: data::Scene,
        tier: vfx::DeviceTier,
        read: impl FnMut(&str) -> Result<Vec<u8>> + 'a,
        mut mesh: impl FnMut(&str) -> Result<Vec<Vertex>>,
    ) -> Result<Self> {
        let plan = data::Plan::prepare(scene, tier, read)?;
        let read = |key: &str| plan.read(key);
        let mut art = view::Artwork::new(plan.scene.view);
        let mut loaded = BTreeMap::new();
        for (key, book) in &plan.books {
            let atlas = book.load(|p| {
                let data = read(&data::asset(key, &p.file)?)?;
                if !crate::game::asset_id::matches(&p.file, &data) {
                    return Err(format!("Broken image page '{}'", p.file));
                }
                let image = xrack_assets::decode_png(&data)?;
                Image::new(image.size, image.rgba)
            })?;
            loaded.insert(key.clone(), art.mount(book.clone(), atlas)?);
        }
        let background = if let Some(path) = &plan.scene.background {
            let raster = xrack_assets::decode_png(&read(path)?)?;
            let first = art.textures.len() as u32;
            art.textures.push(Image::new(raster.size, raster.rgba)?);
            Some(first)
        } else {
            None
        };
        let mut players = vec![];
        let mut effect_clocks = vec![];
        let mut light_history = vec![];
        for (cast, skill) in plan.scene.casts.iter().zip(&plan.skills) {
            let mut assets = Assets::default();
            for o in skill.graph.emitters.iter().flat_map(|v| &v.outputs) {
                match o {
                    vfx::Output::Sprite { sheet: Some(s), .. }
                        if !assets.sheets.contains_key(&s.image) =>
                    {
                        let png =
                            xrack_assets::decode_png(&read(&data::asset(&skill.key, &s.image)?)?)?;
                        assets.sheets.insert(
                            s.image.clone(),
                            Picture {
                                size: png.size,
                                rgba: png.rgba.into(),
                            },
                        );
                    }
                    vfx::Output::Mesh { asset } if !assets.meshes.contains_key(asset) => {
                        let geometry = mesh(&data::asset(&skill.key, asset)?)?;
                        if geometry.is_empty() {
                            return Err(format!("Empty mesh '{asset}'"));
                        }
                        assets.meshes.insert(asset.clone(), geometry);
                    }
                    _ => {}
                }
            }
            let player = Player::new(
                skill.class.variant(&skill.graph, tier, cast.critical),
                assets,
                skill.program.capacities,
            )?;
            player.light_limit(usize::from(skill.class.policy(tier, cast.critical).lights));
            players.push(player);
            effect_clocks.push(skill.program.instance());
            light_history.push(vfx::LightTrack::new(&skill.program));
        }
        art.effect_light_limit = plan
            .skills
            .iter()
            .map(|s| usize::from(s.class.policy(tier, false).lights))
            .max()
            .unwrap_or(0);
        let camera = Camera::new(plan.scene.view);
        let stage = Rc::new(RefCell::new(view::Stage::new(art, camera)));
        let simulation = plan.start()?;
        let mut out = Self {
            terrain: None,
            navigation: None,
            frame: simulation.frame.clone(),
            map: plan.map.clone(),
            plan,
            stage,
            loaded,
            players,
            background,
            quality: tier,
            recording: None,
            simulation: Some(simulation),
            light_pages: BTreeMap::new(),
            removed: BTreeSet::new(),
            effect_clocks,
            light_history,
            sounds: vec![],
            motion_events: vec![],
            motion_cues: vec![],
        };
        out.rebuild_contacts()?;
        out.refresh_bake()?;
        out.draw()?;
        Ok(out)
    }

    pub fn baked(&self) -> bool {
        self.recording.is_some()
    }
    pub fn use_take(&mut self, take: Option<Arc<data::Take>>) -> Result<()> {
        if let Some(record) = &take {
            record.validate(&self.plan)?;
        }
        let tick = self.frame.tick;
        self.recording = take;
        self.restart()?;
        self.seek(tick)
    }
    pub fn restart(&mut self) -> Result<()> {
        self.motion_cues.clear();
        self.motion_events.clear();
        self.sounds.clear();
        for (p, clock) in self.players.iter().zip(&mut self.effect_clocks) {
            p.reset();
            *clock = clock.program().instance();
        }
        for history in &mut self.light_history {
            history.clear();
        }
        self.map = self.plan.map.clone();
        self.removed.clear();
        if let Some(take) = &self.recording {
            self.simulation = None;
            self.frame = take.frames[0].clone();
        } else {
            let simulation = self.plan.start()?;
            self.frame = simulation.frame.clone();
            self.simulation = Some(simulation);
        }
        self.rebuild_contacts()?;
        self.refresh_bake()?;
        self.draw()
    }
    /// Current gameplay window, including removals reconstructed from a take.
    pub fn resident_map(&self) -> Option<&WorldMap> {
        self.map.as_ref()
    }
    pub fn resident_regions(&self) -> usize {
        self.map.as_ref().map_or(0, |m| m.regions().count())
    }
    pub fn resident_light_pages(&self) -> usize {
        self.light_pages.len()
    }
    fn refresh_bake(&mut self) -> Result<()> {
        let (Some(index), Some(path)) = (&self.plan.index, &self.plan.scene.map) else {
            return Ok(());
        };
        if index.light_map.is_none() && index.irradiance.is_empty() {
            return Ok(());
        }
        let mut used = BTreeSet::new();
        let mut fetch = |key: &str| {
            used.insert(key.to_owned());
            if let Some(bytes) = self.light_pages.get(key) {
                return Ok(bytes.clone());
            }
            let bytes = self.plan.read(&data::asset(path, key)?)?;
            self.light_pages.insert(key.to_owned(), bytes.clone());
            Ok(bytes)
        };
        let base = index.load_light_map(&mut fetch)?;
        let camera = self.frame.camera;
        let visible = self.plan.bounds(camera);
        let mut stage = self
            .stage
            .try_borrow_mut()
            .map_err(|_| "Stage is rendering")?;
        let art = &mut stage.art;
        let page = index.compose_repaired(visible, [160, 90], base, fetch, |page| {
            index.repair_bake(
                page,
                camera,
                visible,
                &self.frame.lighting_damage,
                |area, size| {
                    // Sample map receivers only. Characters, flashes and debris
                    // must not become part of persistent indirect illumination.
                    let map = self.map.as_ref().ok_or("Missing terrain for relighting")?;
                    let key = self.plan.ground.as_ref().ok_or("Missing terrain atlas")?;
                    let lib = &self.loaded[key];
                    let time = data::millis(self.frame.tick);
                    art.clear_draws();
                    art.effects.clear();
                    art.bounds = visible;
                    lib.map(art, index, map, 1, time)?;
                    index
                        .lights
                        .apply(&mut art.lighting, lib.first, lib.atlas.pages.len())?;
                    art.lighting.edges = index.contacts(map, visible, time)?.occlusion;
                    let draws = art.view();
                    draws.bake_from(art.lighting_for_pose()?.as_ref(), area, size, 6, &art.draws)
                },
            )
        })?;
        self.light_pages.retain(|k, _| used.contains(k));
        art.baked = page;
        Ok(())
    }
    fn rebuild_contacts(&mut self) -> Result<()> {
        let (Some(map), Some(index)) = (&self.map, &self.plan.index) else {
            return Ok(());
        };
        let bounds = self.plan.bounds(self.frame.camera);
        let frame = index.contacts(map, bounds, data::millis(self.frame.tick))?;
        let spacing = (map.layout.size[0].min(map.layout.size[1]) * 0.25)
            .clamp(4., 64.)
            .max(self.plan.scene.view[0].max(self.plan.scene.view[1]) / 512.);
        let nav = frame.navigation(spacing, 0.)?;
        // Only world-locked canvas simulations share this surface. Local
        // and 3D systems have their own explicitly placed collider sets.
        let mut shared = None;
        for (i, skill) in self.plan.skills.iter().enumerate() {
            if self.plan.scene.casts[i].local
                || skill.graph.space != vfx::Space::Canvas
                || !skill.graph.emitters.iter().any(|e| e.collision.is_some())
            {
                continue;
            }
            if shared.is_none() {
                shared = Some(frame.particles(spacing, spacing * 4.)?);
            }
            let mut shapes = skill.graph.colliders.clone();
            if let Some(scene) = &shared {
                shapes.extend_from_slice(&scene.shapes);
            }
            let environment = vfx::Scene::new(shapes)?;
            self.players[i].environment(environment.clone(), skill.graph.fields.clone())?;
            self.effect_clocks[i].scene(environment)?;
        }
        self.navigation = Some(nav);
        self.terrain = Some(frame);
        Ok(())
    }

    /// Advancing forwards is the only path that delivers audio. A scrub or
    /// device rebind reconstructs pose and simulation without firing sounds.
    pub fn advance(&mut self, steps: u32) -> Result<()> {
        self.motion_cues.clear();
        self.motion_events.clear();
        self.sounds.clear();
        let end = self
            .frame
            .tick
            .saturating_add(steps)
            .min(self.plan.scene.duration);
        while self.frame.tick < end {
            self.step()?;
            self.sounds.extend(self.frame.sounds.iter().cloned());
            self.motion_events
                .extend(self.frame.motion_events.iter().cloned());
            self.motion_cues
                .extend(self.frame.motion_cues.iter().cloned());
        }
        self.draw()
    }
    pub fn seek(&mut self, tick: u32) -> Result<()> {
        self.motion_cues.clear();
        self.motion_events.clear();
        if tick > self.plan.scene.duration {
            return Err("Seek beyond the end of this stage".into());
        }
        if tick < self.frame.tick {
            self.restart()?;
        }
        self.sounds.clear();
        while self.frame.tick < tick {
            self.step()?;
        }
        self.draw()
    }
    fn step(&mut self) -> Result<()> {
        self.step_observed(|_, _| {})
    }
    fn step_observed(&mut self, mut visit: impl FnMut(usize, &vfx::Instance)) -> Result<()> {
        let at = self.frame.tick;
        let (before, blocked) = (self.frame.camera, self.frame.lighting_damage.len());
        if let Some(take) = &self.recording {
            self.frame = take.frames[at as usize + 1].clone();
        } else if let Some(sim) = &mut self.simulation {
            sim.step(&self.plan)?;
            self.frame = sim.frame.clone();
        } else {
            return Err("Select a live or recorded stage".into());
        }
        let mut changed = self.frame.destroyed != self.removed || before != self.frame.camera;
        if let Some(map) = &mut self.map {
            if let Some(sim) = self.simulation.as_ref().and_then(|v| v.map.as_ref()) {
                if changed || map.regions().ne(sim.regions()) {
                    if self.frame.destroyed != self.removed || map.regions().ne(sim.regions()) {
                        map.clone_from(sim);
                    }
                    changed = true;
                }
            } else {
                changed |= self.plan.page(map, &self.frame)?;
                self.plan
                    .apply_removals(map, self.frame.destroyed.difference(&self.removed))?;
            }
            self.removed.clone_from(&self.frame.destroyed);
            changed |= map
                .palette
                .values()
                .any(|m| m.platform.is_some_and(|p| p.travel != [0.; 2]));
        }
        if changed {
            self.rebuild_contacts()?;
        }
        if blocked != self.frame.lighting_damage.len() || before != self.frame.camera {
            self.refresh_bake()?;
        }
        for (i, p) in self.players.iter().enumerate() {
            let Some(age) = at.checked_sub(self.plan.scene.casts[i].start) else {
                continue;
            };
            let program = &self.plan.skills[i].program;
            let next = u64::from(age + 1) * u64::from(program.frequency) / u64::from(data::HZ);
            let engine = &mut self.effect_clocks[i];
            let history = &mut self.light_history[i];
            for (_, name, v) in self.frame.values.iter().filter(|(n, _, _)| *n == i) {
                engine.parameter(name, *v)?;
                p.parameter(name, *v)?;
            }
            for event in self.frame.triggers.iter().filter(|e| e.cast == i) {
                if !engine.feed(event.event) {
                    return Err(format!(
                        "Stage event overflow at tick {at} on {}",
                        self.plan.scene.casts[i].id
                    ));
                }
                history.record(engine.tick(), &event.event);
                p.send(event.event)?;
            }
            while engine.tick() < next {
                engine.step();
                visit(i, engine);
            }
            history.compact(next);
            if next.saturating_sub(p.simulated()) > 2048 {
                p.resume_lit(engine.checkpoint()?, history.clone())?;
            } else {
                p.seek(next)?;
            }
        }
        Ok(())
    }

    /// Replay the exact live or recorded interval through the same terrain,
    /// parameters and multi-rate effect clocks. No draws or audio per step.
    /// On return the committed pose is restored even if a visitor fails.
    pub fn inspect_range(&mut self, from: u32, to: u32, visitor: &mut impl Observer) -> Result<()> {
        if from > to || to > self.plan.scene.duration {
            return Err("Invalid stage inspection range".into());
        }
        let saved = self.frame.tick;
        let cues = std::mem::take(&mut self.motion_cues);
        let events = std::mem::take(&mut self.motion_events);
        let sounds = std::mem::take(&mut self.sounds);
        let inspected = (|| {
            self.seek(from)?;
            visitor.sample(&self.plan, &self.frame, &self.effect_clocks)?;
            while self.frame.tick < to {
                let tick = self.frame.tick + 1;
                self.step_observed(|i, clock| visitor.effect(tick, i, clock))?;
                visitor.sample(&self.plan, &self.frame, &self.effect_clocks)?;
            }
            Ok(())
        })();
        let restored = if inspected.is_err() {
            self.restart().and_then(|()| self.seek(saved))
        } else {
            self.seek(saved)
        };
        self.motion_cues = cues;
        self.motion_events = events;
        self.sounds = sounds;
        restored?;
        inspected
    }
    pub fn instances(&self) -> &[vfx::Instance] {
        &self.effect_clocks
    }
    pub fn particle_count(&self) -> u32 {
        self.effect_clocks.iter().map(|c| c.stats().alive).sum()
    }
    pub fn bind(&self, name: &str) -> Result<super::Binding> {
        view::Stage::register(name, self.stage.clone())
    }
}
