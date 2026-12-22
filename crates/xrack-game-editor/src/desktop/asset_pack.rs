//! Selected authoring assets with their declared inputs. A pack is a
//! data-only Cook bundle. The importer never loads a module from the pack.
use super::{invalid, project};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs, io,
    path::Path,
};
use xrack_assets::{AssetDatabase, cook::CookIndex};

const PROFILE: &str = "xrack-authoring-assets-v1";
const CATALOG: &str = "assets.json";
const MANIFEST_KEY: &str = "xrack.pack.manifest";
#[derive(Debug, serde::Serialize)]
pub struct PackReport {
    pub keys: Vec<String>,
    pub files: usize,
    pub published: bool,
}
fn verify(db: &AssetDatabase, root: &Path) -> io::Result<()> {
    let resolved = db.resolve(root)?;
    project::models(&resolved)?;
    project::sounds(&resolved)?;
    project::images(&resolved)?;
    Ok(())
}
/// Export all assets or the named logical keys. Cook stores a shared
/// dependency only once even when multiple selected models reference it.
pub fn export_asset_pack(root: &Path, keys: &[String], output: &Path) -> io::Result<PackReport> {
    let db = project::read_manifest(root)?;
    let mut selected = AssetDatabase::default();
    for (key, source) in db
        .iter()
        .filter(|(k, _)| keys.is_empty() || keys.iter().any(|n| n == k))
    {
        if key == MANIFEST_KEY || source.inputs.iter().any(|p| p == Path::new(CATALOG)) {
            return Err(invalid("Asset conflicts with the pack manifest"));
        }
        selected.register(key, source.file.clone(), source.inputs.clone())?;
    }
    let names = selected
        .iter()
        .map(|(k, _)| k.to_owned())
        .collect::<Vec<_>>();
    if names.is_empty() || !keys.is_empty() && keys.len() != names.len() {
        return Err(invalid("Choose distinct existing logical asset keys"));
    }
    verify(&selected, root)?;
    let docs = BTreeMap::from([(CATALOG.into(), selected.manifest()?)]);
    selected.register(MANIFEST_KEY, CATALOG.into(), BTreeSet::new())?;
    let files = CookIndex::publish_snapshot(&selected, root, PROFILE, &docs, None, output)?;
    Ok(PackReport {
        keys: names,
        files,
        published: true,
    })
}

/// Check the entire pack before installing it. Namespaces preserve the file
/// suffix used by Studio to distinguish textures, sound clips and models.
pub fn import_asset_pack(
    project_root: &Path,
    bundle: &Path,
    namespace: Option<&str>,
    publish: bool,
) -> io::Result<PackReport> {
    let root = project_root.canonicalize()?;
    let manifest = root.join(CATALOG);
    if !manifest.symlink_metadata()?.is_file() || manifest.metadata()?.len() > 16 << 20 {
        return Err(invalid("Invalid destination manifest"));
    }
    let mut original = fs::read(manifest)?;
    let current = AssetDatabase::from_manifest(&original)?;
    let prefix = match namespace {
        None => String::new(),
        Some(s)
            if (1..=48).contains(&s.len())
                && s.bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_') =>
        {
            format!("{s}.")
        }
        Some(_) => {
            return Err(invalid(
                "Use an asset namespace of letters, digits, dashes or underscores",
            ));
        }
    };
    let index = CookIndex::read(bundle)?;
    if index.profile() != PROFILE {
        return Err(invalid("Expected an XRack authoring pack"));
    }
    let scratch = tempfile::tempdir()?;
    let installed = scratch.path().join("contents");
    let count = CookIndex::install(bundle, None, &installed)?;
    index.verify(&installed)?;
    let incoming = project::read_manifest(&installed)?;
    let graph = incoming.dependents();
    if graph.is_empty()
        || graph.contains_key(Path::new(CATALOG))
        || graph.len() + 1 != index.file_count()
        || index
            .paths()
            .any(|p| p != Path::new(CATALOG) && !graph.contains_key(p))
    {
        return Err(invalid("Unexpected pack files or empty asset list"));
    }
    let mut addition = AssetDatabase::default();
    let mut keys = Vec::new();
    for (name, item) in incoming.iter() {
        let key = format!("{prefix}{name}");
        if key.len() > 96 || xrack_ecs::AssetRef::new(&key).is_err() || key == MANIFEST_KEY {
            return Err(invalid("Invalid destination asset key"));
        }
        if current.source(&key).is_some() {
            return Err(io::Error::new(
                io::ErrorKind::AlreadyExists,
                format!("Asset {key} already exists. Choose a different namespace."),
            ));
        }
        addition.register(&key, item.file.clone(), item.inputs.clone())?;
        keys.push(key);
    }
    verify(&addition, &installed)?;
    if publish {
        project::save_imports(
            &root,
            &addition.resolve(&installed)?,
            &mut original,
            &Default::default(),
        )?;
    }
    Ok(PackReport {
        keys,
        files: count,
        published: publish,
    })
}
