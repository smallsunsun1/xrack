//! Reproducible Studio snapshots use the same .xr root, simulated ticks and
//! GPU pipeline as the desktop host. No editor preferences are written.
mod profile;
mod sequence;
#[cfg(test)]
mod tests;
mod trace;
use super::studio;
use std::{
    fs,
    io::{self, Write},
    path::{Path, PathBuf},
};
use xrack_game::scenes::SceneCatalog;
use xrack_renderer_wgpu::{Renderer, preview::PreviewScene};
use xrack_runtime::{Component, ComponentExt};

#[derive(Clone, Copy, clap::ValueEnum, PartialEq, Eq)]
enum View {
    Play,
    PlaySettings,
    SceneFiles,
    Animation,
    MotionRegions,
    MotionTransition,
    MotionPlayback,
    Variables,
    Groups,
    ProjectGroups,
    Replay,
    Scene,
    Flat,
    Atlas,
    Sprite,
    Layers,
    Clips,
    Timing,
    Data,
    Inputs,
    Collision,
    Character,
    Probe,
    Filters,
    Dialogue,
    Content,
    Sounds,
}

#[derive(clap::Args)]
pub(super) struct Options {
    #[arg(long)]
    project: PathBuf,
    /// New PNG file, or a new directory when using --frames.
    #[arg(long)]
    output: PathBuf,
    #[arg(long, value_enum, default_value = "play")]
    view: View,
    /// Zero-based scene. Defaults to the recording's scene or project entry.
    #[arg(long)]
    scene: Option<u16>,
    /// Scene object to inspect in an animation, script, character or collision panel.
    #[arg(long)]
    actor: Option<u32>,
    /// Choose an outgoing transition source, or travel before a motion-playback snapshot.
    #[arg(long,value_parser=clap::value_parser!(u32).range(1..))]
    motion_state: Option<u32>,
    /// Show collision shapes and contact normals in the selected viewport.
    #[arg(long)]
    collisions: bool,
    /// First image tick. Defaults to 0, or one stride with audio.
    #[arg(long,value_parser=clap::value_parser!(u32).range(0..=36000))]
    ticks: Option<u32>,
    /// Write audio.wav with one mixed stereo block per simulation step.
    #[arg(long, requires = "frames")]
    audio: bool,
    /// Include trace.jsonl with actor state and events for intervening steps.
    #[arg(long, requires = "frames")]
    trace: bool,
    /// Export a local frame inspector with ECS, GPU upload and timing data.
    #[arg(long, requires = "frames")]
    profile: bool,
    /// Export a sequence with numbered PNGs and a timing manifest.
    #[arg(long,value_parser=clap::value_parser!(u32).range(1..=36001))]
    frames: Option<u32>,
    /// Fixed simulation steps between exported frames.
    #[arg(long,requires="frames",default_value_t=1,value_parser=clap::value_parser!(u32).range(1..=36000))]
    stride: u32,
    /// Use recorded local controls. Replay view also displays Studio's replay toolbar.
    #[arg(long)]
    replay: Option<PathBuf>,
    /// Exact output density. The command fails if the adapter cannot fit the full image.
    #[arg(long,default_value_t=1,value_parser=clap::value_parser!(u8).range(1..=4))]
    scale: u8,
    #[arg(long,default_value="en-US",value_parser=["en-US","zh-CN"])]
    locale: String,
}

pub(super) fn renderer() -> io::Result<Renderer> {
    pollster::block_on(Renderer::new(
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
        None,
    ))
    .map_err(io::Error::other)
}

pub(super) fn validate(png: &[u8]) -> io::Result<[u32; 2]> {
    let image = xrack_assets::decode_png(png).map_err(io::Error::other)?;
    validate_pixels(image.size, &image.rgba)
}

fn validate_pixels(size: [u32; 2], rgba: &[u8]) -> io::Result<[u32; 2]> {
    let (pixels, tail) = rgba.as_chunks::<4>();
    if size.contains(&0)
        || !tail.is_empty()
        || u64::from(size[0]) * u64::from(size[1]) != pixels.len() as u64
        || pixels.iter().all(|p| p[3] == 0)
    {
        return Err(io::Error::other(
            "Invalid or fully transparent Studio frame",
        ));
    }
    Ok(size)
}

// Inspect the GPU output directly. Decoding the PNG again would enforce
// the smaller asset import limit on an otherwise valid offline capture.
fn export_frame(
    preview: &mut PreviewScene,
    renderer: &mut Renderer,
    scale: u8,
    png: &mut Vec<u8>,
) -> io::Result<[u32; 2]> {
    let frame = preview
        .snapshot_at_scale(renderer, scale)
        .map_err(io::Error::other)?;
    let size = validate_pixels([frame.width, frame.height], &frame.rgba)?;
    png.clear();
    frame.write_png(png).map_err(io::Error::other)?;
    Ok(size)
}

