use super::{Editor, Studio, ensure_grid, invalid, play, terrain_mesh};
use std::{
    io::{self, Read, Write},
    path::Path,
};
use xrack_ecs::Inspection;
use xrack_game::atlas::{AtlasPreset, Flipbook};

impl Editor {
    pub(in crate::desktop) fn atlas_file(
        &mut self,
        ui: &mut Studio,
        save: bool,
        path: &Path,
    ) -> io::Result<()> {
        if !ui.get_atlas_open()
            || ui.get_player()
            || self.preview
            || self.session.is_some()
            || self.peer.is_some()
            || !ui.get_tile_edit()
            || self.file.cell_session().is_some()
            || ui.get_mirror_layout()
            || path
                .extension()
                .is_none_or(|s| !s.eq_ignore_ascii_case("xratlas"))
        {
            return Err(invalid("Choose a .xratlas file in the local atlas panel"));
        }
        let form = ui.get_atlas_form();
        if form.library || form.art || form.level != self.levels.index as i64 {
            return Err(invalid("Reopen the atlas for this scene"));
        }
        let actor = || {
            self.selected
                .filter(|id| i64::from(*id) == form.actor)
                .ok_or_else(|| invalid("Reopen the atlas for the selected actor"))
        };
        if save {
            let map = self.doc.current();
            let preset = if form.sprite {
                AtlasPreset::Sprite(
                    play::read::<Flipbook>(map, actor()?, "Flipbook")
                        .ok_or_else(|| invalid("Apply the sprite before saving a preset"))?,
                )
            } else {
                AtlasPreset::Tiles(Box::new(
                    map.scene
                        .tileset
                        .clone()
                        .ok_or_else(|| invalid("Apply a tileset before saving a preset"))?,
                ))
            };
            self.board
                .sheet(&self.images, preset.image(), preset.grid())?;
            let bytes = preset.encode()?;
            let parent = path
                .parent()
                .filter(|p| !p.as_os_str().is_empty())
                .unwrap_or(Path::new("."));
            let mut tmp = tempfile::NamedTempFile::new_in(parent)?;
            tmp.write_all(&bytes)?;
            tmp.as_file().sync_all()?;
            tmp.persist_noclobber(path).map_err(|e| e.error)?;
            return Ok(());
        }
        let file = std::fs::File::open(path)?;
        if !file.metadata()?.is_file() {
            return Err(invalid("Select a regular atlas preset file"));
        }
        let mut bytes = Vec::new();
        file.take(AtlasPreset::LIMIT as u64 + 1)
            .read_to_end(&mut bytes)?;
        let preset = AtlasPreset::decode(&bytes)?;
        let sprite = matches!(preset, AtlasPreset::Sprite(_));
        if sprite != form.sprite {
            return Err(invalid("Choose the matching Tiles or Actor sprite tab"));
        }
        self.board
            .sheet(&self.images, preset.image(), preset.grid())?;
        let profile = self.inspector.profile();
        let changed = self.doc.transaction("Apply atlas preset", |map| {
            match preset {
                AtlasPreset::Tiles(set) => {
                    ensure_grid(map)?;
                    map.scene.tileset = Some(*set);
                    terrain_mesh(map)?;
                }
                AtlasPreset::Sprite(sprite) => {
                    let id = actor()?;
                    let mut data = map.scene.components(id).cloned().unwrap_or_default();
                    data.insert("Flipbook".into(), Inspection::collect(&sprite).stored);
                    map.set_components(id, data)?;
                }
            }
            map.validate_components(profile)?;
            map.validate_references(profile)?;
            crate::board::validate(map, &self.images)?;
            map.to_scene()?;
            Ok::<_, io::Error>(())
        })?;
        if changed {
            self.set_terrain(ui)?;
            self.plugin_event(crate::desktop::PluginEvent::SceneChanged);
        }
        ui.set_atlas_form(self.atlas_form(ui, sprite)?);
        ui.set_tile_passability(false);
        self.draw(ui, false);
        Ok(())
    }
}
