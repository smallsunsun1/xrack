//! Resource file operations never write the current scene or overwrite a file.
use super::{Editor, Studio, invalid};
use std::{
    fs::File,
    io::{self, Read, Write},
    path::PathBuf,
};
use xrack_game::authoring::MAX_PREFAB_BYTES;

impl Editor {
    pub(super) fn prefab_resource(
        &mut self,
        ui: &mut Studio,
        action: &str,
    ) -> io::Result<&'static str> {
        match action {
            "gizmo-prefab-refresh" => return self.poll_prefabs(true).map(|s| s.unwrap_or("")),
            "gizmo-prefab-unlink" => {
                let key = self
                    .selected
                    .and_then(|id| self.doc.current().scene.parent(id))
                    .map(|g| g.prefab())
                    .ok_or_else(|| invalid("Select a linked instance"))?;
                self.doc.transaction("Unlink prefab source", |map| {
                    if map.unlink_prefab_source(key) {
                        Ok(())
                    } else {
                        Err(invalid("No linked source"))
                    }
                })?;
                self.prefab_sync.pending = None;
                return Ok("");
            }
            "gizmo-prefab-local" | "gizmo-prefab-incoming" => {
                return self.resolve_source(action == "gizmo-prefab-incoming");
            }
            _ => (),
        }
        if action == "gizmo-variant" {
            let id = self
                .selected
                .ok_or_else(|| invalid("Select a linked instance"))?;
            let name = ui.get_variant_name();
            self.doc.transaction("Create prefab variant", |map| {
                map.create_prefab_variant(id, &name, self.inspector.registry())
                    .map(drop)
            })?;
            ui.set_variant_name(String::new());
            return Ok("");
        }
        let mut path = PathBuf::from(ui.get_prefab_path());
        if let Ok(kind) = crate::resources::Kind::from_path(&path) {
            use crate::resources::Kind;
            let expected = match kind {
                Kind::Audio => "gizmo-prefab-mix",
                Kind::Material => "gizmo-prefab-material",
                Kind::Animation => "gizmo-prefab-animation",
                Kind::Particles => "gizmo-prefab-effect",
            };
            if action != expected {
                return Err(invalid("Select the matching resource category"));
            }
            let source = crate::resources::AssetDocument::open(&path, false)?;
            let targets = self.targets(self.selected.ok_or_else(|| invalid("Select a target"))?);
            self.doc.transaction("Apply asset", |map| {
                for id in targets {
                    let mut components = map.scene.components(id).cloned().unwrap_or_default();
                    if kind == Kind::Material {
                        components.remove("MaterialInstance");
                        map.scene.material_calls.remove(&id);
                    }
                    if kind == Kind::Animation {
                        let model = super::play::visual(map, id)
                            .and_then(|v| v.model.key().map(str::to_owned))
                            .or_else(|| {
                                map.objects
                                    .iter()
                                    .find(|p| p.id == id)
                                    .map(|p| p.kind.clone())
                            })
                            .ok_or_else(|| invalid("Missing actor model"))?;
                        if let Some(overrides) = source.clip_overrides(&model)? {
                            components.insert(crate::motion::NAME.into(), overrides);
                        }
                    }
                    components.insert(kind.component().into(), source.fields().clone());
                    map.set_components(id, components)?;
                }
                map.validate_components(self.inspector.registry())?;
                self.inspector.validate(map)?;
                super::workbench::motion::validate(map, &self.assets)
            })?;
            return Ok("");
        }
        if path.extension().is_none() {
            path.set_extension("xrprefab");
        }
        if path.extension().is_none_or(|v| v != "xrprefab") {
            return Err(invalid("Choose an .xrprefab file"));
        }
        match action {
            "gizmo-prefab-export" => {
                let id = self
                    .selected
                    .ok_or_else(|| invalid("Select a prefab or hierarchy root"))?;
                let source = self.doc.current();
                let bytes = if let Some(instance) = source.scene.parent(id) {
                    source.export_prefab(instance.prefab())?
                } else {
                    let mut private = source.clone();
                    let name = path
                        .file_stem()
                        .and_then(|name| name.to_str())
                        .ok_or_else(|| invalid("Invalid prefab filename"))?;
                    let key = private.capture_hierarchy(
                        name.to_owned(),
                        id,
                        self.inspector.registry(),
                    )?;
                    private.export_prefab(key)?
                };
                let parent = path
                    .parent()
                    .filter(|p| !p.as_os_str().is_empty())
                    .unwrap_or_else(|| std::path::Path::new("."));
                let mut temp = tempfile::NamedTempFile::new_in(parent)?;
                temp.write_all(&bytes)?;
                temp.as_file().sync_all()?;
                temp.persist_noclobber(&path).map_err(|e| e.error)?;
                Ok("Prefab exported")
            }
            "gizmo-prefab-import"
            | "gizmo-prefab-material"
            | "gizmo-prefab-animation"
            | "gizmo-prefab-mix"
            | "gizmo-prefab-effect" => {
                let file = File::open(&path)?;
                if !file.metadata()?.is_file() {
                    return Err(invalid("Expected a prefab file"));
                }
                let mut bytes = Vec::new();
                file.take(MAX_PREFAB_BYTES as u64 + 1)
                    .read_to_end(&mut bytes)?;
                if action != "gizmo-prefab-import" {
                    return self.apply_prefab_channels(action, &bytes);
                }
                let source = self.levels.directory.as_deref().and_then(|root| {
                    let full = path.canonicalize().ok()?;
                    full.strip_prefix(root.canonicalize().ok()?)
                        .ok()?
                        .to_str()
                        .map(|s| s.replace('\\', "/"))
                });
                let mut index = None;
                self.doc.transaction("Import prefab", |map| {
                    let key = map.import_prefab(&bytes, self.inspector.registry())?;
                    if let Some(path) = &source {
                        map.link_prefab_source(key, path)?;
                    }
                    index = Some(key);
                    self.inspector.validate(map)
                })?;
                let index = index.ok_or_else(|| invalid("Missing imported template"))?;
                self.brush = Some(self.palette.len() + index);
                self.preview = self.doc.current().scene.prefabs()[index].is_spatial();
                self.tool = 0;
                self.panels.mode = 0;
                self.linking = false;
                ui.set_tools_open(false);
                Ok("Click the viewport to place the imported prefab")
            }
            _ => Err(invalid("Unknown prefab action")),
        }
    }
}