/// Select the same scene by stable name for video and audio, including
/// projects whose catalog was reordered after the recording was made.
pub(super) fn scene_index(
    catalog: &SceneCatalog,
    requested: Option<u16>,
    recording: Option<&studio::play::ActionReplay>,
) -> io::Result<usize> {
    let recorded = recording
        .map(|tape| {
            catalog
                .names()
                .iter()
                .position(|s| s == tape.scene())
                .ok_or_else(|| io::Error::other("Recorded scene is missing from the project"))
        })
        .transpose()?;
    let index = requested
        .map(usize::from)
        .or(recorded)
        .unwrap_or(catalog.entry());
    if index >= catalog.names().len() || recorded.is_some_and(|id| index != id) {
        return Err(io::Error::other("Select the matching scene in the project"));
    }
    Ok(index)
}

fn check(s: &studio::Studio) -> io::Result<()> {
    if s.get_failed() {
        Err(io::Error::other(s.get_notice()))
    } else {
        Ok(())
    }
}
fn advance(ui: &mut studio::Studio, steps: u32, target: u32) -> io::Result<()> {
    for _ in 0..steps {
        ui.invoke_action("tick".into());
        check(ui)?;
    }
    if ui.get_play_tick() != i64::from(target) {
        return Err(io::Error::other(
            "Simulation stopped before the requested tick",
        ));
    }
    Ok(())
}

fn require_new(path: &Path) -> io::Result<()> {
    match path.symlink_metadata() {
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(e),
        Ok(_) => Err(io::Error::new(
            io::ErrorKind::AlreadyExists,
            "Choose a new output path",
        )),
    }
}

