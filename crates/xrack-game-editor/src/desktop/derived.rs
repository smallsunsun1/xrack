//! Team-managed derived data for static GPU geometry and texture mip chains.
use crate::assets::Assets;
use std::{io, path::Path};
use xrack::engine::PreparedMesh;
use xrack_game::content::{Cache, CacheStats, PixelFormat, SharedAccess};
use xrack_runtime::scene3d::MeshAsset;

pub(super) fn worker_cache(fallback: &Path) -> Cache {
    let local = std::env::var_os("XRACK_STUDIO_CACHE").filter(|s| !s.is_empty());
    let cache = Cache::new(local.as_deref().map(Path::new).unwrap_or(fallback));
    if let Some(shared) = std::env::var_os("XRACK_STUDIO_SHARED_CACHE").filter(|s| !s.is_empty()) {
        cache.with_shared(shared, SharedAccess::ReadOnly)
    } else {
        cache
    }
}

#[derive(serde::Serialize)]
pub struct CacheReport {
    pub meshes: usize,
    pub textures: usize,
    pub skipped: Vec<String>,
    pub recipes: CacheStats,
}

pub fn prepare_assets(
    project: &Path,
    local: &Path,
    shared: Option<&Path>,
) -> io::Result<CacheReport> {
    let root = project.canonicalize()?;
    std::fs::create_dir_all(local)?;
    let local = local.canonicalize()?;
    if local.starts_with(&root) {
        return Err(super::invalid("Choose a cache outside the project"));
    }
    let mut cache = Cache::new(&local);
    if let Some(shared) = shared {
        let shared = shared.canonicalize()?;
        if !shared.is_dir() || shared.starts_with(&local) || local.starts_with(&shared) {
            return Err(super::invalid(
                "Choose separate shared and local cache directories",
            ));
        }
        cache = cache.with_shared(shared, SharedAccess::ReadOnly);
    }
    let assets = Assets::load(&root)?;
    let mut report = CacheReport {
        meshes: 0,
        textures: 0,
        skipped: vec![],
        recipes: Default::default(),
    };
    for (key, asset) in &assets.meshes {
        let Some(MeshAsset::Static(mesh)) = asset.asset() else {
            report.skipped.push(format!("{key}: dynamic geometry"));
            continue;
        };
        match PreparedMesh::warm_surfaces(&cache, "studio-geometry", mesh.clone()) {
            Ok(()) => report.meshes += 1,
            Err(reason) => report.skipped.push(format!("{key}: {reason}")),
        }
    }
    for (key, data) in &assets.images {
        let image = data
            .image()
            .ok_or_else(|| io::Error::other(format!("Invalid texture {key}")))?;
        cache.texture(
            "studio-geometry",
            PixelFormat::Rgba8,
            image.size(),
            image.rgba(),
        )?;
        report.textures += 1;
    }
    report.recipes = cache.stats();
    Ok(report)
}