impl Editor {
    // Reuse the prefab format for domain assets. Scene-local object references
    // must not silently bind to an unrelated object in the destination.
    fn apply_prefab_channels(&mut self, action: &str, bytes: &[u8]) -> io::Result<&'static str> {
        let id = self
            .selected
            .ok_or_else(|| invalid("Select a destination object"))?;
        let targets = self.targets(id);
        let map = self.doc.current();
        let mut source = xrack_game::map::WorldMap::new(map.tiles, map.tile_size)?;
        let index = source.import_prefab(bytes, self.inspector.registry())?;
        let data = source.scene.prefabs()[index]
            .root_components()
            .ok_or_else(|| invalid("Missing prefab root"))?;
        let (label, channels): (&str, &[&str]) = match action {
            "gizmo-prefab-material" => ("Apply material", &["MaterialGraph"]),
            "gizmo-prefab-animation" => (
                "Apply animation",
                &[
                    "Animator",
                    "MotionGraph",
                    "StateBlends",
                    "BlendSpace",
                    "RootMotion",
                    "MotionMatching",
                    "ControlRig",
                    "ClipEdits",
                    "Retarget",
                ],
            ),
            "gizmo-prefab-mix" => ("Apply audio mix", &["AudioMix"]),
            "gizmo-prefab-effect" => ("Apply particle effect", &["ParticleEffect"]),
            _ => return Err(invalid("Unknown prefab channel")),
        };
        if !data.contains_key(channels[0]) {
            return Err(invalid("The prefab root does not contain this asset"));
        }
        for &name in channels {
            if let Some(fields) = data.get(name) {
                let inspected = self
                    .inspector
                    .registry()
                    .inspect_fields(name, Some(fields), None)
                    .map_err(io::Error::other)?;
                if inspected
                    .iter()
                    .any(|(_, p, v)| p.kind == xrack_ecs::FieldKind::Entity && v != "0")
                {
                    return Err(invalid(
                        "Resolve scene object references before applying this asset",
                    ));
                }
            }
        }
        self.doc.transaction(label, |map| {
            for &target in &targets {
                let mut next = map.scene.components(target).cloned().unwrap_or_default();
                for &name in channels {
                    next.remove(name);
                    if let Some(fields) = data.get(name) {
                        next.insert(name.into(), fields.clone());
                    }
                }
                if action == "gizmo-prefab-material" {
                    next.remove("MaterialInstance");
                    map.scene.material_calls.remove(&target);
                }
                map.set_components(target, next)?;
            }
            map.validate_components(self.inspector.registry())?;
            self.inspector.validate(map)?;
            super::workbench::motion::validate(map, &self.assets)
        })?;
        Ok("")
    }
}

