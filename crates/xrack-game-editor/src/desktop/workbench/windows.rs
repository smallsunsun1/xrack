//! Independent native inspectors remain pinned to their original scene object.
//! All edits go through the same map history as the main workbench.
use super::{BenchData, Editor, FieldEdit, Studio, inspect, invalid, play, title};
use std::io;

impl Editor {
    fn pinned_data(&mut self, id: u32, clip: &str, step: i64) -> io::Result<BenchData> {
        let map = self.doc.current();
        let obj = map
            .objects
            .iter()
            .find(|p| p.id == id)
            .ok_or_else(|| invalid("Pinned object deleted"))?;
        let visual = play::visual(map, id);
        let key = visual
            .as_ref()
            .and_then(|v| v.model.key())
            .unwrap_or(&obj.kind);
        let base = self
            .assets
            .get(key)
            .ok_or_else(|| invalid("Only objects with models can be detached"))?;
        let model = self.edited_models.model(map, id, key, base, &self.assets);
        let a = play::appearance(map, id);
        let mut data = BenchData {
            object: id.into(),
            scene: self.levels.index as i64,
            title: title(map, id),
            object_yaw: a.yaw.into(),
            object_scale: a.scale.into(),
            ..Default::default()
        };
        inspect::geometry(map, id, key, Some(&model), &mut data);
        let clips = model.animation_clip_selectors().snapshot();
        if !clips.is_empty() {
            let i = clips.iter().position(|c| c == clip).unwrap_or(0);
            data.clip = clips[(i as i64 + step).rem_euclid(clips.len() as i64) as usize].clone();
            data.duration = model.animation_duration(&data.clip);
        }
        self.material_info(id, map, &mut data);
        Ok(data)
    }

    pub(crate) fn refresh_pins(&mut self, ui: &mut Studio) {
        for (slot, open) in [ui.get_pin_a(), ui.get_pin_b()].into_iter().enumerate() {
            if !open {
                continue;
            }
            let old = if slot == 0 {
                ui.get_view_a()
            } else {
                ui.get_view_b()
            };
            let fresh = (old.scene == self.levels.index as i64
                && self.session.is_none()
                && self.peer.is_none())
            .then(|| self.pinned_data(old.object as u32, &old.clip, 0).ok())
            .flatten();
            match (slot, fresh) {
                (0, Some(data)) => ui.set_view_a(data),
                (_, Some(data)) => ui.set_view_b(data),
                (0, None) => ui.set_pin_a(false),
                (_, None) => ui.set_pin_b(false),
            }
        }
    }

    pub(super) fn pin_action(
        &mut self,
        ui: &mut Studio,
        verb: &str,
        slot: i64,
        value: i64,
    ) -> io::Result<&'static str> {
        if self.peer.is_some() || self.session.is_some() || ui.get_player() {
            return Err(invalid("Detach assets in local edit mode"));
        }
        if verb == "wb-pin" {
            if !matches!(self.bench.mode, 4..=7) || self.selected != self.bench.actor {
                return Err(invalid("Select an object asset"));
            }
            let id = self
                .selected
                .ok_or_else(|| invalid("Select an object first"))?;
            let data = self.pinned_data(id, &ui.get_work_data().clip, 0)?;
            if !ui.get_pin_a() {
                ui.set_view_a(data);
                ui.set_pin_a(true);
            } else if !ui.get_pin_b() {
                ui.set_view_b(data);
                ui.set_pin_b(true);
            } else {
                return Err(invalid("Two editors already open. Close one first"));
            }
            return Ok("Asset detached. Select other objects in the main view");
        }
        let old = match slot {
            0 if ui.get_pin_a() => ui.get_view_a(),
            1 if ui.get_pin_b() => ui.get_view_b(),
            _ => return Err(invalid("Asset window closed")),
        };
        if old.scene != self.levels.index as i64 {
            return Err(invalid("Scene switched"));
        }
        let id = old.object as u32;
        let next = self.pinned_data(
            id,
            &old.clip,
            if verb == "wb-pin-step" {
                value.signum()
            } else {
                0
            },
        )?;
        if old.asset_name != next.asset_name {
            return Err(invalid("Model changed, Detach again"));
        }
        match verb {
            "wb-pin-step" => {
                if slot == 0 {
                    ui.set_view_a(next)
                } else {
                    ui.set_view_b(next)
                }
            }
            "wb-pin-bind" => self.bind_clip(id, &next.clip, value)?,
            "wb-pin-yaw" | "wb-pin-scale" => {
                let (field, v) = if verb == "wb-pin-scale" {
                    (
                        "scale",
                        (old.object_scale + value.clamp(-25, 25)).clamp(25, 300),
                    )
                } else {
                    (
                        "yaw",
                        (old.object_yaw + value.clamp(-15, 15)).rem_euclid(360),
                    )
                };
                self.doc.edit(|m| {
                    self.inspector.update(
                        m,
                        id,
                        "Appearance",
                        Some(FieldEdit::Set(field, &v.to_string())),
                    )
                })?;
            }
            "wb-pin-dock" => {
                self.pick_actor(id)?;
                self.bench_tab(ui, if next.clip.is_empty() { 4 } else { 5 })?;
                if !next.clip.is_empty() {
                    self.bench.clip = next
                        .model
                        .animation_clip_selectors()
                        .snapshot()
                        .iter()
                        .position(|n| n == &next.clip)
                        .unwrap_or(0);
                    self.bench.channel = 0;
                    self.bench.rig = Default::default();
                    ui.set_work_seconds(value.max(0) as f64 / 1000.);
                }
                ui.set_work_floating(false);
                ui.set_work_side(2);
                if slot == 0 {
                    ui.set_pin_a(false)
                } else {
                    ui.set_pin_b(false)
                }
            }
            _ => return Err(invalid("Invalid asset command")),
        }
        if self.bench.mode != 0 && self.bench.actor == Some(id) {
            self.publish_work(ui)?;
        }
        Ok("Pinned assets updated")
    }
}
