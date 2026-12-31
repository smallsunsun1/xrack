//! Document-scoped artist tools shared by the Studio and standalone hosts.
//! The panel stores IDs and observations. Only an explicit action changes a
//! document through its existing history.
use super::*;
use atelier::{
    batch::{Change, Edit, Field},
    catalog,
};
use effect::Emitter;
use panel::{BLUE, MINT, PLUM, WARM};
use serde_json::json;
use session::Mode;
use skin::SkinDesk;
use std::sync::{Arc, mpsc};
use xrack::game::stage2d as seq;

mod animation;
mod assets;
mod batch;
mod choreography;
mod device;
mod dials;
mod extensions;
mod gallery;
mod groups;
mod inspector;
mod links;
use links::Link;
mod maintenance;
mod monitor;
mod motion;
mod profiler;
mod space;
mod stepping;
#[cfg(all(test, feature = "atelier_tests"))]
mod tests;
mod transfer;
pub(super) use animation::{Probe, targets};

/// Keep the target filename readable inside the inspector. Reports retain
/// the complete canonical path for comparisons and automation.
fn path_hint(path: &Path) -> String {
    let raw = path.to_string_lossy().replace('\\', "/");
    let plain = raw.strip_prefix("//?/").unwrap_or(&raw);
    let text = plain
        .strip_prefix("UNC/")
        .map_or_else(|| plain.to_owned(), |v| format!("//{v}"));
    let mut columns = 0;
    let start = text.char_indices().rev().find_map(|(i, c)| {
        columns += if c.is_ascii() { 1 } else { 2 };
        (columns > 42).then_some(i + c.len_utf8())
    });
    let Some(first) = start else {
        return text;
    };
    let end = &text[first..];
    let tail = end.split_once('/').map_or(
        end,
        |(_, part)| if part.chars().count() > 13 { part } else { end },
    );
    let drive = text.get(..2).filter(|v| v.ends_with(':')).unwrap_or("");
    format!("{drive}…/{tail}")
}
const PAGE: usize = 10;
const TABS: [&str; 6] = ["batch", "assets", "motion", "groups", "space", "monitor"];
#[derive(Clone, Copy, PartialEq, Debug)]
enum Tab {
    Batch,
    Assets,
    Motion,
    Groups,
    Space,
    Monitor,
}
impl Tab {
    fn parse(i: usize) -> Result<Self> {
        [
            Self::Batch,
            Self::Assets,
            Self::Motion,
            Self::Groups,
            Self::Space,
            Self::Monitor,
        ]
        .get(i)
        .copied()
        .ok_or("Unknown production panel".into())
    }
    fn works(self, mode: Mode) -> bool {
        match self {
            Self::Assets => true,
            Self::Batch => matches!(mode, Mode::Stage | Mode::Skin | Mode::Effect),
            Self::Motion => matches!(mode, Mode::Skin | Mode::Stage),
            Self::Groups => mode == Mode::Effect,
            Self::Space => mode == Mode::Stage,
            Self::Monitor => matches!(mode, Mode::Stage | Mode::Effect),
        }
    }
}
#[derive(Clone)]
struct Row {
    key: String,
    title: String,
    description: String,
    amount: String,
    tone: u32,
    fraction: f32,
}
impl Row {
    fn new(
        key: impl ToString,
        title: impl ToString,
        description: impl ToString,
        amount: impl ToString,
        tone: u32,
    ) -> Self {
        Self {
            key: key.to_string(),
            title: title.to_string(),
            description: description.to_string(),
            amount: amount.to_string(),
            tone,
            fraction: 0.,
        }
    }
    fn meter(mut self, used: u64, limit: u64) -> Self {
        self.fraction = (used as f32 / limit.max(1) as f32).clamp(0., 1.);
        self
    }
}
#[derive(Default)]
struct Sheet {
    title: String,
    subtitle: String,
    lines: Vec<PanelItem>,
    cards: Vec<FxCard>,
    links: Vec<Link>,
    actions: Vec<PanelItem>,
    shortcuts: Vec<PanelItem>,
    facet: String,
    mode: String,
    field: String,
    extra: String,
    preview: bool,
    overlay: String,
    graph: String,
    graph_marks: Vec<StrokeDot>,
    pins: Vec<StrokeDot>,
    span: Option<(u64, u64)>,
}
impl Sheet {
    fn shortcut(&mut self, topic: &str, selected: bool) {
        self.shortcuts.push(PanelItem {
            topic: topic.into(),
            ..item(self.shortcuts.len(), "", "", selected, MINT)
        });
    }

