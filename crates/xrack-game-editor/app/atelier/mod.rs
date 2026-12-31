//! Desktop shell shared by the standalone editor and Studio's atelier command.
mod curves;
mod demos;
mod effect;
mod event_input;
mod fields;
mod flow_paint;
mod lamps;
mod motion;
mod objects;
mod panel;
mod paths;
mod pose;
mod production;
mod rupture;
mod session;
mod skin;
mod stamps;
#[cfg(all(test, feature = "atelier_tests"))]
mod tests;
mod tile_art;
mod tiles;
mod wet;
mod workshop;

use atelier_ui::{AtelierDesk, FormValue, FxCard, FxPort, Metric, PanelItem, StrokeDot};
use clap::{Args, ValueEnum};
use session::Session;
use std::{
    cell::RefCell,
    collections::{BTreeMap, BTreeSet},
    fmt::Write as _,
    path::{Path, PathBuf},
    rc::Rc,
    sync::atomic::{AtomicU64, Ordering},
};
use xrack::{
    effects::{self, art as view},
    game::{art2d as art, vfx as fx},
};
use xrack_game_editor::atelier::{
    self, art as sprites,
    graph::{self, GraphEditor, Page},
    history::History,
    tiled,
    timeline::{Command, PauseOn, Timeline},
};
use xrack_runtime::{Color, SceneScope};
type Result<T> = std::result::Result<T, String>;

#[derive(Clone, Copy, Debug, Default, ValueEnum, PartialEq)]
pub enum Sample {
    #[default]
    Aurora,
    Comet,
    Fracture,
    Cascade,
    Tank,
    Reservoir,
    Tide,
    Fire,
    Skin,
    Map,
    Stage,
}

#[derive(Clone, Copy, Debug, clap::ValueEnum)]
pub enum Profile {
    Desktop,
    MobileCompute,
    MobileCpu,
}
impl Profile {
    fn limits(self) -> fx::Limits {
        match self {
            Self::Desktop => fx::Limits::desktop(),
            Self::MobileCompute => fx::Limits::mobile(true),
            Self::MobileCpu => fx::Limits::mobile(false),
        }
    }
}
#[derive(Args, Debug)]
pub struct Options {
    /// Target layout for both the preview and the published simulation.
    #[arg(long, value_enum)]
    pub profile: Option<Profile>,
    /// Open an effect, stage, sprite, water recipe or tiled world.
    #[arg(long)]
    pub source: Option<PathBuf>,
    /// Apply an inspector edit such as layer/rate=40. Use --save-as to persist edits.
    /// Use work=monitor, work=motion or work=space for read-only inspection.
    #[arg(long = "set", value_name = "PROPERTY=VALUE", conflicts_with = "sheet")]
    pub edits: Vec<String>,
    /// Initial display language. Leave empty to follow the system.
    #[arg(long)]
    pub locale: Option<String>,
    /// Root for project indexing, map references and shared skill owners.
    #[arg(long)]
    pub root: Option<PathBuf>,
    #[arg(long, value_enum, default_value = "aurora")]
    pub sample: Sample,
    /// Start a 3D projection of the same stage.
    #[arg(long)]
    pub world: bool,
    /// Simulation time in fixed ticks.
    #[arg(long, default_value_t = 127)]
    pub tick: u64,
    /// Trace this particle and compare the committed renderer output to the reference.
    #[arg(long, value_name = "INDEX", conflicts_with = "sheet")]
    pub inspect_slot: Option<usize>,
    /// Freeze the current terrain lighting and publish a separate probe page.
    #[arg(long)]
    pub bake_light: bool,
    /// Bake just the editable region for streamed worlds.
    #[arg(long, conflicts_with = "bake_light")]
    pub bake_section: bool,
    /// Export the active sprite layer as a reusable material asset.
    #[arg(long)]
    pub material: Option<PathBuf>,
    /// Check a document and print a JSON summary without opening a window.
    #[arg(long)]
    pub check: bool,
    /// Save editable source. This is separate from cooked pages.
    #[arg(long)]
    pub save_as: Option<PathBuf>,
    /// Write an external .xratlas, .xrworld, .xrwater or .xrstage bundle.
    #[arg(long)]
    pub export: Option<PathBuf>,
    /// Save a graph recording (.xrsim) or a complete stage take (.xrtake).
    #[arg(long)]
    pub cache: Option<PathBuf>,
    /// Load a recording made for this graph before rendering.
    #[arg(long)]
    pub replay: Option<PathBuf>,
    /// Inspect a baked view from this graph with the portable renderer.
    #[arg(long,conflicts_with_all=["replay","export","cache"])]
    pub sheet: Option<PathBuf>,
    /// Set the number of baked frames.
    #[arg(long, default_value_t = 32)]
    pub frames: u32,
    #[arg(long, default_value_t = 3)]
    pub stride: u32,
    /// Capture an offscreen studio window to PNG.
    #[arg(long)]
    pub snapshot: Option<PathBuf>,
    /// Open the window after checking, saving or exporting.
    #[arg(long)]
    pub edit: bool,
}

