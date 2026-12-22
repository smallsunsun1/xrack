//! The same declared asset loader is used for preview and remote playback.
use super::invalid;
use std::{collections::BTreeMap, fs, io, path::Path};
use xrack_assets::AssetDatabase;
use xrack_runtime::MeshAsset3D;
pub type Sounds = BTreeMap<String, xrack_game::audio::SoundClip>;
pub fn sound_key(key: &str) -> bool {
    key.ends_with(".xrsound")
}
pub fn model_key(key: &str) -> bool {
    !image_key(key) && !sound_key(key)
}
pub fn sound(path: &Path) -> io::Result<xrack_game::audio::SoundClip> {
    let decoded = xrack_media::decode_effect(path).map_err(io::Error::other)?;
    xrack_game::audio::SoundClip::from_stereo(decoded)
}
/// Reject oversized decoded libraries before publishing them. Instances
/// and sessions retain the same immutable decoded buffers.
pub(crate) fn check_sound_memory(bytes: usize) -> io::Result<()> {
    if bytes > 128 * 1024 * 1024 {
        return Err(invalid("Decoded sound library exceeds 128 MiB"));
    }
    Ok(())
}
pub(crate) fn sound_bytes(bank: &Sounds) -> usize {
    bank.values()
        .fold(0usize, |n, clip| n.saturating_add(clip.bytes()))
}
pub fn validate_bank(bank: &Sounds) -> io::Result<()> {
    check_sound_memory(sound_bytes(bank))
}
pub fn sounds(db: &AssetDatabase) -> io::Result<Sounds> {
    let mut result = Sounds::new();
    let mut seen = BTreeMap::new();
    let mut used = 0usize;
    for (key, s) in db.iter().filter(|(key, _)| sound_key(key)) {
        if s.inputs.len() != 1 || !s.inputs.contains(&s.file) {
            return Err(invalid("Sound file missing from manifest"));
        }
        let clip = match seen.entry(&s.file) {
            std::collections::btree_map::Entry::Occupied(v) => v.into_mut(),
            std::collections::btree_map::Entry::Vacant(v) => v.insert(sound(&s.file)?),
        };
        used = used.saturating_add(clip.bytes());
        check_sound_memory(used)?;
        result.insert(key.to_owned(), clip.clone());
    }
    Ok(result)
}

pub type Images = BTreeMap<String, xrack_runtime::TextureData2D>;
pub fn image_key(key: &str) -> bool {
    key.ends_with(".xrtex")
}
pub fn image(path: &Path) -> io::Result<xrack_runtime::TextureData2D> {
    use std::io::Read;
    let mut raw = Vec::new();
    let f = fs::File::open(path)?;
    if !f.metadata()?.is_file() {
        return Err(invalid("Select PNG File"));
    }
    f.take(xrack_assets::MAX_ASSET_BYTES + 1)
        .read_to_end(&mut raw)?;
    if raw.len() as u64 > xrack_assets::MAX_ASSET_BYTES {
        return Err(invalid("Texture exceeds size limit"));
    }
    let raster = xrack_assets::decode_png(&raw).map_err(io::Error::other)?;
    let [w, h] = raster.size;
    let data = xrack_runtime::TextureData2D::from_rgba8(w.into(), h.into(), raster.rgba);
    if !data.is_valid() {
        return Err(invalid("Invalid texture size"));
    }
    Ok(data)
}
pub fn images(db: &AssetDatabase) -> io::Result<Images> {
    db.iter()
        .filter(|(key, _)| image_key(key))
        .map(|(key, s)| {
            if s.inputs.len() != 1 || !s.inputs.contains(&s.file) {
                return Err(invalid("Texture missing from manifest"));
            }
            Ok((key.to_owned(), image(&s.file)?))
        })
        .collect()
}
pub fn models(db: &AssetDatabase) -> io::Result<BTreeMap<String, MeshAsset3D>> {
    db.iter()
        .filter(|(key, _)| model_key(key))
        .map(|(key, s)| {
            let loaded =
                xrack_scene_import::load_declared_mesh(&s.file, Default::default(), &s.inputs)
                    .map_err(io::Error::other)?;
            Ok((key.to_owned(), loaded.asset))
        })
        .collect()
}

#[derive(Clone, Default)]
pub struct Assets {
    pub identity: u64,
    pub meshes: BTreeMap<String, MeshAsset3D>,
    pub images: Images,
    pub sounds: Sounds,
    pub marks: crate::logic::SceneMarks,
}
impl Assets {
    pub fn load(root: &Path) -> io::Result<Self> {
        let db =
            AssetDatabase::from_manifest(&fs::read(root.join("assets.json"))?)?.resolve(root)?;
        let marks = match fs::read(root.join("debug.json")) {
            Ok(data) if data.len() <= 256 * 1024 => serde_json::from_slice(&data)?,
            Err(e) if e.kind() == io::ErrorKind::NotFound => Default::default(),
            _ => return Err(invalid("Invalid breakpoint metadata")),
        };
        Self::from_database(root, &db, marks)
    }

