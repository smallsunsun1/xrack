//! The socket stays on the Tokio reactor. Only the editor thread publishes
//! new maps and UI state. A play session uses an isolated map snapshot.
use super::{Editor, History, MapFile, SceneScope, Studio, WorldMap, invalid, mount, project};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    io::{Read, Write},
};
use std::{
    io,
    net::SocketAddr,
    path::{Path, PathBuf},
};
use xrack_game::{
    collaboration::{Collaborator, DocumentServer, MAX_PROJECT_BYTES, Update},
    transport::{Channel, Identity},
};

type Stamps = BTreeMap<String, (std::time::SystemTime, u64)>;
struct Snapshot {
    assets: BTreeSet<String>,
    files: BTreeMap<String, Vec<u8>>,
    stamp: Stamps,
}
fn stamp_file(path: &Path) -> io::Result<(std::time::SystemTime, u64)> {
    let info = fs::symlink_metadata(path)?;
    if !info.is_file() {
        return Err(invalid("A regular asset file is required"));
    }
    Ok((info.modified()?, info.len()))
}
fn load_snapshot(root: &Path) -> io::Result<Snapshot> {
    let manifest_path = root.join("assets.json");
    if manifest_path.canonicalize()? != manifest_path
        || manifest_path.metadata()?.len() > 16 * 1024 * 1024
    {
        return Err(invalid("Invalid asset manifest"));
    }
    let manifest = fs::read(manifest_path)?;
    let db = xrack_assets::AssetDatabase::from_manifest(&manifest)?;
    let resolved = db.resolve(root)?;
    let assets = db
        .iter()
        .map(|(k, _)| k.to_string())
        .collect::<BTreeSet<_>>();
    let mut remain = MAX_PROJECT_BYTES
        .checked_sub(manifest.len())
        .ok_or_else(|| invalid("Project asset too large"))?;
    let mut files = BTreeMap::from([("assets.json".into(), manifest)]);
    for (key, source) in db.iter() {
        let entry = resolved
            .source(key)
            .ok_or_else(|| invalid("Missing model"))?;
        let inputs = if project::sound_key(key) {
            project::sound(&entry.file)?;
            BTreeSet::from([entry.file.clone()])
        } else if project::image_key(key) {
            project::image(&entry.file)?;
            BTreeSet::from([entry.file.clone()])
        } else {
            xrack_scene_import::load_declared_mesh(&entry.file, Default::default(), &entry.inputs)
                .map_err(io::Error::other)?
                .inputs
        };
        for path in &source.inputs {
            let file = root.join(path);
            if !path.starts_with("assets")
                || file.canonicalize()? != file
                || !inputs.contains(&file)
            {
                return Err(invalid(
                    "Publish only assets Files used by models in this folder",
                ));
            }
            let name = path
                .to_str()
                .ok_or_else(|| invalid("Invalid asset path"))?
                .replace('\\', "/");
            if files.contains_key(&name) {
                continue;
            }
            let mut bytes = vec![];
            fs::File::open(&file)?
                .take(remain as u64 + 1)
                .read_to_end(&mut bytes)?;
            remain = remain
                .checked_sub(bytes.len())
                .ok_or_else(|| invalid("Project assets exceed 128 MiB"))?;
            files.insert(name, bytes);
        }
    }

    // Re-import precisely the staged bytes, not mutable source paths.
    let (tmp, _db, _models) = materialize(files.iter().map(|(p, d)| (p.as_str(), d.as_slice())))?;
    drop(tmp);
    let mut stamp = Stamps::new();
    for (name, data) in &files {
        let path = root.join(name);
        let before = stamp_file(&path)?;
        if before.1 != data.len() as u64
            || path.canonicalize()? != path
            || fs::read(&path)? != *data
            || stamp_file(&path)? != before
        {
            return Err(invalid("Asset changed while reading"));
        }
        stamp.insert(name.clone(), before);
    }
    Ok(Snapshot {
        assets,
        files,
        stamp,
    })
}
struct Refresh {
    root: PathBuf,
    stamp: Stamps,
    next: std::time::Instant,
    handle: tokio::runtime::Handle,
    task: Option<std::sync::mpsc::Receiver<io::Result<Option<Snapshot>>>>,
}
impl Refresh {
    fn retry(&mut self) {
        self.next = std::time::Instant::now() + std::time::Duration::from_secs(2);
    }
    fn poll(&mut self) -> io::Result<Option<Snapshot>> {
        if let Some(rx) = &self.task {
            let result = rx.try_recv();
            if matches!(result, Err(std::sync::mpsc::TryRecvError::Empty)) {
                return Ok(None);
            }
            self.task = None;
            return result.map_err(io::Error::other)?;
        }
        if std::time::Instant::now() >= self.next {
            self.next = std::time::Instant::now() + std::time::Duration::from_millis(300);
            let previous = self.stamp.clone();
            let dir = self.root.clone();
            let (tx, rx) = std::sync::mpsc::sync_channel(1);
            self.task = Some(rx);
            self.handle.spawn_blocking(move || {
                let dirty = previous
                    .iter()
                    .any(|(path, &stamp)| stamp_file(&dir.join(path)).ok() != Some(stamp));
                let result = if dirty {
                    load_snapshot(&dir).map(Some)
                } else {
                    Ok(None)
                };
                let _ = tx.send(result);
            });
        }
        Ok(None)
    }
}
type Imported = (
    tempfile::TempDir,
    xrack_assets::AssetDatabase,
    BTreeMap<String, xrack_runtime::MeshAsset3D>,
);
fn stage_files<'a>(
    files: impl Iterator<Item = (&'a str, &'a [u8])>,
) -> io::Result<tempfile::TempDir> {
    let tmp = tempfile::tempdir()?;
    let root = tmp.path().canonicalize()?;
    for (name, data) in files {
        let target = root.join(name);
        if let Some(parent) = target.parent() {
            fs::create_dir_all(parent)?;
        }
        fs::File::create_new(target)?.write_all(data)?;
    }
    Ok(tmp)
}
fn materialize<'a>(files: impl Iterator<Item = (&'a str, &'a [u8])>) -> io::Result<Imported> {
    let tmp = stage_files(files)?;
    let (db, models) = project::read_assets(&tmp.path().canonicalize()?)?;
    Ok((tmp, db, models))
}
fn prepare_upload(
    root: &Path,
    change: &xrack_game::collaboration::AssetChange,
) -> io::Result<xrack_game::collaboration::AssetCommit> {
    // Reject edits against an unpublished change, including changed sidecars.
    let mut stamps = Vec::new();
    for (name, data) in change.files() {
        let file = root.join(name);
        let base = if name == change.key() {
            change.previous()
        } else {
            data
        };
        let stamp = stamp_file(&file)?;
        if stamp.1 != base.len() as u64 || file.canonicalize()? != file || fs::read(&file)? != base
        {
            return Err(invalid("Server file changed"));
        }
        stamps.push((file, stamp));
    }
    // Reuse the regular project importer, including checks for inputs that
    // would become undeclared or unused after replacing a model.
    let temp = stage_files(change.files())?;
    let staged = load_snapshot(&temp.path().canonicalize()?)?;
    if staged.files.len() != change.files().count() {
        return Err(invalid("Published files cannot be changed"));
    }
    let path = root.join(change.key());
    let parent = path
        .parent()
        .ok_or_else(|| invalid("Missing asset folder"))?;
    let mut output = tempfile::NamedTempFile::new_in(parent)?;
    output.write_all(change.replacement())?;
    output
        .as_file()
        .set_permissions(path.metadata()?.permissions())?;
    output.as_file().sync_data()?;
    let expected = change.previous().to_vec();
    Ok(Box::new(move || {
        for (file, stamp) in stamps {
            if stamp_file(&file)? != stamp || file.canonicalize()? != file {
                return Err(invalid("Project assets changed during import"));
            }
        }
        if fs::read(&path)? != expected {
            return Err(invalid("Asset baseline changed"));
        }
        output.persist(path).map_err(|e| e.error)?;
        Ok(())
    }))
}