/// Studio must not save a document merely because a tool was opened.
pub(super) fn inspection(command: &str) -> bool {
    let Some((k, v)) = command.split_once('=') else {
        return false;
    };
    match k {
        "stage-context" | "stage-filter" | "stage-item" | "work" | "work-report" | "work-query"
        | "work-pick" | "work-mark" | "work-value" | "work-extra" | "work-seek" | "work-field"
        | "work-copy" | "work-list" | "work-measure" | "work-code" | "work-open-recipes"
        | "work-save-recipe" => true,
        "work-do" => matches!(
            v,
            "all"
                | "none"
                | "capture"
                | "mode"
                | "facet"
                | "open"
                | "tab"
                | "run"
                | "link"
                | "cancel"
                | "open-asset"
                | "analyze"
                | "machine"
                | "retarget"
                | "sequencer"
                | "wrap-states"
                | "layer-states"
                | "inspect-map"
                | "append-section"
                | "stop-action"
                | "generate"
                | "fluid"
                | "vary"
                | "edit-fx"
                | "preview-fx"
                | "plus-jet"
                | "plus-lamp"
                | "change-integrator"
                | "audit-fluid"
                | "hide-field"
                | "tune"
                | "catalog"
                | "exchange"
                | "repair"
                | "recook"
                | "auto-link"
                | "pair-link"
                | "check-disk"
                | "clear-draft"
                | "publish-disk"
                | "undo-disk"
                | "redo-disk"
                | "drill"
                | "up"
                | "peak"
                | "issue"
                | "solo"
                | "show-all"
                | "device"
                | "graph"
                | "wgsl"
                | "data"
                | "new-def"
                | "reload-def"
                | "stream"
                | "multi"
                | "arm"
                | "port"
                | "counters"
                | "probe"
                | "live"
                | "freeze"
                | "gpu-pin"
                | "reset-device"
                | "pin"
                | "at-pin"
                | "previous-stop"
                | "next-stop"
                | "step-back"
                | "step-next"
                | "locate"
                | "preview"
                | "original"
                | "proposed"
                | "discard"
                | "invert"
                | "impact"
                | "dependencies"
                | "refresh"
                | "rescan"
                | "owner"
                | "center"
                | "sample"
                | "tree"
                | "enter"
                | "back"
                | "prev"
                | "next"
                | "close"
        ),
        _ => false,
    }
}
fn err(e: impl std::fmt::Display) -> String {
    e.to_string()
}
fn folder(path: &Path) -> &Path {
    path.parent()
        .filter(|v| !v.as_os_str().is_empty())
        .unwrap_or(Path::new("."))
}
fn required(file: &Path, extension: &str) -> Result<()> {
    if file.extension().is_none_or(|s| s != extension) {
        return Err(format!("Choose an output ending in .{extension}"));
    }
    Ok(())
}
fn name(path: &Path) -> String {
    path.file_name()
        .unwrap_or_default()
        .to_string_lossy()
        .into_owned()
}
fn registration(kind: &str) -> String {
    static GENERATION: AtomicU64 = AtomicU64::new(1);
    format!(
        "atelier/{kind}/{}",
        GENERATION.fetch_add(1, Ordering::Relaxed)
    )
}
fn scale([x, y]: art::Point, s: f32) -> art::Point {
    [x * s, y * s]
}
fn translate([x, y]: art::Point, [u, v]: art::Point) -> art::Point {
    [x + u, y + v]
}
fn difference([x, y]: art::Point, [u, v]: art::Point) -> art::Point {
    [x - u, y - v]
}
fn metric(kind: &str, a: impl ToString, b: impl ToString, c: impl ToString) -> Metric {
    Metric {
        kind: kind.to_owned(),
        a: a.to_string(),
        b: b.to_string(),
        c: c.to_string(),
    }
}
fn note(kind: &str) -> Metric {
    metric(kind, "", "", "")
}
fn item(
    id: usize,
    title: impl Into<String>,
    extra: impl Into<String>,
    active: bool,
    tone: u32,
) -> PanelItem {
    PanelItem {
        id: id as i64,
        topic: String::new(),
        sockets: 0,
        title: title.into(),
        detail: extra.into(),
        active,
        tone: Color(tone),
    }
}
fn tool(id: usize, topic: &str, active: bool, tone: u32) -> PanelItem {
    PanelItem {
        topic: topic.into(),
        ..item(id, "", "", active, tone)
    }
}
fn field(key: impl Into<String>, title: impl Into<String>, value: impl ToString) -> FormValue {
    let key = key.into();
    let ordinal = |s: &str| s.parse::<i64>().unwrap_or_default().saturating_add(1);
    let (topic, number) = match key.split('/').collect::<Vec<_>>().as_slice() {
        ["node", "inputs", i, "Value"] => ("input-value".into(), ordinal(i)),
        ["node", "inputs", i] => ("input-binding".into(), ordinal(i)),
        ["node", "kind", "Curve", i, field] => (format!("key-{field}"), ordinal(i)),
        ["graph", "links", _, name] => (format!("link-{name}"), 0),
        ["graph", "parameters", ..] if key != "graph/parameters" => (String::new(), 0),
        _ => (key.replace('/', "-"), 0),
    };
    FormValue {
        topic,
        ordinal: number,
        editable: !key.is_empty(),
        key,
        title: title.into(),
        content: value.to_string(),
    }
}
fn line(out: &mut String, [x, y]: art::Point, [u, v]: art::Point) {
    let _ = write!(out, "M{x:.2} {y:.2} L{u:.2} {v:.2} ");
}
fn connect(out: &mut String, [x, y]: art::Point, [u, v]: art::Point) {
    let offset = ((u - x) * 0.48).max(18.);
    let _ = write!(
        out,
        "M{x:.2} {y:.2} C{:.2} {y:.2} {:.2} {v:.2} {u:.2} {v:.2} ",
        x + offset,
        u - offset
    );
}

