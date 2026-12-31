//! An isolated renderer for draft recipes. Preview transport never seeks the
//! current effect or delivers an event into its input journal.
use super::*;
use atelier::presets::RecipeLibrary;
use fx::{EffectGraph, EffectRecipe, Medium, Pattern};
const LAST: u64 = 240;

pub(super) struct Example {
    pub name: String,
    player: effects::Player,
    binding: effects::Binding,
    asset: EffectGraph,
    pub frequency: u32,
    pub tick: u64,
    pub playing: bool,
    fraction: f64,
}
impl Example {
    pub fn release(&self) {
        self.binding.release_canvas();
        self.player.release_device();
    }
    pub fn seek(&mut self, n: u64) -> Result<()> {
        if n > LAST {
            return Err("Preview range is 0 through 240".into());
        }
        self.player.seek(n)?;
        self.tick = n;
        Ok(())
    }
    fn step(&mut self, dt: f64) -> Result<bool> {
        if !self.playing || !dt.is_finite() || dt <= 0. {
            return Ok(false);
        }
        self.fraction += dt.min(0.25) * self.frequency as f64;
        let n = (self.fraction.floor() as u64).min(16);
        if n == 0 {
            return Ok(false);
        }
        self.fraction -= n as f64;
        self.seek((self.tick + n).min(LAST))?;
        if self.tick == LAST {
            self.playing = false;
        }
        Ok(true)
    }
}
#[derive(Default)]
pub(super) struct Gallery {
    pub preview: Option<Example>,
    pub saved: RecipeLibrary,
    pub source: String,

