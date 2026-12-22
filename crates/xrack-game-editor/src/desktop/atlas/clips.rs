//! Edit an actor's named strips as one validated change. The image and
//! slicing grid are shared by all strips on the same sheet.
use super::{
    AtlasForm, Editor, Flipbook, Inspection, Playback, Studio, board, grid, invalid, io, play,
    slice, strip,
};
use xrack_ecs::AssetRef;
use xrack_game::{animation::Animator, atlas::SpriteClip};

pub(super) fn mode(n: i64) -> io::Result<Playback> {
    match n {
        0 => Ok(Playback::Loop),
        1 => Ok(Playback::Once),
        2 => Ok(Playback::PingPong),
        _ => Err(invalid("Unknown sprite playback mode")),
    }
}
pub(super) fn index(mode: Playback) -> i64 {
    match mode {
        Playback::Loop => 0,
        Playback::Once => 1,
        Playback::PingPong => 2,
    }
}

impl Editor {
    pub(super) fn clip_form(&mut self, ui: &mut Studio, slot: Option<i64>) -> io::Result<()> {
        let id = self
            .selected
            .ok_or_else(|| invalid("Select a sprite actor"))?;
        let sprite = play::read::<Flipbook>(self.doc.current(), id, "Flipbook")
            .ok_or_else(|| invalid("Apply the actor sprite before editing clips"))?;
        let mut form = self.atlas_form(ui, true)?;
        let n = sprite.clips.len() as i64;
        let i = slot.unwrap_or_else(|| {
            sprite
                .clips
                .iter()
                .position(|c| c.name == sprite.active)
                .map_or(0, |i| i as i64)
        });
        form.library = true;
        form.slot = if n > 0 && i >= 0 { i.rem_euclid(n) } else { -1 };
        form.version = self.doc.cursor() as i64;
        form.clip_count = n;
        form.automatic = sprite.follow_pose;
        form.assigned = form.slot >= 0;
        if let Some(clip) = sprite.clips.get(form.slot as usize) {
            slice(&mut form, sprite.grid, clip.strip);
            form.mode = index(clip.mode);
            form.original = clip.name.clone();
            form.primary = clip.name == sprite.active;
            ui.set_sprite_clip_name(clip.name.clone());
        } else {
            let settings =
                play::read::<Animator>(self.doc.current(), id, "Animator").unwrap_or_default();
            let suggestion = [
                settings.idle,
                settings.travel,
                settings.cast,
                settings.hurt,
                settings.fallen,
            ]
            .into_iter()
            .filter(|c| !c.is_empty())
            .chain((1..=Flipbook::MAX_CLIPS + 1).map(|i| format!("Clip-{i}")))
            .find(|name| sprite.named(name).is_none())
            .ok_or_else(|| invalid("Choose a clip name"))?;
            form.primary = sprite.clips.is_empty();
            ui.set_sprite_clip_name(suggestion);
        }
        self.clear_sprite_preview(ui);
        if form.assigned {
            self.preview_clip(ui, sprite, &form.original)?;
        }
        ui.set_atlas_form(form);
        ui.set_atlas_open(true);
        Ok(())
    }

    pub(super) fn apply_clip(
        &mut self,
        ui: &mut Studio,
        f: &AtlasForm,
        remove: bool,
    ) -> io::Result<bool> {
        let id = self
            .selected
            .filter(|&i| i64::from(i) == f.actor)
            .ok_or_else(|| invalid("Select the original sprite actor"))?;
        if !f.sprite
            || f.art
            || f.level != self.levels.index as i64
            || f.version != self.doc.cursor() as i64
        {
            return Err(invalid("Sprite changed. Reopen the clip library"));
        }
        let name = ui.get_sprite_clip_name().trim().to_string();
        let registry = self.inspector.registry();
        let changed = self.doc.transaction("Edit sprite clip", |map| {
            let mut components = map.scene.components(id).cloned().unwrap_or_default();
            let mut sprite = play::read::<Flipbook>(map, id, "Flipbook")
                .ok_or_else(|| invalid("No sprite attached"))?;
            if f.assigned
                && sprite
                    .clips
                    .get(f.slot as usize)
                    .is_none_or(|clip| clip.name != f.original)
            {
                return Err(invalid("Clip selection changed"));
            }
            if remove {
                sprite.remove_clip(&f.original)?;
            } else {
                sprite.image = AssetRef::new(&f.key).map_err(io::Error::other)?;
                sprite.grid = grid(f)?;
                sprite.define(
                    f.assigned.then_some(f.original.as_str()),
                    SpriteClip {
                        keys: sprite
                            .named(&f.original)
                            .filter(|_| f.assigned)
                            .map(|c| c.keys.clone())
                            .unwrap_or_default(),
                        name: name.clone(),
                        strip: strip(f)?,
                        mode: mode(f.mode)?,
                    },
                )?;
                if f.primary {
                    sprite.play_clip(&name, true)?;
                } else if sprite.active == name {
                    sprite.play_clip("", true)?;
                }
                sprite.follow_pose = f.automatic;
                if f.automatic && !components.contains_key("Animator") {
                    components.insert(
                        "Animator".into(),
                        Inspection::collect(&Animator::default()).stored,
                    );
                }
            }
            components.insert("Flipbook".into(), Inspection::collect(&sprite).stored);
            map.set_components(id, components)?;
            map.validate_components(registry)?;
            map.validate_references(registry)?;
            board::validate(map, &self.images)?;
            map.to_scene()?;
            Ok::<_, io::Error>(())
        })?;
        let pos = if remove {
            None
        } else if f.assigned {
            Some(f.slot)
        } else {
            Some(f.clip_count)
        };
        self.clip_form(ui, pos)?;
        Ok(changed)
    }
}
