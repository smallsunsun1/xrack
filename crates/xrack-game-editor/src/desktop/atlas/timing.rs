//! The preview advances a detached Flipbook. Scrubbing, looping and markers
//! use the player clock without delivering events to the scene or its audio.
use super::{
    AtlasForm, Editor, Flipbook, Inspection, Studio, board, clips, grid, invalid, io, number, play,
    strip,
};
use crate::studio_ui::{FrameThumb, SpriteSample, TimingForm};
use xrack_game::atlas::{FrameKey, SpriteClip};

const PAGE: u16 = 8;
fn missing() -> io::Error {
    invalid("Reopen the selected animation")
}
fn sample(sprite: &Flipbook, marker: String) -> SpriteSample {
    SpriteSample {
        available: true,
        index: sprite.logical_frame().into(),
        cell: sprite.frame().into(),
        marker,
    }
}

fn apply(
    sprite: &mut Flipbook,
    clip: &str,
    form: &TimingForm,
    name: String,
    clear: bool,
) -> io::Result<()> {
    let index = number(form.index)?;
    let mut next = sprite.named(clip).ok_or_else(missing)?.clone();
    let key = if clear {
        FrameKey {
            index,
            ..Default::default()
        }
    } else {
        let ticks = number(form.ticks)?;
        let cell = number(form.cell)?;
        if ticks == 0 {
            return Err(invalid("A frame must last at least one tick"));
        }
        FrameKey {
            index,
            ticks: if ticks == next.strip.ticks { 0 } else { ticks },
            cell: (Some(cell) != next.strip.first.checked_add(index)).then_some(cell),
            marker: name.trim().into(),
        }
    };
    next.set_key(sprite.grid, key)?;
    sprite.define(Some(clip), next)?;
    if !clear {
        sprite.set_speed(
            form.speed
                .try_into()
                .map_err(|_| invalid("Invalid sprite speed"))?,
        )?;
    }
    Ok(())
}

fn draft(sprite: &Flipbook, clip: &SpriteClip, index: u16) -> io::Result<TimingForm> {
    let start = index / PAGE * PAGE;
    let rows = (start..start.saturating_add(PAGE).min(clip.strip.frames))
        .map(|i| {
            let key = clip.key(i);
            Ok(FrameThumb {
                slot: (i - start).into(),
                index: i.into(),
                cell: clip.frame_cell(i).ok_or_else(missing)?.into(),
                ticks: clip.frame_ticks(i).ok_or_else(missing)?.into(),
                marked: key.is_some_and(|k| !k.marker.is_empty()),
                custom: key.is_some(),
            })
        })
        .collect::<io::Result<Vec<_>>>()?;
    Ok(TimingForm {
        opened: true,
        index: index.into(),
        cell: clip.frame_cell(index).ok_or_else(missing)?.into(),
        ticks: clip.frame_ticks(index).ok_or_else(missing)?.into(),
        speed: sprite.speed.into(),
        duration: sprite.period() as i64,
        rows: rows.into(),
        running: false,
        previewing: false,
        custom: clip.key(index).is_some(),
    })
}

impl Editor {
    pub(super) fn clear_sprite_preview(&mut self, ui: &mut Studio) {
        self.sprite_preview = None;
        ui.set_frame_timing(Default::default());
        ui.set_frame_sample(Default::default());
        ui.set_sprite_marker(String::new());
    }
    pub(super) fn preview_clip(
        &mut self,
        ui: &mut Studio,
        mut sprite: Flipbook,
        name: &str,
    ) -> io::Result<()> {
        sprite.play_clip(name, true)?;
        ui.set_frame_sample(sample(&sprite, String::new()));
        self.sprite_preview = Some(sprite);
        Ok(())
    }
    pub(in crate::desktop) fn step_sprite_preview(&mut self, ui: &mut Studio) {
        let Some(sprite) = self.sprite_preview.as_mut() else {
            return;
        };
        if !ui.get_atlas_open() || !sprite.playing {
            return;
        }
        let mut marker = None;
        let (finished, _) =
            sprite.advance_with_markers(1, |_, key, _| marker = Some(key.marker.clone()));
        let last = ui.get_frame_sample();
        if last.cell != i64::from(sprite.frame())
            || last.index != i64::from(sprite.logical_frame())
            || marker.is_some()
        {
            ui.set_frame_sample(sample(sprite, marker.unwrap_or(last.marker)));
        }
        if finished {
            let mut form = ui.get_frame_timing();
            if form.opened && form.running {
                form.running = false;
                ui.set_frame_timing(form);
            }
        }
    }
    fn select_frame(&mut self, ui: &mut Studio, atlas: &AtlasForm, at: i64) -> io::Result<()> {
        let sprite = self.sprite_preview.as_mut().ok_or_else(missing)?;
        let index = number(at)?;
        sprite.play_clip(&atlas.original, true)?;
        sprite.seek_frame(index)?;
        sprite.playing = false;
        let clip = sprite.named(&atlas.original).ok_or_else(missing)?;
        let form = draft(sprite, clip, index)?;
        ui.set_sprite_marker(
            clip.key(index)
                .map_or_else(String::new, |k| k.marker.clone()),
        );
        ui.set_frame_sample(sample(sprite, String::new()));
        ui.set_frame_timing(form);
        Ok(())
    }