use crate::assets::{PublishedFiles as Files, changed_sources};

struct AssetDelta {
    files: Files,
    changed: Imported,
    images: project::Images,
    sounds: project::Sounds,
}

fn import_delta(previous: &Files, files: Files) -> io::Result<AssetDelta> {
    let dirty = changed_sources(previous, &files)?;
    let tmp = stage_files(files.iter().map(|(p, bytes)| (p.as_str(), bytes.as_ref())))?;
    let root = tmp.path().canonicalize()?;
    let db = xrack_assets::AssetDatabase::from_manifest(&files["assets.json"])?.resolve(&root)?;
    let dirty = dirty.resolve(&root)?;
    let models = project::models(&dirty)?;
    let images = project::images(&dirty)?;
    let sounds = project::sounds(&dirty)?;
    Ok(AssetDelta {
        files,
        changed: (tmp, db, models),
        sounds,
        images,
    })
}

pub(super) struct Reload {
    handle: tokio::runtime::Handle,
    // Compare with the last successfully installed revision, including after
    // a failed decode or validation. The transport retains immutable buffers.
    published: Files,
    pending: Option<std::sync::mpsc::Receiver<io::Result<AssetDelta>>>,
}
/// Validate the same registered data as a local preview.
pub struct Authority {
    server: DocumentServer,
    profile: crate::GameProfile,
    assets: Option<BTreeSet<String>>,
    refresh: Option<Refresh>,
}
impl Authority {
    pub async fn open(addr: SocketAddr, path: &Path) -> io::Result<Self> {
        Self::open_with_profile(addr, path, crate::GameProfile::new()?).await
    }
    pub async fn open_with_profile(
        addr: SocketAddr,
        path: &Path,
        profile: crate::GameProfile,
    ) -> io::Result<Self> {
        let server = DocumentServer::open(addr, 16, path, &profile).await?;
        profile.start(server.document(), Default::default())?;
        Ok(Self {
            server,
            profile,
            assets: None,
            refresh: None,
        })
    }
    /// Track validated changes to declared assets. Edits are persisted
    /// independently for each validated scene in the catalog.
    pub async fn project(addr: SocketAddr, dir: &Path) -> io::Result<Self> {
        Self::project_with_profile(addr, dir, crate::GameProfile::new()?).await
    }
    pub async fn project_with_profile(
        addr: SocketAddr,
        dir: &Path,
        profile: crate::GameProfile,
    ) -> io::Result<Self> {
        let root = dir.canonicalize()?;
        let editor = Editor::project_levels(&root, profile, false)?;
        let catalog = editor.levels.catalog.clone();
        let profile = editor.inspector.profile().clone();
        for (index, (_, map)) in editor.documents().enumerate() {
            if !super::logic::files::groups(map)?.is_empty()
                && (if index == editor.levels.index {
                    editor.doc.dirty()
                } else {
                    editor.levels.parked[&index].doc.dirty()
                })
            {
                return Err(invalid(
                    "Save updated script snapshots before starting collaboration",
                ));
            }
        }
        let snapshot = load_snapshot(&root)?;
        let Snapshot {
            assets,
            files,
            stamp,
        } = snapshot;
        let server = DocumentServer::project(addr, 16, &root, &catalog, files, &profile).await?;
        for map in server.documents() {
            editor.inspector.validate(map)?;
            profile.start(map, Default::default())?;
        }
        Ok(Self {
            server,
            profile,
            assets: Some(assets),
            refresh: Some(Refresh {
                root,
                stamp,
                next: std::time::Instant::now(),
                task: None,
                handle: tokio::runtime::Handle::current(),
            }),
        })
    }
    pub fn require_tls(mut self, dir: &Path) -> io::Result<Self> {
        self.server = self
            .server
            .require_tls(xrack_game::transport::Identity::load(dir)?)?;
        Ok(self)
    }
    pub fn restrict(mut self, path: &Path) -> io::Result<Self> {
        self.server = self
            .server
            .restrict(xrack_game::transport::Accounts::load(path)?)?;
        Ok(self)
    }
    pub fn allow_uploads(mut self) -> io::Result<Self> {
        let root = self
            .refresh
            .as_ref()
            .ok_or_else(|| invalid("Only shared projects can upload assets"))?
            .root
            .clone();
        self.server = self
            .server
            .allow_uploads(move |change| prepare_upload(&root, change))?;
        Ok(self)
    }
    pub fn address(&self) -> io::Result<SocketAddr> {
        self.server.address()
    }
    pub fn poll(&mut self) -> io::Result<usize> {
        if let Some(refresh) = &mut self.refresh {
            match refresh.poll() {
                Ok(Some(next)) => {
                    let valid = self.server.documents().try_for_each(|map| {
                        map.validate_assets(&self.profile, |k| {
                            k.is_empty() || next.assets.contains(k)
                        })
                    });
                    match valid.and_then(|()| self.server.publish(next.files)) {
                        Ok(_) => {
                            self.assets = Some(next.assets);
                            refresh.stamp = next.stamp;
                        }
                        Err(e) => {
                            eprintln!("Keep published assets, Update failed {e}");
                            refresh.retry();
                        }
                    }
                }
                Err(e) => {
                    eprintln!("Keep published assets, Import failed {e}");
                    refresh.retry();
                }
                Ok(None) => {}
            }
        }
        let generation = self.server.asset_generation();
        let edits = self.server.poll(&self.profile, |m| {
            if let Some(assets) = &self.assets {
                m.validate_assets(&self.profile, |key| key.is_empty() || assets.contains(key))?;
            }
            self.profile.start(m, Default::default()).map(|_| ())
        })?;
        if self.server.asset_generation() != generation
            && let Some(refresh) = &mut self.refresh
        {
            // Discard any snapshot taken before the compare-and-swap commit.
            refresh.task = None;
            refresh.next = std::time::Instant::now();
        }
        Ok(edits)
    }
}

