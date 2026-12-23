//! File-backed shared blueprints. Only the authoring process opens source
//! files. A game, a replay and a remote history entry consume inline snapshots.
use super::{ActorSource, NAME, Projection, host, library};
use crate::desktop::{Editor, invalid, play};
pub(crate) use crate::logic::files::groups;
use crate::logic::files::{linked, members, path, read};
use crate::studio_ui::Studio;
use std::{
    collections::BTreeMap,
    fs,
    io::{self, Write},
    path::{Path, PathBuf},
};
use xrack_ecs::{FieldEdit, Registry};
use xrack_game::map::WorldMap;

#[derive(Default)]
pub(crate) struct Links {
    root: Option<PathBuf>,
    // Per-scene ancestry prevents one scene's write from authorizing another.
    base: BTreeMap<(usize, String), String>,
}

fn write(file: &Path, data: &str, previous: Option<&str>) -> io::Result<()> {
    let dir = file
        .parent()
        .ok_or_else(|| invalid("Missing script folder"))?;
    let mut temp = tempfile::NamedTempFile::new_in(dir)?;
    temp.write_all(data.as_bytes())?;
    temp.as_file().sync_all()?;
    if let Some(old) = previous {
        if read(file)? != old {
            return Err(invalid(
                "File changed on disk. Reload or save a separate copy",
            ));
        }
        temp.as_file()
            .set_permissions(file.metadata()?.permissions())?;
        temp.persist(file).map_err(|e| e.error)?;
    } else {
        temp.persist_noclobber(file).map_err(|e| e.error)?;
    }
    Ok(())
}

pub(crate) fn export(root: &Path, map: &WorldMap) -> io::Result<()> {
    for (name, source) in groups(map)? {
        let file = path(&root.canonicalize()?, &name, true)?;
        match read(&file) {
            Ok(data) if data == source => (),
            Ok(_) => {
                return Err(invalid(
                    "Resolve divergent script revisions before exporting",
                ));
            }
            Err(e) if e.kind() == io::ErrorKind::NotFound => write(&file, &source, None)?,
            Err(e) => return Err(e),
        }
    }
    Ok(())
}

fn apply(
    reg: &Registry,
    map: &mut WorldMap,
    ids: &[u32],
    name: &str,
    text: &str,
) -> io::Result<()> {
    let doc = Projection::for_editor(text)?;
    host::check(&doc, reg)?;
    for &id in ids {
        library::check_member(reg, map, id, &doc)
            .map_err(|e| io::Error::other(format!("{name} · #{id} · {e}")))?;
        let mut data = map.scene.components(id).cloned().unwrap_or_default();
        reg.attach_data(&mut data, NAME).map_err(io::Error::other)?;
        let result = reg
            .edit_fields(
                NAME,
                data.get(NAME),
                &[
                    FieldEdit::Set("source", text),
                    FieldEdit::Set("shared", name),
                ],
            )
            .map_err(io::Error::other)?;
        data.insert(NAME.into(), result.stored);
        map.set_components(id, data)?;
    }
    Ok(())
}

