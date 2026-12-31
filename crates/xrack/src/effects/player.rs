use super::{
    Capture, Flipbook, GpuSystem, Painter, Pending, Projection, Surface, Upload, Vertex,
    device_limits, fx, w,
};
use crate::renderer::{self, SceneExtensionRender, SceneRenderExtension};
use std::{
    cell::RefCell,
    collections::{BTreeMap, VecDeque},
    rc::Rc,
    sync::Arc,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Backend {
    Hidden,
    Compute,
    Host,
    Flipbook,
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Preference {
    #[default]
    Automatic,
    Simulation,
    Flipbook,
}
#[derive(Clone)]
pub struct Picture {
    pub size: [u32; 2],
    pub rgba: Arc<[u8]>,
}
impl Picture {
    pub fn upload(&self, device: &w::Device, queue: &w::Queue) -> Result<w::TextureView, String> {
        use w::util::DeviceExt;
        let [width, height] = self.size;
        if width == 0
            || height == 0
            || width.max(height) > device.limits().max_texture_dimension_2d
            || u64::from(width) * u64::from(height) * 4 != self.rgba.len() as u64
        {
            return Err("Invalid RGBA8 picture or unsupported texture size".into());
        }
        Ok(device
            .create_texture_with_data(
                queue,
                &w::TextureDescriptor {
                    label: Some("Game sprite sheet"),
                    size: w::Extent3d {
                        width,
                        height,
                        depth_or_array_layers: 1,
                    },
                    mip_level_count: 1,
                    sample_count: 1,
                    dimension: w::TextureDimension::D2,
                    format: w::TextureFormat::Rgba8UnormSrgb,
                    usage: w::TextureUsages::TEXTURE_BINDING,
                    view_formats: &[],
                },
                w::util::TextureDataOrder::LayerMajor,
                &self.rgba,
            )
            .create_view(&Default::default()))
    }
}

#[derive(Clone, Default)]
pub struct Assets {
    pub sheets: BTreeMap<String, Picture>,
    pub meshes: BTreeMap<String, Vec<Vertex>>,
}
impl Assets {
    pub fn install(
        &self,
        painter: &mut Painter,
        device: &w::Device,
        queue: &w::Queue,
    ) -> Result<(), String> {
        for (k, v) in &self.sheets {
            painter.set_image(k.clone(), v.upload(device, queue)?)?;
        }
        for (k, v) in &self.meshes {
            painter.set_mesh(k.clone(), v)?;
        }
        Ok(())
    }
}

enum Simulation {
    Gpu(GpuSystem),
    Host(fx::Instance, Upload),
}
struct Resident {
    observer: super::probe::Observer,
    queue: w::Queue,
    device: w::Device,
    painter: Painter,
    sim: Simulation,
}
impl Resident {
    fn tick(&self) -> u64 {
        match &self.sim {
            Simulation::Gpu(g) => g.tick(),
            Simulation::Host(h, _) => h.tick(),
        }
    }
}
/// A single clock is shared across all passes. The input journal permits
/// backwards seeks and replay after losing the rendering device.
struct Environment {
    scene: fx::Scene,
    fields: Vec<(String, fx::VectorField)>,
}
type TrackedObjects = Option<Arc<[xrack_runtime::scene3d::SceneObject]>>;
struct Tracking {
    selection: fx::SceneSelection,
    viewport: Option<String>,
    base: Vec<fx::Collider>,
    previous: Option<(TrackedObjects, [f32; 4])>,
}
struct Playback {
    meter: super::meter::Meter,
    tracking: Option<Tracking>,
    source_key: u64,
    preference: Preference,
    choice: Option<fx::Allowance>,
    slots: BTreeMap<u64, u32>,
    hidden: bool,
    flipbook: Option<Flipbook>,
    baked_tick: Option<u64>,
    dormant: Option<u64>,
    checkpoint: Option<fx::Snapshot>,
    interactive: bool,
    inspect: bool,
    injections: BTreeMap<u64, Vec<fx::Injection>>,
    environment: BTreeMap<u64, Environment>,
    graph: fx::EffectGraph,
    assets: Assets,
    limits: fx::Limits,
    resident: Option<Resident>,
    target: u64,
    inputs: BTreeMap<u64, Vec<fx::Event>>,
    lighting: fx::LightTrack,
    disposable: bool,
    light_limit: usize,
    local_to_canvas: crate::game::art2d::Transform,
    uniforms: BTreeMap<(u64, String), fx::V4>,
    data_writes: BTreeMap<u64, Vec<fx::DataWrite>>,
    pending: VecDeque<Pending>,
    feedback: VecDeque<Capture>,
    queue_limit: usize,
    dropped: usize,
    center: Option<f32>,
    camera: Option<crate::game::art2d::Camera>,
    world: [f32; 4],
    softness: f32,
    replay_start: u64,
}

const MAX_REPLAY: u64 = 4096;
impl Playback {
    // Hidden and baked views progress on the global clock without owning
    // a pool. A live input, an inspector or a bus always requires real ticks.
    fn passive(&self, limits: fx::Limits) -> Option<Backend> {
        if self.mandatory() {
            return None;
        }
        let choice = self.choice.map(|a| a.representation);
        if choice == Some(fx::Representation::Hidden) {
            return Some(Backend::Hidden);
        }
        let sheet = match self.preference {
            Preference::Flipbook => true,
            Preference::Automatic => {
                self.flipbook.is_some()
                    && choice.is_none_or(|r| r == fx::Representation::Sheet)
                    && (choice.is_some() || !limits.compute || limits.quality == fx::Quality::Low)
            }
            Preference::Simulation => false,
        };
        sheet.then_some(Backend::Flipbook)
    }
    fn standby(&mut self) {
        self.dormant = Some(self.target);
        self.baked_tick = Some(self.target);
        self.replay_start = self.target;
        self.resident = None;
    }
    fn position(&self, tick: u64) -> u64 {
        [
            self.dormant,
            self.resident.as_ref().map(Resident::tick),
            self.checkpoint.as_ref().map(|s| s.tick),
        ]
        .into_iter()
        .flatten()
        .filter(|&t| t <= tick)
        .max()
        .unwrap_or(0)
    }
    fn mandatory(&self) -> bool {
        self.live()
            && (!self.disposable || self.inspect || self.queue_limit > 0 || self.tracking.is_some())
    }
    fn live(&self) -> bool {
        self.interactive
            || self.tracking.is_some()
            || self.inspect
            || self.queue_limit > 0
            || self.checkpoint.is_some()
            || !self.uniforms.is_empty()
            || !self.data_writes.is_empty()
            || !self.inputs.is_empty()
            || !self.environment.is_empty()
            || !self.injections.is_empty()
    }
    fn sample_scene(
        &mut self,
        name: Option<&str>,
        model: Option<&xrack_runtime::scene3d::SceneModel>,
    ) -> Result<(), String> {
        let Some(track) = &mut self.tracking else {
            return Ok(());
        };
        if track.viewport.as_deref().is_some_and(|v| Some(v) != name) {
            return Ok(());
        }
        let objects = model.map(|m| m.collision_geometry().objects().clone());
        if let Some((last, transform)) = &track.previous
            && self.world == *transform
            && match (last, &objects) {
                (Some(a), Some(b)) => Arc::ptr_eq(a, b),
                (None, None) => true,
                _ => false,
            }
        {
            return Ok(());
        }
        let [x, y, z, units] = self.world;
        let mut shapes = track.base.clone();
        if let Some(model) = &objects {
            shapes.extend(track.selection.capture(model, [x, y, z], units)?.shapes);
        }
        let scene = fx::Scene::new(shapes)?;
        let cursor = self
            .resident
            .as_ref()
            .map_or_else(
                || self.checkpoint.as_ref().map_or(0, |v| v.tick),
                Resident::tick,
            )
            .min(self.target);
        let fields = self
            .graph
            .fields
            .iter()
            .map(|(k, v)| (k.clone(), v.clone()))
            .collect();
        self.environment
            .insert(cursor, Environment { scene, fields });
        track.previous = Some((objects, self.world));
        Ok(())
    }
    fn allow_input(&self) -> Result<(), String> {
        if self.preference == Preference::Flipbook {
            return Err("Baked playback cannot accept simulation inputs".into());
        }
        Ok(())
    }
    fn draw(
        &mut self,
        device: &w::Device,
        queue: &w::Queue,
        encoder: &mut w::CommandEncoder,
        target: Surface<'_>,
        projection: Projection,
        placement: Option<super::draw::Placement<'_>>,
    ) -> Result<(), String> {
        let limits = device_limits(device, self.limits);
        let passive = self.passive(limits);
        if passive == Some(Backend::Hidden) {
            self.hidden = true;
            self.standby();
            if target.clear {
                drop(encoder.begin_render_pass(&w::RenderPassDescriptor {
                    label: Some("Hidden effect"),
                    color_attachments: &[Some(w::RenderPassColorAttachment {
                        view: target.target,
                        resolve_target: None,
                        depth_slice: None,
                        ops: w::Operations {
                            load: w::LoadOp::Clear(w::Color::TRANSPARENT),
                            store: w::StoreOp::Store,
                        },
                    })],
                    ..Default::default()
                }));
            }
            return Ok(());
        }
        self.hidden = false;
        let can_flatten = placement.is_none_or(|slot| {
            slot.stencil.is_none()
                && self.graph.emitters.iter().all(|l| l.canvas == slot.layer)
                && (self.graph.medium.is_none() || slot.layer.ordinary())
        });
        if can_flatten && passive == Some(Backend::Flipbook) {
            self.flipbook
                .as_mut()
                .ok_or("Install an effect flipbook before playback")?
                .draw(device, queue, encoder, target, projection, self.target)?;
            self.standby();
            return Ok(());
        }
        if self.preference == Preference::Flipbook {
            return Err("Baked effects do not produce live events".into());
        }
        if device.limits().max_storage_buffers_per_shader_stage < 3 {
            return Err("This device requires a baked flipbook for effects. Live feedback needs storage buffers.".into());
        }
        // Recreate purely decorative state from a short pre-roll. Preserve
        // absolute delays, event indices and animation phase on both backends.
        // Never publish historical events from the pre-roll to the game.
        let dormant = self.dormant.unwrap_or(0).min(self.target);
        let start = dormant.saturating_sub(u64::from(self.graph.frequency).min(120));
        if !self
            .resident
            .as_ref()
            .is_some_and(|r| r.device == *device && (start..=self.target).contains(&r.tick()))
        {
            let checkpoint = self.checkpoint.as_ref().filter(|c| c.tick <= self.target);
            let initial = checkpoint.map_or(start, |s| s.tick);
            if self.target - initial > MAX_REPLAY + 120 {
                return Err("A live replay needs a recent checkpoint after device loss".into());
            }
            let prior_slots = self.slots.range(..initial).next_back().map(|(_, v)| *v);
            self.pending.clear();
            self.feedback.clear();
            let mut painter = Painter::new(device);
            self.assets.install(&mut painter, device, queue)?;
            let p = self.graph.compile(limits)?;
            let sim = if limits.compute {
                let mut gpu = GpuSystem::new(device, p)?;
                if let Some(last) = checkpoint {
                    let mut e = device.create_command_encoder(&Default::default());
                    gpu.restore(&mut e, last)?;
                    queue.submit([e.finish()]);
                } else {
                    gpu.tick = initial;
                    if let Some(n) = prior_slots {
                        gpu.admit(n);
                    }
                }
                Simulation::Gpu(gpu)
            } else {
                let mut state = p.instance();
                if let Some(last) = checkpoint {
                    state.restore(last)?;
                } else {
                    if initial != 0 {
                        state.restart_at(initial as u32);
                    }
                    if let Some(n) = prior_slots {
                        state.admit(n);
                    }
                }
                let upload = Upload::new(device, &state)?;
                Simulation::Host(state, upload)
            };
            self.resident = Some(Resident {
                observer: Default::default(),
                queue: queue.clone(),
                device: device.clone(),
                sim,
                painter,
            });
            self.replay_start = self.replay_start.max(initial);
        }
        self.replay_start = self.replay_start.max(dormant);
        self.dormant = None;
        self.baked_tick = None;
        // Full inspection borrows a single feedback slot when the game
        // requests none. Never overwrite the host's subscription.
        let captures = self.queue_limit.max(usize::from(self.inspect));
        let state = self
            .resident
            .as_mut()
            .ok_or("Effect initialization failed")?;
        if state.tick() < self.target {
            // Publish independently of each viewport's drawing encoder.
            // An abandoned viewport cannot lose a tick for a second reader.
            match &mut state.sim {
                Simulation::Gpu(system) => {
                    let mut compute = device.create_command_encoder(&w::CommandEncoderDescriptor {
                        label: Some("Shared effect steps"),
                    });
                    let mut timer = self.meter.begin(
                        device,
                        &mut compute,
                        super::Interval::Simulation,
                        system.tick(),
                    );
                    while system.tick() < self.target {
                        let t = system.tick();
                        if let Some(&limit) = self.slots.get(&t) {
                            system.admit(limit);
                        }
                        if let Some(env) = self.environment.get(&t) {
                            system.set_scene(env.scene.clone(), &env.fields)?;
                        }
                        if let Some(updates) = self.data_writes.get(&t) {
                            for update in updates {
                                system.write_data(&mut compute, update)?;
                            }
                        }

                        if let Some(jets) = self.injections.get(&t) {
                            for &jet in jets {
                                system.inject(jet)?;
                            }
                        }
                        for ((_, key), value) in self
                            .uniforms
                            .range((t, String::new())..(t + 1, String::new()))
                        {
                            system.parameter(key, *value)?;
                        }
                        system
                            .step(&mut compute, self.inputs.get(&t).map_or(&[], Vec::as_slice))?;
                        if captures > 0 && t >= self.replay_start {
                            if self.pending.len() + self.feedback.len() < captures {
                                let snap = system.snapshot(&mut compute, self.inspect);
                                self.pending.push_back(snap.on_submit(&compute));
                            } else {
                                self.dropped += 1
                            }
                        }
                        if system.tick() % 32 == 0 && system.tick() < self.target {
                            self.meter.end(timer, queue, &mut compute, system.tick());
                            queue.submit([compute.finish()]);
                            compute = device.create_command_encoder(&Default::default());
                            timer = self.meter.begin(
                                device,
                                &mut compute,
                                super::Interval::Simulation,
                                system.tick(),
                            );
                        }
                    }
                    self.meter.end(timer, queue, &mut compute, system.tick());
                    queue.submit([compute.finish()]);
                }
                Simulation::Host(system, upload) => {
                    while system.tick() < self.target {
                        let t = system.tick();
                        if let Some(&limit) = self.slots.get(&t) {
                            system.admit(limit);
                        }
                        if let Some(env) = self.environment.get(&t) {
                            system.scene(env.scene.clone())?;
                            for (key, value) in &env.fields {
                                system.field(key, value.clone())?;
                            }
                        }
                        if let Some(updates) = self.data_writes.get(&t) {
                            for update in updates {
                                system.write_data(update)?;
                            }
                        }

                        if let Some(jets) = self.injections.get(&t) {
                            for &jet in jets {
                                system.inject(jet)?;
                            }
                        }
                        for ((_, key), value) in self
                            .uniforms
                            .range((t, String::new())..(t + 1, String::new()))
                        {
                            system.parameter(key, *value)?;
                        }
                        if let Some(inputs) = self.inputs.get(&t) {
                            for e in inputs {
                                if !system.feed(*e) {
                                    return Err("Host simulation rejected an effect input".into());
                                }
                            }
                        }
                        let stats = system.step();
                        if captures > 0 && t >= self.replay_start {
                            if self.feedback.len() < captures {
                                self.feedback.push_back(Capture {
                                    tick: fx::Tick {
                                        index: t,
                                        events: system.events().to_vec(),
                                        stats,
                                    },
                                    particles: if self.inspect {
                                        system.particles().to_vec()
                                    } else {
                                        vec![]
                                    },
                                    trails: if self.inspect {
                                        system.history().to_vec()
                                    } else {
                                        vec![]
                                    },
                                });
                            } else {
                                self.dropped += 1
                            }
                        }
                    }
                    *upload = Upload::new(device, system)?;
                }
            }
            self.replay_start = self.target;
        }
        let streams = match &state.sim {
            Simulation::Gpu(g) => g.streams(),
            Simulation::Host(h, b) => b.streams(h),
        };
        let timer = self
            .meter
            .begin(device, encoder, super::Interval::Draw, state.tick());
        state
            .painter
            .draw_placed(encoder, streams, target, projection, placement)?;
        self.meter.end(timer, queue, encoder, state.tick());
        Ok(())
    }
}

#[derive(Clone)]
pub struct Player(Rc<RefCell<Playback>>);
impl Player {
    /// Record timestamps only while a consumer is attached. Disabling
    /// collection also drops unread samples and their staging buffers.
    pub fn profile(&self, enabled: bool) {
        let mut player = self.0.borrow_mut();
        if player.meter.enabled != enabled {
            player.meter.enabled = enabled;
            player.meter.clear();
        }
    }

    /// Release retained device objects between independent preview renderers.
    /// Native handles can compare equal across different wgpu instances.
    /// The input journal and the simulation cursor remain authoritative.
    pub fn release_device(&self) {
        let mut p = self.0.borrow_mut();
        p.resident = None;
        p.pending.clear();
        p.replay_start = p.target;
        p.meter.clear();
    }
    pub fn device_profile(&self) -> Result<super::DeviceProfile, String> {
        let backend = self.backend();
        let mut player = self.0.try_borrow_mut().map_err(|_| "Busy effect player")?;
        let mut report = player.meter.report();
        report.backend = backend;
        report.requested = player.target;
        if let Some(state) = &player.resident {
            report.simulated = state.tick();
            report.bytes = match &state.sim {
                Simulation::Gpu(g) => g.resident_bytes(),
                Simulation::Host(_, b) => b.resident_bytes(),
            };
            state.painter.account(&mut report.bytes);
        }
        Ok(report)
    }
    pub(super) fn shares_clock(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }
    pub(super) fn program(&self) -> Result<std::sync::Arc<fx::Compiled>, String> {
        let p = self.0.try_borrow().map_err(|_| "Busy effect player")?;
        p.graph.compile(p.limits)
    }
    pub(super) fn requirements(&self) -> (bool, bool) {
        let p = self.0.borrow();
        (
            p.mandatory(),
            !p.live() && p.flipbook.is_some() && p.preference != Preference::Simulation,
        )
    }

    pub fn new(graph: fx::EffectGraph, assets: Assets, limits: fx::Limits) -> Result<Self, String> {
        let program = graph.compile(limits)?;
        let source_key = program.source_key;
        for output in graph.emitters.iter().flat_map(|l| &l.outputs) {
            if let fx::Output::Sprite {
                sheet: Some(input), ..
            } = output
            {
                let pic = assets
                    .sheets
                    .get(&input.image)
                    .ok_or_else(|| format!("Missing sprite sheet '{}'", input.image))?;
                input.check_size(pic.size)?;
            }
        }
        Ok(Self(Rc::new(RefCell::new(Playback {
            meter: Default::default(),
            source_key,
            tracking: None,
            graph,
            assets,
            limits,
            resident: None,
            flipbook: None,
            baked_tick: None,
            dormant: None,
            preference: Preference::Automatic,
            choice: None,
            slots: BTreeMap::new(),
            hidden: false,
            checkpoint: None,
            interactive: false,
            inspect: false,
            target: 0,
            inputs: BTreeMap::new(),
            lighting: fx::LightTrack::new(&program),
            disposable: false,
            light_limit: 128,
            local_to_canvas: Default::default(),
            injections: BTreeMap::new(),
            environment: BTreeMap::new(),
            uniforms: BTreeMap::new(),
            data_writes: BTreeMap::new(),
            pending: VecDeque::new(),
            feedback: VecDeque::new(),
            queue_limit: 0,
            dropped: 0,
            center: None,
            camera: None,
            world: [0., 0., 0., 1.],
            softness: 0.,
            replay_start: 0,
        }))))
    }
    pub fn backend(&self) -> Option<Backend> {
        let p = self.0.borrow();
        if p.hidden {
            return Some(Backend::Hidden);
        }
        if p.baked_tick.is_some() {
            return Some(Backend::Flipbook);
        }
        p.resident.as_ref().map(|r| match &r.sim {
            Simulation::Gpu(_) => Backend::Compute,
            Simulation::Host(..) => Backend::Host,
        })
    }
    /// Reallocate future births at a frame boundary. Existing state can drain
    /// through its normal collision, expiration and child-event paths.
    pub fn apply_budget(&self, choice: Option<fx::Allowance>) -> Result<(), String> {
        let mut p = self.0.borrow_mut();
        if let Some(c) = choice {
            if p.mandatory() && c.representation != fx::Representation::Live {
                return Err("Interactive effects need a live allowance".into());
            }
            if c.representation == fx::Representation::Sheet && p.flipbook.is_none() {
                return Err("No baked view was installed".into());
            }
        }
        if p.choice != choice {
            let tick = p.target;
            let n = choice
                .filter(|c| c.representation == fx::Representation::Live)
                .map_or(u32::MAX, |v| v.slots);
            p.slots.insert(tick, n);
            p.choice = choice;
        }
        Ok(())
    }
    pub fn install_flipbook(&self, book: Flipbook) -> Result<(), String> {
        let mut p = self.0.borrow_mut();
        book.for_graph(&p.graph, &p.assets)?;
        p.flipbook = Some(book);
        Ok(())
    }
    pub fn prefer(&self, mode: Preference) -> Result<(), String> {
        let mut p = self.0.borrow_mut();
        if mode == Preference::Flipbook && (p.flipbook.is_none() || p.live()) {
            return Err("A baked view requires a matching book and no live inputs".into());
        }
        p.preference = mode;
        Ok(())
    }
    pub fn resume(&self, state: fx::Snapshot) -> Result<(), String> {
        let mut p = self.0.borrow_mut();
        p.allow_input()?;
        let program = p.graph.compile(p.limits)?;
        program.instance().restore(&state)?;
        p.meter.clear();
        p.target = state.tick;
        p.lighting.clear();
        p.replay_start = state.tick;
        p.checkpoint = Some(state);
        p.pending.clear();
        p.feedback.clear();
        p.resident = None;
        p.baked_tick = None;
        p.dormant = None;
        p.slots.clear();
        p.choice = None;
        p.hidden = false;
        p.inputs.clear();
        p.injections.clear();
        p.environment.clear();
        if let Some(track) = &mut p.tracking {
            track.previous = None;
        }
        p.uniforms.clear();
        p.data_writes.clear();
        Ok(())
    }
    pub(super) fn resume_lit(
        &self,
        state: fx::Snapshot,
        history: fx::LightTrack,
    ) -> Result<(), String> {
        self.resume(state)?;
        self.0.borrow_mut().lighting = history;
        Ok(())
    }
    /// Explicit inspection enables full particle and trail readback.
    pub fn inspect(&self, enabled: bool) {
        self.0.borrow_mut().inspect = enabled;
    }
    pub fn target(&self) -> u64 {
        self.0.borrow().target
    }
    pub fn simulated(&self) -> u64 {
        let p = self.0.borrow();
        p.baked_tick
            .unwrap_or_else(|| p.resident.as_ref().map_or(0, Resident::tick))
    }
    /// A playhead is explicit. Use the same value for CustomRender.revision
    /// and SceneView3D.render-extension-revision so retained layers invalidate.
    pub fn seek(&self, tick: u64) -> Result<(), String> {
        let mut p = self.0.borrow_mut();
        let passive = p.passive(p.limits).is_some();
        if tick > u32::MAX as u64 || (!passive && tick - p.position(tick) > MAX_REPLAY) {
            return Err("Scrub in intervals of at most 4096 ticks".into());
        }
        if tick < p.target {
            if let Some(track) = &mut p.tracking {
                track.previous = None;
            }
            p.pending.clear();
            p.feedback.clear();
            p.meter.clear();
            p.inputs.retain(|&key, _| key < tick);
            p.lighting.rewind(tick);
            p.injections.retain(|&k, _| k < tick);
            p.slots.retain(|&k, _| k < tick);
            if !passive {
                p.choice = None;
            }
            p.dormant = p.dormant.filter(|&t| t <= tick);
            p.environment.retain(|&k, _| k < tick);
            p.uniforms.retain(|(key, _), _| *key < tick);
            p.data_writes.retain(|t, _| *t < tick);
            p.replay_start = tick;
            if p.checkpoint.as_ref().is_some_and(|s| s.tick > tick) {
                p.checkpoint = None;
            }
        }
        if passive {
            p.dormant = Some(tick);
        }
        p.target = tick;
        Ok(())
    }
    pub fn reset(&self) {
        let mut p = self.0.borrow_mut();
        p.meter.clear();
        p.target = 0;
        p.lighting.clear();
        p.baked_tick = None;
        p.dormant = None;
        p.checkpoint = None;
        p.interactive = false;
        p.choice = None;
        p.hidden = false;
        p.slots.clear();
        p.resident = None;
        p.inputs.clear();
        p.injections.clear();
        p.environment.clear();
        if let Some(track) = &mut p.tracking {
            track.previous = None;
        }
        p.uniforms.clear();
        p.pending.clear();
        p.data_writes.clear();
        p.feedback.clear();
        p.dropped = 0;
        p.replay_start = 0;
    }
    /// Retire old input journal entries for a forward-only game.
    pub fn compact(&self) {
        let mut p = self.0.borrow_mut();
        let tick = p.position(p.target);
        // Only retiring simulation inputs makes this player forward-only.
        // Observing or hiding a decorative source must remain reversible.
        p.interactive |= p.inputs.keys().any(|&t| t < tick)
            || p.uniforms.keys().any(|(t, _)| *t < tick)
            || p.data_writes.keys().any(|t| *t < tick)
            || p.environment.keys().any(|&t| t < tick)
            || p.injections.keys().any(|&t| t < tick);
        p.lighting.compact(tick);
        let last = p.slots.range(..tick).next_back().map(|(&k, _)| k);
        p.slots.retain(|&k, _| k >= tick || Some(k) == last);
        p.inputs.retain(|&k, _| k >= tick);
        p.injections.retain(|&k, _| k >= tick);
        if let Some((_, environment)) = p.environment.range(..tick).next_back() {
            let fields = environment.fields.iter().cloned().collect();
            let shapes = environment.scene.shapes.clone();
            p.graph.fields = fields;
            p.graph.colliders = shapes;
        }
        p.environment.retain(|&k, _| k >= tick);

        let keep = p.data_writes.split_off(&tick);
        for update in std::mem::replace(&mut p.data_writes, keep)
            .into_values()
            .flatten()
        {
            if let Some(fx::Table::Data(grid)) = p.graph.tables.get_mut(&update.name) {
                // Submitted ranges have already passed shape and type validation.
                for (value, source) in grid.values[update.first as usize..]
                    .iter_mut()
                    .zip(&update.values)
                {
                    *value = source.values();
                }
            }
        }
        let mut defaults = BTreeMap::new();
        p.uniforms.retain(|(k, name), v| {
            if *k >= tick {
                return true;
            }
            defaults.insert(name.clone(), *v);
            false
        });
        for (k, v) in defaults {
            p.graph.parameters.insert(k, v);
        }
    }
    /// Track an ArtLayer2D camera without resetting any world-space particles.
    pub fn camera(&self, camera: Option<crate::game::art2d::Camera>) -> Result<(), String> {
        if let Some(c) = camera {
            c.matrix()?;
        }
        self.0.borrow_mut().camera = camera;
        Ok(())
    }
    pub fn configure_canvas(&self, pixels_per_unit: Option<f32>) {
        self.0.borrow_mut().center = pixels_per_unit.filter(|v| v.is_finite() && *v > 0.);
    }
    pub fn configure_world(&self, origin: fx::V3, scale: f32, softness: f32) -> Result<(), String> {
        if !origin.into_iter().all(f32::is_finite)
            || !scale.is_finite()
            || scale <= 0.
            || !softness.is_finite()
            || softness < 0.
        {
            return Err("Invalid effect transform".into());
        }
        let mut p = self.0.borrow_mut();
        p.world = [origin[0], origin[1], origin[2], scale];
        p.softness = softness;
        Ok(())
    }

    /// Apply a typed patch at the player's next simulation boundary. This
    /// journal survives view changes, deferred draws and device migration.
    pub fn write_data(&self, write: fx::DataWrite) -> Result<(), String> {
        let mut p = self.0.borrow_mut();
        p.allow_input()?;
        let Some(fx::Table::Data(grid)) = p.graph.tables.get(&write.name) else {
            return Err("Unknown effect data interface".into());
        };
        write.validate(grid)?;
        let tick = p.target;
        p.data_writes.entry(tick).or_default().push(write);
        Ok(())
    }
    pub fn pull(
        &self,
        name: &str,
        provider: &mut (impl fx::DataInterface + ?Sized),
    ) -> Result<(), String> {
        let (tick, element, size, sampling) = {
            let p = self.0.borrow();
            let Some(fx::Table::Data(g)) = p.graph.tables.get(name) else {
                return Err("Unknown data interface".into());
            };
            (p.target, g.element, g.size, g.sampling)
        };
        let (first, values) = provider.read(fx::DataRequest {
            name,
            tick,
            element,
            size,
            sampling,
        })?;
        if self.target() != tick {
            return Err("Player advanced during data sampling".into());
        }
        self.write_data(fx::DataWrite {
            name: name.into(),
            first,
            values,
        })
    }
    pub fn parameter(&self, name: &str, value: fx::V4) -> Result<(), String> {
        let mut p = self.0.borrow_mut();
        p.allow_input()?;
        if let Some(kind) = p.graph.types.get(name) {
            kind.read(value)?;
        }
        if !p.graph.parameters.contains_key(name)
            || !value.iter().all(|v| v.is_finite() && v.abs() <= 1e7)
        {
            return Err("Invalid effect parameter".into());
        }
        let tick = p.target;
        p.uniforms.insert((tick, name.to_owned()), value);
        Ok(())
    }
    /// Select one world view to supply collidable poses. Manual entry points
    /// can call SceneSelection::capture followed by environment instead.
    pub fn follow_scene(
        &self,
        selection: Option<fx::SceneSelection>,
        viewport: Option<&str>,
    ) -> Result<(), String> {
        let mut p = self.0.borrow_mut();
        p.allow_input()?;
        if let Some(old) = p.tracking.take() {
            let scene = fx::Scene::new(old.base.clone())?;
            p.graph.colliders = old.base;
            let tick = p.target;
            let fields = p
                .graph
                .fields
                .iter()
                .map(|(k, v)| (k.clone(), v.clone()))
                .collect();
            p.environment.insert(tick, Environment { scene, fields });
        }
        if let Some(selection) = selection {
            let base = p.graph.colliders.clone();
            p.tracking = Some(Tracking {
                selection,
                viewport: viewport.map(String::from),
                base,
                previous: None,
            });
        }
        Ok(())
    }
    /// Change colliders or painted force fields on a tick boundary.
    pub fn environment(
        &self,
        scene: fx::Scene,
        fields: BTreeMap<String, fx::VectorField>,
    ) -> Result<(), String> {
        let mut p = self.0.borrow_mut();
        p.allow_input()?;
        if p.tracking.is_some() {
            return Err("Detach scene tracking before supplying a manual environment".into());
        }
        if !p.graph.fields.keys().eq(fields.keys()) {
            return Err("Vector field bindings changed".into());
        }
        for value in fields.values() {
            value.validate()?;
        }
        let scene = fx::Scene::new(scene.shapes)?;
        let tick = p.target;
        p.environment.insert(
            tick,
            Environment {
                scene,
                fields: fields.into_iter().collect(),
            },
        );
        Ok(())
    }
    pub fn inject(&self, injection: fx::Injection) -> Result<(), String> {
        injection.validate()?;
        let mut p = self.0.borrow_mut();
        p.allow_input()?;
        if p.graph.medium.is_none() {
            return Err("No volume in effect".into());
        }
        let tick = p.target;
        let items = p.injections.entry(tick).or_default();
        if items.len() >= 32 {
            return Err("Too many fluid injections on this tick".into());
        }
        items.push(injection);
        Ok(())
    }
    pub fn send(&self, event: fx::Event) -> Result<(), String> {
        let mut p = self.0.borrow_mut();
        p.allow_input()?;
        if !event.valid_input(&p.graph) {
            return Err("Invalid game event".into());
        }
        let max = p.graph.event_capacity.min(p.limits.events) as usize;
        let tick = p.target;
        let events = p.inputs.entry(tick).or_default();
        if events.len() >= max {
            return Err("Effect inbox is full".into());
        }
        events.push(event);
        p.lighting.record(tick, &event);
        Ok(())
    }
    pub fn feedback(&self, queue: usize) {
        self.0.borrow_mut().queue_limit = queue.min(32);
    }
    /// Request one slot or just the counters from the last rendered pool.
    /// Read repeatedly until the sample reaches the desired cursor. This
    /// never waits for the device, advances time, or consumes the ECS queue.
    pub fn sample_slot(&self, slot: Option<u32>) -> Result<Option<super::SlotSample>, String> {
        let mut state = self.0.borrow_mut();
        let Some(resident) = &mut state.resident else {
            return Ok(None);
        };
        match &resident.sim {
            Simulation::Gpu(gpu) => resident.observer.read(gpu, &resident.queue, slot),
            Simulation::Host(host, _) => {
                let particle = slot
                    .map(|i| {
                        host.particles()
                            .get(i as usize)
                            .copied()
                            .ok_or("Particle slot outside the host pool")
                    })
                    .transpose()?;
                Ok(Some(super::SlotSample {
                    backend: Backend::Host,
                    tick: host.tick(),
                    slot,
                    stats: host.stats(),
                    particle,
                }))
            }
        }
    }
    pub fn dropped_captures(&self) -> usize {
        self.0.borrow().dropped
    }
    pub fn poll(&self) -> Result<Vec<Capture>, String> {
        let mut state = self.0.borrow_mut();
        while let Some(item) = state.pending.front_mut() {
            let Some(data) = item.poll()? else { break };
            state.pending.pop_front();
            state.feedback.push_back(data);
        }
        Ok(state.feedback.drain(..).collect())
    }
    pub fn bind_bus(
        &self,
        bus: &mut fx::Bus,
        source: fx::Source,
        queue: usize,
    ) -> Result<(), String> {
        let mut state = self.0.borrow_mut();
        state.allow_input()?;
        let program = state.graph.compile(state.limits)?;
        state.source_key = program.source_key;
        state.queue_limit = queue.clamp(1, 32);
        bus.bind_gpu(source, program);
        Ok(())
    }
    pub fn exchange(&self, bus: &mut fx::Bus, source: fx::Source) -> Result<usize, String> {
        if bus
            .program(source)
            .is_none_or(|p| p.source_key != self.0.borrow().source_key)
        {
            return Err("The effect bus belongs to a different graph".into());
        }
        let mut sent = 0;
        for c in self.poll()? {
            sent += c.tick.events.len();
            c.publish(bus, source);
        }
        bus.flush_gpu(source, |event| self.send(event))?;
        Ok(sent)
    }
    /// Supply receiver lighting without forcing GPU readback. Scene hosts
    /// can project these records to their regular SceneView3D light model.
    pub fn light_limit(&self, budget: usize) {
        self.0.borrow_mut().light_limit = budget.min(128);
    }
    pub(super) fn region(&self, critical: bool, budget: u16) {
        let mut p = self.0.borrow_mut();
        p.disposable = !critical;
        p.light_limit = budget as usize;
    }
    pub fn scene_lights(&self, limit: usize) -> Result<Vec<fx::SceneLamp>, String> {
        let p = self.0.try_borrow().map_err(|_| "Reentrant light query")?;
        if p.passive(p.limits) == Some(Backend::Hidden) {
            return Ok(Vec::new());
        }
        let [x, y, z, scale] = p.world;
        p.lighting
            .sample(p.target, limit.min(p.light_limit))
            .into_iter()
            .map(|l| l.transformed([x, y, z], scale))
            .collect()
    }
    pub fn place(&self, placement: crate::game::art2d::Transform) -> Result<(), String> {
        if !placement.valid() || placement.inverse().is_none() {
            return Err("Invalid particle placement".into());
        }
        self.0.borrow_mut().local_to_canvas = placement;
        Ok(())
    }
    pub fn planar_lights(&self, limit: usize) -> Result<Vec<crate::game::art2d::Lamp>, String> {
        let p = self.0.try_borrow().map_err(|_| "Reentrant light query")?;
        if p.passive(p.limits) == Some(Backend::Hidden) {
            return Ok(Vec::new());
        }
        Ok(p.lighting
            .sample(p.target, limit.min(p.light_limit))
            .into_iter()
            .map(|s| {
                let mut l = s.planar();
                let m = p.local_to_canvas;
                l.position = m.map(l.position);
                let factor = (m.x[0] * m.y[1] - m.x[1] * m.y[0]).abs().sqrt();
                l.radius *= factor;
                l.softness *= factor;
                l.elevation *= factor;
                l
            })
            .collect())
    }
    pub(super) fn groups(&self) -> Result<Vec<fx::CanvasSlot>, String> {
        let p = self
            .0
            .try_borrow()
            .map_err(|_| "Reentrant effect ordering")?;
        let mut slots = p
            .graph
            .emitters
            .iter()
            .map(|l| l.canvas)
            .collect::<Vec<_>>();
        if p.graph.medium.is_some() || slots.is_empty() {
            slots.push(fx::CanvasSlot::default());
        }
        slots.sort();
        slots.dedup();
        Ok(slots)
    }
    pub(super) fn planar(
        &self,
        device: &w::Device,
        queue: &w::Queue,
        encoder: &mut w::CommandEncoder,
        surface: Surface<'_>,
        projection: Projection,
        placement: super::draw::Placement<'_>,
    ) -> Result<(), String> {
        let mut p = self
            .0
            .try_borrow_mut()
            .map_err(|_| "Reentrant planar effect")?;
        let m = p.local_to_canvas;
        let mut projection = projection;
        for row in &mut projection.clip {
            let old = *row;
            let d = |v: [f32; 2]| old[0] * v[0] + old[1] * v[1];
            *row = [d(m.x), d(m.y), old[2], old[3] + d(m.offset)];
        }
        p.draw(device, queue, encoder, surface, projection, Some(placement))
    }
    pub fn register(&self, name: &str) -> Result<Binding, String> {
        let canvas = self.clone();
        let paint = super::display::register(name, move |ctx, q| {
            let mut p = canvas
                .0
                .try_borrow_mut()
                .map_err(|_| "Reentrant particle painting")?;
            let [w, h] = ctx.size.map(|x| x as f32);
            let projection = if let Some(camera) = p.camera {
                let [w, h] = camera.view;
                let t = camera.matrix()?;
                let mut view = Projection::canvas(w, h);
                view.clip[0] = [
                    2. * t.x[0] / w,
                    2. * t.y[0] / w,
                    0.,
                    2. * t.offset[0] / w - 1.,
                ];
                view.clip[1] = [
                    -2. * t.x[1] / h,
                    -2. * t.y[1] / h,
                    0.,
                    1. - 2. * t.offset[1] / h,
                ];
                view
            } else {
                match p.center {
                    Some(scale) => {
                        Projection::centered(p.graph.space, w, h, scale * ctx.paint.scale)
                    }
                    None => {
                        let mut v = Projection::canvas(w, h);
                        v.scale = ctx.paint.scale;
                        v
                    }
                }
            };
            p.draw(
                ctx.device,
                q,
                ctx.encoder,
                Surface {
                    target: ctx.target,
                    format: ctx.format,
                    size: ctx.size,
                    depth: None,
                    scissor: None,
                    clear: true,
                },
                projection,
                None,
            )
        })?;
        let scene = renderer::register_scene_extension(name, self.clone())?;
        Ok(Binding {
            _paint: paint,
            scene,
        })
    }
}
#[must_use]
pub struct Binding {
    pub(super) _paint: super::display::Registration,
    pub scene: renderer::SceneExtensionRegistration,
}
impl Binding {
    /// Release the intermediate HDR canvas when leaving a renderer.
    pub fn release_canvas(&self) {
        self._paint.reset();
    }
}
impl SceneRenderExtension for Player {
    fn needs_depth(&self) -> bool {
        true
    }
    fn prepare(&self, ctx: renderer::SceneExtensionPrepare<'_>) -> Result<(), String> {
        if ctx.frame.capture_name.is_none() {
            self.0
                .try_borrow_mut()
                .map_err(|_| "Reentrant scene tracking")?
                .sample_scene(ctx.frame.viewport_id, ctx.frame.model)?;
        }
        Ok(())
    }
    fn render(&self, ctx: SceneExtensionRender<'_>) -> Result<(), String> {
        let mut state = self
            .0
            .try_borrow_mut()
            .map_err(|_| "Reentrant particle rendering")?;
        let mut projection = Projection::world(ctx.frame.camera);
        let [x, y, z, scale] = state.world;
        projection.origin = [x, y, z];
        projection.scale = scale;
        projection.softness = state.softness;
        state.draw(
            ctx.device,
            ctx.queue,
            ctx.encoder,
            Surface {
                target: ctx.color,
                format: ctx.color_format,
                size: ctx.frame.size,
                depth: ctx.depth,
                scissor: Some(ctx.frame.scissor),
                clear: false,
            },
            projection,
            None,
        )
    }
}
