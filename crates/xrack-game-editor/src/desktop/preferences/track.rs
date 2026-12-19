//! Camera blocking runs on its own 30 Hz clock. It never advances gameplay
//! or writes the scene. Only key edits are persisted to workspace settings.
use super::{CameraPose, Editor, Studio, invalid};
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, io};
use xrack_game::view::CameraCurve;

const END: u16 = 300;
const MAX_KEYS: usize = 64;

#[derive(Clone, Copy, Serialize, Deserialize)]
pub(super) struct Key {
    pose: CameraPose,
    curve: CameraCurve,
}
pub(super) type Track = BTreeMap<u16, Key>;

fn sample(track: &Track, frame: u16) -> Option<CameraPose> {
    let (&start, key) = track
        .range(..=frame)
        .next_back()
        .or_else(|| track.first_key_value())?;
    let Some((&end, target)) = track.range(frame..).next() else {
        return Some(key.pose);
    };
    if start == end {
        return Some(key.pose);
    }
    key.pose.sample(
        target.pose,
        f64::from(frame - start) / f64::from(end - start),
        key.curve,
    )
}

impl Editor {
    pub(crate) fn local_camera_keys(
        &self,
    ) -> io::Result<BTreeMap<u32, xrack_game::view::cinematic::Shot>> {
        let keys = self
            .prefs
            .tracks
            .get(self.scene_key())
            .filter(|k| !k.is_empty())
            .ok_or_else(|| invalid("No local camera keys"))?;
        Ok(keys
            .iter()
            .map(|(&n, k)| {
                (
                    u32::from(n),
                    xrack_game::view::cinematic::Shot::capture(k.pose, k.curve),
                )
            })
            .collect())
    }
    fn record_key(&mut self, action: &str, frame: u16) -> io::Result<()> {
        let mut prefs = self.prefs.clone();
        let track = prefs.tracks.entry(self.scene_key().to_owned()).or_default();
        match action {
            "record" => {
                if track.len() >= MAX_KEYS && !track.contains_key(&frame) {
                    return Err(invalid("Each scene can store up to 64 camera keys"));
                }
                let curve = track.get(&frame).map_or(CameraCurve::Smooth, |k| k.curve);
                track.insert(
                    frame,
                    Key {
                        pose: self.camera.pose(),
                        curve,
                    },
                );
            }
            "delete" => {
                track
                    .remove(&frame)
                    .ok_or_else(|| invalid("No keyframe here"))?;
                if track.is_empty() {
                    prefs.tracks.remove(self.scene_key());
                }
            }
            "curve" => {
                let key = track
                    .get_mut(&frame)
                    .ok_or_else(|| invalid("Locate a keyframe"))?;
                key.curve = match key.curve {
                    CameraCurve::Smooth => CameraCurve::Linear,
                    CameraCurve::Linear => CameraCurve::Cut,
                    CameraCurve::Cut => CameraCurve::Smooth,
                };
            }
            _ => return Err(invalid("Unsupported camera action")),
        }
        self.persist(prefs)
    }

    pub(crate) fn camera_track(
        &mut self,
        ui: &mut Studio,
        verb: &str,
        frame: f64,
    ) -> io::Result<&'static str> {
        if self.session.is_some()
            || self.peer.is_some()
            || !self.preview
            || ui.get_player()
            || !frame.is_finite()
        {
            return Err(invalid("Return to local mode first 3D Edit view"));
        }
        let mut frame = frame.round().clamp(0., f64::from(END)) as u16;
        let running = ui.get_track_running();
        if verb != "step" {
            ui.set_track_running(false)
        }
        if verb == "open" {
            self.deck.track_origin.get_or_insert(self.camera);
            ui.set_sequencing(true);
            frame = 0;
        } else if !ui.get_sequencing() {
            return Err(invalid("Open the camera track"));
        }
        self.camera_drag = None;
        self.drag = None;
        if matches!(verb, "restore" | "close") {
            if let Some(original) = self.deck.track_origin.take()
                && verb == "restore"
            {
                self.camera = original;
            }
            ui.set_sequencing(false);
            return Ok("Camera preview closed");
        }
        let editing = matches!(verb, "record" | "delete" | "curve");
        if editing {
            self.record_key(verb, frame)?;
        }
        let empty = Track::default();
        let keys = self.prefs.tracks.get(self.scene_key()).unwrap_or(&empty);
        let (&first, &last) = (
            keys.keys().next().unwrap_or(&0),
            keys.keys().next_back().unwrap_or(&0),
        );
        if last > END || keys.len() > MAX_KEYS {
            return Err(invalid("Invalid camera track"));
        }
        if editing || verb == "open" {
            ui.set_track_keys(keys.keys().map(|&key| i64::from(key)).collect());
        }
        let mut seek = false;
        match verb {
            "open" | "record" | "delete" | "curve" => {}
            "seek" => seek = true,
            "next" | "previous" => {
                let to = if verb == "next" {
                    keys.range(frame + 1..).next()
                } else {
                    keys.range(..frame).next_back()
                };
                frame = to.map_or(frame, |(&n, _)| n);
                seek = true;
            }
            "play" if running => return Ok("Camera preview paused"),
            "play" => {
                if keys.len() < 2 {
                    return Err(invalid("Add at least two keyframes"));
                }
                if frame >= last || frame < first {
                    frame = first
                }
                ui.set_track_running(true);
                seek = true;
            }
            "step" if running => {
                frame = frame.min(last);
                if frame == last {
                    ui.set_track_running(false);
                }
                seek = true;
            }
            "step" => return Ok("Camera preview paused"),
            _ => return Err(invalid("Invalid camera action")),
        }
        if seek && !keys.is_empty() {
            let pose = sample(keys, frame).ok_or_else(|| invalid("Invalid camera key"))?;
            if !self.camera.restore(pose) {
                return Err(invalid("Cannot restore camera"));
            }
        }
        ui.set_track_frame(i64::from(frame));
        let key = keys.get(&frame);
        ui.set_on_key(key.is_some());
        ui.set_curve_name(
            key.map_or("Interpolation", |key| match key.curve {
                CameraCurve::Smooth => "Smooth",
                CameraCurve::Linear => "Linear",
                CameraCurve::Cut => "Cut",
            })
            .into(),
        );
        Ok(if ui.get_track_running() {
            "Camera preview · 30 Frame/s"
        } else {
            "Scrub to seek, Position the camera then add a key · Local preview only"
        })
    }
}