    fn line(&mut self, key: &str, detail: impl ToString, tone: u32) {
        self.lines.push(PanelItem {
            topic: key.to_owned(),
            ..item(self.lines.len(), "", detail.to_string(), false, tone)
        });
    }
    fn action(&mut self, code: &str, enabled: bool) {
        self.actions.push(PanelItem {
            topic: code.into(),
            ..item(self.actions.len(), "", "", enabled, MINT)
        });
    }
    fn pair(&mut self, code: &str, detail: impl ToString) {
        self.line(code, detail, BLUE);
    }
}
#[derive(Default)]
pub(super) struct Work {
    gallery: gallery::Gallery,
    maintenance: maintenance::Tasks,
    mapping: Option<choreography::Mapping>,
    cue_owner: String,
    live: device::Live,
    pane: String,
    code: String,
    wire: Option<fx::Input>,
    multi_out: bool,

    tab: Option<Tab>,
    rows: Vec<Row>,
    results: Vec<usize>,
    focus: Option<usize>,
    query: String,
    page: usize,
    checked: BTreeSet<String>,
    asset_marks: BTreeSet<String>,
    facet: usize,
    mode: usize,
    value: String,
    extra: String,
    message: String,
    root: Option<PathBuf>,
    catalog: Option<Arc<catalog::Index>>,
    worker: Option<mpsc::Receiver<Result<catalog::Index>>>,
    transfer: Option<transfer::CopyJob>,
    copied: Option<PathBuf>,
    pub interactive: bool,
    anchor: Option<(String, bool)>,
    review: Option<batch::Review>,
    group_page: Option<Page>,
    return_to: Vec<(Page, u32)>,
    probes: Vec<Probe>,
    motion: Option<animation::Trace>,
    reference: Option<animation::Moment>,
    monitor: Option<monitor::Monitor>,
    drill: Option<usize>,
    solo: Option<usize>,
    goal: Option<u64>,
    fraction: f64,
    center_on_target: bool,
    include_owner: bool,
    local_override: bool,
    spatial: Vec<production::SpatialPort>,
}
impl Work {
    pub fn scope(&self, file: &Path) -> Option<&Path> {
        self.root.as_deref().filter(|root| {
            root.canonicalize()
                .is_ok_and(|r| file.canonicalize().is_ok_and(|f| f.starts_with(r)))
        })
    }
    pub fn document(&mut self, file: &Path) {
        if self.scope(file).is_none() {
            self.root = Some(folder(file).to_owned());
            self.asset_marks.clear();
            if self.tab == Some(Tab::Assets) {
                self.checked.clear();
            }
            self.catalog = None;
            self.worker = None;
        }
    }