    pub(super) fn frame_action(
        &mut self,
        ui: &mut Studio,
        f: &AtlasForm,
        verb: &str,
        k: i64,
    ) -> io::Result<bool> {
        let actor = self
            .selected
            .filter(|&id| i64::from(id) == f.actor)
            .ok_or_else(missing)?;
        if !f.library
            || !f.assigned
            || f.version != self.doc.cursor() as i64
            || f.level != self.levels.index as i64
        {
            return Err(missing());
        }
        let mut form = ui.get_frame_timing();
        let name = &f.original;
        let saved =
            play::read::<Flipbook>(self.doc.current(), actor, "Flipbook").ok_or_else(missing)?;
        let clip = saved
            .clips
            .get(f.slot as usize)
            .filter(|clip| &clip.name == name)
            .ok_or_else(missing)?;
        if ui.get_sprite_clip_name().trim() != name
            || saved.image.key() != Some(f.key.as_str())
            || grid(f)? != saved.grid
            || strip(f)? != clip.strip
            || f.mode != clips::index(clip.mode)
            || f.automatic != saved.follow_pose
            || f.primary != (saved.active == *name)
        {
            return Err(invalid("Apply the clip edits before editing its frames"));
        }
        if verb == "restart" || verb == "open" {
            self.preview_clip(ui, saved, name)?;
            if verb == "open" {
                self.select_frame(ui, f, 0)?;
            }
            return Ok(false);
        }
        if !form.opened {
            return Err(missing());
        }
        match verb {
            "back" => self.clip_form(ui, Some(f.slot))?,
            "undo" | "redo" => {
                crate::desktop::tuning::history(self, ui, verb)?;
                self.clip_form(ui, Some(f.slot))?;
                let fresh = ui.get_atlas_form();
                if fresh.original == *name {
                    self.select_frame(ui, &fresh, form.index.min(fresh.frames - 1))?;
                }
            }
            "pick" | "next" | "page" => {
                let index = match verb {
                    "pick" if (0..f.frames).contains(&k) => k,
                    "next" => (form.index + k.signum()).rem_euclid(f.frames),
                    "page" => {
                        (form.index / i64::from(PAGE) + k.signum()).rem_euclid((f.frames + 7) / 8)
                            * 8
                    }
                    _ => return Err(missing()),
                };
                self.preview_clip(ui, saved, name)?;
                self.select_frame(ui, f, index)?;
            }
            "play" => {
                if form.running {
                    if let Some(sprite) = self.sprite_preview.as_mut() {
                        sprite.playing = false;
                    }
                    form.running = false;
                } else {
                    let mut run = saved;
                    apply(&mut run, name, &form, ui.get_sprite_marker(), false)?;
                    if run.speed == 0 {
                        return Err(invalid("Choose a nonzero speed to preview"));
                    }
                    self.preview_clip(ui, run, name)?;
                    form.running = true;
                    form.previewing = true;
                    form.duration =
                        self.sprite_preview.as_ref().ok_or_else(missing)?.period() as i64;
                }
                ui.set_frame_timing(form);
            }
            "cell" | "ticks" | "speed" => {
                match verb {
                    "cell" if (0..f.cols * f.rows).contains(&k) => form.cell = k,
                    "ticks" if (1..=65535).contains(&k) => form.ticks = k,
                    "speed" if (-1600..=1600).contains(&k) => form.speed = k,
                    _ => return Err(invalid("Frame setting out of range")),
                }
                form.running = false;
                form.previewing = false;
                if let Some(sprite) = self.sprite_preview.as_mut() {
                    sprite.playing = false;
                }
                ui.set_frame_timing(form);
            }
            "apply" | "clear" => {
                let mut next = saved;
                apply(
                    &mut next,
                    name,
                    &form,
                    ui.get_sprite_marker(),
                    verb == "clear",
                )?;
                let registry = self.inspector.registry();
                let changed = self.doc.transaction("Edit sprite frame", |map| {
                    let mut components =
                        map.scene.components(actor).cloned().ok_or_else(missing)?;
                    components.insert("Flipbook".into(), Inspection::collect(&next).stored);
                    map.set_components(actor, components)?;
                    map.validate_components(registry)?;
                    map.validate_references(registry)?;
                    board::validate(map, &self.images)?;
                    map.to_scene()?;
                    Ok::<_, io::Error>(())
                })?;
                self.clip_form(ui, Some(f.slot))?;
                let atlas = ui.get_atlas_form();
                self.select_frame(ui, &atlas, form.index)?;
                return Ok(changed);
            }
            _ => return Err(missing()),
        }
        Ok(false)
    }
}
