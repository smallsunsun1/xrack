use super::*;
use fx::{EffectGraph, Input, Operation, Signal, Space, Stage};

pub(super) struct Clip {
    pub start: u64,
    pub stride: u64,
    pub count: u64,
    pub pages: usize,
}
pub(super) struct Emitter {
    pub compare: Option<(u64, Vec<fx::Particle>)>,
    pub table: bool,
    pub row_start: usize,
    pub column: usize,
    pub selection: BTreeSet<u32>,
    pub multiple: bool,
    pub query: String,
    pub library_page: bool,
    pub baked: Option<Clip>,
    pub doc: GraphEditor,
    pub assets: effects::Assets,
    pub program: std::sync::Arc<fx::Compiled>,
    pub player: effects::Player,
    pub timeline: Timeline,
    pub rupture: Option<rupture::Preview>,
    pub binding: String,
    pub(super) registration: effects::Binding,
    pub sample: Sample,
    pub path: Option<PathBuf>,
    pub page: usize,
    pub selected: u32,
    pub pin: u32,
    pub links: bool,
    pub slot: usize,
    pub palette: usize,
    pub pencil: Option<super::flow_paint::Pencil>,
    pub channel: usize,
    pub input: event_input::EventInput,
    pub test_values: BTreeMap<String, fx::Payload>,
    pub scale: f32,
}
fn clip(sample: Sample) -> EffectGraph {
    match sample {
        Sample::Comet => fx::showcase(Space::World),
        Sample::Fire => fx::hearth(Space::World),
        Sample::Fracture | Sample::Cascade => rupture::graph(),
        _ => demos::aurora(),
    }
}