    fn reset(&mut self, tab: Option<Tab>) {
        let old = std::mem::take(self);
        let mut assets = if old.tab == Some(Tab::Assets) {
            old.checked
        } else {
            old.asset_marks
        };
        let checked = if tab == Some(Tab::Assets) {
            std::mem::take(&mut assets)
        } else {
            BTreeSet::new()
        };
        *self = Self {
            root: old.root,
            gallery: gallery::Gallery {
                saved: old.gallery.saved,
                ..Default::default()
            },
            maintenance: old.maintenance.history_only(),
            catalog: old.catalog,
            worker: old.worker,
            interactive: old.interactive,
            asset_marks: assets,
            checked,
            tab,
            ..Self::default()
        };
    }
    pub fn new(options: &Options) -> Self {
        Self {
            root: options
                .root
                .clone()
                .or_else(|| options.source.as_deref().map(|p| folder(p).to_owned())),
            ..Default::default()
        }
    }
    pub fn active(&self) -> bool {
        self.tab.is_some()
    }
    fn page_count(&self) -> usize {
        self.results.len().div_ceil(PAGE).max(1)
    }
    fn current(&self) -> Option<&Row> {
        self.focus.and_then(|i| self.rows.get(i))
    }
    fn key(&self) -> Result<&str> {
        self.current()
            .map(|r| r.key.as_str())
            .ok_or("Select a row".into())
    }
    fn filter(&mut self, preferred: Option<&str>) {
        let filter = self.query.to_lowercase();
        let terms = filter.split_whitespace().collect::<Vec<_>>();
        self.results = self
            .rows
            .iter()
            .enumerate()
            .filter(|(_, v)| {
                if terms.is_empty() {
                    return true;
                }
                let haystack =
                    format!("{} {} {} {}", v.title, v.description, v.key, v.amount).to_lowercase();
                terms.iter().all(|x| haystack.contains(x))
            })
            .map(|(i, _)| i)
            .collect();
        self.page = self.page.min(self.page_count() - 1);
        let selected =
            preferred.and_then(|name| self.results.iter().position(|i| self.rows[*i].key == name));
        if let Some(pos) = selected {
            self.page = pos / PAGE;
        }
        self.focus = self
            .results
            .get(selected.unwrap_or(self.page * PAGE))
            .copied();
    }
    fn focus_key(&mut self, key: &str) -> Result<()> {
        let pos = self
            .results
            .iter()
            .position(|i| self.rows[*i].key == key)
            .ok_or_else(|| format!("No matching row '{key}'"))?;
        self.focus = Some(self.results[pos]);
        self.page = pos / PAGE;
        Ok(())
    }
    fn invalidate(&mut self) {
        self.maintenance.draft = None;
        self.review = None;
        self.message.clear();
    }
    fn range(&self, limit: u64) -> Result<(u64, u64)> {
        let (a, b) = self
            .value
            .split_once("..")
            .ok_or("Use start..end in ticks")?;
        let from = a.trim().parse::<u64>().map_err(err)?;
        let to = b.trim().parse::<u64>().map_err(err)?;
        if from > to || to > limit || to - from > 3600 {
            return Err(format!("Use 0..{limit}, up to 3600 ticks per capture"));
        }
        Ok((from, to))
    }
}

