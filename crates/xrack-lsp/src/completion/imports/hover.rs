//! Render glTF and mesh metadata for editor hover.

use super::Workspace;
use super::metadata::{
    heightfield_description, matches_asset_extension, obj_metadata, scene_metadata,
};
use crate::analysis::Source;
use crate::editor_tokens::{Token, name};
use serde_json::{Value, json};
use std::fmt::Write;
use std::path::Path;
use xrack_parser::builtins::{HEIGHTFIELD_EXTENSION, OBJ_EXTENSION};
use xrack_parser::gltf_metadata::{
    GltfMetadata, INSTANCE_COLOR_ALIAS, INSTANCE_COLOR_ATTRIBUTE, INSTANCE_DATA_ATTRIBUTE,
};

pub(in crate::completion) fn mesh_asset_hover(
    source: &Source<'_>,
    tokens: &[Token<'_>],
    cursor: usize,
    workspace: &Workspace<'_>,
) -> Option<Value> {
    let (url, path) = tokens.windows(4).find_map(|tokens| {
        let [url, open, path, close] = tokens else {
            return None;
        };
        (url.text == "@mesh-url"
            && open.text == "("
            && path.quoted()
            && matches!(close.text, ")" | ",")
            && (url.range.contains(&cursor) || path.range.contains(&cursor)))
        .then_some((url, path))
    })?;
    let asset: String = serde_json::from_str(path.text).ok()?;
    if matches_asset_extension(Path::new(&asset), &[HEIGHTFIELD_EXTENSION]) {
        return Some(json!({
            "contents": {"kind": "plaintext", "value": heightfield_description(&asset, workspace)?},
            "range": source.range(url.range.start, path.range.end),
        }));
    }
    if matches_asset_extension(Path::new(&asset), &[OBJ_EXTENSION]) {
        let info = obj_metadata(&asset, workspace)?;
        let mut message = format!(
            "Wavefront OBJ · {} vertices · {} faces",
            info.vertices, info.faces
        );
        for (slot, name) in info.slots().take(16) {
            let _ = write!(message, "\n{slot}  {}", name.unwrap_or("implicit material"));
        }
        if info.names.len() + usize::from(info.default_slot) > 16 {
            message.push_str("\n…");
        }
        return Some(json!({
            "contents": {"kind": "plaintext", "value": message},
            "range": source.range(url.range.start, path.range.end),
        }));
    }
    let metadata = scene_metadata(&asset, workspace)?;
    let mut message = String::new();
    describe_extensions(&metadata, &mut message);
    describe_primitives(&metadata, &mut message);
    describe_meshes(&metadata, &mut message);
    describe_materials(&metadata, &mut message);
    describe_cameras_and_lights(&metadata, &mut message);
    describe_filters(&metadata, &mut message);
    if message.is_empty() {
        return None;
    }
    let hovered = if url.range.contains(&cursor) {
        url
    } else {
        path
    };
    Some(json!({
        "contents": { "kind": "plaintext", "value": message },
        "range": source.range(hovered.range.start, hovered.range.end),
    }))
}

fn describe_extensions(metadata: &GltfMetadata, message: &mut String) {
    if metadata.requires_mesh_quantization() {
        message.push_str("glTF quantized mesh attributes (KHR_mesh_quantization)");
    }
    for extension in metadata.meshopt_extensions() {
        if !message.is_empty() {
            message.push_str("\n\n");
        }
        let _ = write!(
            message,
            "glTF meshopt-compressed buffer views ({extension})"
        );
    }
    if metadata.uses_draco_compression() {
        if !message.is_empty() {
            message.push_str("\n\n");
        }
        message.push_str("glTF Draco-compressed primitives (KHR_draco_mesh_compression)");
    }
    if metadata.uses_webp_textures() {
        if !message.is_empty() {
            message.push_str("\n\n");
        }
        message.push_str("glTF WebP material textures (EXT_texture_webp)");
    }
    if metadata.uses_basis_textures() {
        if !message.is_empty() {
            message.push_str("\n\n");
        }
        message.push_str("glTF Basis Universal material textures (KHR_texture_basisu)");
    }
}
fn describe_primitives(metadata: &GltfMetadata, message: &mut String) {
    let primitives = metadata.primitive_summary();
    if primitives.modes[..4].iter().any(|count| *count != 0) {
        if !message.is_empty() {
            message.push_str("\n\n");
        }
        message.push_str("glTF primitive topology");
        for (name, count) in [
            "POINTS",
            "LINES",
            "LINE_LOOP",
            "LINE_STRIP",
            "TRIANGLES",
            "TRIANGLE_STRIP",
            "TRIANGLE_FAN",
        ]
        .into_iter()
        .zip(primitives.modes)
        {
            if count != 0 {
                let _ = write!(message, "\n{name}  {count}");
            }
        }
        for (label, count) in [
            (
                "Base color + emission (no NORMAL)",
                primitives.point_line_unlit,
            ),
            (
                "Vertex lighting (NORMAL only)",
                primitives.point_line_normals,
            ),
            (
                "Authored tangent frame (NORMAL + TANGENT)",
                primitives.point_line_tangents,
            ),
        ] {
            if count != 0 {
                let _ = write!(message, "\n{label}  {count}");
            }
        }
        message.push_str("\nViewport picking uses point size and line width. World rays and mesh collision use triangle surfaces.");
    }
}
fn describe_meshes(metadata: &GltfMetadata, message: &mut String) {
    let mut meshes = metadata.mesh_morph_counts().peekable();
    let mut groups = metadata.gpu_instance_groups().peekable();
    if groups.peek().is_some() {
        if !message.is_empty() {
            message.push_str("\n\n");
        }
        message.push_str("glTF GPU instancing (EXT_mesh_gpu_instancing)");
        for (index, name, count, attributes) in groups.by_ref().take(8) {
            let _ = write!(message, "\nNode #{index}");
            if let Some(name) =
                name.filter(|name| name.len() <= 80 && !name.chars().any(char::is_control))
            {
                let _ = write!(message, "  {name}");
            }
            if let Some(count) = count {
                let _ = write!(message, "  {count} instances");
            }
            let color = [INSTANCE_COLOR_ATTRIBUTE, INSTANCE_COLOR_ALIAS]
                .into_iter()
                .find(|name| attributes.contains_key(*name));
            if let Some(color) = color {
                let _ = write!(message, "\n  {color} → instance tint");
            }
            if attributes.contains_key(INSTANCE_DATA_ATTRIBUTE) {
                let _ = write!(
                    message,
                    "\n  {INSTANCE_DATA_ATTRIBUTE} → WGSL input.instance_data"
                );
            }
        }
        if groups.peek().is_some() {
            message.push_str("\n…");
        }
    }
    if meshes.peek().is_some() {
        if !message.is_empty() {
            message.push_str("\n\n");
        }
        message.push_str("glTF morph targets for morph-weights");
        for (mesh, count) in meshes.by_ref().take(8) {
            let names = if count <= 32 {
                metadata.morph_target_names(mesh, count)
            } else {
                Vec::new()
            };
            let _ = write!(message, "\n\nMesh #{mesh}");
            for index in 0..count.min(32) {
                let _ = write!(message, "\ntarget-{index}");
                if let Some(alias) = names.get(index)
                    && name(alias)
                    && alias.len() <= 80
                    && alias
                        .bytes()
                        .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_'))
                {
                    let _ = write!(message, "  {alias}");
                }
            }
            if count > 32 {
                message.push_str("\n…");
            }
        }
        if meshes.peek().is_some() {
            message.push_str("\n…");
        }
    }
}
fn describe_materials(metadata: &GltfMetadata, message: &mut String) {
    if (0..metadata.material_count()).any(|index| metadata.material_name(index).is_some()) {
        if !message.is_empty() {
            message.push_str("\n\n");
        }
        message.push_str("glTF material slots");
        for index in 0..metadata.material_count().min(64) {
            let _ = write!(message, "\n#{index}");
            if let Some(name) = metadata.material_name(index) {
                let _ = write!(message, "  {name}");
            }
        }
        if metadata.uses_default_material() {
            message.push_str("\n#default  implicit material");
        }
    }
    let variants = metadata.material_variant_names();
    if variants.len() != 0 {
        if !message.is_empty() {
            message.push_str("\n\n");
        }
        message.push_str("glTF material variants (material-variant)");
        for (index, name) in variants.take(64).enumerate() {
            let _ = write!(message, "\n#{index}");
            if name.len() <= 80 && !name.chars().any(char::is_control) {
                let _ = write!(message, "  {name}");
            }
        }
    }
    let mut extensions = metadata.material_extensions().peekable();
    if extensions.peek().is_some() {
        if !message.is_empty() {
            message.push_str("\n\n");
        }
        message.push_str("glTF material extensions");
        for extension in extensions {
            let _ = write!(message, "\n{extension}");
        }
    }
    if metadata.uses_texture_transform() {
        if !message.is_empty() {
            message.push_str("\n\n");
        }
        message.push_str(
            "glTF texture coordinates\nKHR_texture_transform (offset, rotation, scale, UV set)",
        );
    }
}
fn describe_cameras_and_lights(metadata: &GltfMetadata, message: &mut String) {
    let cameras = metadata.camera_nodes();
    if !cameras.is_empty() {
        if !message.is_empty() {
            message.push_str("\n\n");
        }
        message.push_str("glTF camera nodes (use row-id/selector)");
        for &(index, kind, alias) in cameras.iter().take(8) {
            let _ = write!(message, "\n#{index}  {kind}");
            if let Some(alias) = alias.filter(|alias| alias.len() <= 80) {
                let _ = write!(message, "  {alias}");
            }
        }
        if cameras.len() > 8 {
            message.push_str("\n…");
        }
    }
    let mut lights = metadata.punctual_lights().peekable();
    if lights.peek().is_some() {
        if !message.is_empty() {
            message.push_str("\n\n");
        }
        message.push_str("glTF punctual lights");
        for (index, kind, name) in lights.by_ref().take(8) {
            let _ = write!(message, "\nLight #{index}  {kind}");
            if let Some(name) = name.filter(|name| {
                !name.is_empty() && name.len() <= 80 && !name.chars().any(char::is_control)
            }) {
                let _ = write!(message, "  {name}");
            }
        }
        if lights.peek().is_some() {
            message.push_str("\n…");
        }
    }
}
fn describe_filters(metadata: &GltfMetadata, message: &mut String) {
    let mut filters = metadata.texture_min_filters().peekable();
    if filters.peek().is_some() {
        if !message.is_empty() {
            message.push_str("\n\n");
        }
        message.push_str("glTF texture minification");
        for (index, filter) in filters.by_ref().take(8) {
            let _ = write!(message, "\nTexture #{index}  {filter}");
        }
        if filters.peek().is_some() {
            message.push_str("\n…");
        }
    }
}
