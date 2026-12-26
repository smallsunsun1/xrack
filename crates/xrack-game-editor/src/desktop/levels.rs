use super::{Editor, invalid, play, project, watch};
use std::{
    collections::BTreeMap,
    fs, io,
    path::{Path, PathBuf},
};
use xrack_game::{
    map::{History, MapFile, WorldMap},
    scenes::SceneCatalog,
};

pub(super) struct Parked {
    pub file: MapFile,
    pub doc: History<WorldMap>,
    pub selected: Option<u32>,
    pub view: Option<ViewState>,
}
pub(super) struct ViewState {
    deck: super::viewports::Deck,
    world_view: super::world::View,
    camera: super::OrbitRig,
    preview: bool,
    tool: u8,
    isolate: bool,
    hidden: std::collections::BTreeSet<u32>,
    colliders: bool,
    districts: bool,
}
#[derive(Default)]
pub(super) struct Levels {
    /// Suspended worlds exist only for the current Play run. Explicit saves
    /// in the editor keep their separate, user-controlled lifetime.
    pub suspended: BTreeMap<usize, xrack_game::save::SceneSave>,
    pub saves: Option<PathBuf>,
    pub interface: crate::interface::ProjectInterface,
    pub blueprints: crate::desktop::logic::assets::Catalog,
    pub materials: crate::desktop::materials::catalog::Library,
    pub catalog: SceneCatalog,
    pub index: usize,
    pub parked: BTreeMap<usize, Parked>,
    pub directory: Option<PathBuf>,
    pub asset_manifest: Vec<u8>,
    pub imported: bool,
    pub watched: watch::WatchedInputs,
    pub remapped: std::collections::BTreeSet<String>,
    pub pending: std::collections::BTreeSet<usize>,
    pub original: Option<Vec<u8>>,
}
pub(super) use crate::player::{read_catalog, scene_path};