    pub stats: Option<Profile>,
    pub worker: Option<mpsc::Receiver<Result<Profile>>>,
}
#[derive(serde::Serialize)]
pub(super) struct Profile {
    tick: u64,
    occupied: usize,
    peak_heat: f32,
    peak_speed: f32,
    density: f64,
    fuel: f64,
    pressure: [f32; 2],
}
impl Work {
    pub(super) fn gallery_mode(&self) -> bool {
        matches!(
            self.pane.as_str(),
            "generate" | "recipe" | "fluid" | "medium"
        )
    }
    pub(super) fn fluid_mode(&self) -> bool {
        matches!(self.pane.as_str(), "fluid" | "medium")
    }
    pub(super) fn gallery_running(&self) -> bool {
        self.gallery_mode() && self.gallery.preview.as_ref().is_some_and(|v| v.playing)
    }
    pub(super) fn parameters(&self) -> Result<EffectRecipe> {
        let mut r = EffectRecipe::decode(self.code.as_bytes())?;
        if !self.extra.trim().is_empty() {
            r.seed = self.extra.trim().parse().map_err(err)?;
        }
        Ok(r)
    }
    pub(super) fn draft_fluid(&self) -> Result<Medium> {
        serde_json::from_str(&self.code).map_err(err)
    }
    fn store_recipe(&mut self, r: &EffectRecipe) -> Result<()> {
        self.code = String::from_utf8(r.encode()?).map_err(err)?;
        self.extra = r.seed.to_string();
        Ok(())
    }
    pub(super) fn gallery_data(&self) -> serde_json::Value {
        let g = &self.gallery;
        let demo=g.preview.as_ref().map(|preview|json!({
            "tick":preview.tick,"playing":preview.playing,"frequency":preview.frequency,
            "space":preview.asset.space,"layers":preview.asset.emitters.len(),"medium":preview.asset.medium,
        }));
        json!({"library":g.saved.path(),"preset":g.source,"preview":demo,"field":g.stats,
            "recipe":if self.fluid_mode(){None}else{self.parameters().ok()}})
    }
}
impl Session {
    fn available_recipes(&self) -> Vec<(String, String, EffectRecipe)> {
        let mut all = Vec::new();
        for (k, v) in self.work.gallery.saved.recipes() {
            all.push((format!("saved/{k}"), k.clone(), v.clone()));
        }
        for (k, v) in &self.effect.doc.library().recipes {
            all.push((format!("linked/{k}"), k.clone(), v.clone()));
        }
        for pattern in Pattern::ALL {
            let key = pattern.name();
            all.push((
                key.into(),
                key.into(),
                pattern.recipe(self.effect.doc.asset().space),
            ));
        }
        all
    }
    pub(super) fn gallery_rows(&self) -> Vec<Row> {
        if self.work.fluid_mode() {
            let mut list = Vec::new();
            if let Some(m) = &self.effect.doc.asset().medium {
                list.push(Row::new(
                    "current",
                    self.effect.name(),
                    format!(
                        "{:?}  ·  {:?}  ·  ×{}",
                        m.grid.size, m.transport.method, m.transport.substeps
                    ),
                    format!("×{}", m.jets.len()),
                    MINT,
                ));
            }
            for mode in [Pattern::Smoke, Pattern::Inferno, Pattern::Nebula] {
                let r = mode.recipe(self.effect.doc.asset().space);
                list.push(Row::new(
                    mode.name(),
                    mode.name(),
                    format!("{:?}  ·  MacCormack  ·  ×2", r.space),
                    format!("×{}", r.arms),
                    PLUM,
                ));
            }
            list
        } else {
            self.available_recipes()
                .into_iter()
                .map(|(key, name, r)| {
                    let tone = if key.starts_with("saved/") {
                        WARM
                    } else if key.starts_with("linked/") {
                        MINT
                    } else if r.pattern.volume() {
                        PLUM
                    } else {
                        BLUE
                    };
                    Row::new(
                        key,
                        name,
                        format!(
                            "{:?}  ·  {:?}   ×{}    ·    #{:08X}",
                            r.pattern, r.space, r.arms, r.seed
                        ),
                        format!("{:.2}×", r.speed),
                        tone,
                    )
                })
                .collect()
        }
    }
    pub(super) fn open_gallery(&mut self, fluid: bool) -> Result<()> {
        let saved = std::mem::take(&mut self.work.gallery.saved);
        self.work.reset(Some(Tab::Groups));
        self.work.gallery.saved = saved;
        self.work.pane = if fluid { "fluid" } else { "generate" }.into();
        self.relist()?;
        self.gallery_pick()
    }
    pub(super) fn gallery_pick(&mut self) -> Result<()> {
        let Some(row) = self.work.current() else {
            self.work.gallery.preview = None;
            self.work.gallery.source.clear();
            return Ok(());
        };
        if self.work.gallery.source == row.key {
            return Ok(());
        }
        let key = row.key.clone();
        let title = row.title.clone();
        let asset = self.effect.doc.asset();
        if self.work.fluid_mode() {
            let medium = if key == "current" {
                asset.medium.clone().ok_or("No current fluid")?
            } else {
                let style = Pattern::ALL
                    .into_iter()
                    .find(|p| p.name() == key)
                    .ok_or("Unknown volume preset")?;
                let profile = style.recipe(asset.space);
                let span = if let Some(m) = &asset.medium {
                    m.grid.step[1] * m.grid.size[1] as f32 / 4.
                } else if asset.space == fx::Space::Canvas {
                    72.
                } else {
                    1.
                };
                let mut m = profile.volume_profile(span)?;
                m.emitters.clear();
                for j in &mut m.jets {
                    j.driver = None;
                }
                for l in &mut m.lights {
                    l.driver = None;
                }
                m
            };
            self.work.code = serde_json::to_string_pretty(&medium).map_err(err)?;
            self.work.value = title;
            self.work.extra.clear();
        } else {
            let r = self
                .available_recipes()
                .into_iter()
                .find(|(k, _, _)| k == &key)
                .ok_or("Missing recipe")?
                .2;
            self.work.value = title.rsplit('/').next().unwrap_or(&title).into();
            self.work.store_recipe(&r)?;
        }
        self.work.gallery.source = key;
        self.preview_gallery()
    }
    pub(super) fn preview_gallery(&mut self) -> Result<()> {
        let w = &mut self.work;
        let volume = w.fluid_mode();
        let (asset, assets, zoom) = if volume {
            let mut g = self.effect.doc.asset().clone();
            g.medium = Some(w.draft_fluid()?);
            let scale = effect::view_scale(&g);
            (g, self.effect.assets.clone(), scale)
        } else {
            let r = w.parameters()?;
            let g = r.build()?;
            let mut scale = effect::view_scale(&g);
            if !r.pattern.volume() {
                scale /= r.scale;
            }
            w.store_recipe(&r)?;
            (g, effects::Assets::default(), scale)
        };
        let p = effects::Player::new(asset.clone(), assets, self.effect.program.capacities)?;
        p.configure_canvas(Some(zoom * 0.63));
        let tick = w.gallery.preview.as_ref().map_or(52, |v| v.tick);
        p.seek(tick)?;
        let name = registration("audition");
        let binding = p.register(&name)?;
        w.gallery.stats = None;
        w.gallery.worker = None;
        w.gallery.preview = Some(Example {
            name,
            player: p,
            binding,
            frequency: asset.frequency,
            tick,
            asset,
            playing: false,
            fraction: 0.,
        });
        w.pane = if volume { "fluid" } else { "generate" }.into();
        Ok(())
    }
    pub(super) fn gallery_clock(&mut self, op: &str, id: usize) -> Result<()> {
        let p = self
            .work
            .gallery
            .preview
            .as_mut()
            .ok_or("Choose a preset first")?;
        self.work.gallery.stats = None;
        if op == "work-run" {
            if p.tick == LAST {
                p.seek(0)?;
            }
            p.playing = !p.playing;
            p.fraction = 0.;
            return Ok(());
        }
        p.playing = false;
        p.seek(match op {
            "work-step-back" => p.tick.saturating_sub(1),
            "work-step-next" => (p.tick + 1).min(LAST),
            _ => id as u64,
        })
    }
    pub(super) fn pulse_gallery(&mut self, ui: &mut AtelierDesk, dt: f64) -> Result<()> {
        if let Some(p) = &mut self.work.gallery.preview
            && p.step(dt)?
        {
            ui.set_work_preview_tick(p.tick as i64);
            ui.set_work_running(p.playing);
        }
        Ok(())
    }