fn capture(ui: AtelierDesk, path: &Path, state: &Session) -> Result<()> {
    use xrack_renderer_wgpu::{Renderer, preview::PreviewScene};
    required(path, "png")?;
    let mut renderer = pollster::block_on(Renderer::new(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))
    .map_err(err)?;
    let weak = ui.as_weak();
    let mut scene = PreviewScene::new(Box::new(ui));
    let mut frame = scene.snapshot_at_scale(&mut renderer, 1).map_err(err)?;
    if state.needs_probe() {
        let mut window = weak.upgrade().ok_or("Inspector window closed")?;
        state.effect.probe(&mut window)?;
        if window.get_probe_pending() {
            // This is an offline capture. The interactive host polls asynchronously.
            renderer
                .device
                .poll(wgpu::PollType::wait_indefinitely())
                .map_err(err)?;
            state.effect.probe(&mut window)?;
        }
        if window.get_probe_pending() {
            return Err("No committed renderer sample for this frame".into());
        }
        frame = scene.snapshot_at_scale(&mut renderer, 1).map_err(err)?;
    }
    let mut png = Vec::new();
    if state.work.active() {
        state.release_measurement();
    }
    frame.write_png(&mut png).map_err(err)?;
    atelier::publish(path, &png)
}
pub fn run(options: &Options) -> Result<()> {
    let mut state = Session::new(options)?;
    for edit in &options.edits {
        let (key, value) = edit.split_once('=').ok_or("Use --set PROPERTY=VALUE")?;
        // Resolve an explicit preview before applying any edits or replay.
        if key != "stage-context" || state.mode != session::Mode::Stage {
            state.property(key, value)?;
        }
    }
    if state.mode == session::Mode::Effect && !options.edits.is_empty() {
        state.effect.synchronize()?;
    }
    if let Some(slot) = options.inspect_slot {
        if state.mode != session::Mode::Effect {
            return Err("Choose an effect to inspect a particle slot".into());
        }
        state.effect.watch(slot)?;
        state.inspect = true;
    }
    if options.bake_section {
        if state.mode != session::Mode::Map {
            return Err("Select a map before baking a region".into());
        }
        state.map.bake_section()?;
    }
    if options.bake_light {
        if state.mode != session::Mode::Map {
            return Err("Select a tile world to export a light map".into());
        }
        state.map.pose(state.tick, &mut AtelierDesk::new())?;
        state.map.bake_light()?;
    }
    if let Some(file) = &options.material {
        if state.mode != session::Mode::Skin {
            return Err("Choose a sprite layer to export a material".into());
        }
        state.skin.save_material(file)?;
    }
    if options.check
        && state.mode == session::Mode::Stage
        && options.save_as.is_none()
        && options.export.is_none()
    {
        state.production.player.plan.preflight()?;
    }
    if let Some(path) = &options.save_as {
        state.save(path)?;
    }
    if let Some(path) = &options.export {
        state.export(path, options.frames, options.stride)?;
    }
    if let Some(path) = &options.cache {
        state.cache(path)?;
    }
    let warnings = match state.mode {
        session::Mode::Skin => state.skin.warnings(),
        session::Mode::Map => &state.map.source.warnings,
        _ => &[] as &[String],
    };
    for warning in warnings {
        eprintln!("Atelier: {warning}");
    }
    if options.check {
        println!(
            "{}",
            serde_json::to_string_pretty(&state.summary()).map_err(err)?
        );
    }
    let live = options.edit
        || (!options.check
            && options.snapshot.is_none()
            && options.save_as.is_none()
            && options.material.is_none()
            && options.export.is_none()
            && options.cache.is_none());
    if let Some(path) = &options.snapshot {
        let mut ui = AtelierDesk::new();
        state.language(&mut ui)?;
        ui.set_playing(false);
        state.publish(&mut ui, true)?;
        capture(ui, path, &state)?;
    }
    if live {
        let (ui, _scope) = session::mount(state)?;
        xrack_platform_winit::run(ui)?;
    }
    Ok(())
}
