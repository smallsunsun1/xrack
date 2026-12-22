//! The content browser uses declared clips. Dropping onto an actor only
//! edits that actor's reflected source and preserves other audio settings.
use super::{Editor, Studio, invalid, play};
use std::{io, sync::Arc};
use xrack_ecs::{AssetRef, Inspection};
use xrack_game::audio::{SoundClip, SoundSource};

#[derive(Default)]
pub(super) struct Waveform {
    source: Option<Arc<[f32]>>,
    commands: String,
}
impl Waveform {
    pub(super) fn trace(&mut self, clip: Option<&SoundClip>) -> String {
        if let Some(clip) = clip {
            let data = clip.stereo();
            if self
                .source
                .as_ref()
                .is_none_or(|old| !Arc::ptr_eq(old, &data))
            {
                self.commands = crate::resources::waveform(data.as_chunks::<2>().0, 80);
                self.source = Some(data);
            }
        } else {
            self.source = None;
            self.commands.clear();
        }
        self.commands.clone()
    }
}

impl Editor {
    pub(super) fn sound_action(
        &mut self,
        ui: &mut Studio,
        action: &str,
        slot: usize,
    ) -> io::Result<&'static str> {
        if action == "sound-stop" {
            self.audition = None;
            return Ok("");
        }
        let key = ui.get_content_title();
        if self.sound_slot(slot) != Some(&key) || self.session.is_some() || ui.get_player() {
            return Err(invalid("Select a sound asset"));
        }
        match action {
            "sound-listen" => {
                let clip = self
                    .sounds
                    .get(&key)
                    .ok_or_else(|| invalid("Select a sound asset"))?;
                self.audition = Some(
                    xrack_media::StereoPreview::start(
                        clip.stereo().as_chunks::<2>().0.to_vec(),
                        0.35,
                        false,
                    )
                    .map_err(io::Error::other)?,
                );
                Ok("")
            }
            "sound-attach" => self.attach_sound(ui, &key, self.selected),
            _ => Err(invalid("Unknown sound action")),
        }
    }

    pub(super) fn attach_sound(
        &mut self,
        ui: &mut Studio,
        key: &str,
        actor: Option<u32>,
    ) -> io::Result<&'static str> {
        let id = actor
            .filter(|id| self.doc.current().objects.iter().any(|p| p.id == *id))
            .ok_or_else(|| invalid("Select or drop onto a sound emitter"))?;
        if self.session.is_some()
            || self.peer.is_some()
            || self.file.cell_session().is_some()
            || ui.get_player()
            || ui.get_mirror_layout()
            || self.pending_import.is_some()
            || !self.sounds.contains_key(key)
        {
            return Err(invalid("Select a WAV in a complete local scene"));
        }
        let registry = self.inspector.registry();
        self.doc.transaction("Attach sound", |map| {
            let mut components = map.scene.components(id).cloned().unwrap_or_default();
            let mut src = play::read::<SoundSource>(map, id, "SoundSource").unwrap_or_default();
            src.clip = AssetRef::new(key).map_err(io::Error::other)?;
            src.cursor = 0;
            components.insert("SoundSource".into(), Inspection::collect(&src).stored);
            map.set_components(id, components)?;
            map.validate_components(registry)?;
            map.validate_references(registry)?;
            play::validate_audio(map, &self.sounds)?;
            map.to_scene()?;
            Ok::<_, io::Error>(())
        })?;
        self.audition = None;
        self.selected = Some(id);
        self.selected_set.clear();
        self.multiple = false;
        self.properties = true;
        self.catalog = false;
        self.inspector.select_component("SoundSource")?;
        self.inspector.select_page(0);
        ui.set_drawer(false);
        Ok("")
    }
}