    pub(super) fn gallery_sheet(&self, s: &mut Sheet) {
        let w = &self.work;
        let fluid = w.fluid_mode();
        let editor = matches!(w.pane.as_str(), "recipe" | "medium");
        let p = w.gallery.preview.as_ref();
        s.title = if w.value.is_empty() {
            w.gallery.source.clone()
        } else {
            w.value.clone()
        };
        let Some(view) = p else {
            return;
        };
        s.preview = !editor;
        if !editor {
            s.span = Some((0, LAST));
        }
        let g = &view.asset;
        let slots: u64 = g.emitters.iter().map(|e| u64::from(e.capacity)).sum();
        s.subtitle = format!(
            "{:?}    ·    {} Hz    ·    ×{}   /    {}",
            g.space,
            g.frequency,
            g.emitters.len(),
            slots
        );
        let mut valid = true;
        if fluid {
            match w.draft_fluid() {
                Ok(m) => {
                    let [x, y, z] = m.grid.size;
                    s.pair(
                        "lattice",
                        format!("{} × {} × {}   ·   {} Hz", x, y, z, g.frequency),
                    );
                    s.line(
                        "integrator",
                        format!(
                            "{:?}   ×{}    /    {} Jacobi",
                            m.transport.method, m.transport.substeps, m.iterations
                        ),
                        MINT,
                    );
                    s.pair("jets", format!("{}   /   {}", m.jets.len(), m.lights.len()));
                    s.pair(
                        "rays",
                        format!("{}   /   {}", m.optics.steps, m.optics.light_steps),
                    );
                    s.pair(
                        "mixing",
                        format!(
                            "{:.4}  /  {:.4}",
                            m.transport.viscosity, m.transport.diffusivity
                        ),
                    );
                    if let Some(stats) = &w.gallery.stats {
                        s.line(
                            "density",
                            format!(
                                "t{}    ·    {}    ·    Σ {:.3}",
                                stats.tick, stats.occupied, stats.density
                            ),
                            PLUM,
                        );
                        s.pair(
                            "pressure",
                            format!("{:.4}  →  {:.4}", stats.pressure[0], stats.pressure[1]),
                        );
                        s.pair(
                            "flow-max",
                            format!("{:.3}    /    {:.3}", stats.peak_speed, stats.peak_heat),
                        );
                        s.pair("fuel", format!("{:.3}", stats.fuel));
                    }
                }
                Err(e) => {
                    s.line("problem", e, WARM);
                    valid = false;
                }
            }
            s.action(if editor { "preview-fx" } else { "edit-fx" }, true);
            s.action("change-integrator", valid);
            s.action("apply-medium", valid && !editor);
            s.action("plus-jet", valid);
            s.action("plus-lamp", valid);
            s.action(
                if w.gallery.stats.is_some() {
                    "hide-field"
                } else {
                    "audit-fluid"
                },
                !editor && w.gallery.worker.is_none(),
            );
        } else {
            s.field = "recipe-key".into();
            s.extra = "recipe-seed".into();
            match w.parameters() {
                Ok(r) => {
                    s.line(
                        "pattern",
                        format!(
                            "{}    ·    ×{}    ·    {:.2}×",
                            r.pattern.name(),
                            r.arms,
                            r.density
                        ),
                        MINT,
                    );
                    s.pair(
                        "spread-speed",
                        format!("{:.3}   /   {:.3}   /   {:.3}", r.spread, r.speed, r.twist),
                    );
                    s.pair("scale-trails", format!("{:.2}   /   {}", r.scale, r.trails));
                    if let Some(m) = &g.medium {
                        s.line(
                            "integrator",
                            format!(
                                "{:?} ×{}   ·   {:?}",
                                m.transport.method, m.transport.substeps, m.grid.size
                            ),
                            PLUM,
                        );
                    }
                }
                Err(e) => {
                    s.line("problem", e, WARM);
                    valid = false;
                }
            }
            if let Some(file) = w.gallery.saved.path() {
                s.pair("recipe-file", path_hint(file));
            }
            let ready = valid && !editor;
            s.action("vary", valid);
            s.action(if editor { "preview-fx" } else { "edit-fx" }, true);
            s.action(
                "append-fx",
                ready
                    && g.space == self.effect.doc.asset().space
                    && !(g.medium.is_some() && self.effect.doc.asset().medium.is_some()),
            );
            s.action("replace-fx", ready);
            s.action("open-recipes", true);
            s.action("save-recipe", valid);
        }
    }

