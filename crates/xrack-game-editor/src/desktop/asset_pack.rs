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
    let mut docs = BTreeMap::new();
    crate::atelier::dependencies::include(root, &mut selected, &mut docs)?;
    verify(&selected, root)?;
    docs.insert(CATALOG.into(), selected.manifest()?);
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
    install_pack(project_root, bundle, namespace, publish, false)
}

/// Upgrade exactly the supplied logical keys. Existing scenes keep their references.
pub fn reimport_asset_pack(
    project_root: &Path,
    bundle: &Path,
    namespace: Option<&str>,
    publish: bool,
) -> io::Result<PackReport> {
    install_pack(project_root, bundle, namespace, publish, true)
}

fn compatible(
    key: &str,
    before: &xrack_runtime::MeshAsset3D,
    after: &xrack_runtime::MeshAsset3D,
) -> io::Result<()> {
    for node in before.mesh_nodes("all") {
        let new = after.node_at(node.source_index);
        if !new.valid()
            || new.path != node.path
            || new.parent_index != node.parent_index
            || (node.has_mesh && !new.has_mesh)
            || (node.has_camera && !new.has_camera)
            || (node.has_light && !new.has_light)
        {
            return Err(io::Error::other(format!(
                "{key}: incompatible node {} at index {}",
                node.path, node.source_index
            )));
        }
    }
    let check = |kind: &str, old: &[String], new: &[String]| -> io::Result<()> {
        if let Some((index, name)) = old
            .iter()
            .enumerate()
            .find(|(i, name)| new.get(*i) != Some(*name))
        {
            return Err(io::Error::other(format!(
                "{key}: removed or reordered {kind} {name} at index {index}"
            )));
        }
        Ok(())
    };
    check(
        "clip",
        &before.animation_clip_selectors().snapshot(),
        &after.animation_clip_selectors().snapshot(),
    )?;
    let variants = before.material_variant_selectors().snapshot();
    check(
        "material variant",
        &variants,
        &after.material_variant_selectors().snapshot(),
    )?;
    for variant in std::iter::once("").chain(variants.iter().map(String::as_str)) {
        check(
            "material slot",
            &before.material_slot_selectors(variant).snapshot(),
            &after.material_slot_selectors(variant).snapshot(),
        )?;
    }
    Ok(())
}

fn install_pack(
    project_root: &Path,
    bundle: &Path,
    namespace: Option<&str>,
    publish: bool,
    replace: bool,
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
        if replace && current.source(&key).is_none() {
            return Err(io::Error::new(
                io::ErrorKind::NotFound,
                format!("Cannot reimport unknown key {key}"),
            ));
        }
        if !replace && current.source(&key).is_some() {
            return Err(io::Error::new(
                io::ErrorKind::AlreadyExists,
                format!("Asset {key} already exists. Choose a different namespace."),
            ));
        }
        addition.register(&key, item.file.clone(), item.inputs.clone())?;
        keys.push(key);
    }
    verify(&addition, &installed)?;
    let mut replacing = BTreeSet::new();
    if replace {
        let before = project::models(&current.resolve(&root)?)?;
        let after = project::models(&addition.resolve(&installed)?)?;
        for (key, new) in &after {
            let old = before
                .get(key)
                .ok_or_else(|| invalid("Expected a previously imported model"))?;
            compatible(key, old, new)?;
        }
        replacing.extend(keys.iter().cloned());
    }
    if publish {
        project::save_imports(
            &root,
            &addition.resolve(&installed)?,
            &mut original,
            &replacing,
        )?;
    }
    Ok(PackReport {
        keys,
        files: count,
        published: publish,
    })
}
