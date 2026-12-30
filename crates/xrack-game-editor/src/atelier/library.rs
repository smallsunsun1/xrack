//! Resolve editor inputs against the selected project, never the process
//! working directory. Image and mesh payloads remain external to programs.
use super::{Result, graph::GraphEditor, read};
use crate::resources::AssetDocument;
use std::path::Path;
use xrack::effects::{Assets, Picture, Vertex};
use xrack_ecs::Reflect;
use xrack_game::{
    effects::ParticleEffect,
    vfx::{EffectGraph, Output, Space},
};

pub fn open(path: &Path) -> Result<GraphEditor> {
    if path.extension().is_some_and(|v| v == "xreffect") {
        let document = AssetDocument::open(path, false).map_err(|e| e.to_string())?;
        let effect = ParticleEffect::from_fields(document.fields()).map_err(|e| e.to_string())?;
        GraphEditor::new(effect.graph(Space::World)?)
    } else {
        GraphEditor::open(path)
    }
}

pub fn resolve(graph: &EffectGraph, root: &Path) -> Result<Assets> {
    graph.validate()?;
    let mut assets = Assets::default();
    let root = root.canonicalize().map_err(|e| e.to_string())?;
    let resolve = |id: &str| -> Result<std::path::PathBuf> {
        let path = root
            .join(id)
            .canonicalize()
            .map_err(|e| format!("{id}: {e}"))?;
        if !path.starts_with(&root) || !path.is_file() {
            return Err(format!(
                "Effect input '{id}' is outside its asset directory"
            ));
        }
        Ok(path)
    };
    for output in graph.emitters.iter().flat_map(|v| &v.outputs) {
        match output {
            Output::Sprite {
                sheet: Some(input), ..
            } => {
                let picture = match assets.sheets.entry(input.image.clone()) {
                    std::collections::btree_map::Entry::Vacant(v) => {
                        let file = resolve(&input.image)?;
                        let image = xrack_assets::decode_png(&read(&file, 80 << 20)?)?;
                        v.insert(Picture {
                            size: image.size,
                            rgba: image.rgba.into(),
                        })
                    }
                    std::collections::btree_map::Entry::Occupied(v) => v.into_mut(),
                };
                input.check_size(picture.size)?;
            }
            Output::Mesh { asset } if !assets.meshes.contains_key(asset) => {
                let file = xrack_scene_import::load_project_mesh(&resolve(asset)?, &root, &|_| {})?;
                let mesh = file
                    .asset
                    .asset()
                    .ok_or("No mesh geometry in effect asset")?;
                let mut vertices = vec![];
                for mesh in mesh.geometry_meshes() {
                    for (section, _) in mesh.triangle_sections() {
                        vertices.extend(mesh.vertices()[section].iter().map(|v| Vertex {
                            position: v.position,
                            normal: v.normal,
                            uv: v.uv,
                        }));
                    }
                }
                if vertices.is_empty() {
                    return Err("A particle mesh needs triangles".into());
                }
                assets.meshes.insert(asset.clone(), vertices);
            }
            _ => {}
        }
    }
    Ok(assets)
}