use xrack_game::authoring::PrefabResolution;
#[derive(Default)]
pub(super) struct SyncState {
    observed: std::collections::BTreeMap<(PathBuf, String), (std::time::SystemTime, u64)>,
    pending: Option<Conflict>,
}
struct Conflict {
    scene: PathBuf,
    path: String,
    bytes: Vec<u8>,
    revision: u64,
    fields: Vec<String>,
}
impl SyncState {
    pub(super) fn conflict_text(&self, path: &std::path::Path) -> String {
        self.pending
            .as_ref()
            .filter(|p| p.scene == path)
            .map(|p| {
                format!(
                    "{}\n{}",
                    p.path,
                    p.fields
                        .iter()
                        .take(5)
                        .cloned()
                        .collect::<Vec<_>>()
                        .join("\n")
                )
            })
            .unwrap_or_default()
    }
}
fn read_source(
    root: &std::path::Path,
    key: &str,
) -> io::Result<(PathBuf, (std::time::SystemTime, u64))> {
    let path = root.join(key);
    if path.canonicalize()? != path || !path.starts_with(root) {
        return Err(invalid("Prefab source must be inside the project"));
    }
    let meta = path.metadata()?;
    if !meta.is_file() || meta.len() > MAX_PREFAB_BYTES as u64 {
        return Err(invalid("Invalid prefab source"));
    }
    Ok((path, (meta.modified()?, meta.len())))
}
fn source_bytes(path: &std::path::Path) -> io::Result<Vec<u8>> {
    let mut bytes = Vec::new();
    File::open(path)?
        .take(MAX_PREFAB_BYTES as u64 + 1)
        .read_to_end(&mut bytes)?;
    Ok(bytes)
}
impl Editor {
    pub(super) fn poll_prefabs(&mut self, explicit: bool) -> io::Result<Option<&'static str>> {
        let Some(root) = self.levels.directory.clone() else {
            return Ok(None);
        };
        if self.peer.is_some() || self.session.is_some() {
            return Ok(None);
        }
        let keys: Vec<_> = self
            .doc
            .current()
            .scene
            .prefab_sources()
            .map(|(k, _)| k.to_owned())
            .collect();
        let mut updated = false;
        for key in keys {
            let (path, stamp) = read_source(&root, &key)?;
            let id = (self.file.path().to_owned(), key.clone());
            if !explicit && self.prefab_sync.observed.get(&id) == Some(&stamp) {
                continue;
            }
            let bytes = source_bytes(&path)?;
            let mut draft = self.doc.current().clone();
            let conflicts = draft.refresh_prefab_source(
                &key,
                &bytes,
                self.inspector.registry(),
                PrefabResolution::Review,
            )?;
            self.prefab_sync.observed.insert(id, stamp);
            if !conflicts.is_empty() {
                self.prefab_sync.pending = Some(Conflict {
                    scene: self.file.path().to_owned(),
                    path: key,
                    bytes,
                    revision: self.doc.cursor(),
                    fields: conflicts,
                });
                return Ok(Some("Review conflicting prefab fields in Tools"));
            }
            if self
                .prefab_sync
                .pending
                .as_ref()
                .is_some_and(|p| p.path == key)
            {
                self.prefab_sync.pending = None;
            }
            if &draft != self.doc.current() {
                self.inspector.validate(&draft)?;
                super::workbench::motion::validate(&draft, &self.assets)?;
                self.doc.transaction("Update prefab source", |map| {
                    *map = draft;
                    Ok::<_, io::Error>(())
                })?;
                updated = true;
            }
        }
        Ok(updated.then_some("Prefab definitions updated"))
    }
    fn resolve_source(&mut self, incoming: bool) -> io::Result<&'static str> {
        let pending = self
            .prefab_sync
            .pending
            .as_ref()
            .ok_or_else(|| invalid("No pending prefab conflict"))?;
        let root = self
            .levels
            .directory
            .as_deref()
            .ok_or_else(|| invalid("Open a project"))?;
        let (path, _) = read_source(root, &pending.path)?;
        if pending.scene != self.file.path()
            || pending.revision != self.doc.cursor()
            || source_bytes(&path)? != pending.bytes
        {
            return Err(invalid("Scene or prefab changed. Check for updates again"));
        }
        let policy = if incoming {
            PrefabResolution::Incoming
        } else {
            PrefabResolution::KeepLocal
        };
        self.doc.transaction("Resolve prefab conflicts", |map| {
            map.refresh_prefab_source(
                &pending.path,
                &pending.bytes,
                self.inspector.registry(),
                policy,
            )?;
            self.inspector.validate(map)?;
            super::workbench::motion::validate(map, &self.assets)
        })?;
        self.prefab_sync.pending = None;
        Ok("")
    }
}
