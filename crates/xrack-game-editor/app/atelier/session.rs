use super::*;
use effect::Emitter;
use skin::SkinDesk;
use tiles::Terrain;

pub(super) fn stage(
    art: view::Artwork,
) -> Result<(Rc<RefCell<view::Stage>>, String, effects::Binding)> {
    let mut stage = view::Stage::new(art, art::Camera::new([800., 308.]));
    stage.plane = view::Plane {
        origin: [-5., 1.925, 0.],
        x: [1. / 80., 0., 0.],
        y: [0., -1. / 80., 0.],
        ..Default::default()
    };
    let name = registration("stage");
    let rc = Rc::new(RefCell::new(stage));
    let binding = view::Stage::register(&name, rc.clone())?;
    Ok((rc, name, binding))
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Mode {
    Effect,
    Skin,
    Map,
    Water,
    Stage,
}
impl Mode {
    pub(super) fn source(path: &Path) -> Result<Self> {
        let ext = path
            .extension()
            .and_then(|v| v.to_str())
            .unwrap_or("")
            .to_ascii_lowercase();
        match ext.as_str() {
            "xrstage" | "xrskill" | "xratlas" => Ok(Self::Stage),
            "xrwater" => Ok(Self::Water),
            "xrvfx" | "xreffect" => Ok(Self::Effect),
            "png" | "psd" | "psb" | "aseprite" | "ase" | "xrsprite" => Ok(Self::Skin),
            "tmj" | "tmx" | "json" | "xrworld" => Ok(Self::Map),
            _ => Err("Choose a graph, sprite project, layered image or map".into()),
        }
    }
}
pub(super) struct Session {
    pub(super) work: workshop::Work,
    pub production: production::Desk,
    locale: Option<String>,
    pub effect: Emitter,
    pub skin: SkinDesk,
    pub map: Terrain,
    pub water: wet::Wet,
    pub mode: Mode,
    pub tick: u64,
    pub world: bool,
    pub inspect: bool,
    pub looping: bool,
    accumulator: f64,
    revision: i64,
    probe_elapsed: f64,
    frames: u32,
    stride: u32,
    history: Vec<f32>,
    status: Metric,
}
impl Session {
    pub fn new(options: &Options) -> Result<Self> {
        if options.tick > 1_000_000 {
            return Err("Start tick is outside the preview range".into());
        }
        let file = options.source.as_deref();
        let mode = if let Some(file) = file {
            Mode::source(file)?
        } else {
            match options.sample {
                Sample::Tank | Sample::Reservoir | Sample::Tide => Mode::Water,
                Sample::Map => Mode::Map,
                Sample::Stage => Mode::Stage,
                Sample::Skin => Mode::Skin,
                _ => Mode::Effect,
            }
        };
        if options.replay.is_some()
            && options.edits.iter().any(|v| {
                !inspection(v)
                    || v == "work-do=stream"
                    || (mode != Mode::Stage && v.starts_with("stage-"))
            })
        {
            return Err("Choose live playback before editing. Select a context, an item or an inspection tool to review this recording.".into());
        }
        let limits = if let Some(p) = options.profile {
            p.limits()
        } else if let Some(file) = options.replay.as_ref().filter(|_| mode == Mode::Effect) {
            fx::Archive::header(&atelier::read(file, 16 << 20)?)?.profile
        } else {
            fx::Limits::desktop()
        };
        let mut effect = Emitter::load(
            options.sample,
            file.filter(|_| mode == Mode::Effect),
            if mode == Mode::Effect {
                options.tick
            } else {
                0
            },
            limits,
        )?;
        let water = wet::Wet::new(
            file.filter(|_| mode == Mode::Water),
            options.sample,
            if mode == Mode::Water { options.tick } else { 0 },
        )?;
        let skin = SkinDesk::load(file.filter(|_| mode == Mode::Skin))?;
        let map = Terrain::load(file.filter(|_| mode == Mode::Map), options.root.as_deref())?;
        let mut production = production::Desk::open_in(
            file.filter(|_| mode == Mode::Stage),
            options.profile,
            if mode == Mode::Stage { options.tick } else { 0 },
            options.root.as_deref(),
        )?;
        if mode == Mode::Stage {
            let mut contexts = options
                .edits
                .iter()
                .filter_map(|v| v.strip_prefix("stage-context="));
            if let Some(key) = contexts.next() {
                if contexts.next().is_some() {
                    return Err("Choose only one skill preview".into());
                }
                production.choose_by_name(key)?;
            }
        }
        if mode == Mode::Stage
            && let Some(record) = &options.replay
        {
            production.replay(record)?;
        }
        if let Some(file) = &options.replay
            && mode != Mode::Stage
        {
            if mode != Mode::Effect {
                return Err("Recordings require an effect graph".into());
            }
            effect.timeline.load(file, options.tick)?;
            effect
                .player
                .resume(effect.timeline.state().checkpoint()?)?;
        }
        let mut tick = if mode == Mode::Stage {
            production.tick()
        } else if mode == Mode::Water {
            options.tick.min(water.duration())
        } else {
            options.tick
        };
        if let Some(file) = &options.sheet {
            if mode != Mode::Effect {
                return Err("A sheet needs a matching effect graph".into());
            }
            let base = effect.sheet(file)?;
            tick = options.tick.saturating_sub(base);
            if let Some(clip) = &effect.baked {
                tick %= clip.count * clip.stride;
            }
            effect.player.seek(base + tick)?;
        }
        Ok(Self {
            locale: options.locale.clone(),
            work: workshop::Work::new(options),
            effect,
            skin,
            map,
            mode,
            tick,
            water,
            production,
            world: mode != Mode::Stage
                && (options.world
                    || matches!(
                        options.sample,
                        Sample::Fracture | Sample::Cascade | Sample::Reservoir | Sample::Tide
                    )),
            inspect: false,
            looping: true,
            accumulator: 0.,
            revision: 0,
            probe_elapsed: 0.,
            frames: options.frames,
            stride: options.stride,
            history: vec![],
            status: Metric::default(),
        })
    }
    pub fn language(&self, ui: &mut AtelierDesk) -> Result<()> {
        if let Some(tag) = &self.locale {
            let context = xrack_runtime::LocaleContext::default();
            context.set_locale(tag)?;
            xrack_runtime::ComponentExt::set_locale_context(ui, context);
        }
        Ok(())
    }
    pub(super) fn frequency(&self) -> u32 {
        if self.mode == Mode::Effect {
            self.effect.program.frequency
        } else {
            60
        }
    }
    pub(super) fn duration(&self) -> u64 {
        if self.mode == Mode::Stage {
            return self.production.duration();
        }
        if self.mode == Mode::Water {
            return self.water.duration();
        }
        if self.mode == Mode::Skin && self.skin.posing() {
            return self.skin.period();
        }
        if self.mode == Mode::Effect
            && let Some(clip) = &self.effect.baked
        {
            return clip.count * clip.stride;
        }
        u64::from(self.frequency()) * 6
    }
    fn dirty(&self) -> bool {
        self.effect.doc.dirty()
            || self.skin.dirty()
            || self.map.dirty()
            || self.water.dirty()
            || self.production.dirty()
    }
    fn document(&self) -> String {
        match self.mode {
            Mode::Effect => self.effect.name(),
            Mode::Skin => self.skin.name(),
            Mode::Map => self.map.name(),
            Mode::Water => self.water.name(),
            Mode::Stage => self.production.name(),
        }
    }
    fn activate(&mut self, mode: Mode) {
        self.mode = mode;
        self.tick = if mode == Mode::Stage {
            self.world = false;
            self.production.tick()
        } else if mode == Mode::Effect {
            self.effect.timeline.cursor()
        } else {
            0
        };
        self.accumulator = 0.;
        self.history.clear();
        self.inspect = false;
        self.status = Metric::default();
    }
    pub fn open(&mut self, file: &Path) -> Result<()> {
        let mode = Mode::source(file)?;
        match mode {
            Mode::Stage => {
                if self.production.dirty() {
                    return Err("Save the current stage first".into());
                }
                self.production =
                    production::Desk::open_in(Some(file), None, 0, self.work.scope(file))?;
            }
            Mode::Effect => {
                if self.effect.doc.dirty() {
                    return Err("Save the edited graph before replacing it".into());
                }
                self.effect = Emitter::load(
                    Sample::Aurora,
                    Some(file),
                    60,
                    self.effect.program.capacities,
                )?;
            }
            Mode::Skin => {
                if self.skin.dirty() {
                    return Err("Save the edited sprite before replacing it".into());
                }
                self.skin = SkinDesk::load(Some(file))?;
            }
            Mode::Water => {
                if self.water.dirty() {
                    return Err("Save the edited water scene first".into());
                }
                self.water = wet::Wet::new(Some(file), Sample::Tank, 0)?;
            }
            Mode::Map => {
                if self.map.dirty() {
                    return Err("Save the edited map before replacing it".into());
                }
                self.map = Terrain::load(Some(file), self.work.scope(file))?;
            }
        }
        self.work.document(file);
        self.activate(mode);
        Ok(())
    }
    pub fn save(&mut self, file: &Path) -> Result<()> {
        match self.mode {
            Mode::Effect => self.effect.save(file)?,
            Mode::Skin => self.skin.save(file)?,
            Mode::Map => self.map.save(file)?,
            Mode::Water => self.water.save(file, true)?,
            Mode::Stage => self.production.save(file, true)?,
        }
        self.work.document(file);
        self.status = metric("save", file.display(), "", "");
        Ok(())
    }
    pub fn export(&mut self, file: &Path, frames: u32, stride: u32) -> Result<()> {
        match self.mode {
            Mode::Effect => self.effect.export(file, frames, stride)?,
            Mode::Skin => self.skin.export(file)?,
            Mode::Map => self.map.export(file)?,
            Mode::Water => self.water.save(file, false)?,
            Mode::Stage => self.production.save(file, false)?,
        }
        self.status = metric("export", file.display(), "", "");
        Ok(())
    }
    pub fn cache(&mut self, file: &Path) -> Result<()> {
        if self.mode == Mode::Stage {
            return self.production.cache(file);
        }
        required(file, "xrsim")?;
        if self.mode != Mode::Effect {
            return Err("Select an effect to bake a simulation cache".into());
        }
        self.effect
            .timeline
            .export(file, self.duration().max(self.tick), 30)?;
        self.status = metric("cache", file.display(), "", "");
        Ok(())
    }
    pub(super) fn live(&mut self) -> Result<()> {
        if self.mode == Mode::Effect
            && let Some(clip) = &self.effect.baked
        {
            self.tick += clip.start;
            self.effect.live(self.tick)?;
            self.history.clear();
        }
        Ok(())
    }
    pub(super) fn seek(&mut self, tick: u64) -> Result<()> {
        match self.mode {
            Mode::Effect if self.effect.baked.is_some() => self
                .effect
                .player
                .seek(tick + self.effect.baked.as_ref().map_or(0, |b| b.start))?,
            Mode::Effect => self.effect.seek(tick)?,
            Mode::Skin => {}
            Mode::Map => self.map.rewind(tick)?,
            Mode::Water => self.water.seek(tick)?,
            Mode::Stage => self.production.seek(tick)?,
        }
        self.tick = if self.mode == Mode::Stage {
            self.production.tick()
        } else {
            tick
        };
        self.accumulator = 0.;
        self.history.clear();
        Ok(())
    }
    // Stage, rig and map inspection reads the committed CPU sample directly.
    pub(super) fn needs_probe(&self) -> bool {
        !self.work.active()
            && self.mode == Mode::Effect
            && self.inspect
            && self.effect.baked.is_none()
    }
    fn advance(&mut self, ui: &mut AtelierDesk, dt: f64) -> Result<()> {
        if self.work.active() {
            return self.pulse_work(ui, dt);
        }

        if !dt.is_finite() || dt <= 0. {
            return Ok(());
        }
        if self.mode == Mode::Stage {
            match self.production.poll(dt) {
                Ok(true) => {
                    ui.set_failure(String::new());
                    self.tick = self.production.tick();
                    self.publish(ui, true)?;
                }
                Ok(false) => {}
                Err(error) => ui.set_failure(error),
            }
        }
        if !ui.get_playing() {
            if self.needs_probe() && ui.get_probe_pending() {
                self.effect.probe(ui)?;
                self.probe_elapsed += dt;
                if self.probe_elapsed >= 2. {
                    ui.set_probe_pending(false);
                }
            }
            return Ok(());
        }
        self.accumulator += dt.min(0.25) * f64::from(self.frequency());
        let n = (self.accumulator.floor() as u32).min(16);
        if n == 0 {
            return Ok(());
        }
        self.accumulator -= f64::from(n);
        let count = u64::from(n).min(self.duration().saturating_sub(self.tick)) as u32;
        match self.mode {
            Mode::Effect if self.effect.baked.is_some() => {
                self.tick += u64::from(count);
                self.effect
                    .player
                    .seek(self.tick + self.effect.baked.as_ref().map_or(0, |b| b.start))?;
            }
            Mode::Effect => {
                if self.effect.play(count)? {
                    self.status = metric("breakpoint", self.effect.timeline.cursor(), "", "");
                    ui.set_status(self.status.clone());
                    ui.set_playing(false);
                }
                self.tick = self.effect.timeline.cursor();
            }
            Mode::Stage => {
                self.production.player.advance(count)?;
                self.tick = self.production.tick();
                self.production.audio(ui)?;
            }
            Mode::Skin | Mode::Water => self.tick += u64::from(count),
            Mode::Map => {
                self.map.advance(count)?;
                self.tick += u64::from(count);
            }
        }
        if self.tick >= self.duration() && ui.get_playing() {
            if self.looping {
                self.seek(0)?;
            } else {
                ui.set_playing(false);
            }
        }
        self.publish(ui, false)
    }
    fn pose(&mut self, ui: &mut AtelierDesk) -> Result<f32> {
        self.probe_elapsed = 0.;
        ui.set_probe_pending(false);
        let lamps = if self.mode == Mode::Effect && self.world && self.effect.baked.is_none() {
            self.effect
                .timeline
                .lights(32)
                .into_iter()
                .map(rupture::lamp)
                .collect()
        } else {
            Vec::new()
        };
        ui.set_lamps(lamps);
        match self.mode {
            Mode::Effect => {
                if let Some(clip) = &self.effect.baked {
                    let frame = (self.tick / clip.stride) % clip.count;
                    ui.set_scenery(Default::default());
                    ui.set_legend(note("sheet"));
                    ui.set_rate_info(metric("atlas", clip.count, clip.pages, ""));
                    ui.set_usage(metric("frame", frame + 1, clip.count, ""));
                    ui.set_made(metric("tick", clip.start + frame * clip.stride, "", ""));
                    return Ok((frame + 1) as f32 / clip.count as f32);
                }
                self.effect.telemetry(ui);
                if self.world
                    && let Some(rupture) = &self.effect.rupture
                {
                    ui.set_scenery(rupture.scene(self.tick));
                    ui.set_legend(note("fracture"));
                } else if self.world
                    && self.effect.program.space == fx::Space::World
                    && self
                        .effect
                        .doc
                        .asset()
                        .emitters
                        .iter()
                        .any(|e| e.illumination.is_some())
                {
                    ui.set_scenery(rupture::receiver());
                } else if self.world {
                    ui.set_scenery(Default::default());
                }
                if self.inspect {
                    self.effect.probe(ui)?;
                }
                let stats = self.effect.timeline.state().stats();
                Ok(stats.alive as f32 / self.effect.program.count.max(1) as f32)
            }
            Mode::Skin => self.skin.pose(self.tick, ui),
            Mode::Water => self.water.pose(self.tick, self.world, ui),
            Mode::Stage => Ok(self.production.pose(ui)),
            Mode::Map => {
                self.map.pose(self.tick, ui)?;
                Ok((self.map.fragments.len() as f32 * 0.1).min(1.))
            }
        }
    }
    pub fn publish(&mut self, ui: &mut AtelierDesk, all: bool) -> Result<()> {
        if self.mode == Mode::Stage {
            self.tick = self.production.tick();
        }
        if self.mode == Mode::Skin {
            if !self.work.active() && self.skin.posing() && self.tick > self.skin.period() {
                self.tick %= self.skin.period();
            }
            self.skin.cursor = self.tick;
        }
        if all {
            if self.mode == Mode::Effect {
                self.effect.synchronize()?;
            }
            ui.set_mode(self.mode as i64);
            ui.set_baked(self.mode == Mode::Effect && self.effect.baked.is_some());
            ui.set_document(self.document());
            ui.set_inspecting(self.inspect);
            ui.set_dirty(self.dirty());
            ui.set_world(self.world);
            if self.mode != Mode::Effect || self.effect.rupture.is_none() {
                ui.set_scenery(Default::default());
            }
            let direct = if self.mode == Mode::Skin {
                &self.skin.stage
            } else {
                &self.map.stage
            };
            let art = &direct.borrow().art;
            ui.set_gi(art.indirect.is_some() && art.baked.is_none());
            ui.set_light_baked(art.baked.is_some());
            ui.set_closed_loop(self.looping);
            ui.set_paused_at_event(false);
            ui.set_frequency(self.frequency().into());
            ui.set_duration(self.duration().max(self.tick) as i64);
            ui.set_status(self.status.clone());
            ui.set_view_name(match self.mode {
                Mode::Effect => String::new(),
                Mode::Skin => self.skin.binding.clone(),
                Mode::Map => self.map.binding.clone(),
                Mode::Water => self.water.binding.clone(),
                Mode::Stage => self.production.binding.clone(),
            });
            ui.set_overlay_name(match self.mode {
                Mode::Effect => self.effect.binding.clone(),
                Mode::Skin => String::new(),
                Mode::Map => self.map.glow.clone(),
                Mode::Water | Mode::Stage => String::new(),
            });
            match self.mode {
                Mode::Effect => {
                    ui.set_guide(false);
                    ui.set_mesh_path(panel::grid());
                    ui.set_dots(vec![]);
                    ui.set_flow_mode(self.effect.pencil.is_some());
                    self.effect.field_display(ui);
                    ui.set_heading(self.effect.name());
                    ui.set_event_input(self.effect.input.name.clone());
                    self.effect.panels(ui, self.inspect)?;
                }
                Mode::Skin => (),
                Mode::Map => self.map.panels(ui, self.inspect),
                Mode::Water => self.water.panels(ui),
                Mode::Stage => self.production.publish(ui, self.inspect),
            }
        }
        let meter = self.pose(ui)?;
        if self.mode == Mode::Skin {
            if all {
                self.skin.panels(ui, self.inspect);
            } else {
                self.skin.update_graph(ui);
            }
        }
        self.history.push(meter);
        if self.history.len() > 96 {
            self.history.remove(0);
        }
        ui.set_ramp(panel::curve(&self.history));
        self.revision = self.revision.wrapping_add(1);
        ui.set_ticks(self.tick as i64);
        if all {
            self.publish_work(ui)?;
        }
        ui.set_update_id(self.revision);
        Ok(())
    }
    pub fn summary(&self) -> serde_json::Value {
        use serde_json::json;
        let detail = match self.mode {
            Mode::Effect => {
                let report = self.effect.timeline.report();
                json!({"emitters":self.effect.program.emitters.len(),"slots":self.effect.program.count,
                    "alive":report.stats.alive,"events":report.stats.events,"layers":report.layer_counts,
                    "unread":self.effect.program.unread_fields(&self.effect.input.name),
                    "volume":self.effect.program.flow.as_ref().map(|m|m.medium.grid.size)})
            }
            Mode::Skin => {
                json!({"layers":self.skin.layers(),"selected":self.skin.active,"warnings":self.skin.warnings()})
            }
            Mode::Water => self.water.details(),
            Mode::Stage => self.production.summary(),
            Mode::Map => {
                json!({"layers":self.map.source.index.layers.len(),"tiles":self.map.source.map.palette.len(),
                "regions":self.map.source.map.regions().count(),"warnings":self.map.source.warnings})
            }
        };
        let mut summary = json!({"document":self.document(),"tick":self.tick,"frequency":self.frequency(),"content":detail});
        if self.work.active() {
            summary["workshop"] = self.work_summary(false);
        }
        summary
    }
    pub(super) fn step_history(&mut self, undo: bool) -> Result<()> {
        match self.mode {
            Mode::Effect => {
                if undo {
                    self.effect.doc.undo()?;
                } else {
                    self.effect.doc.redo()?;
                }
                self.effect.pin = 0;
                self.effect.pencil = None;
            }
            Mode::Skin => self.skin.history(undo)?,
            Mode::Map => self.map.history(undo)?,
            Mode::Water => self.water.history(undo, self.tick)?,
            Mode::Stage => self.production.history(undo)?,
        }
        Ok(())
    }
    fn next_sample(&mut self) -> Result<()> {
        match self.mode {
            Mode::Effect => {
                if self.effect.doc.dirty() {
                    return Err("Save your current effect before switching examples".into());
                }
                let sample = match self.effect.sample {
                    Sample::Aurora => Sample::Comet,
                    Sample::Comet => Sample::Fire,
                    Sample::Fire => Sample::Fracture,
                    Sample::Fracture => Sample::Cascade,
                    _ => Sample::Aurora,
                };
                self.effect = Emitter::load(
                    sample,
                    None,
                    if sample == Sample::Comet { 90 } else { 67 },
                    self.effect.program.capacities,
                )?;
                self.world = matches!(sample, Sample::Fracture | Sample::Cascade);
                self.activate(Mode::Effect);
            }
            Mode::Stage => self.production.reload()?,
            Mode::Skin => {
                self.status = self.skin.reimport()?;
            }
            Mode::Water => {
                self.water.seek(0)?;
                self.tick = 0;
            }
            Mode::Map => {
                if self.map.dirty() {
                    return Err("Save the map before reimporting".into());
                }
                self.map.reload()?;
            }
        }
        Ok(())
    }
    pub fn command(&mut self, op: &str, id: i64) -> Result<()> {
        self.status = Metric::default();
        let i = usize::try_from(id).map_err(err)?;
        if op.starts_with("work-") {
            return self.work_command(op, i);
        }
        if self.work.active() {
            return Err("Close the production panel before changing the workspace".into());
        }
        if !matches!(op, "loop" | "view" | "seek") {
            self.live()?;
        }
        if op == "live" {
            return Ok(());
        }
        match op {
            "workspace" => self.activate(match i {
                0 => Mode::Effect,
                1 => Mode::Skin,
                2 => Mode::Map,
                3 => Mode::Water,
                4 => Mode::Stage,
                _ => return Err("Unknown workspace".into()),
            }),
            "select-port" | "select-source" | "bind-port" | "reset-port" => {
                self.production.binding_edit(op)?
            }
            "stage-owner" => {
                self.production.choose_owner(i, true)?;
                self.tick = self.production.tick();
            }
            "stage-list" => self.production.show_owners()?,
            "stage-channel" => self.production.cycle_event()?,
            "stage-tier" => self.production.tier()?,
            "stage-take" => self.production.toggle_take()?,
            "stage-copy" => self.production.copy()?,
            "stage-event" => self.production.cue("add-cue")?,
            "event-next" => self.effect.cycle_input(i == 1)?,
            "event-fire" => {
                self.effect.fire(self.effect.input.position)?;
                self.tick = self.effect.timeline.cursor();
            }
            "field" => {
                self.world = false;
                self.inspect = false;
                self.effect.field_toggle()?;
            }
            "channel" => self.effect.channel = i.min(3),
            "key-add" | "key-remove" => self.effect.key_count(op == "key-add")?,
            "emitter-add" | "emitter-remove" => self.effect.layers(op == "emitter-add")?,
            "section" => match self.mode {
                Mode::Effect => self.effect.select(i)?,
                Mode::Skin => self.skin.select(i)?,
                Mode::Map => self.map.select(i)?,
                Mode::Stage => self.production.select(i)?,
                Mode::Water => {
                    self.water.sample(i)?;
                    self.tick = 0;
                    self.world = i != 0;
                }
            },
            "tool" => match self.mode {
                Mode::Effect => self.effect.palette = i,
                Mode::Skin => self.skin.tool(i)?,
                Mode::Map => self.map.tool(i)?,
                Mode::Stage => match i {
                    0 => self.production.copy()?,
                    1 => self.production.remove()?,
                    2 => self.production.cue("add-cue")?,
                    3 => self.production.cue("add-camera")?,
                    4 => self.production.cue("remove-cue")?,
                    5..=9 => self
                        .production
                        .template(["fire", "wave", "entry", "break", "water"][i - 5])?,
                    10 => self
                        .production
                        .edit("actor-controller", &pose::json(self.skin.recording()))?,
                    11 => self.production.cycle_event()?,
                    12 => self.production.fork_skill()?,
                    13 => self.production.cue("resume")?,
                    14 => self.production.show_owners()?,
                    15 => self.production.cue("animate")?,
                    _ => return Err("Unknown stage tool".into()),
                },
                Mode::Water => match i {
                    0 => self.world = false,
                    1 => self.water.probes = !self.water.probes,
                    2 => self.water.clear(self.tick)?,
                    _ => return Err("Unknown water tool".into()),
                },
            },
            "motion" if self.mode == Mode::Skin => {
                self.skin.cursor = self.tick;
                self.skin.motion(i)?;
                self.inspect = false;
                if i == 3 || i == 4 {
                    self.tick = 0;
                }
            }
            "panel" => self.inspect = i == 1,
            "sample" => self.next_sample()?,
            "reload-art" if self.mode == Mode::Effect => {
                if !self.effect.doc.library().imports.is_empty() {
                    self.effect
                        .relink(self.effect.doc.library().imports.clone())?;
                }
                self.effect.reload_art(None)?;
                self.status = metric(
                    "reload-art",
                    self.effect.assets.sheets.len(),
                    self.effect.assets.meshes.len(),
                    "",
                );
            }
            "stop" => match self.mode {
                Mode::Effect => self.effect.toggle_stop(),
                Mode::Skin => self.skin.tool(7)?,
                Mode::Map => self.map.edit("center", "[400,154]")?,
                Mode::Water | Mode::Stage => self.seek(0)?,
            },
            "loop" => self.looping = !self.looping,
            "seek" => self.seek(i as u64)?,
            "view" => self.world = i != 0 && self.mode != Mode::Stage,
            "undo" | "redo" => self.step_history(op == "undo")?,
            "links" => {
                self.effect.links = !self.effect.links;
                self.effect.pin = 0;
                self.inspect = false;
            }
            "particle-table" => {
                self.effect.table = !self.effect.table;
                self.inspect = true;
            }
            "pin-frame" => {
                self.effect.pin_frame()?;
                self.inspect = true;
            }
            "multi" => {
                self.effect.multiple = !self.effect.multiple;
                self.effect.selection.clear();
            }
            "all-nodes" => self.effect.select_group()?,
            "copy-nodes" => self.effect.node(op)?,
            "library" => {
                self.effect.library_page = !self.effect.library_page;
                self.inspect = false;
            }
            "insert" | "delete" | "group" | "tidy" => {
                self.effect.links = false;
                self.effect.node(op)?;
            }
            "guide" => {
                if self.mode == Mode::Skin {
                    self.skin.guide = !self.skin.guide;
                } else {
                    self.map.guide = !self.map.guide;
                }
            }
            "reset-brush" if self.mode == Mode::Water => {
                self.water.radius = 0.6;
                self.water.spray = 3.;
            }
            "reset-brush" => {
                if self.mode == Mode::Skin {
                    self.skin.reset_brush();
                } else {
                    self.map.reset_brush();
                }
            }
            "lights" => {
                if self.mode == Mode::Skin {
                    self.skin.lights();
                } else {
                    self.map.lights()?;
                }
            }
            "gi" => {
                let stage = if self.mode == Mode::Skin {
                    &self.skin.stage
                } else {
                    &self.map.stage
                };
                let art = &mut stage.borrow_mut().art;
                let active = art.indirect.is_some() && art.baked.is_none();
                art.baked = None;
                art.indirect = (!active).then_some(view::Indirect {
                    size: [100, 39],
                    reflectance: 0.52,
                    ..Default::default()
                });
                self.status = if active {
                    note("direct")
                } else {
                    note("diffuse")
                };
            }
            "lightmap" => {
                let stage = if self.mode == Mode::Skin {
                    &self.skin.stage
                } else {
                    &self.map.stage
                };
                let frozen = stage.borrow().art.baked.is_some();
                if frozen {
                    if self.mode == Mode::Map {
                        self.map.clear_lighting()?;
                    } else {
                        stage.borrow_mut().art.baked = None;
                    }
                    self.status = note("dynamic");
                } else {
                    if self.mode == Mode::Map {
                        self.map.bake_light()?;
                    } else {
                        stage.borrow_mut().art.bake([100, 39], 6)?;
                    }
                    self.status = note("baked");
                }
            }
            _ => return Err("Unknown workshop action".into()),
        }
        Ok(())
    }
    pub fn canvas(&mut self, op: &str, key: i64, slot: i64, x: f64, y: f64) -> Result<()> {
        self.live()?;
        if self.mode == Mode::Skin && op.starts_with("blend-") {
            return self.skin.blend(op, [x as f32, y as f32]);
        }
        if op == "curve" {
            return self.effect.move_key(
                usize::try_from(key).map_err(err)?,
                usize::try_from(slot).map_err(err)?,
                x as f32,
                y as f32,
            );
        }
        let id = u32::try_from(key).map_err(err)?;
        match self.mode {
            Mode::Effect => {
                if self.effect.links {
                    self.effect.event_port(
                        op,
                        id,
                        usize::try_from(slot).map_err(err)?,
                        x as u32,
                    )?;
                } else {
                    self.effect.canvas(
                        op,
                        id,
                        usize::try_from(slot).map_err(err)?,
                        x as f32,
                        y as f32,
                    )?;
                }
            }
            Mode::Skin => self.skin.select_card(id as usize)?,
            Mode::Map => self.map.paint_with(id)?,
            Mode::Stage => {
                self.production
                    .track(id as usize, usize::try_from(slot).map_err(err)?, x)?
            }
            Mode::Water => {}
        }
        Ok(())
    }
    pub fn stroke(&mut self, phase: &str, p: art::Point, delta: art::Point) -> Result<()> {
        if self.world && self.mode == Mode::Water && phase == "splash" {
            self.water.world_pulse(self.tick, [p[0], p[1], delta[0]])?;
            self.tick = (self.tick + 1).min(self.duration());
            return Ok(());
        }
        if self.world || self.mode == Mode::Effect && self.effect.baked.is_some() {
            return Ok(());
        }
        match self.mode {
            Mode::Effect => {
                if self.effect.pencil.is_some() {
                    self.effect.field_stroke(phase, p, delta)?;
                } else if phase == "begin" {
                    self.effect.trigger(p[0], p[1])?;
                    self.tick = self.effect.timeline.cursor();
                }
            }
            Mode::Skin => self.skin.stroke(phase, p, delta)?,
            Mode::Map => self.map.stroke(phase, p, delta)?,
            Mode::Stage => self.production.stroke(phase, p)?,
            Mode::Water => {
                if phase == "begin" {
                    self.water.pulse(self.tick, p)?;
                    self.tick = (self.tick + 1).min(self.duration());
                }
            }
        }
        Ok(())
    }
    pub fn property(&mut self, key: &str, value: &str) -> Result<()> {
        if matches!(key, "work-list" | "work-copy") {
            return self.selection_file(key, Path::new(value));
        }

        if key == "work-report" {
            return self.export_report(Path::new(value));
        }
        if key == "work" || key.starts_with("work-") {
            return self.work_property(key, value);
        }
        if self.work.active() {
            return Err("Close the production panel before editing another property".into());
        }

        self.live()?;
        match self.mode {
            Mode::Effect => self.effect.edit(key, value),
            Mode::Skin => {
                self.skin.cursor = self.tick;
                self.skin.edit(key, value)
            }
            Mode::Map => self.map.edit(key, value),
            Mode::Water => self.water.edit(key, value, self.tick),
            Mode::Stage => {
                self.production.edit(key, value)?;
                if key == "stage-filter" {
                    self.inspect = true;
                }
                self.tick = self.production.tick();
                Ok(())
            }
        }
    }
    fn file(&mut self, op: &str, value: &str) -> Result<()> {
        let file = Path::new(value);
        if matches!(op, "work-open-recipes" | "work-save-recipe") {
            return self.gallery_file(op, file);
        }
        if matches!(op, "work-list" | "work-copy") {
            return self.selection_file(op, file);
        }
        if op == "work-folder" {
            return self.choose_folder(file);
        }
        if op == "work-report" {
            return self.export_report(file);
        }
        self.live()?;
        match op {
            "sheet" => {
                self.effect.sheet(file)?;
                self.effect.pencil = None;
                self.inspect = false;
                self.history.clear();
                self.tick = 0;
                self.accumulator = 0.;
                self.status = metric("play", file.display(), "", "");
                Ok(())
            }
            "place" => self
                .production
                .drop_files(&[value.to_string()], [400., 154.]),
            "open-take" => self.production.replay(file),
            "open" => self.open(file),
            "module" => self.effect.doc.export_module(&self.effect.page()?, file),
            "attach-module" => {
                let source = self
                    .effect
                    .path
                    .as_ref()
                    .ok_or("Save the effect beside the shared module first")?;
                let dir = folder(source).canonicalize().map_err(err)?;
                let absolute = file.canonicalize().map_err(err)?;
                let path = absolute
                    .strip_prefix(dir)
                    .map_err(|_| "The module must be inside the graph folder")?;
                let name = file
                    .file_stem()
                    .and_then(|k| k.to_str())
                    .ok_or("Choose a module")?
                    .to_owned();
                let mut imports = self.effect.doc.library().imports.clone();
                imports.insert(name, path.to_string_lossy().replace(char::from(92), "/"));
                self.effect.relink(imports)
            }
            "save" => self.save(file),
            "export" => self.export(file, self.frames, self.stride),
            "cache" => self.cache(file),
            _ => Err("Unknown file operation".into()),
        }
    }
}

fn transaction(
    ui: &mut AtelierDesk,
    shared: &Rc<RefCell<Session>>,
    update: impl FnOnce(&mut Session) -> Result<()>,
) {
    let result = shared.try_borrow_mut().map_err(err).and_then(|mut state| {
        update(&mut state)?;
        state.publish(ui, true)
    });
    ui.set_failure(result.err().unwrap_or_default());
}
pub(super) fn mount(mut initial: Session) -> Result<(AtelierDesk, SceneScope)> {
    let mut ui = AtelierDesk::new();
    initial.language(&mut ui)?;
    initial.publish(&mut ui, true)?;
    ui.set_playing(!initial.work.active());
    initial.work.interactive = true;
    let state = Rc::new(RefCell::new(initial));
    let mut scope = SceneScope::new();
    let s = state.clone();
    scope.keep(
        ui.command()
            .connect_component(ui.as_weak(), move |ui, (op, id)| {
                if op == "language" {
                    let mut state = s.borrow_mut();
                    state.locale = Some(if ui.get_chinese() { "en-US" } else { "zh-CN" }.into());
                    if let Err(e) = state.language(ui) {
                        ui.set_failure(e);
                    }
                    return;
                }
                if op.starts_with("work-") {
                    ui.set_playing(false);
                }
                transaction(ui, &s, |state| state.command(op, *id));
            }),
    );
    let s = state.clone();
    scope.keep(
        ui.canvas()
            .connect_component(ui.as_weak(), move |ui, (op, key, slot, x, y)| {
                transaction(ui, &s, |state| state.canvas(op, *key, *slot, *x, *y));
            }),
    );
    let s = state.clone();
    scope.keep(
        ui.edited()
            .connect_component(ui.as_weak(), move |ui, (key, value)| {
                if key.starts_with("motion-") {
                    ui.set_playing(false);
                }
                transaction(ui, &s, |state| state.property(key, value));
            }),
    );
    let s = state.clone();
    scope.keep(
        ui.io()
            .connect_component(ui.as_weak(), move |ui, (op, path)| {
                ui.set_playing(false);
                transaction(ui, &s, |state| state.file(op, path));
            }),
    );
    let s = state.clone();
    scope.keep(
        ui.stroke()
            .connect_component(ui.as_weak(), move |ui, (phase, x, y, dx, dy)| {
                if matches!(s.borrow().mode, Mode::Skin | Mode::Stage)
                    || (s.borrow().mode == Mode::Map && s.borrow().map.tool == 27)
                {
                    ui.set_playing(false);
                }
                if s.borrow().mode == Mode::Map && s.borrow().map.tool == 2 {
                    ui.set_playing(true);
                }
                transaction(ui, &s, |state| {
                    state.stroke(phase, [*x as f32, *y as f32], [*dx as f32, *dy as f32])
                });
            }),
    );
    let s = state.clone();
    scope.keep(
        ui.place_files()
            .connect_component(ui.as_weak(), move |ui, (files, x, y)| {
                ui.set_playing(false);
                transaction(ui, &s, |state| {
                    if state.mode != Mode::Stage {
                        return Err("Open the Stage workspace".into());
                    }
                    state.production.drop_files(files, [*x as f32, *y as f32])
                });
            }),
    );
    scope.keep(ui.pulse().connect_component(ui.as_weak(), move |ui, dt| {
        if let Err(error) = state
            .try_borrow_mut()
            .map_err(err)
            .and_then(|mut session| session.advance(ui, *dt))
        {
            ui.set_playing(false);
            ui.set_probe_pending(false);
            ui.set_failure(error);
        }
    }));
    Ok((ui, scope))
}