impl Options {
    fn first_tick(&self) -> u32 {
        self.ticks
            .unwrap_or(if self.audio { self.stride } else { 0 })
    }
    fn last_tick(&self) -> io::Result<u32> {
        if self.actor.is_some()
            && !matches!(
                self.view,
                View::Collision
                    | View::Probe
                    | View::Filters
                    | View::Character
                    | View::Animation
                    | View::MotionRegions
                    | View::MotionTransition
                    | View::MotionPlayback
                    | View::Variables
                    | View::Groups
                    | View::ProjectGroups
            )
        {
            return Err(io::Error::other(
                "Choose a script, group, motion, character or collision view to inspect an actor",
            ));
        }
        if self.collisions && !matches!(self.view, View::Scene | View::Flat | View::Replay) {
            return Err(io::Error::other(
                "Collision overlays require scene, flat or replay view",
            ));
        }
        if self.motion_state.is_some()
            && !matches!(self.view, View::MotionPlayback | View::MotionTransition)
        {
            return Err(io::Error::other(
                "Use --motion-state with --view motion-playback or motion-transition",
            ));
        }
        if !matches!(self.view, View::Play | View::Replay)
            && ((self.ticks.is_some()
                && !matches!(
                    self.view,
                    View::Variables | View::MotionPlayback | View::Groups
                ))
                || self.replay.is_some()
                || self.frames.is_some())
        {
            return Err(io::Error::other(
                "Use play or replay for sequences and recordings, or variables, groups and motion-playback for a fixed tick",
            ));
        }
        if self.view == View::Replay && self.replay.is_none() {
            return Err(io::Error::other("Replay view requires --replay FILE"));
        }
        if self.audio && self.first_tick() < self.stride {
            return Err(io::Error::other(
                "The first image with audio must be at least one stride into the simulation",
            ));
        }
        require_new(&self.output)?;
        if self.frames.is_none()
            && self
                .output
                .extension()
                .is_none_or(|ext| !ext.eq_ignore_ascii_case("png"))
        {
            return Err(io::Error::other("Choose a new PNG output file"));
        }
        self.frames
            .unwrap_or(1)
            .checked_sub(1)
            .and_then(|n| n.checked_mul(self.stride))
            .and_then(|dt| self.first_tick().checked_add(dt))
            .filter(|tick| *tick <= 36000)
            .ok_or_else(|| io::Error::other("Capture must finish by tick 36000"))
    }
    pub(super) fn capture(&self, profile: studio::GameProfile) -> io::Result<()> {
        let last = self.last_tick()?;
        let (mut ui, _scope, capture) =
            studio::open_project_for_capture(&self.project, profile, self.audio)?;
        let catalog = capture.catalog();
        let recording = self
            .replay
            .as_deref()
            .map(studio::play::ActionReplay::read)
            .transpose()?;
        let index = scene_index(catalog, self.scene, recording.as_ref())?;
        let locale = xrack_runtime::LocaleContext::default();
        locale.set_locale(&self.locale).map_err(io::Error::other)?;
        ui.set_locale_context(locale.clone());
        if index != catalog.entry() {
            ui.invoke_send("open-scene".into(), index as f64, 0., 0., 0.);
            check(&ui)?;
        }
        ui.invoke_action(
            if matches!(self.view, View::Scene | View::Play | View::Replay) {
                "model"
            } else {
                "flat"
            }
            .into(),
        );
        check(&ui)?;
        match self.view {
            View::Play | View::Replay => {
                ui.invoke_action("play".into());
                check(&ui)?;
                if let Some(tape) = recording {
                    if last > tape.ticks() {
                        return Err(io::Error::other(
                            "Capture step exceeds the recording length",
                        ));
                    }
                    capture.replay(&mut ui, tape)?;
                    check(&ui)?;
                }
                ui.set_player(self.view == View::Play);
                if self.frames.is_none() {
                    advance(&mut ui, last, last)?;
                }
            }
            View::Atlas | View::Sprite | View::Layers | View::Clips | View::Timing => {
                ui.set_tile_edit(true);
                ui.invoke_action("atlas-open".into());
                check(&ui)?;
                if self.view != View::Atlas {
                    ui.invoke_send(
                        "atlas-tab".into(),
                        match self.view {
                            View::Layers => 2.,
                            View::Clips | View::Timing => 3.,
                            _ => 1.,
                        },
                        0.,
                        0.,
                        0.,
                    );
                    check(&ui)?;
                    if self.view == View::Timing {
                        ui.invoke_send("atlas-frame-open".into(), 0., 0., 0., 0.);
                        check(&ui)?;
                    }
                }
            }
            View::Data
            | View::Dialogue
            | View::Inputs
            | View::Collision
            | View::Probe
            | View::Filters
            | View::Character => {
                ui.invoke_data_action("open".into(), 0, String::new());
                check(&ui)?;
                if self.view == View::Dialogue {
                    ui.invoke_data_action("story".into(), 0, String::new());
                    check(&ui)?;
                }
                if self.view == View::Inputs {
                    ui.invoke_data_action("inputs".into(), 0, String::new());
                    check(&ui)?;
                }
                if self.view == View::Character {
                    ui.invoke_data_action(
                        "character".into(),
                        self.actor.map_or(0, i64::from),
                        String::new(),
                    );
                    check(&ui)?;
                }
                if matches!(self.view, View::Collision | View::Probe | View::Filters) {
                    ui.invoke_data_action(
                        "collision".into(),
                        self.actor.map_or(0, i64::from),
                        String::new(),
                    );
                    check(&ui)?;
                    if matches!(self.view, View::Probe | View::Filters) {
                        ui.invoke_data_action(
                            "collision-tab".into(),
                            if self.view == View::Probe { 2 } else { 3 },
                            String::new(),
                        );
                        check(&ui)?;
                    }
                }
            }
            View::Content | View::Sounds => {
                ui.set_drawer(true);
                if self.view == View::Sounds {
                    ui.set_content_filter(6);
                } else if ui.get_texture_count() > 0 {
                    ui.set_content_filter(5);
                }
                ui.invoke_action("content-search".into());
                check(&ui)?;
            }
            View::Groups | View::ProjectGroups => {
                if let Some(id) = self.actor {
                    ui.invoke_send("select".into(), id.into(), 0., 0., 0.);
                    check(&ui)?;
                    if ui.get_focus_id() != id as i64 {
                        return Err(io::Error::other("Unknown scene group member"));
                    }
                }
                if let Some(ticks) = self.ticks {
                    ui.invoke_action("play".into());
                    check(&ui)?;
                    advance(&mut ui, ticks, ticks)?;
                }
                ui.invoke_action("groups-open".into());
                check(&ui)?;
                if !ui.get_scene_groups_open() {
                    return Err(io::Error::other("Scene groups did not open"));
                }
                if self.view == View::ProjectGroups {
                    ui.invoke_action("groups-project".into());
                    check(&ui)?;
                    if !ui.get_group_project() {
                        return Err(io::Error::other("Project group directory did not open"));
                    }
                }
            }
            View::Animation
            | View::MotionRegions
            | View::MotionTransition
            | View::MotionPlayback
            | View::Variables => {
                if let Some(id) = self.actor {
                    ui.invoke_send("select".into(), f64::from(id), 0., 0., 0.);
                    check(&ui)?;
                    if ui.get_focus_id() != i64::from(id) {
                        return Err(io::Error::other("Unknown animation actor"));
                    }
                }
                if self.view == View::Variables {
                    ui.invoke_action("xr-open".into());
                    check(&ui)?;
                    if !ui.get_xr_attached() {
                        return Err(io::Error::other("Select an actor with an XRack component"));
                    }
                    if let Some(ticks) = self.ticks {
                        ui.invoke_action("play".into());
                        check(&ui)?;
                        advance(&mut ui, ticks, ticks)?;
                    }
                    ui.set_xr_palette(true);
                    ui.set_xr_mode(6);
                    ui.invoke_action("xr-search".into());
                    check(&ui)?;
                    if ui.get_panel() != 10 || ui.get_xr_fields().is_empty() {
                        return Err(io::Error::other(
                            "Select an actor with editable scalar properties",
                        ));
                    }
                } else {
                    ui.invoke_send("panel".into(), 4., 0., 0., 0.);
                    check(&ui)?;
                }
                if matches!(self.view, View::MotionPlayback | View::MotionTransition) {
                    ui.invoke_action("graph-open".into());
                    check(&ui)?;
                    if !ui.get_graph_attached() {
                        return Err(io::Error::other("Choose an actor with an animation graph"));
                    }
                    if self.view == View::MotionPlayback {
                        ui.invoke_action("play".into());
                        check(&ui)?;
                    } else {
                        ui.set_edge_editor(true);
                    }
                    if let Some(node) = self.motion_state {
                        ui.invoke_send("graph-node".into(), node.into(), 0., 0., 0.);
                        check(&ui)?;
                    }
                    if self.view == View::MotionTransition {
                        ui.invoke_action("graph-wire".into());
                        check(&ui)?;
                    } else {
                        if self.motion_state.is_some() {
                            ui.invoke_action("motion-travel".into());
                            check(&ui)?;
                        }
                        advance(&mut ui, last, last)?;
                    }
                }
                if self.view == View::MotionRegions {
                    ui.invoke_action("motion-region-open".into());
                    check(&ui)?;
                    if !ui.get_motion_regions_open() {
                        return Err(io::Error::other("Choose an actor with an animation graph"));
                    }
                }
            }
            View::SceneFiles => {
                ui.invoke_send("panel".into(), 1., 0., 0., 0.);
                check(&ui)?;
                ui.invoke_action("scene-file-open".into());
                check(&ui)?;
                if !ui.get_organizing_scene() {
                    return Err(io::Error::other("Scene organizer did not open"));
                }
            }
            View::PlaySettings => {
                ui.invoke_send("panel".into(), 1., 0., 0., 0.);
                check(&ui)?;
                ui.invoke_action("play-config-open".into());
                check(&ui)?;
                if !ui.get_play_setup().opened {
                    return Err(io::Error::other("Play settings did not open"));
                }
            }
            View::Flat | View::Scene => {}
        }
        if self.collisions && !ui.get_colliders() {
            ui.invoke_action(
                if ui.get_preview() {
                    "colliders"
                } else {
                    "ground-colliders"
                }
                .into(),
            );
            check(&ui)?;
        }
        if let Some(count) = self.frames {
            return self.render_frames(&capture, index, ui, count, last);
        }
        let component: Box<dyn Component> = if self.view == View::MotionRegions {
            // Mount the same secondary window requested by Studio. Keep its
            // parent and the document scope alive through GPU readback.
            let windows = ui.secondary_windows();
            let [window] = windows.as_deref().unwrap_or_default() else {
                return Err(io::Error::other(
                    "Expected a single animation region window",
                ));
            };
            let child = window
                .mount()
                .ok_or_else(|| io::Error::other("Animation window closed"))?;
            child.set_locale_context(locale);
            child
        } else {
            Box::new(ui)
        };
        let mut gpu = renderer()?;
        let mut preview = PreviewScene::new(component);
        let mut png = Vec::new();
        let [width, height] = export_frame(&mut preview, &mut gpu, self.scale, &mut png)?;
        let mut file = fs::File::create_new(&self.output)?;
        if let Err(e) = file.write_all(&png).and_then(|()| file.sync_all()) {
            let _ = fs::remove_file(&self.output);
            return Err(e);
        }
        println!(
            "{}",
            serde_json::json!({"width":width,"height":height,"ticks":last,"path":self.output})
        );
        Ok(())
    }
}