    pub(crate) fn from_database(
        root: &Path,
        db: &AssetDatabase,
        marks: crate::logic::SceneMarks,
    ) -> io::Result<Self> {
        // A map without a companion and a project with no declared assets
        // have the same inputs, including when replayed in another process.
        if db.iter().next().is_none() {
            return Ok(Self {
                marks,
                ..Self::default()
            });
        }
        // Content identity excludes debugger marks and temporary directory names.
        use std::{
            hash::{DefaultHasher, Hash, Hasher},
            io::Read,
        };
        let mut stamp = DefaultHasher::new();
        let root = root.canonicalize()?;
        let mut seen = std::collections::BTreeSet::new();
        let mut buffer = vec![0u8; 65536];
        for (name, item) in db.iter() {
            name.hash(&mut stamp);
            item.file
                .strip_prefix(&root)
                .map_err(io::Error::other)?
                .hash(&mut stamp);
            for file in &item.inputs {
                file.strip_prefix(&root)
                    .map_err(io::Error::other)?
                    .hash(&mut stamp);
                if !seen.insert(file) {
                    continue;
                }
                let mut input = fs::File::open(file)?;
                input.metadata()?.len().hash(&mut stamp);
                loop {
                    let n = input.read(&mut buffer)?;
                    if n == 0 {
                        break;
                    }
                    stamp.write(&buffer[..n]);
                }
            }
        }
        Ok(Self {
            identity: stamp.finish(),
            meshes: models(db)?,
            images: images(db)?,
            sounds: sounds(db)?,
            marks,
        })
    }
}

/// Immutable project files from the last accepted publication.
pub type PublishedFiles = BTreeMap<String, std::sync::Arc<[u8]>>;

/// Return only new or modified assets (including shared sidecars). Resolve
/// the full manifest separately when deciding which old keys to retire.
pub fn changed_sources(
    previous: &PublishedFiles,
    next: &PublishedFiles,
) -> io::Result<xrack_assets::AssetDatabase> {
    let manifest = |files: &PublishedFiles| {
        let data = files
            .get("assets.json")
            .ok_or_else(|| invalid("Missing asset manifest"))?;
        if data.len() > 16 * 1024 * 1024 {
            return Err(invalid("Invalid asset manifest"));
        }
        xrack_assets::AssetDatabase::from_manifest(data)
    };
    let before = manifest(previous)?;
    let current = manifest(next)?;
    let mut dirty = xrack_assets::AssetDatabase::default();
    for (key, entry) in current.iter() {
        if before.source(key) != Some(entry)
            || entry.inputs.iter().any(|p| {
                let path = p.to_string_lossy().replace('\\', "/");
                match (previous.get(&path), next.get(&path)) {
                    (Some(a), Some(b)) => !std::sync::Arc::ptr_eq(a, b) && a != b,
                    _ => true,
                }
            })
        {
            dirty.register(key, entry.file.clone(), entry.inputs.clone())?;
        }
    }
    Ok(dirty)
}

#[test]
fn publication_reimports_shared_dependencies_and_new_keys_only() -> io::Result<()> {
    let mut db = AssetDatabase::default();
    let mut old = PublishedFiles::new();
    for name in ["oak", "pine", "rock"] {
        let path = format!("assets/{name}.gltf");
        let mut inputs = std::collections::BTreeSet::new();
        if name != "rock" {
            inputs.insert("assets/bark.png".into());
        }
        db.register(name, path.clone().into(), inputs)?;
        old.insert(path, vec![1].into());
    }
    old.insert("assets.json".into(), db.manifest()?.into());
    old.insert("assets/bark.png".into(), vec![2].into());
    let mut next = old.clone();
    next.insert("assets/bark.png".into(), vec![2].into());
    assert_eq!(changed_sources(&old, &next)?.iter().count(), 0);
    next.insert("assets/bark.png".into(), vec![3].into());
    let delta = changed_sources(&old, &next)?;
    assert_eq!(
        delta.iter().map(|(k, _)| k).collect::<Vec<_>>(),
        ["oak", "pine"]
    );
    next.insert("assets.json".into(), vec![0].into());
    assert!(changed_sources(&old, &next).is_err());
    db.register("granite", "assets/rock.gltf".into(), Default::default())?;
    next.insert("assets.json".into(), db.manifest()?.into());
    assert_eq!(changed_sources(&old, &next)?.iter().count(), 3);
    Ok(())
}