impl Editor {
    pub(super) fn level_name(&self) -> &str {
        self.levels
            .catalog
            .names()
            .get(self.levels.index)
            .map_or("scene", String::as_str)
    }
    pub(super) fn project_levels(
        dir: &Path,
        profile: super::GameProfile,
        streaming: bool,
    ) -> io::Result<Self> {
        let mut editor = Self::project_snapshots(dir, profile, streaming)?;
        editor.link_project(Some(dir), true)?;
        editor.watch = Some(watch::Watch::new(editor.file.path(), &editor.sources));
        Ok(editor)
    }
    // A pinned workspace must not re-read a moving source file when it
    // exports a history entry or checks out an older acknowledged revision.
    pub(super) fn project_snapshots(
        dir: &Path,
        profile: super::GameProfile,
        streaming: bool,
    ) -> io::Result<Self> {
        let root = dir.canonicalize()?;
        let (catalog, original) = read_catalog(&root)?;
        let mut profile = profile.resolve(&catalog)?;
        let interface = crate::interface::ProjectInterface::load(&root, &catalog, &profile)?;
        profile.configure_play(&catalog, &interface);
        let index = catalog.entry();
        let (db, assets) = project::read_assets(&root)?;
        let (file, doc) = Self::level_document(
            &scene_path(&root, &catalog, index)?,
            false,
            &profile,
            streaming,
        )?;
        let mut editor = Self::from_document(file, doc, db, assets, profile)?;
        let mut parked = BTreeMap::new();
        for i in 0..catalog.names().len() {
            if i == index {
                continue;
            }
            let (file, doc) = Self::level_document(
                &scene_path(&root, &catalog, i)?,
                false,
                editor.inspector.registry(),
                streaming,
            )?;
            let selected = doc.current().objects.first().map(|p| p.id);
            parked.insert(
                i,
                Parked {
                    view: None,
                    file,
                    doc,
                    selected,
                },
            );
        }
        editor.levels = Levels {
            suspended: Default::default(),
            saves: None,
            interface,
            materials: crate::desktop::materials::catalog::Library::load(&root)?,
            blueprints: crate::desktop::logic::assets::Catalog::load(
                &root,
                editor.inspector.registry(),
            )?,
            index,
            catalog,
            parked,
            asset_manifest: fs::read(root.join("assets.json"))?,
            directory: Some(root),
            imported: false,
            watched: Default::default(),
            remapped: Default::default(),
            pending: Default::default(),
            original,
        };
        Ok(editor)
    }
    pub(super) fn documents(&self) -> impl Iterator<Item = (&MapFile, &WorldMap)> {
        (0..self.levels.catalog.names().len()).map(|i| {
            if i == self.levels.index {
                (&self.file, self.doc.current())
            } else {
                let saved = &self.levels.parked[&i];
                (&saved.file, saved.doc.current())
            }
        })
    }
    pub(super) fn switch_level(&mut self, index: usize) -> io::Result<()> {
        self.leave_prefab();
        if index == self.levels.index {
            return Ok(());
        }
        let target = self
            .levels
            .parked
            .get(&index)
            .ok_or_else(|| invalid("Scene not found"))?;
        let map = target.doc.current();
        super::terrain_mesh(map)?;
        let mut snapshot = None;
        let next = if let Some(old) = &self.session {
            self.inspector.validate(map)?;
            crate::board::validate(map, &self.images)?;
            crate::play::validate_audio(map, &self.sounds)?;
            super::workbench::motion::validate(map, &self.assets)?;
            let plan = super::logic::host::live::Plan::new(self.scene_marks(index), None);
            let mut session = if old.preview_dir.is_some() {
                play::partition_preview(map, self.inspector.profile(), plan)?
            } else if let Some(save) = self.levels.suspended.get(&index)
                && old.campaign().is_some()
                && self.levels.saves.is_none()
            {
                self.inspector.profile().restore(map, save, plan)?
            } else if let Some(saves) = &self.levels.saves
                && let slot = saves.join(format!("{}.xrsave", self.levels.catalog.names()[index]))
                && slot.try_exists()?
            {
                if !slot.symlink_metadata()?.is_file() {
                    return Err(invalid("Expected a regular save file"));
                }
                let game = self.inspector.profile().load(map, &slot, plan)?;
                if game
                    .campaign()
                    .is_some_and(|c| c.progress.route.current != self.levels.catalog.names()[index])
                {
                    return Err(invalid("Saved progress belongs to another level"));
                }
                game
            } else {
                self.inspector.profile().start(map, plan)?
            };
            if let Some(campaign) = old.campaign() {
                use xrack_game::campaign::Destination;
                let route = match self.gameplay.transition.target() {
                    Some((target, route)) if *target == index => route.clone(),
                    Some(_) => return Err(invalid("Another scene is loading")),
                    None => {
                        campaign
                            .progress
                            .route
                            .plan(
                                &self.levels.catalog,
                                Destination::Replace(self.levels.catalog.names()[index].clone()),
                            )?
                            .1
                    }
                };
                session.bring_players(old, route)?;
            }
            session.pause(old.runtime.app.paused() || session.actors.monitor.hit.is_some());
            if self.levels.saves.is_none() && old.campaign().is_some() && old.preview_dir.is_none()
            {
                snapshot = Some(old.checkpoint(self.doc.current())?);
            }
            if let Some(saves) = &self.levels.saves
                && session.campaign().is_some()
            {
                let slot = saves.join(format!("{}.xrsave", self.levels.catalog.names()[index]));
                old.save(self.doc.current(), &self.progress_path())?;
                session.save(map, &slot)?;
                crate::player::mark_scene(&slot)?;
            }
            Some(session)
        } else {
            None
        };
        self.keep_recording()?;
        if let Some(save) = snapshot {
            self.levels.suspended.remove(&index);
            self.levels.suspended.insert(self.levels.index, save);
        }
        let mut slot = self
            .levels
            .parked
            .remove(&index)
            .ok_or_else(|| invalid("Scene not found"))?;
        std::mem::swap(&mut self.file, &mut slot.file);
        std::mem::swap(&mut self.doc, &mut slot.doc);
        std::mem::swap(&mut self.selected, &mut slot.selected);
        let restored = slot.view.replace(ViewState {
            deck: std::mem::take(&mut self.deck),
            world_view: std::mem::take(&mut self.world_view),
            camera: self.camera,
            preview: self.preview,
            tool: self.tool,
            isolate: self.work.isolate,
            hidden: std::mem::take(&mut self.work.hidden),
            colliders: self.colliders,
            districts: self.districts,
        });
        self.levels.parked.insert(self.levels.index, slot);
        self.levels.index = index;
        self.edited_models = Default::default();
        self.session = next;
        self.properties = false;
        self.catalog = false;
        self.linking = false;
        self.brush = None;
        self.selected_set.clear();
        self.multiple = false;
        self.camera = Default::default();
        self.tool = 0;
        self.work.isolate = false;
        self.camera_drag = None;
        self.drag = None;
        if restored.is_none()
            && self.file.is_scene()
            && self.doc.current().scene.has_spatial_objects()
        {
            self.preview = true;
            if let Some(id) = self.selected {
                let at = self.doc.current().world_pose(id)?.origin();
                self.camera.focus([at.x, at.y, at.z]);
            }
        }
        if let Some(view) = restored {
            self.camera = view.camera;
            self.deck = view.deck;
            self.world_view = view.world_view;
            self.work.hidden = view.hidden;
            self.tool = view.tool;
            self.colliders = view.colliders;
            self.districts = view.districts;
            if self.session.is_none() {
                self.preview = view.preview;
                self.work.isolate = view.isolate;
            }
        }
        if self.session.is_some() {
            self.preview = !crate::board::flat(self.doc.current());
        }
        self.panels = Default::default();
        self.panels.scene_page = index / 7;
        self.inspector.select_page(0);
        if self.watch.is_some() {
            self.watch = Some(watch::Watch::new(self.file.path(), &self.sources));
        }
        for object in &self.doc.current().objects {
            if !self.palette.contains(&object.kind) {
                self.palette.push(object.kind.clone());
            }
        }
        Ok(())
    }
    pub(super) fn add_level(&mut self, duplicate: bool) -> io::Result<()> {
        let map = if duplicate {
            self.doc.current().clone()
        } else {
            let mut map = WorldMap::new_scene()?;
            map.place_3d("spawn", None, xrack_game::scene::SceneTransform::default())?;
            map
        };
        let (stem, path) = (1..=1024)
            .find_map(|n| {
                let stem = format!("level-{n:02}");
                let path = self.levels.directory.as_ref().map_or_else(
                    || self.file.path().with_file_name(format!("{stem}.xrscene")),
                    |root| root.join(format!("{stem}.xrscene")),
                );
                (!path.exists()
                    && !self
                        .levels
                        .catalog
                        .names()
                        .iter()
                        .any(|s| s.eq_ignore_ascii_case(&stem)))
                .then_some((stem, path))
            })
            .ok_or_else(|| invalid("No available scene filename"))?;
        let selected = map.objects.first().map(|o| o.id);
        let index = self.levels.catalog.add(&stem)?;
        self.levels.pending.insert(index);
        self.levels.parked.insert(
            index,
            Parked {
                view: None,
                file: MapFile::new(path),
                doc: History::new(map, 64),
                selected,
            },
        );
        self.switch_level(index)
    }
    pub(super) fn save_level(&mut self) -> io::Result<()> {
        let Some(root) = &self.levels.directory else {
            self.file.save(self.doc.current())?;
            self.doc.mark_saved();
            return Ok(());
        };
        let name = root.join("scenes.json");
        let disk = match fs::read(&name) {
            Ok(d) => Some(d),
            Err(e) if e.kind() == io::ErrorKind::NotFound => None,
            Err(e) => return Err(e),
        };
        if disk != self.levels.original {
            return Err(invalid(
                "Scene directory changed externally. Keep local draft",
            ));
        }
        if self.levels.imported {
            self.sources = project::save_project_imports(
                root,
                &self.sources,
                &mut self.levels.asset_manifest,
                &self.levels.remapped,
                &self.levels.watched,
            )?;
            self.levels.watched = Default::default();
            self.converted_sources.clear();
            self.levels.remapped.clear();
            self.levels.imported = false;
            if self.watch.is_some() {
                self.watch = Some(watch::Watch::new(self.file.path(), &self.sources));
            }
        }
        let bytes = self.levels.catalog.encode()?;
        self.file.save(self.doc.current())?;
        self.doc.mark_saved();
        self.levels.pending.remove(&self.levels.index);
        // A catalog must never point at a file that still exists only in memory.
        if self.levels.original.as_deref() != Some(bytes.as_slice()) {
            for (&index, slot) in &mut self.levels.parked {
                if self.levels.pending.contains(&index) {
                    // MapFile uses create-only semantics for new scenes.
                    slot.file.save(slot.doc.current())?;
                    slot.doc.mark_saved();
                    self.levels.pending.remove(&index);
                }
            }
            let tmp = root.join(format!(".scenes-{}.tmp", std::process::id()));
            let mut dst = fs::File::create_new(&tmp)?;
            use io::Write;
            let result = (|| {
                dst.write_all(&bytes)?;
                dst.sync_all()?;
                drop(dst);
                fs::rename(&tmp, &name)
            })();
            if result.is_err() {
                let _ = fs::remove_file(tmp);
            }
            result?;
            self.levels.original = Some(bytes);
        }
        Ok(())
    }
}