pub(super) fn view_scale(g: &EffectGraph) -> f32 {
    if let Some(m) = &g.medium {
        let height = m.grid.step[1] * m.grid.size[1] as f32;
        let width = m.grid.step[0] * m.grid.size[0] as f32;
        (288. / height).min(760. / width).clamp(0.01, 10000.)
    } else if g.space == fx::Space::Canvas {
        1.
    } else {
        79.
    }
}
fn assets(doc: &GraphEditor, path: Option<&Path>) -> Result<effects::Assets> {
    atelier::library::resolve(doc.asset(), path.map_or_else(|| Path::new("."), folder))
}
impl Emitter {
    pub fn load(
        sample: Sample,
        path: Option<&Path>,
        tick: u64,
        limits: fx::Limits,
    ) -> Result<Self> {
        let doc = if let Some(file) = path {
            atelier::library::open(file)?
        } else {
            GraphEditor::new(clip(sample))?
        };
        let assets = assets(&doc, path)?;
        let g = doc.asset();
        if matches!(sample, Sample::Cascade | Sample::Fracture)
            && path.is_some()
            && g.space != fx::Space::World
        {
            return Err("A fracture scene needs a world-space effect".into());
        }
        let program = g.compile(limits)?;
        let player = effects::Player::new(g.clone(), assets.clone(), limits)?;
        let scale = view_scale(g);
        player.configure_canvas(Some(scale));
        let mut timeline = Timeline::new(program.clone());
        let rupture = if sample == Sample::Cascade {
            Some(rupture::Preview::cascade(&mut timeline)?)
        } else if sample == Sample::Fracture {
            Some(rupture::Preview::record(&mut timeline)?)
        } else {
            None
        };
        timeline.seek(tick)?;
        player.resume(timeline.state().checkpoint()?)?;
        let binding = registration("effects");
        let registered = player.register(&binding)?;
        let page = graph::pages(g)
            .iter()
            .position(|page| {
                matches!(page, Page::Layer(_, Stage::Update))
                    && page.get(g).is_ok_and(|s| !s.nodes.is_empty())
            })
            .unwrap_or(0);
        let mut out = Self {
            compare: None,
            table: false,
            row_start: 0,
            column: fx::POS,
            selection: Default::default(),
            multiple: false,
            query: String::new(),
            library_page: false,
            baked: None,
            doc,
            assets,
            player,
            program,
            timeline,
            rupture,
            binding,
            registration: registered,
            sample,
            path: path.map(Path::to_owned),
            page,
            selected: 0,
            pin: 0,
            links: false,
            slot: 0,
            palette: 0,
            pencil: None,
            channel: 3,
            input: Default::default(),
            test_values: Default::default(),
            scale,
        };
        out.select(page)?;
        Ok(out)
    }
    pub fn name(&self) -> String {
        if let Some(p) = &self.path {
            return name(&p.with_extension("xrvfx"));
        }
        match self.sample {
            Sample::Comet => "comet.xrvfx",
            Sample::Fracture => "debris.xrvfx",
            Sample::Cascade => "span.xrvfx",
            Sample::Fire => "hearth.xrvfx",
            _ => "aurora.xrvfx",
        }
        .into()
    }
    pub fn page(&self) -> Result<Page> {
        graph::pages(self.doc.asset())
            .get(self.page)
            .cloned()
            .ok_or_else(|| "No emitter stage selected".into())
    }
    pub fn layer(&self) -> Option<usize> {
        let Page::Layer(name, _) = self.page().ok()? else {
            return None;
        };
        self.program.emitter(&name)
    }
    pub fn select(&mut self, index: usize) -> Result<()> {
        self.selection.clear();
        self.multiple = false;
        self.pencil = None;
        let Some(page) = graph::pages(self.doc.asset()).get(index).cloned() else {
            self.page = 0;
            self.pin = 0;
            self.selected = 0;
            self.links = false;
            return Ok(());
        };
        self.page = index;
        self.pin = 0;
        self.links = false;
        let stage = page.get(self.doc.asset())?;
        self.selected = stage
            .nodes
            .iter()
            .find(|n| matches!(n.kind, Operation::Curve(_)))
            .or_else(|| stage.nodes.first())
            .map_or(0, |n| n.id);
        if let Page::Layer(name, _) = &page
            && let Some(i) = self.program.emitter(name)
        {
            let layer = &self.program.emitters[i];
            if layer.count > 0 {
                self.watch(layer.start as usize)?;
            }
        }
        self.input_for_selection(None)
    }
    pub fn watch(&mut self, slot: usize) -> Result<()> {
        self.timeline.inspect(Some(fx::Inspect {
            slot,
            ..Default::default()
        }))?;
        self.slot = slot;
        Ok(())
    }
    pub fn synchronize(&mut self) -> Result<()> {
        if self.program.source_key == self.doc.asset().source_key()? {
            return Ok(());
        }
        let g = self.doc.asset();
        let limits = self.program.capacities;
        let program = g.compile(limits)?;
        let assets = assets(&self.doc, self.path.as_deref())?;
        let next = effects::Player::new(g.clone(), assets.clone(), limits)?;
        let scale = if g.space != self.program.space
            || g.medium.is_some() != self.program.flow.is_some()
            || g.medium
                .as_ref()
                .zip(self.program.flow.as_ref())
                .is_some_and(|(m, p)| m.grid != p.medium.grid)
        {
            view_scale(g)
        } else {
            self.scale
        };
        next.configure_canvas(Some(scale));
        let mut timeline = Timeline::new(program.clone());
        if self.rupture.is_none() {
            timeline.inherit(&self.timeline)?;
        }
        if program.count > 0 {
            self.slot = self.slot.min(program.count as usize - 1);
            timeline.inspect(Some(fx::Inspect {
                slot: self.slot,
                ..Default::default()
            }))?;
        }
        let rupture = if self.rupture.is_some() && self.sample == Sample::Cascade {
            Some(rupture::Preview::cascade(&mut timeline)?)
        } else if self.rupture.is_some() {
            Some(rupture::Preview::record(&mut timeline)?)
        } else {
            None
        };
        timeline.until = self.timeline.until.clone();
        timeline.seek(self.timeline.cursor())?;
        next.resume(timeline.state().checkpoint()?)?;
        let key = registration("effects");
        let registration = next.register(&key)?;
        self.rupture = rupture;
        self.timeline = timeline;
        self.compare = None;
        self.player = next;
        self.scale = scale;
        self.program = program;
        self.assets = assets;
        self.registration = registration;
        self.binding = key;
        if self.page().is_err() {
            self.select(0)?;
        } else {
            let name = self.input.name.clone();
            self.test_values
                .retain(|key, _| self.program.payloads.contains_key(key));
            let preferred = self.test_routes().contains(&name).then_some(name.as_str());
            self.input_for_selection(preferred)?;
        }
        Ok(())
    }
    /// Replace only the presentation resources. Keep node history, timeline
    /// inputs, breakpoints, the current cursor and the previous valid view
    /// until every file has loaded and the replacement can be registered.
    pub fn reload_art(&mut self, save_to: Option<&Path>) -> Result<()> {
        let base = save_to.or(self.path.as_deref());
        let resolved = assets(&self.doc, base)?;
        let graph = self.doc.asset();
        let player =
            effects::Player::new(graph.clone(), resolved.clone(), self.program.capacities)?;
        player.configure_canvas(Some(self.scale));
        player.resume(self.timeline.state().checkpoint()?)?;
        let key = registration("effects");
        let handle = player.register(&key)?;
        if let Some(file) = save_to {
            self.doc.save(file)?;
            self.path = Some(file.to_owned());
        }
        self.player = player;
        self.assets = resolved;
        self.binding = key;
        self.registration = handle;
        self.baked = None;
        Ok(())
    }
    pub fn save(&mut self, file: &Path) -> Result<()> {
        required(file, "xrvfx")?;
        if self.assets.meshes.is_empty() && self.assets.sheets.is_empty() {
            self.doc.save(file)?;
            self.path = Some(file.to_owned());
            Ok(())
        } else {
            self.reload_art(Some(file))
        }
    }
    pub fn export(&self, file: &Path, frames: u32, stride: u32) -> Result<()> {
        required(file, "xratlas")?;
        let instance =
            wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env());
        let adapter = pollster::block_on(
            xrack_renderer_wgpu::GpuSelection::from_env()?.select(&instance, None),
        )
        .map_err(err)?;
        let (device, queue) =
            pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor::default()))
                .map_err(err)?;
        let mut baker = effects::Baker::new(&device, &queue, &self.assets)?;
        let settings = effects::BakeSettings {
            size: [512, 256],
            start: self.timeline.cursor(),
            stride,
            frames,
            pixels_per_unit: self.scale * (512. / 800.),
            ..Default::default()
        };
        let program = self.program.clone();
        let (book, atlas) = baker.flipbook(program, settings, |t, state| {
            for action in self.timeline.inputs(t) {
                action.apply(state)?;
            }
            Ok(())
        })?;
        sprites::Bundle {
            book,
            atlas,
            warnings: vec![],
        }
        .write(file)?;
        Ok(())
    }
    pub fn seek(&mut self, next: u64) -> Result<()> {
        if self.baked.is_some() {
            return self.player.seek(next);
        }
        self.timeline.seek(next)?;
        self.player.resume(self.timeline.state().checkpoint()?)
    }
    pub fn sheet(&mut self, file: &Path) -> Result<u64> {
        let loaded = sprites::Bundle::open(file)?;
        let meta = loaded
            .book
            .baked
            .as_ref()
            .ok_or("Choose a flipbook made for this graph")?;
        let clip = Clip {
            start: meta.start,
            stride: u64::from(meta.stride),
            count: loaded.book.exposures.len() as u64,
            pages: loaded.book.pages.len(),
        };
        let flip = effects::Flipbook::new(loaded.book, loaded.atlas)?;
        let start = clip.start;
        self.player.install_flipbook(flip)?;
        self.player.reset();
        self.player.prefer(effects::Preference::Flipbook)?;
        self.player.seek(start)?;
        self.baked = Some(clip);
        Ok(start)
    }
    pub fn live(&mut self, tick: u64) -> Result<()> {
        if self.baked.take().is_some() {
            self.player.prefer(effects::Preference::Simulation)?;
            self.seek(tick)?;
        }
        Ok(())
    }
    pub fn play(&mut self, count: u32) -> Result<bool> {
        self.timeline.paused = false;
        for _ in 0..count {
            let t = self.timeline.cursor();
            let mut surface = false;
            for input in self.timeline.inputs(t) {
                match input {
                    Command::Data(write) => self.player.write_data(write.clone())?,
                    Command::Set(name, v) => self.player.parameter(name, *v)?,
                    Command::Trigger(e) => self.player.send(*e)?,
                    Command::Puff(jet) => self.player.inject(*jet)?,
                    Command::Colliders(_) | Command::Vectors(..) => surface = true,
                }
            }
            self.timeline.step()?;
            if surface {
                let (scene, fields) = self.timeline.state().environment();
                self.player
                    .environment(scene.clone(), fields.iter().cloned().collect())?;
            }
            self.player.seek(self.timeline.cursor())?;
            if self.timeline.paused {
                break;
            }
        }
        Ok(self.timeline.stopped.is_some())
    }
    pub fn set_scale(&mut self, scale: f32) {
        self.scale = scale;
        self.player.configure_canvas(Some(scale));
    }
    pub fn effect_y(&self) -> f32 {
        if self.program.space == fx::Space::Canvas {
            1.
        } else {
            -1.
        }
    }
    pub fn effect_point(&self, [x, y]: art::Point) -> [f32; 3] {
        [
            (x - 400.) / self.scale,
            (y - 154.) * self.effect_y() / self.scale,
            0.,
        ]
    }
    pub fn trigger(&mut self, x: f32, y: f32) -> Result<()> {
        self.fire(self.effect_point([x, y]))
    }
    pub fn fire(&mut self, position: fx::V3) -> Result<()> {
        let action = if self.input.name == "@fluid" {
            let jet = fx::Injection {
                center: position,
                radius: 0.46,
                heat: 260.,
                fuel: 170.,
                density: 40.,
                acceleration: [4., -160. * self.effect_y(), 0.],
            };
            Command::Puff(jet)
        } else {
            Command::Trigger(self.test_event(&self.input, position)?)
        };
        self.timeline.schedule(self.timeline.cursor(), action)?;
        self.input.position = position;
        self.seek(self.timeline.cursor() + 1)
    }
    pub fn toggle_stop(&mut self) {
        self.timeline.until = if self.timeline.until.is_some() {
            None
        } else {
            Some(PauseOn::Signal {
                source: None,
                signal: Signal::Collision,
            })
        };
    }
    pub fn canvas(&mut self, op: &str, key: u32, port: usize, dx: f32, dy: f32) -> Result<()> {
        let page = self.page()?;
        match op {
            "move" => {
                self.links = false;
                if dx.abs() + dy.abs() > 2. {
                    if !self.selection.contains(&key) && self.selected != key {
                        self.selection.clear();
                    }
                    self.selected = key;
                    let ids = self.chosen(&page)?;
                    self.doc.translate(&page, &ids, [dx, dy])?;
                } else if self.multiple {
                    if self.selected != 0 {
                        self.selection.insert(self.selected);
                    }
                    if !self.selection.insert(key) {
                        self.selection.remove(&key);
                    }
                    self.selected = if self.selection.contains(&key) {
                        key
                    } else {
                        self.selection.first().copied().unwrap_or(0)
                    };
                } else {
                    self.selection.clear();
                    self.selected = key;
                }
            }
            "source" => {
                self.selected = key;
                self.pin = if key == self.pin { 0 } else { key };
            }
            "wire" => {
                let source = if dx > 0. { dx as u32 } else { self.pin };
                let input = if source == 0 {
                    Input::scalar(0.)
                } else {
                    Input::Socket(source)
                };
                self.doc.connect(&page, key, port, input)?;
                self.selected = key;
                self.pin = 0;
            }
            _ => return Err("Unknown node command".into()),
        }
        Ok(())
    }

    pub fn chosen(&self, page: &Page) -> Result<BTreeSet<u32>> {
        let nodes = &page.get(self.doc.asset())?.nodes;
        let mut selected = self.selection.clone();
        if self.selected != 0 {
            selected.insert(self.selected);
        }
        selected.retain(|id| nodes.iter().any(|n| n.id == *id));
        Ok(selected)
    }

    pub fn pin_frame(&mut self) -> Result<()> {
        self.synchronize()?;
        let data = self.timeline.state().particles();
        if std::mem::size_of_val(data) > 128 << 20 {
            return Err("Use a smaller inspection profile".into());
        }
        self.compare = Some((self.timeline.cursor(), data.to_vec()));
        self.table = true;
        Ok(())
    }
    pub fn select_group(&mut self) -> Result<()> {
        let page = self.page()?;
        let group = self.doc.annotation(&page, self.selected).group;
        self.selection = page
            .get(self.doc.asset())?
            .nodes
            .iter()
            .filter(|n| group.is_empty() || self.doc.annotation(&page, n.id).group == group)
            .map(|v| v.id)
            .collect();
        self.multiple = true;
        Ok(())
    }
    pub fn relink(&mut self, imports: BTreeMap<String, String>) -> Result<()> {
        let path = self
            .path
            .as_deref()
            .unwrap_or_else(|| Path::new("effect.xrvfx"));
        self.doc.relink(path, imports)?;
        if let Err(problem) = self.synchronize() {
            self.doc.undo()?;
            return Err(problem);
        }
        Ok(())
    }
    pub fn node(&mut self, op: &str) -> Result<()> {
        let page = self.page()?;
        let id = self.selected;
        match op {
            "delete" => {
                let ids = self.chosen(&page)?;
                self.doc.erase(&page, &ids)?;
                self.selection.clear();
                self.selected = 0;
                self.pin = 0;
            }
            "copy-nodes" => {
                let ids = self.chosen(&page)?;
                self.selection = self.doc.duplicate(&page, &ids)?;
                self.selected = self.selection.first().copied().unwrap_or(0);
                self.multiple = true;
            }
            "tidy" => self.doc.tidy(&page)?,
            "group" => {
                let mut ids = self.chosen(&page)?;
                if ids.len() == 1 {
                    ids = self.doc.inputs(&page, id)?;
                }
                let number = (1..)
                    .find(|n| {
                        !self
                            .doc
                            .asset()
                            .subgraphs
                            .contains_key(&format!("expression-{n}"))
                    })
                    .ok_or("No free group name")?;
                self.doc
                    .extract(&page, &ids, id, &format!("expression-{number}"))?;
                self.page = graph::pages(self.doc.asset())
                    .iter()
                    .position(|v| v == &page)
                    .ok_or("Missing parent page")?;
                self.selection.clear();
                self.multiple = false;
                self.pin = 0;
            }
            "insert" => {
                let (kind, inputs) = self
                    .palette()
                    .get(self.palette)
                    .cloned()
                    .ok_or("Choose an operation")?;
                let position = self.doc.positions(&page)?;
                let slot = position.len();
                self.selected = self.doc.insert(
                    &page,
                    kind,
                    inputs,
                    [
                        18. + (slot % 4) as f32 * 192.,
                        20. + (slot / 4) as f32 * 152.,
                    ],
                )?;
            }
            _ => return Err("Unknown effect command".into()),
        }
        Ok(())
    }
}

