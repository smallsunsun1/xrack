//! Authoring tools edit a local proposal. The game validates it and returns
//! a replacement scene through the same history path as inspector edits.
use super::{
    ConnectedPlayer, Request, Workspace,
    wire::{invalid, scene::Action},
};
use std::io;
use xrack_game::{
    animation::{AnimationLayers, LayerTrack},
    map::WorldMap,
    physics::{Area2D, Shape2D},
};

fn coordinate<T: TryFrom<i64>>(v: f64) -> io::Result<T> {
    if !v.is_finite() {
        return Err(invalid("Expected a finite tool value"));
    }
    T::try_from(v.round() as i64).map_err(|_| invalid("Tool value out of range"))
}
impl Workspace {
    pub(super) fn design(&mut self, ui: &mut ConnectedPlayer, cmd: &str) -> io::Result<()> {
        if cmd == "tool-cancel" {
            ui.set_tool_mode(0);
            ui.set_notice(String::new());
            ui.set_failed(false);
            return Ok(());
        }
        if !ui.get_standard_tools()
            || !ui.get_paused()
            || ui.get_live()
            || self.pending.is_some()
            || !self.commands.is_empty()
            || ui.get_selection_size() != 1
        {
            return Err(invalid("Pause the game and select one scene object"));
        }
        let member = self
            .outliner
            .selected()
            .ok_or_else(|| invalid("Select an object"))?;
        let map = WorldMap::from_tiled(&self.document.bytes)?;
        if cmd == "detector" {
            let area =
                super::studio::play::read::<Area2D>(&map, member, "Area2D").unwrap_or_default();
            let f = area.footprint;
            ui.set_detector_shape(match f.shape {
                Shape2D::Circle => 0,
                Shape2D::Rectangle => 1,
                Shape2D::Capsule => 2,
            });
            ui.set_detector_width(f.width.into());
            ui.set_detector_depth(f.depth.into());
            ui.set_detector_x(f.x.into());
            ui.set_detector_z(f.z.into());
            ui.set_detector_yaw(f.yaw.into());
            let radius = f64::from(f.width.max(f.depth)) * 0.72;
            let scale = (228. / (radius + f64::from(f.x).abs()))
                .min(126. / (radius + f64::from(f.z).abs()));
            ui.set_detector_scale(scale.min(1.0));
            ui.set_tool_mode(2);
        } else if matches!(cmd, "timeline" | "select-layer" | "new-layer") {
            let layers =
                super::studio::play::read::<AnimationLayers>(&map, member, "AnimationLayers")
                    .unwrap_or_default();
            let index = match cmd {
                "new-layer" => layers.tracks.len(),
                "timeline" => 0,
                _ => usize::try_from(ui.get_layer_index()).map_err(|_| invalid("Invalid layer"))?,
            };
            if index >= 16 || index > layers.tracks.len() {
                return Err(invalid("Choose a layer between 1 and 16"));
            }
            let layer = layers
                .tracks
                .get(index)
                .cloned()
                .unwrap_or_else(|| LayerTrack {
                    duration: 60,
                    fade_in: 6,
                    fade_out: 6,
                    ..Default::default()
                });
            if layer.start.saturating_add(layer.duration) > 1200 {
                return Err(invalid("Use the inspector for tracks beyond 1200 ticks"));
            }
            let mut names: Vec<_> = layers
                .tracks
                .iter()
                .enumerate()
                .map(|(i, t)| format!("{}   ·   {}", i + 1, t.clip))
                .collect();
            if index == names.len() {
                names.push(format!("+   {}", layer.clip));
            }
            ui.set_layer_names(names);
            ui.set_layer_index(index as i64);
            ui.set_existing_layer(index < layers.tracks.len());
            ui.set_clip_name(layer.clip);
            ui.set_clip_start(layer.start.into());
            ui.set_clip_duration(layer.duration.into());
            ui.set_clip_fade_in(layer.fade_in.into());
            ui.set_clip_fade_out(layer.fade_out.into());
            ui.set_clip_weight(layer.weight.into());
            ui.set_scrub_tick(ui.get_tick().clamp(0, 1200) as f64);
            ui.set_tool_mode(1);
        } else if cmd == "scrub" && ui.get_tool_mode() == 1 {
            let tick: u32 = coordinate(ui.get_scrub_tick())?;
            if tick > 1200 {
                return Err(invalid("Preview is limited to 1200 ticks"));
            }
            self.commands.push_back(Request::Scrub {
                world: self.outliner.world,
                tick,
            });
            ui.set_tool_mode(0);
        } else if matches!(cmd, "delete-layer" | "tool-apply") {
            let action = match ui.get_tool_mode() {
                1 => {
                    let index = coordinate(ui.get_layer_index() as f64)?;
                    let remove = cmd == "delete-layer";
                    let clip = ui.get_clip_name();
                    let start: u32 = coordinate(ui.get_clip_start())?;
                    let duration: u32 = coordinate(ui.get_clip_duration())?;
                    let fade_in: u32 = coordinate(ui.get_clip_fade_in())?;
                    let fade_out: u32 = coordinate(ui.get_clip_fade_out())?;
                    if !remove
                        && (clip.trim().is_empty()
                            || start.saturating_add(duration) > 1200
                            || duration == 0 && fade_out > 0
                            || duration > 0 && fade_in.saturating_add(fade_out) > duration)
                    {
                        return Err(invalid("Check the clip name, start, duration and fades"));
                    }
                    self.outliner.prefer("AnimationLayers".into());
                    Action::EditLayer {
                        index,
                        clip,
                        start,
                        duration,
                        fade_in,
                        fade_out,
                        weight: coordinate(ui.get_clip_weight())?,
                        remove,
                    }
                }
                2 if cmd == "tool-apply" => {
                    self.outliner.prefer("Area2D".into());
                    Action::EditDetector {
                        shape: coordinate(ui.get_detector_shape() as f64)?,
                        width: coordinate(ui.get_detector_width())?,
                        depth: coordinate(ui.get_detector_depth())?,
                        x: coordinate(ui.get_detector_x())?,
                        z: coordinate(ui.get_detector_z())?,
                        yaw: coordinate(ui.get_detector_yaw())?,
                    }
                }
                _ => return Err(invalid("No active editor")),
            };
            let request = self
                .outliner
                .author(ui, action)
                .ok_or_else(|| invalid("Missing editable selection"))?;
            self.commands.push_back(request);
            ui.set_tool_mode(0);
        } else {
            return Ok(());
        }
        ui.set_notice(String::new());
        ui.set_failed(false);
        Ok(())
    }
}