impl Editor {
    pub(crate) fn link_project(&mut self, root: Option<&Path>, reload: bool) -> io::Result<()> {
        self.links = Links {
            root: root.map(Path::canonicalize).transpose()?,
            ..Default::default()
        };
        if self.links.root.is_none() {
            return Ok(());
        }
        for index in 0..self.levels.catalog.names().len() {
            let history = if self.levels.index == index {
                &mut self.doc
            } else {
                &mut self
                    .levels
                    .parked
                    .get_mut(&index)
                    .ok_or_else(|| invalid("Missing scene"))?
                    .doc
            };
            for (name, local) in groups(history.current())? {
                let text = if reload {
                    self.links.read(&name)?
                } else {
                    local.clone()
                };
                if text != local {
                    let ids = members(history.current(), &name);
                    history.transaction("Load .xr file", |map| {
                        apply(self.inspector.registry(), map, &ids, &name, &text)
                    })?;
                }
                self.links.base.insert((index, name), text);
            }
        }
        Ok(())
    }
    // The disk file may have moved since publication, and the published
    // draft might itself contain unwritten edits. In that case neither side
    // is an ancestor. Require an explicit reload or a separate copy.
    pub(crate) fn guard_pinned_sources(&mut self) {
        let uncertain = self
            .links
            .base
            .iter()
            .filter(|((_, name), snapshot)| self.links.read(name).as_ref().ok() != Some(*snapshot))
            .map(|(key, _)| key.clone())
            .collect::<Vec<_>>();
        for key in uncertain {
            self.links.base.remove(&key);
        }
    }
    pub(crate) fn script_controls(&self, ui: &mut Studio) {
        let enabled = self.links.root.is_some() && self.peer.is_none();
        ui.set_xr_project(enabled);
        ui.set_xr_watch_files(
            enabled
                && self.levels.saves.is_none()
                && (self.levels.interface.has_hud() || linked(self.doc.current()).next().is_some()),
        );
        let actor = self
            .selected
            .and_then(|id| play::read::<ActorSource>(self.doc.current(), id, NAME))
            .filter(|a| a.shared.starts_with("scripts/"));
        ui.set_xr_file_dirty(actor.as_ref().is_some_and(|a| {
            self.links.base.get(&(self.levels.index, a.shared.clone())) != Some(&a.source)
        }));
        ui.set_xr_linked_file(actor.map_or_else(String::new, |a| a.shared));
    }
    pub(super) fn file_action(
        &mut self,
        ui: &mut Studio,
        id: u32,
        action: &str,
    ) -> io::Result<&'static str> {
        if self.session.is_some() || self.peer.is_some() {
            return Err(invalid("Stop play or leave collaboration first"));
        }
        let root = self
            .links
            .root
            .as_deref()
            .ok_or_else(|| invalid("Open a Studio project first"))?;
        let actor = play::read::<ActorSource>(self.doc.current(), id, NAME).unwrap_or_default();
        let linking = action == "xr-file-link";
        let name = if linking {
            if !actor.shared.is_empty() || !actor.blueprint.is_empty() {
                return Err(invalid("Detach this blueprint first"));
            }
            let field = ui.get_xr_file();
            if field.trim().is_empty() {
                format!("scripts/Actor-{id}.xr")
            } else {
                field.trim().to_owned()
            }
        } else {
            actor.shared
        };
        let file = path(root, &name, linking)?;
        let key = (self.levels.index, name.clone());
        if action == "xr-file-write" {
            let old = self
                .links
                .base
                .get(&key)
                .ok_or_else(|| invalid("Reload the linked file first"))?;
            let disk = read(&file)?;
            if disk != actor.source {
                if &disk != old {
                    return Err(invalid(
                        "Both sources changed. Save a copy or reload the file first",
                    ));
                }
                write(&file, &actor.source, Some(old))?;
            }
            self.links.base.insert(key, actor.source);
            return Ok(if self.index_sources(root).is_ok() {
                "Wrote .xr source and updated completion data"
            } else {
                "Wrote .xr source. Could not update completion data"
            });
        }
        let (data, new) = match read(&file) {
            Ok(text) => (text, false),
            Err(e) if linking && e.kind() == io::ErrorKind::NotFound => (actor.source, true),
            Err(e) => return Err(e),
        };
        let ids = library::targets(self.doc.current(), id, &name);
        if linking && ids.len() > 1 && groups(self.doc.current())?.get(&name) != Some(&data) {
            return Err(invalid("Resolve other instances before linking"));
        }
        let reg = self.inspector.registry();
        self.doc.transaction("Link or reload .xr", |map| {
            apply(reg, map, &ids, &name, &data)?;
            map.validate_references(reg)?;
            if new {
                write(&file, &data, None)?;
            }
            Ok::<_, io::Error>(())
        })?;
        self.links.base.insert(key, data);
        ui.set_xr_file(name);
        Ok(if self.index_sources(root).is_ok() {
            "File linked. External edits refresh automatically. Write publishes graph edits."
        } else {
            "File linked. Could not update completion data"
        })
    }
    pub(crate) fn refresh_scripts(&mut self, pending: bool) -> io::Result<bool> {
        if self.links.root.is_none() || self.peer.is_some() {
            return Ok(false);
        }
        let mut updates = Vec::new();
        let mut next = None;
        let reg = self.inspector.registry();
        for (name, local) in groups(self.doc.current())? {
            let key = (self.levels.index, name.clone());
            let text = self.links.read(&name)?;
            let old = self.links.base.get(&key);
            if old == Some(&text) {
                continue;
            }
            if local != text {
                if pending || old != Some(&local) {
                    return Err(io::Error::other(format!(
                        "{name} changed on disk. Draft preserved. Save a copy or reload."
                    )));
                }
                let map = next.get_or_insert_with(|| self.doc.current().clone());
                let ids = members(map, &name);
                apply(reg, map, &ids, &name, &text)
                    .map_err(|e| io::Error::other(format!("{name} · {e}")))?;
            }
            updates.push((key, text));
        }
        let changed = next.is_some();
        if let Some(map) = next {
            map.validate_references(reg)?;
            let plan = self.debug_plan();
            if let Some(session) = self.session.as_mut() {
                session.reload_watching(self.doc.current(), &map, plan)?;
            }
            self.doc.transaction("Refresh .xr sources", |draft| {
                *draft = map;
                Ok::<_, io::Error>(())
            })?;
        }
        self.links.base.extend(updates);
        Ok(changed)
    }
    /// Metadata is advisory, contains no instance values, and can be
    /// regenerated from the actual runtime field allowlist.
    pub(crate) fn index_sources(&self, root: &Path) -> io::Result<()> {
        use serde_json::json;
        type Fields = BTreeMap<(String, String), serde_json::Value>;
        let mut files: BTreeMap<String, Fields> = BTreeMap::new();
        for (_, map) in self.documents() {
            for (id, actor) in linked(map) {
                let mut fields = Fields::new();
                for field in super::fields::catalog(self.inspector.registry(), map, id, None)? {
                    let access = field.access;
                    let row = json!({"owner": access.owner, "path": access.path, "kind": access.kind.name(), "label":field.label, "writable":field.writable, "limits":field.limits});
                    fields.insert((access.owner, access.path), row);
                }
                files
                    .entry(actor.shared)
                    .and_modify(|common| common.retain(|k, v| fields.get(k) == Some(v)))
                    .or_insert(fields);
            }
        }
        for (name, rows) in files {
            let file = path(&root.canonicalize()?, &name, false)?.with_extension("xr.fields.json");
            let raw = serde_json::to_string_pretty(
                &json!({"format":"xrack.actor-fields.v1","fields":rows.into_values().collect::<Vec<_>>()}),
            )?;
            if raw.len() > 512 * 1024 {
                return Err(invalid("Too many reflected fields for code completion"));
            }
            match file.symlink_metadata() {
                Ok(m) if m.is_file() && m.len() <= 512 * 1024 => {
                    let previous = fs::read_to_string(&file)?;
                    if previous == raw {
                        continue;
                    }
                    if serde_json::from_str::<serde_json::Value>(&previous)?["format"]
                        != "xrack.actor-fields.v1"
                    {
                        return Err(invalid("Existing file is not a Studio field index"));
                    }
                    let mut temp = tempfile::NamedTempFile::new_in(
                        file.parent().ok_or_else(|| invalid("No script folder"))?,
                    )?;
                    temp.write_all(raw.as_bytes())?;
                    temp.persist(&file).map_err(|e| e.error)?;
                }
                Ok(_) => return Err(invalid("Invalid Studio field index")),
                Err(e) if e.kind() == io::ErrorKind::NotFound => write(&file, &raw, None)?,
                Err(e) => return Err(e),
            }
        }
        Ok(())
    }
    pub(crate) fn check_script_save(&self, index: usize, map: &WorldMap) -> io::Result<()> {
        if self.links.root.is_some() {
            for (name, local) in groups(map)? {
                if self.links.base.get(&(index, name.clone())) != Some(&local)
                    || self.links.read(&name)? != local
                {
                    return Err(io::Error::other(format!(
                        "Write or reload {name} in Blueprint Source before saving"
                    )));
                }
            }
        }
        Ok(())
    }
}
impl Links {
    fn read(&self, name: &str) -> io::Result<String> {
        let root = self
            .root
            .as_deref()
            .ok_or_else(|| invalid("Missing project"))?;
        read(&path(root, name, false)?).map_err(|e| io::Error::other(format!("{name} · {e}")))
    }
}

impl Links {
    pub(crate) fn remap(&mut self, indices: &[usize]) {
        self.base = std::mem::take(&mut self.base)
            .into_iter()
            .filter_map(|((index, name), data)| Some(((*indices.get(index)?, name), data)))
            .collect();
    }
}