fn local_bytes(file: &Path) -> io::Result<Vec<u8>> {
    let mut bytes = Vec::new();
    fs::File::open(file)?
        .take(MAX_PROJECT_BYTES as u64 + 1)
        .read_to_end(&mut bytes)?;
    if bytes.len() > MAX_PROJECT_BYTES {
        return Err(invalid("File exceeds project size limit"));
    }
    Ok(bytes)
}

/// Copy a published input to a new local file, or upload a replacement
/// against an explicitly supplied base. No map edits are sent.
pub async fn transfer_asset(
    addr: SocketAddr,
    credentials: &Path,
    server: Option<&str>,
    name: &str,
    file: &Path,
    base: Option<&Path>,
    merge_blocks: bool,
) -> io::Result<String> {
    let mut peer = Collaborator::connect_tls(addr, Identity::load(credentials)?, server).await?;
    let Some(base) = base else {
        let bytes = peer
            .asset_files()
            .get(name)
            .ok_or_else(|| invalid("Published asset not found"))?;
        fs::File::create_new(file)?.write_all(bytes)?;
        return Ok(format!(
            "Downloaded {name}, Asset revision {}, total {} bytes",
            peer.asset_generation(),
            bytes.len()
        ));
    };
    let original = local_bytes(base)?;
    let draft = local_bytes(file)?;
    let size = if merge_blocks {
        let remote = peer
            .asset_files()
            .get(name)
            .cloned()
            .ok_or_else(|| invalid("Published asset not found"))?;
        let merged = xrack_game::collaboration::merge_asset_blocks(&original, &draft, &remote)?;
        if merged == remote.as_ref() {
            return Ok(format!(
                "Already applied remotely, Asset revision {}",
                peer.asset_generation()
            ));
        }
        peer.push_asset(name, &remote, &merged)?
    } else {
        peer.push_asset(name, &original, &draft)?
    };
    let reg = crate::GameProfile::new()?;
    let mut local = peer.document().clone();
    tokio::time::timeout(std::time::Duration::from_secs(60), async {
        loop {
            if let Update::Replace(next) = peer.sync(&local, &reg)? {
                local = *next;
            }
            if let Some(result) = peer.take_asset_result() {
                return result.map(|n| {
                    format!("Published {name}, Asset revision {n}, Delta package {size} bytes")
                });
            }
            tokio::time::sleep(std::time::Duration::from_millis(5)).await;
        }
    })
    .await?
}
pub async fn join(
    addr: SocketAddr,
    path: PathBuf,
    imports: &[PathBuf],
) -> io::Result<(Studio, SceneScope)> {
    join_with(addr, path, imports, None).await
}
pub async fn join_with(
    addr: SocketAddr,
    path: PathBuf,
    imports: &[PathBuf],
    tls: Option<(&Path, Option<&str>)>,
) -> io::Result<(Studio, SceneScope)> {
    join_scene(addr, path, imports, tls, None).await
}
pub async fn join_scene(
    addr: SocketAddr,
    path: PathBuf,
    imports: &[PathBuf],
    tls: Option<(&Path, Option<&str>)>,
    scene: Option<&str>,
) -> io::Result<(Studio, SceneScope)> {
    join_scene_with_profile(addr, path, imports, tls, scene, crate::GameProfile::new()?).await
}
pub async fn join_scene_with_profile(
    addr: SocketAddr,
    path: PathBuf,
    imports: &[PathBuf],
    tls: Option<(&Path, Option<&str>)>,
    scene: Option<&str>,
    reg: crate::GameProfile,
) -> io::Result<(Studio, SceneScope)> {
    if path.try_exists()? {
        return Err(invalid(
            "Collaborative copy needs a new path. Keep the existing file",
        ));
    }
    let channel = if let Some((dir, name)) = tls {
        Channel::connect_tls(addr, Identity::load(dir)?, name).await?
    } else {
        Channel::connect(addr).await?
    };
    let peer = Collaborator::subscribe(channel, scene).await?;
    let mut cache = None;
    let (sources, assets) = if peer.scene_name().is_some() {
        if !imports.is_empty() {
            return Err(invalid(
                "Shared project already has a snapshot. Remove --asset",
            ));
        }
        let (tmp, db, assets) = materialize(
            peer.asset_files()
                .iter()
                .map(|(p, b)| (p.as_str(), b.as_ref())),
        )?;
        cache = Some(tmp);
        (db, assets)
    } else {
        project::import(imports)?
    };
    let mut doc = History::new(peer.document().clone(), 64);
    doc.mark_saved();
    let mut editor = Editor::from_document(MapFile::new(path), doc, sources, assets, reg)?;
    editor.inspector.validate(editor.doc.current())?;
    editor.asset_cache = cache;
    editor.reload = Some(Reload {
        published: peer.asset_files().clone(),
        handle: tokio::runtime::Handle::current(),
        pending: None,
    });
    editor.peer = Some(peer);
    mount(editor, false)
}