    pub(in super::super) fn gallery_file(&mut self, op: &str, file: &Path) -> Result<()> {
        if !self.work.gallery_mode() || self.work.fluid_mode() {
            return Err("Open the procedural effect browser".into());
        }
        let key = if op == "work-open-recipes" {
            let lib = RecipeLibrary::open(file)?;
            let first = lib
                .recipes()
                .keys()
                .next()
                .ok_or("No procedural recipes in this module")?
                .clone();
            self.work.gallery.saved = lib;
            first
        } else {
            let r = self.work.parameters()?;
            let name = self.work.value.trim().to_owned();
            self.work.gallery.saved.save(file, &name, r)?;
            name
        };
        self.work.gallery.source.clear();
        self.work.query.clear();
        self.relist()?;
        self.work.focus_key(&format!("saved/{key}"))?;
        self.gallery_pick()?;
        self.work.message = if op == "work-open-recipes" {
            "recipe-opened"
        } else {
            "recipe-stored"
        }
        .into();
        Ok(())
    }
    pub(super) fn gallery_command(&mut self, op: &str) -> Result<()> {
        let fluid = self.work.fluid_mode();
        if let Some(p) = &mut self.work.gallery.preview {
            p.playing = false;
        }
        match op {
            "work-edit-fx" => self.work.pane = if fluid { "medium" } else { "recipe" }.into(),
            "work-preview-fx" => self.preview_gallery()?,
            "work-vary" if !fluid => {
                let r = self.work.parameters()?.variant(1);
                self.work.store_recipe(&r)?;
                self.preview_gallery()?;
            }
            "work-append-fx" | "work-replace-fx" if !fluid => {
                let r = self.work.parameters()?;
                let name = self.work.value.trim().to_string();
                let append = (op == "work-append-fx").then_some(name.as_str());
                let prior = self.effect.doc.revision();
                let page = if append.is_some() {
                    self.effect.doc.asset().emitters.len() * 4
                } else {
                    0
                };
                self.effect.doc.compose(&r, append)?;
                self.sync_graph(prior)?;
                self.effect.select(page + 1)?;

                self.work.message = "fx-applied".into();
            }
            "work-change-integrator" | "work-plus-jet" | "work-plus-lamp" if fluid => {
                let mut m = self.work.draft_fluid()?;
                use fx::Advection;
                if op == "work-change-integrator" {
                    m.transport.method = match m.transport.method {
                        Advection::Euler => Advection::Midpoint,
                        Advection::Midpoint => Advection::MacCormack,
                        Advection::MacCormack => Advection::Euler,
                    };
                } else {
                    let p = m.grid.origin;
                    let size: fx::V3 =
                        std::array::from_fn(|i| m.grid.step[i] * m.grid.size[i] as f32);
                    let center = std::array::from_fn(|i| p[i] + (size[i] - m.grid.step[i]) * 0.5);
                    if op == "work-plus-jet" {
                        m.jets.push(fx::Jet {
                            injection: fx::Injection {
                                center,
                                radius: size[1] * 0.125,
                                density: 7.,
                                heat: 4.,
                                ..Default::default()
                            },
                            driver: None,
                        });
                    } else {
                        m.lights.push(fx::VolumeLight {
                            position: center,
                            range: size[1] * 0.5,
                            color: [0.12, 0.72, 1.9],
                            intensity: 4.,
                            ..Default::default()
                        });
                    }
                }
                self.work.code = serde_json::to_string_pretty(&m).map_err(err)?;
                self.preview_gallery()?;
            }
            "work-apply-medium" if fluid => {
                let m = self.work.draft_fluid()?;
                let prior = self.effect.doc.revision();
                self.effect.doc.edit(move |g| {
                    g.medium = Some(m);
                    Ok(())
                })?;
                self.sync_graph(prior)?;

                self.work.message = "fx-applied".into();
            }
            "work-hide-field" if fluid => self.work.gallery.stats = None,
            "work-audit-fluid" if fluid => self.audit_flow()?,
            _ => return Err("Unknown preset command".into()),
        }
        Ok(())
    }
    fn audit_flow(&mut self) -> Result<()> {
        let demo = self
            .work
            .gallery
            .preview
            .as_ref()
            .ok_or("Preview a fluid")?;
        let program = demo.asset.compile(self.effect.program.capacities)?;
        let tick = demo.tick;
        let measure = move || -> Result<Profile> {
            let mut sim = program.instance();
            for _ in 0..tick {
                sim.step();
            }
            let flow = sim.flow().ok_or("Missing fluid")?;
            let mut p = Profile {
                tick,
                occupied: 0,
                density: 0.,
                peak_heat: 0.,
                peak_speed: 0.,
                fuel: 0.,
                pressure: [flow.before, flow.after],
            };
            for v in flow.voxels() {
                p.occupied += usize::from(v.density > 0.0001);
                p.density += f64::from(v.density);
                p.fuel += f64::from(v.fuel);
                p.peak_heat = p.peak_heat.max(v.heat);
                p.peak_speed = p
                    .peak_speed
                    .max(v.velocity.into_iter().map(|x| x * x).sum::<f32>().sqrt());
            }
            Ok(p)
        };
        if self.work.interactive {
            let (tx, rx) = mpsc::channel();
            std::thread::Builder::new()
                .name("atelier-fluid".into())
                .spawn(move || {
                    let _ = tx.send(measure());
                })
                .map_err(err)?;
            self.work.gallery.worker = Some(rx);
        } else {
            self.work.gallery.stats = Some(measure()?);
        }
        Ok(())
    }
    pub(super) fn poll_gallery(&mut self, ui: &mut AtelierDesk) -> Result<()> {
        if let Some(rx) = &self.work.gallery.worker {
            let data = match rx.try_recv() {
                Ok(v) => v,
                Err(mpsc::TryRecvError::Empty) => return Ok(()),
                Err(_) => Err("Flow report stopped".into()),
            };
            self.work.gallery.worker = None;
            let p = data?;
            if self
                .work
                .gallery
                .preview
                .as_ref()
                .is_some_and(|v| v.tick == p.tick)
            {
                self.work.gallery.stats = Some(p);
            }
            self.publish_work(ui)?;
        }
        Ok(())
    }
}