impl Emitter {
    pub fn layers(&mut self, add: bool) -> Result<()> {
        let current = self.layer();
        let index = self.doc.edit(|g| {
            if add {
                let name = (1..=fx::MAX_LAYERS + 1)
                    .map(|i| format!("layer-{i}"))
                    .find(|name| g.emitters.iter().all(|e| e.name != *name))
                    .ok_or("No free layer name")?;
                g.emitters.push(fx::Layer {
                    name,
                    spread: [1.2, 1.5, 0.35],
                    ..Default::default()
                });
                return Ok(g.emitters.len() - 1);
            }
            let i = current.ok_or("Select an emitter to remove")?;
            let name = g.emitters.remove(i).name;
            g.links
                .retain(|l| l.source.as_ref() != Some(&name) && l.target != name);
            if let Some(m) = g.medium.as_mut() {
                m.emitters.remove(&name);
            }
            Ok(i.min(g.emitters.len().saturating_sub(1)))
        })?;
        self.synchronize()?;
        self.select(index * 4 + 1)
    }
    pub fn event_port(&mut self, op: &str, key: u32, port: usize, dragged: u32) -> Result<()> {
        if op == "move" {
            if key >= 2 {
                self.select((key as usize - 2) * 4 + 1)?;
            }
            return Ok(());
        }
        if op == "source" {
            self.pin = if self.pin == key { 0 } else { key };
            return Ok(());
        }
        if op != "wire" || key < 2 {
            return Err("Choose an emitter input".into());
        }
        let pin = if dragged > 0 { dragged } else { self.pin };
        self.doc.edit(|g| {
            let target = g
                .emitters
                .get(key as usize - 2)
                .ok_or("Invalid event target")?
                .name
                .clone();
            if pin == 0 {
                if let Some(link) = g.links.get(port)
                    && link.target == target
                {
                    g.links.remove(port);
                }
                return Ok(());
            }
            let source = if pin == 1 {
                None
            } else {
                Some(
                    g.emitters
                        .get(pin as usize - 2)
                        .ok_or("Invalid event source")?
                        .name
                        .clone(),
                )
            };
            if let Some(link) = g.links.get_mut(port)
                && link.target == target
            {
                link.source = source;
                return Ok(());
            }
            let signal = if source.is_none() {
                if g.channels.is_empty() {
                    g.channels.push("pulse".into());
                }
                Signal::Channel(g.channels[0].clone())
            } else {
                Signal::Birth
            };
            g.links
                .push(fx::Link::new(source.as_deref(), signal, &target, 1));
            Ok(())
        })?;
        self.pin = 0;
        Ok(())
    }
}