impl Editor {
    fn accept_map(&mut self, map: WorldMap, saved: bool) -> io::Result<()> {
        self.inspector.validate(&map)?;
        let exists = |k| map.objects.iter().any(|p| p.id == k);
        if self.selected.is_none_or(|k| !exists(k)) {
            self.selected = map.objects.first().map(|p| p.id);
        }
        self.selected_set.retain(|k| exists(*k));
        self.road_start = None;
        self.linking = false;
        self.placing = false;
        self.confirm = false;
        self.drag = None;
        for p in &map.objects {
            if !self.palette.contains(&p.kind) {
                self.palette.push(p.kind.clone())
            }
        }
        // Remote history must never be undone by a local full-document undo.
        self.doc = History::new(map, 64);
        if saved {
            self.doc.mark_saved();
        }
        Ok(())
    }
    pub(super) fn sync_label(&self, ui: &mut Studio) {
        ui.set_online(self.peer.is_some());
        ui.set_disconnected(self.offline);
        if let Some(peer) = &self.peer {
            ui.set_conflict(peer.conflicted());
            let status = if self.offline {
                "Disconnected"
            } else if peer.conflicted() {
                "Conflict"
            } else if self.doc.dirty() {
                "Syncing"
            } else {
                "Collaboration"
            };
            let name = peer.scene_name().unwrap_or("");
            ui.set_room(format!(
                "{status} {} · r{} {name}",
                peer.cursors().len() + 1,
                peer.revision()
            ));
        }
    }
    pub(super) fn cursor(&mut self, at: [f64; 2], hover: bool) -> io::Result<()> {
        let point = if hover {
            if self.preview {
                self.ground_point(at).ok().and_then(|[x, z]| {
                    super::project(self.doc.current(), [360. + x * 20., 240. + z * 20.]).ok()
                })
            } else {
                super::project(self.doc.current(), at).ok()
            }
        } else {
            None
        };
        if let Some(peer) = &mut self.peer {
            peer.set_cursor(point)?;
        }
        Ok(())
    }
    pub(super) fn conflict_action(&mut self, ui: &mut Studio, action: &str) -> io::Result<String> {
        use xrack_game::map::EditChoice;
        if action == "resolve-close" {
            self.review_edits = None;
            ui.set_resolve_open(false);
            return Ok("Both versions unchanged".into());
        }
        let peer = self
            .peer
            .as_mut()
            .ok_or_else(|| invalid("Connect to a shared scene"))?;
        if self.offline || self.session.is_some() {
            return Err(invalid("Stay online and stop play"));
        }
        if action == "resolve-open" {
            let mut rows = vec![];
            let revision = peer.revision();
            // The provisional all-remote choice may leave a dangling local
            // reference. Review all rows before validating the actual choices.
            let provisional = peer.review_edits(
                self.doc.current(),
                revision,
                self.inspector.registry(),
                |row| {
                    rows.push((row, None));
                    Ok(EditChoice::Remote)
                },
            );
            if rows.is_empty() {
                provisional?;
                return Err(invalid(
                    "No conflicts to review. Check the region lock, permissions and server messages.",
                ));
            }
            self.review_edits = Some(Box::new(Review {
                revision,
                original: self.doc.current().clone(),
                rows,
                selected: 0,
            }));
        }
        let state = self
            .review_edits
            .as_mut()
            .ok_or_else(|| invalid("Reopen conflict review"))?;
        if peer.revision() != state.revision || self.doc.current() != &state.original {
            self.review_edits = None;
            ui.set_resolve_open(false);
            return Err(invalid("Scene changed. Selection expired. Check again"));
        }
        let count = state.rows.len();
        match action {
            "resolve-local" => state.rows[state.selected].1 = Some(EditChoice::Local),
            "resolve-remote" => state.rows[state.selected].1 = Some(EditChoice::Remote),
            "resolve-next" => state.selected = (state.selected + 1) % count,
            "resolve-prev" => state.selected = state.selected.checked_sub(1).unwrap_or(count - 1),
            "resolve-apply" => {
                let mut rows = state.rows.iter();
                let merged = peer.review_edits(
                    self.doc.current(),
                    state.revision,
                    self.inspector.registry(),
                    |row| {
                        rows.next()
                            .filter(|(item, _)| item == &row)
                            .and_then(|(_, choice)| *choice)
                            .ok_or_else(|| invalid("Choose a version for each conflict"))
                    },
                )?;
                if rows.next().is_some() {
                    return Err(invalid("Conflict set changed"));
                }
                self.inspector.validate(&merged)?;
                super::workbench::motion::validate(&merged, &self.assets)?;
                merged.to_scene()?;
                let copy = backup(self.file.path(), state.revision, self.doc.current())?;
                let saved = merged == *peer.document();
                peer.accept_remote()?;
                self.accept_map(merged, saved)?;
                self.set_terrain(ui)?;
                self.review_edits = None;
                ui.set_resolve_open(false);
                self.sync_label(ui);
                return Ok(format!("Merged · Local copy {}", copy.display()));
            }
            "resolve-open" => {}
            _ => return Err(invalid("Unknown conflict action")),
        }
        let (row, choice) = &state.rows[state.selected];
        let remaining = state.rows.iter().filter(|(_, c)| c.is_none()).count();
        ui.set_resolve_title(format!(
            "r{}   ·   {} / {}    {}    {}",
            state.revision,
            state.selected + 1,
            count,
            if row.actor == 0 {
                "Scene".to_owned()
            } else {
                format!("#{}", row.actor)
            },
            row.path
        ));
        ui.set_resolve_choice(match choice {
            None => 0,
            Some(EditChoice::Local) => 1,
            Some(EditChoice::Remote) => 2,
        });
        ui.set_resolve_base(row.base.clone());
        ui.set_resolve_local(row.local.clone());
        ui.set_resolve_remote(row.remote.clone());
        ui.set_resolve_left(remaining as i64);
        ui.set_resolve_open(true);
        Ok("Non-conflicting edits are kept · Keep a local copy on confirmation".into())
    }
    pub(super) fn next_peer(&mut self, ui: &mut Studio) {
        let Some(peer) = &self.peer else {
            return;
        };
        let current = ui.get_follow_id() as u64;
        let next = peer
            .cursors()
            .iter()
            .find(|(id, p)| id.0 > current && p.is_some())
            .map_or(0, |(id, _)| id.0);
        ui.set_follow_id(next as i64);
        if next != 0 {
            self.preview = true;
        }
        ui.set_notice(if next != 0 {
            format!("Following P{next} · Click room status to switch or leave")
        } else {
            "Follow off · An online peer must move the scene cursor".into()
        });
        self.follow_peer(ui);
        self.draw(ui, false);
        self.show_peers(ui);
    }
    pub(super) fn follow_peer(&mut self, ui: &mut Studio) -> bool {
        let id = ui.get_follow_id();
        if id <= 0 {
            return false;
        }
        let Some(p) = self.peer.as_ref().and_then(|peer| {
            peer.cursors()
                .iter()
                .find(|(key, _)| key.0 == id as u64)
                .map(|(_, p)| p)
        }) else {
            ui.set_follow_id(0);
            return false;
        };
        let Some([u, v]) = *p else {
            return false;
        };
        if !self.preview
            || self.drag.is_some()
            || self.camera_drag.is_some()
            || self.panels.mode != 0
        {
            return false;
        }
        let (w, h, s) = super::dimensions(self.doc.current());
        let center = [
            (f64::from(u) - w * 0.5) / s,
            0.,
            (f64::from(v) - h * 0.5) / s,
        ];
        if self.camera.center() == center {
            return false;
        }
        self.camera.focus(center);
        true
    }
    pub(super) fn show_peers(&self, ui: &mut Studio) {
        let Some(peer) = &self.peer else { return };
        let (w, h, s) = super::dimensions(self.doc.current());
        let rows = peer
            .cursors()
            .iter()
            .filter_map(|(id, p)| {
                let [u, v] = (*p)?;
                let [x, y] = super::route_screen(
                    self.preview,
                    self.camera,
                    [(f64::from(u) - w / 2.) / s, 0., (f64::from(v) - h / 2.) / s],
                );
                (x.is_finite() && y.is_finite()).then(|| crate::studio_ui::PeerCursor {
                    x,
                    y,
                    label: format!("P{}", id.0),
                })
            })
            .collect::<Vec<_>>();
        ui.set_peers(rows);
        self.draw_reservations(ui);
        self.sync_label(ui);
    }
    pub(super) fn sync_tick(
        &mut self,
        ui: &mut Studio,
        resolve: bool,
    ) -> io::Result<Option<String>> {
        if self.session.is_some() || self.drag.is_some() || self.offline {
            return Ok(None);
        }
        let Some(peer) = self.peer.as_mut() else {
            return Ok(None);
        };
        if resolve {
            if !peer.conflicted() {
                return Err(invalid("No pending conflicts"));
            }
            let copy = backup(self.file.path(), peer.revision(), self.doc.current())?;
            self.review_edits = None;
            ui.set_resolve_open(false);
            let map = peer.accept_remote()?;
            self.accept_map(map, true)?;
            self.set_terrain(ui)?;
            return Ok(Some(format!(
                "Shared map received, Local conflict copy saved to {}",
                copy.display()
            )));
        }
        if let Some(reload) = &mut self.reload
            && let Some(rx) = &reload.pending
        {
            let result = rx.try_recv();
            if matches!(result, Err(std::sync::mpsc::TryRecvError::Empty)) {
                return Ok(None);
            }
            reload.pending = None;
            let AssetDelta {
                files,
                changed: (tmp, db, changed),
                images: textures,
                sounds: clips,
            } = result.map_err(io::Error::other)??;
            let mut assets = self.assets.clone();
            let mut images = self.images.clone();
            assets.retain(|key, _| db.source(key).is_some());
            images.retain(|key, _| db.source(key).is_some());
            assets.extend(changed);
            images.extend(textures);
            let mut sounds = self.sounds.clone();
            sounds.retain(|key, _| db.source(key).is_some());
            sounds.extend(clips);
            crate::assets::validate_bank(&sounds)?;
            crate::play::validate_audio(peer.document(), &sounds)?;
            crate::board::validate(peer.document(), &images)?;
            super::workbench::motion::validate(peer.document(), &assets)?;
            peer.document()
                .validate_assets(self.inspector.registry(), |key| {
                    key.is_empty()
                        || assets.contains_key(key)
                        || images.contains_key(key)
                        || sounds.contains_key(key)
                })?;
            self.palette
                .retain(|name| !self.assets.contains_key(name) || assets.contains_key(name));
            for name in assets.keys() {
                if !self.palette.contains(name) {
                    self.palette.push(name.clone());
                }
            }
            self.inspector.assets(assets.keys().cloned());
            self.inspector.images(images.keys().cloned());
            self.images = images;
            self.inspector.sounds(&sounds)?;
            self.sounds = sounds;
            self.audition = None;
            self.surfaces = Default::default();
            self.sources = db;
            self.assets = assets;
            self.asset_cache = Some(tmp);
            self.edited_models = Default::default();
            self.forest = Default::default();
            reload.published = files;
            self.brush = None;
            if self.doc.current() == peer.document() {
                self.doc.mark_saved();
            }
            return Ok(Some(format!(
                "Models and materials synced  ·  Asset revision {}  ·  Transferred {} bytes",
                peer.asset_generation(),
                peer.asset_delta_bytes()
            )));
        }
        let update = match peer.sync(self.doc.current(), self.inspector.registry()) {
            Ok(update) => update,
            Err(e) => {
                self.offline = true;
                return Err(e);
            }
        };
        let revision = peer.revision();
        if matches!(update, Update::Idle | Update::Saved)
            && let Some(result) = peer.take_asset_result()
        {
            if matches!(update, Update::Saved) {
                self.doc.mark_saved();
            }
            return result.map(|n| {
                Some(format!(
                    "Server confirmed asset lock operation · Asset revision {n}"
                ))
            });
        }
        match update {
            Update::Assets => {
                let reload = self
                    .reload
                    .as_mut()
                    .ok_or_else(|| invalid("Asset sync not initialized"))?;
                let files = peer.asset_files().clone();
                let (tx, rx) = std::sync::mpsc::sync_channel(1);
                reload.pending = Some(rx);
                let previous = reload.published.clone();
                reload.handle.spawn_blocking(move || {
                    let _ = tx.send(import_delta(&previous, files));
                });
                Ok(None)
            }
            Update::Idle | Update::Sent => Ok(None),
            Update::Conflict(reason) => Err(io::Error::other(format!(
                "Edit conflict, Local draft kept. {reason}"
            ))),
            Update::Saved => {
                self.doc.mark_saved();
                Ok(Some(format!("Shared map saved  ·  r{revision}")))
            }
            Update::Replace(map) => {
                let saved = map.as_ref() == peer.document();
                if let Err(e) = self.accept_map(*map, saved) {
                    self.offline = true;
                    return Err(e);
                }
                self.set_terrain(ui)?;
                Ok(Some(format!("Shared map synced  ·  r{revision}")))
            }
        }
    }
}

pub(super) struct Review {
    revision: u64,
    original: WorldMap,
    rows: Vec<(
        xrack_game::map::EditConflict,
        Option<xrack_game::map::EditChoice>,
    )>,
    selected: usize,
}
fn backup(path: &std::path::Path, revision: u64, map: &WorldMap) -> io::Result<std::path::PathBuf> {
    let copy = path.with_extension(format!(
        "r{revision}-{}.xrscene",
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_err(io::Error::other)?
            .as_nanos()
    ));
    MapFile::new(&copy).save(map)?;
    Ok(copy)
}