impl Session {
    pub(super) fn begin_work(&mut self, index: usize) -> Result<()> {
        let tab = Tab::parse(index)?;
        if !tab.works(self.mode) {
            return Err("Open a compatible document first".into());
        }
        if self.mode == Mode::Stage && tab != Tab::Assets {
            self.production.require_owner()?;
        }
        if self.mode == Mode::Effect && tab != Tab::Assets {
            self.live()?;
            self.effect.synchronize()?;
        }
        if self.mode == Mode::Stage && self.work.solo.is_some() {
            self.production.player.draw()?;
        }

        self.stop_profile();
        self.work.reset(Some(tab));
        if tab == Tab::Groups && self.effect.page().is_err() {
            return self.open_gallery(true);
        }
        let start = self.tick.saturating_sub(60);
        let end = self.duration().max(self.tick).min(start + 240);
        match tab {
            Tab::Batch => {
                self.work.facet = usize::from(
                    self.mode == Mode::Stage && self.production.player.plan.scene.actors.is_empty(),
                );
                self.batch_defaults();
            }
            Tab::Assets => self.scan(false)?,
            Tab::Motion => {
                self.work.value = format!("{start}..{end}");
                self.prepare_motion()?;
            }
            Tab::Groups => {
                let selected = self.effect.selected;
                let picks = self.effect.chosen(&self.effect.page()?)?;
                self.group_page(self.effect.page()?)?;
                self.effect.selected = selected;
                self.work.checked = picks.iter().map(u32::to_string).collect();
            }
            Tab::Space => self.space_ports()?,
            Tab::Monitor => self.work.value = format!("{start}..{end}"),
        }
        self.relist()?;
        match tab {
            Tab::Groups => {
                let _ = self.work.focus_key(&self.effect.selected.to_string());
            }
            Tab::Space => {
                let active = self.production.selected_id();
                let scene = &self.production.player.plan.scene;
                if let Some(port) = self
                    .work
                    .spatial
                    .iter()
                    .find(|v| !v.shadowed && Some(&scene.casts[v.cast].id) == active.as_ref())
                    .or_else(|| self.work.spatial.iter().find(|p| !p.shadowed))
                {
                    self.work.focus_key(&port.key(scene))?;
                }
                self.read_port();
            }
            Tab::Batch => {
                let key = match self.mode {
                    Mode::Skin => Some(self.skin.batch_source().1.to_string()),
                    Mode::Effect => self
                        .effect
                        .layer()
                        .and_then(|i| self.effect.doc.asset().emitters.get(i))
                        .map(|v| v.name.clone()),
                    Mode::Stage => self.production.selected_id(),
                    _ => None,
                };
                if let Some(k) = key {
                    let _ = self.work.focus_key(&k);
                }
            }
            _ => {}
        }
        Ok(())
    }
    fn close_work(&mut self) -> Result<()> {
        if self.work.solo.take().is_some() {
            self.production.player.draw()?;
        }
        self.stop_profile();
        self.work.reset(None);
        Ok(())
    }
    fn relist(&mut self) -> Result<()> {
        let key = self.work.current().map(|v| v.key.clone());
        let rows = match self.work.tab {
            Some(Tab::Batch) => self.batch_rows(),
            Some(Tab::Assets) if !self.work.pane.is_empty() => self.maintenance_rows(),
            Some(Tab::Assets) => self.asset_rows(),
            Some(Tab::Groups) if self.work.gallery_mode() => self.gallery_rows(),
            Some(Tab::Groups) if !self.work.pane.is_empty() => self.extension_rows(),
            Some(Tab::Groups) => self.group_rows()?,
            Some(Tab::Space) => self.space_rows(),
            Some(Tab::Motion) if !self.work.pane.is_empty() => self.author_rows()?,
            Some(Tab::Motion) => self.motion_rows(),
            Some(Tab::Monitor) if self.work.live.device => self.gpu_rows(),
            Some(Tab::Monitor) => self.monitor_rows(),
            None => return Ok(()),
        };
        self.work.rows = rows;
        self.work.filter(key.as_deref());
        Ok(())
    }
    fn focus_changed(&mut self) -> Result<()> {
        if self.work.live.device {
            self.work.live.drain = 4;
        }
        match self.work.tab {
            Some(Tab::Space) => self.read_port(),
            Some(Tab::Groups) if self.work.gallery_mode() => self.gallery_pick()?,
            Some(Tab::Groups) if !self.work.pane.is_empty() => self.extension_pick(),
            Some(Tab::Groups) => self.work.mode = 0,
            Some(Tab::Motion) if !self.work.pane.is_empty() => self.author_pick()?,

            _ => {}
        }
        Ok(())
    }
    fn select_work(&mut self, id: usize, mark: bool) -> Result<()> {
        let row = self.work.rows.get(id).ok_or("Missing production row")?;
        let key = row.key.clone();
        self.work.focus_key(&key)?;
        if mark {
            if !matches!(self.work.tab, Some(Tab::Batch | Tab::Groups | Tab::Assets))
                && self.work.pane != "machine"
            {
                return Err("This page uses single selection".into());
            }
            if !self.work.checked.remove(&key) {
                self.work.checked.insert(key);
            }
            self.work.invalidate();
            if self.work.tab != Some(Tab::Assets) || self.work.facet == 6 {
                self.relist()?;
            }
        }
        if self.work.tab == Some(Tab::Motion) && self.work.pane.is_empty() {
            self.motion_pick()?;
        }
        self.focus_changed()
    }
    pub(super) fn work_command(&mut self, op: &str, id: usize) -> Result<()> {
        if self.work.maintenance.busy() {
            if op == "work-cancel" {
                self.work.maintenance.stop();
            }
            return Ok(());
        }
        if let Some(copy) = &self.work.transfer {
            if op == "work-cancel" {
                copy.stop();
            }
            return Ok(());
        }

        if op == "work-open" {
            return self.begin_work(if Tab::Batch.works(self.mode) { 0 } else { 1 });
        }
        if op == "work-tab" {
            return self.begin_work(id);
        }
        let tab = self.work.tab.ok_or("Open the production tools first")?;
        if self.mode == Mode::Stage
            && self.production.player.baked()
            && matches!(
                op,
                "work-apply-motion"
                    | "work-apply"
                    | "work-bind"
                    | "work-unbind"
                    | "work-undo"
                    | "work-redo"
            )
        {
            return Err("Switch to live playback to edit this take".into());
        }
        if op != "work-run" {
            self.work.goal = None;
        }
        self.work.message.clear();
        match op {
            "work-run" | "work-step-back" | "work-step-next" | "work-seek"
                if self.work.gallery_mode() =>
            {
                return self.gallery_clock(op, id);
            }
            "work-run" | "work-step-back" | "work-step-next" => return self.transport(op),
            "work-link" => return self.follow(id),
            "work-close" => return self.close_work(),
            "work-pick" | "work-mark" => return self.select_work(id, op == "work-mark"),
            "work-all" | "work-none" => {
                self.work.invalidate();
                if op == "work-none" {
                    self.work.checked.clear();
                } else {
                    self.work.checked.extend(
                        self.work
                            .results
                            .iter()
                            .map(|i| self.work.rows[*i].key.clone()),
                    );
                }
            }
            "work-next" | "work-prev" => {
                let next = if op == "work-next" {
                    (self.work.page + 1).min(self.work.page_count() - 1)
                } else {
                    self.work.page.saturating_sub(1)
                };
                if next != self.work.page {
                    self.work.page = next;
                    self.work.focus = self.work.results.get(next * PAGE).copied();
                    self.focus_changed()?;
                }
                return Ok(());
            }
            "work-undo" | "work-redo" => {
                if !matches!(tab, Tab::Batch | Tab::Groups | Tab::Space)
                    && !(tab == Tab::Motion && !self.work.pane.is_empty())
                {
                    return Err("Only edit panels change history".into());
                }
                self.work.invalidate();
                self.step_history(op == "work-undo")?;
                if tab == Tab::Motion {
                    let pane = self.work.pane.clone();
                    self.change_author(&pane)?;
                    self.work.message = "history".into();
                    return Ok(());
                }
                if self.mode == Mode::Effect {
                    self.effect.synchronize()?;
                    if tab == Tab::Groups {
                        if self.work.gallery_mode() {
                            self.effect.select(0)?;

                            if self.work.fluid_mode() {
                                self.open_gallery(true)?;
                            }
                        } else if self.work.pane.is_empty() {
                            self.reset_groups()?;
                        } else {
                            self.relist()?;
                            self.extension_pick();
                        }
                    }
                }
                if tab == Tab::Space {
                    self.space_ports()?;
                }
                self.work.message = "history".into();
            }
            "work-seek" => {
                let t = id as u64;
                if t > 1_000_000 {
                    return Err("Tick outside preview".into());
                }
                self.scrub_work(t)?;
            }

            "work-tune" if self.work.gallery_mode() => return self.tune(id),
            "work-exchange" | "work-repair" | "work-recook" if tab == Tab::Assets => {
                return self.maintenance_page(op.trim_start_matches("work-"));
            }
            "work-catalog" if tab == Tab::Assets => return self.begin_work(Tab::Assets as usize),
            _ if tab == Tab::Assets && !self.work.pane.is_empty() => {
                self.maintenance_command(op)?
            }
            "work-machine" | "work-retarget" | "work-sequencer" if tab == Tab::Motion => {
                return self.change_author(op.trim_start_matches("work-"));
            }
            "work-analyze" if tab == Tab::Motion => return self.begin_work(Tab::Motion as usize),
            _ if tab == Tab::Motion && !self.work.pane.is_empty() => self.author_command(op)?,

            "work-generate" | "work-fluid" if tab == Tab::Groups => {
                return self.open_gallery(op == "work-fluid");
            }
            "work-wgsl" | "work-data" if tab == Tab::Groups => {
                return self.start_extension(op.trim_start_matches("work-"));
            }
            "work-graph" if tab == Tab::Groups => return self.begin_work(Tab::Groups as usize),
            _ if tab == Tab::Groups && self.work.gallery_mode() => self.gallery_command(op)?,
            _ if tab == Tab::Groups && !self.work.pane.is_empty() => self.extension_command(op)?,
            "work-device" if tab == Tab::Monitor => return self.set_device(),
            "work-counters" if tab == Tab::Monitor => {
                self.stop_profile();
                self.work.mode = 0;
                self.work.page = 0;
                self.work.focus = None;
                self.work.query.clear();
                self.work.extra.clear();
            }
            _ if self.work.live.device => return self.device_command(op),
            _ => match tab {
                Tab::Batch => self.edit_batch(op)?,
                Tab::Assets => self.manage_assets(op)?,
                Tab::Groups => self.edit_groups(op)?,
                Tab::Space => self.edit_space(op)?,
                Tab::Motion => self.debug_motion(op)?,
                Tab::Monitor => self.debug_system(op)?,
            },
        }
        self.relist()?;
        if tab == Tab::Motion
            && self.work.facet == 1
            && matches!(op, "work-facet" | "work-mode" | "work-capture")
        {
            let _ = self.work.focus_key(&self.tick.to_string());
        }
        if tab == Tab::Space
            && matches!(op, "work-undo" | "work-redo" | "work-bind" | "work-unbind")
        {
            self.read_port();
        }
        Ok(())
    }
    pub(super) fn work_property(&mut self, key: &str, value: &str) -> Result<()> {
        if self.work.maintenance.busy() {
            return Ok(());
        }
        let w = &mut self.work;
        w.goal = None;
        match key {
            "work" => {
                return self.begin_work(
                    TABS.iter()
                        .position(|s| *s == value)
                        .ok_or("Invalid production page")?,
                );
            }
            _ if !w.active() => return Err("Open a production panel first".into()),

            "work-open-recipes" | "work-save-recipe" => {
                return self.gallery_file(key, Path::new(value));
            }
            "work-measure" => return self.measure_effects(value.parse().map_err(err)?),
            "work-code" => {
                w.code = value.into();
                if w.gallery_mode() {
                    if !w.fluid_mode()
                        && let Ok(r) = fx::EffectRecipe::decode(value.as_bytes())
                    {
                        w.extra = r.seed.to_string();
                    }
                    if let Some(p) = &mut w.gallery.preview {
                        p.playing = false;
                    }
                    if w.pane == "generate" {
                        w.pane = "recipe".into();
                    } else if w.pane == "fluid" {
                        w.pane = "medium".into();
                    }
                }
                w.maintenance.draft = None;
                w.mapping = None;
                w.message.clear();
            }
            "work-query" => {
                w.query = value.into();
                w.page = 0;
                w.filter(None);
                self.focus_changed()?;
            }
            "work-value" | "work-extra" => {
                w.mapping = None;
                w.invalidate();
                if key == "work-value" {
                    if w.value != value {
                        if w.tab == Some(Tab::Motion) && w.pane.is_empty() {
                            let target = w.motion.as_ref().map(|t| t.target.key());
                            w.motion = None;
                            w.reference = None;
                            if w.facet == 1 {
                                w.facet = 0;
                                w.query.clear();
                                w.page = 0;
                                self.relist()?;
                                if let Some(k) = target {
                                    self.work.focus_key(&k)?;
                                }
                            }
                        } else if w.tab == Some(Tab::Monitor) {
                            w.monitor = None;
                            w.facet = 0;
                        }
                    }
                    self.work.value = value.into();
                } else {
                    w.extra = value.into();
                    if w.gallery_mode() && !w.fluid_mode() && w.pane == "generate" {
                        w.pane = "recipe".into();
                        if let Some(p) = &mut w.gallery.preview {
                            p.playing = false;
                        }
                    }
                    if w.live.device {
                        w.live.drain = 4;
                    }
                }
                self.relist()?;
            }
            "work-pick" | "work-mark" => {
                let id = if let Some(id) = w.results.iter().find(|&&i| w.rows[i].key == value) {
                    *id
                } else {
                    let mut hits = w.results.iter().filter(|&&i| w.rows[i].title == value);
                    let first = *hits
                        .next()
                        .ok_or_else(|| format!("No matching row '{value}'"))?;
                    if hits.next().is_some() {
                        return Err(format!(
                            "Multiple rows named '{value}'. Use the exact key from a report."
                        ));
                    }
                    first
                };
                return self.select_work(id, key == "work-mark");
            }
            "work-do" => return self.work_command(&format!("work-{value}"), 0),
            "work-field" => {
                self.pick_batch_field(value)?;
                self.relist()?;
            }
            "work-seek" => return self.work_command("work-seek", value.parse().map_err(err)?),
            _ => return Err(format!("Unknown production setting {key}")),
        }
        Ok(())
    }
}
