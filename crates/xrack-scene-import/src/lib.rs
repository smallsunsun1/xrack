//! Shared file-backed 3D resource preparation for the compiler and applications.

#[cfg(not(xrack_compiler_data))]
mod host;
#[cfg(not(xrack_compiler_data))]
pub use host::{
    MeshFile, install_mesh_importer, load_declared_mesh, load_mesh_file, load_project_mesh,
};
#[cfg(not(xrack_compiler_data))]
mod library;
#[cfg(not(xrack_compiler_data))]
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
#[derive(Clone, Copy)]
enum Inputs<'a> {
    Declared(&'a BTreeSet<PathBuf>),
    #[cfg(not(xrack_compiler_data))]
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
        #[cfg(not(xrack_compiler_data))]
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
