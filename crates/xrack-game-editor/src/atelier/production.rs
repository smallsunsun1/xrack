//! Desktop stage transactions. Keep sources and cooked art outside the executable.
use super::{
    Result,
    publish_stage::{Batch, Revisions},
    read,
};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::{Path, PathBuf},
};
use xrack::effects::stage2d::Production;
use xrack_game::{
    stage2d::{self as data, Scene, Skill},
    vfx,
};

#[derive(Default, Clone, Debug, Serialize, Deserialize)]
pub struct Document {
    pub scene: Scene,
    /// Only authoring overrides. Unedited external modules stay hot reloadable.
    pub skills: BTreeMap<String, Skill>,
    pub generated: BTreeMap<String, String>,
    pub mounts: BTreeMap<String, PathBuf>,
}

impl Document {
    pub fn open(file: &Path) -> Result<Self> {
        Ok(Self {
            scene: Scene::decode(&read(file, 8 << 20)?)?,
            ..Self::default()
        })
    }
    pub fn resolve(&self, root: &Path, key: &str) -> Result<PathBuf> {
        data::asset("", key)?;
        let (folder, name) = if let Some((alias, tail)) = key.split_once('/')
            && let Some(mount) = self.mounts.get(alias)
        {
            (mount.as_path(), tail)
        } else {
            (root, key)
        };
        let base = folder.canonicalize().map_err(|e| e.to_string())?;
        let file = base
            .join(name)
            .canonicalize()
            .map_err(|e| format!("Missing stage input '{key}': {e}"))?;
        if !file.starts_with(base) || !file.is_file() {
            return Err(format!("Stage input outside project: {key}"));
        }
        Ok(file)
    }
    pub fn contents(&self, root: &Path, key: &str) -> Result<Vec<u8>> {
        if let Some(source) = self.generated.get(key) {
            return Ok(source.as_bytes().to_vec());
        }
        if let Some(skill) = self.skills.get(key) {
            return skill.encode();
        }
        read(&self.resolve(root, key)?, 256 << 20)
    }
    pub fn import(&mut self, root: &Path, path: &Path) -> Result<String> {
        let file = path.canonicalize().map_err(|e| e.to_string())?;
        if !file.is_file() {
            return Err("Choose a file to place".into());
        }
        let path =
            if let Ok(local) = file.strip_prefix(root.canonicalize().map_err(|e| e.to_string())?) {
                local.to_owned()
            } else {
                let folder = super::folder(&file);
                let alias = if let Some((id, _)) =
                    self.mounts.iter().find(|(_, dir)| dir.as_path() == folder)
                {
                    id.clone()
                } else {
                    let id = (1..=8192)
                        .map(|i| format!("import-{i}"))
                        .find(|key| !self.mounts.contains_key(key) && !root.join(key).exists())
                        .ok_or("Too many asset folders")?;
                    self.mounts.insert(id.clone(), folder.to_owned());
                    id
                };
                PathBuf::from(alias).join(file.file_name().ok_or("Missing input name")?)
            };
        data::asset(
            "",
            &path
                .to_str()
                .ok_or("Invalid input path")?
                .replace('\\', "/"),
        )
    }
    pub fn launch(
        &self,
        root: &Path,
        tier: vfx::DeviceTier,
        tick: u32,
    ) -> Result<Production<'static>> {
        let files = self.clone();
        let directory = root.to_path_buf();
        let mut play = Production::load(
            self.scene.clone(),
            tier,
            move |key| files.contents(&directory, key),
            |key| {
                let path = self.resolve(root, key)?;
                let mesh =
                    xrack_scene_import::load_project_mesh(&path, super::folder(&path), &|_| {})?;
                let vertices = Production::vertices(mesh.asset.asset().ok_or("No mesh geometry")?);
                Ok(vertices)
            },
        )?;
        for key in play.plan.users.keys() {
            if !self.skills.contains_key(key) && !self.generated.contains_key(key) {
                self.resolve(root, key)?;
            }
        }
        for (skill, cast) in play.plan.skills.iter().zip(&self.scene.casts) {
            for device in vfx::DeviceTier::ALL {
                let compiled = skill
                    .class
                    .variant(&skill.graph, device, cast.critical)
                    .compile(skill.class.limits(device, cast.critical))
                    .map_err(|e| format!("{} / {device:?}: {e}", cast.id))?;
                if cast.critical && compiled.count == 0 && compiled.flow.is_none() {
                    return Err(format!("{} has no visible emitter on {device:?}", cast.id));
                }
            }
        }
        play.seek(tick.min(self.scene.duration))?;
        Ok(play)
    }

    pub fn revisions(
        &self,
        root: &Path,
        file: Option<&Path>,
        plan: &data::Plan,
    ) -> Result<Revisions> {
        let mut revisions = Revisions::stage(file, &self.scene)?;
        self.track_skills(root, plan, &mut revisions)?;
        Ok(revisions)
    }
    pub fn track_skills(
        &self,
        root: &Path,
        plan: &data::Plan,
        versions: &mut Revisions,
    ) -> Result<()> {
        let mut observed = BTreeMap::new();
        for (cast, skill) in plan.scene.casts.iter().zip(&plan.skills) {
            let key = &cast.skill;
            if !key.ends_with(".xrskill")
                || self.skills.contains_key(key)
                || self.generated.contains_key(key)
            {
                continue;
            }
            if let Some(previous) = observed.insert(key, &skill.script) {
                if previous != &skill.script {
                    return Err(format!("Shared skill '{key}' changed while loading"));
                }
                continue;
            }
            let path = self.resolve(root, key)?;
            versions.remember(&path, |bytes| Ok(Skill::decode(bytes)? == skill.script))?;
        }
        Ok(())
    }

    /// Copy a verified dependency set first. Publish the stage last. The
    /// destination never references the editor's absolute import paths.
    pub fn save(
        &self,
        root: &Path,
        target: &Path,
        plan: &data::Plan,
        versions: &Revisions,
        tick: u32,
    ) -> Result<(Self, Production<'static>, Revisions)> {
        plan.preflight()?;
        let mut batch = Batch::default();
        if target.extension().is_none_or(|v| v != "xrstage") {
            return Err("Choose an .xrstage file".into());
        }
        let folder = super::folder(target);
        fs::create_dir_all(folder).map_err(|e| e.to_string())?;
        let base = folder.canonicalize().map_err(|e| e.to_string())?;
        let mut stage = plan.scene.clone();
        stage.geometry.clear();
        let mut keys = plan.users.keys().cloned().collect::<BTreeSet<_>>();
        for skill in &plan.skills {
            for output in skill.graph.emitters.iter().flat_map(|l| &l.outputs) {
                let vfx::Output::Mesh { asset } = output else {
                    continue;
                };
                let key = data::asset(&skill.key, asset)?;
                let file = self.resolve(root, &key)?;
                let dir = super::folder(&file);
                let mesh = xrack_scene_import::load_project_mesh(&file, dir, &|_| {})?;
                if !stage.geometry.contains_key(&key) {
                    let staging = tempfile::tempdir_in(&base).map_err(|e| e.to_string())?;
                    let payload = staging.path().join("particles.xra");
                    let mut writer = xrack_assets::native::Writer::create(
                        &payload,
                        xrack_scene_import::pack_mesh_image,
                    )
                    .map_err(|e| e.to_string())?;
                    writer
                        .mesh(
                            "particles",
                            mesh.asset.asset().ok_or("Invalid particle mesh")?,
                        )
                        .map_err(|e| e.to_string())?;
                    let interface = writer.finish().map_err(|e| e.to_string())?;
                    let bytes = read(&payload, 256 << 20)?;
                    let name = format!("{}.xra", xrack_game::asset_id::digest(&bytes));
                    if !stage.geometry.values().any(|page| page.file == name) {
                        batch.add(&base.join(&name), &bytes, versions, target)?;
                    }
                    stage.geometry.insert(
                        key.clone(),
                        data::MeshPage {
                            file: name,
                            interface,
                        },
                    );
                }
                for input in mesh.inputs {
                    let local = input
                        .strip_prefix(dir)
                        .map_err(|_| "Mesh reference outside stage")?;
                    keys.insert(data::asset(
                        &key,
                        &local.to_string_lossy().replace('\\', "/"),
                    )?);
                }
            }
        }
        for key in keys {
            data::asset("", &key)?;
            let destination = base.join(&key);
            let mut dir = base.clone();
            for segment in key.split('/').take(key.split('/').count() - 1) {
                dir.push(segment);
                if !dir.exists() {
                    fs::create_dir(&dir).map_err(|e| e.to_string())?;
                }
                if !dir
                    .canonicalize()
                    .map_err(|e| e.to_string())?
                    .starts_with(&base)
                {
                    return Err("Stage folder escaped export".into());
                }
            }
            if destination.is_symlink() {
                return Err("Refusing to replace a linked stage asset".into());
            }
            if let Some(content) = self.generated.get(&key) {
                batch.add(&destination, content.as_bytes(), versions, target)?;
                continue;
            }
            if let Some(skill) = self.skills.get(&key) {
                batch.add(&destination, &skill.encode()?, versions, target)?;
                continue;
            }
            let source = self.resolve(root, &key)?;
            if destination.exists() {
                if destination.canonicalize().map_err(|e| e.to_string())? == source {
                    continue;
                }
                if !same_file(&source, &destination)? {
                    return Err(format!("Export conflict for '{key}'"));
                }
            } else {
                batch.copy(source, destination)?;
            }
        }
        batch.add(target, &stage.encode()?, versions, target)?;
        batch.finish(|| {
            let reloaded = Self::open(target)?;
            let linked = reloaded.launch(&base, plan.tier, tick)?;
            if linked.plan.identity()? != plan.identity()? {
                return Err("Saved stage identity changed during publication".into());
            }
            // Capture the versions before releasing the publication locks.
            let saved = reloaded.revisions(&base, Some(target), &linked.plan)?;
            Ok((reloaded, linked, saved))
        })
    }
}
pub(super) fn same_file(a: &Path, b: &Path) -> Result<bool> {
    use std::io::Read;
    let mut left = fs::File::open(a).map_err(|e| e.to_string())?;
    let mut right = fs::File::open(b).map_err(|e| e.to_string())?;
    if left.metadata().map_err(|e| e.to_string())?.len()
        != right.metadata().map_err(|e| e.to_string())?.len()
    {
        return Ok(false);
    }
    let mut one = vec![0; 65536];
    let mut two = vec![0; 65536];
    loop {
        let n = left.read(&mut one).map_err(|e| e.to_string())?;
        if n == 0 {
            return Ok(true);
        }
        right.read_exact(&mut two[..n]).map_err(|e| e.to_string())?;
        if one[..n] != two[..n] {
            return Ok(false);
        }
    }
}
