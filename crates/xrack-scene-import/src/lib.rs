//! Shared file-backed 3D resource preparation for the compiler and applications.

mod library;
pub use library::{MeshLibrary, MeshRequest};
mod heightfield;
mod lightmap_unwrap;
mod mesh;
mod mesh_animation;
mod mesh_attributes;
mod mesh_compression;
mod mesh_draco;
mod mesh_instances;
mod mesh_lights;
mod mesh_lod;
mod mesh_lod_motion;
mod mesh_materials;
mod mesh_morph;
mod mesh_obj;
mod mesh_skin;
mod mesh_tangents;

#[doc(hidden)]
pub use mesh::MeshSource;
#[doc(hidden)]
pub use mesh_lod::generate as generate_mesh_lod;
#[doc(hidden)]
pub use mesh_materials::{decode_scene_texture, pack_mesh_image, prepare_scene_texture};
pub use xrack_runtime::scene3d::MeshImportOptions;

use std::{
    collections::BTreeSet,
    path::{Path, PathBuf},
};
use xrack_runtime::MeshAsset3D;

/// A prepared mesh and the complete set of canonical files read for it.
pub struct MeshFile {
    pub asset: MeshAsset3D,
    pub inputs: BTreeSet<PathBuf>,
}

/// Read a local mesh from a host-selected path. Paths referenced by the file
/// follow the same relative resolution rules as statically embedded meshes.
pub fn load_mesh_file(
    path: impl AsRef<Path>,
    options: MeshImportOptions,
) -> Result<MeshFile, String> {
    let file = path.as_ref();
    load(file, options, None).map_err(|error| format!("{}: {error}", file.display()))
}

/// Load a model using only the canonical files declared by the project.
pub fn load_declared_mesh(
    path: &Path,
    options: MeshImportOptions,
    declared: &BTreeSet<PathBuf>,
) -> Result<MeshFile, String> {
    load(path, options, Some(Inputs::Declared(declared)))
        .map_err(|error| format!("{}: {error}", path.display()))
}

/// Discover dependencies during a local Studio reimport. The callback also
/// sees missing local sidecars so creating one can wake a failed job.
pub fn load_project_mesh(
    path: &Path,
    root: &Path,
    observe: &dyn Fn(&Path),
) -> Result<MeshFile, String> {
    load(
        path,
        Default::default(),
        Some(Inputs::Project(root, observe)),
    )
    .map_err(|error| format!("{}: {error}", path.display()))
}

#[derive(Clone, Copy)]
enum Inputs<'a> {
    Declared(&'a BTreeSet<PathBuf>),
    Project(&'a Path, &'a dyn Fn(&Path)),
}
fn asset_path(
    base: &Path,
    relative: &Path,
    inputs: Option<Inputs<'_>>,
    kind: &str,
) -> Result<PathBuf, String> {
    let declared = match inputs {
        Some(Inputs::Declared(files)) => Some(files),
        Some(Inputs::Project(root, observe)) => {
            let path = base.join(relative);
            let resolved = match path.canonicalize() {
                Ok(p) => p,
                Err(err) => {
                    if let Some(parent) = path.parent().and_then(|p| p.canonicalize().ok())
                        && parent.starts_with(root)
                        && let Some(file) = path.file_name()
                    {
                        observe(&parent.join(file));
                    }
                    return Err(err.to_string());
                }
            };
            if !resolved.starts_with(root) {
                return Err(format!("{kind} outside the project"));
            }
            observe(&resolved);
            return Ok(resolved);
        }
        None => None,
    };
    xrack_assets::files::asset_path(base, relative, declared, kind)
}

fn load(
    path: &Path,
    options: MeshImportOptions,
    declared: Option<Inputs<'_>>,
) -> Result<MeshFile, String> {
    let source = MeshSource::from_path(path)?;
    let path = path.canonicalize().map_err(|error| error.to_string())?;
    match declared {
        Some(Inputs::Declared(files)) if !files.contains(&path) => {
            return Err("undeclared mesh".into());
        }
        Some(Inputs::Project(root, observe)) => {
            if !path.starts_with(root) {
                return Err("mesh outside the project".into());
            }
            observe(&path);
        }
        _ => {}
    }
    let (mut asset, inputs) = source.load_with(&path, declared)?;
    if options.lightmap_uv {
        asset = asset.map_material_variants(|mesh| source.generate_lightmap_uv(mesh))?;
    }
    if options.automatic_lod {
        asset = asset
            .map_material_variants(|mesh| Ok(generate_mesh_lod(mesh)))
            .unwrap_or_else(|never: std::convert::Infallible| match never {});
    }
    Ok(MeshFile {
        asset: MeshAsset3D::new(asset),
        inputs,
    })
}

/// Enable declarative mesh imports on a native or headless application host.
#[doc(hidden)]
pub fn install_mesh_importer() {
    xrack_runtime::register_mesh_importer(|path, options| {
        load_mesh_file(path, options).map(|file| file.asset)
    });
}
