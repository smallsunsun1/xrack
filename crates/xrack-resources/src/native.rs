//! Convert the same validated resources used by the interpreter into runtime
//! records. A mesh-only Bazel action needs the stable import plan and its
//! declared inputs. It never compiles a Rust crate.
use crate::{
    EmbeddedImage, EmbeddedTranslations, MeshPlan, ResolvedAssets, pack_cubemap, pack_environment,
    pack_mesh_image,
};
use std::{
    io,
    path::{Path, PathBuf},
};
use xrack_assets::native::Writer;

fn invalid(message: impl Into<String>) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message.into())
}
fn glb_name(path: &Path) -> io::Result<&str> {
    path.file_name()
        .and_then(|s| s.to_str())
        .filter(|name| name.to_ascii_lowercase().ends_with(".glb"))
        .ok_or_else(|| invalid("independent mesh packs require self-contained GLB files"))
}

pub fn write_pack(
    file: &Path,
    assets: &ResolvedAssets,
    translations: Option<&EmbeddedTranslations>,
    mesh_shards: bool,
    values: bool,
) -> io::Result<u64> {
    let mut output = Writer::create(file, pack_mesh_image)?;
    for (name, image) in &assets.images {
        match image {
            EmbeddedImage::Static {
                format,
                size,
                bytes,
            } => output.image(name, *size, *format, bytes)?,
            EmbeddedImage::Animated {
                size,
                plays,
                frames,
            } => output.animation(name, *size, *plays, frames)?,
        }
    }
    if let Some(catalog) = translations {
        output.translations(&catalog.default, &catalog.locales)?;
    }
    if !assets.fonts.is_empty() {
        output.fonts(&assets.fonts)?;
    }
    output.scene(&assets.scene, pack_cubemap, pack_environment)?;
    if values {
        let values_path = file.with_extension("values.xra");
        output.values_file(
            values_path
                .file_name()
                .and_then(|v| v.to_str())
                .ok_or_else(|| invalid("invalid AOT value table name"))?,
        )?;
    }
    if let Some(plan) = &assets.mesh_plan {
        let prefix = file
            .file_stem()
            .and_then(|s| s.to_str())
            .ok_or_else(|| invalid("invalid native archive name"))?;
        for (key, url) in &plan.textures {
            let leaf = Path::new(url)
                .file_name()
                .and_then(|s| s.to_str())
                .ok_or_else(|| invalid("invalid texture request"))?;
            output.texture_file(key, &format!("{prefix}.texture.{leaf}.xra"))?;
        }
        for (key, request) in &plan.requests {
            let name = if mesh_shards {
                format!("{prefix}.mesh.{}.xra", glb_name(Path::new(&request.url))?)
            } else {
                format!("{prefix}.meshes.xra")
            };
            output.mesh_file(key, &name)?;
        }
    }
    output.finish()
}

/// Split the compiler's request list before scheduling imports. Keep the
/// original URLs, options and keys: only the cook action owns a source file
/// and can check its complete path. An unused, declared file has an empty
/// plan so removing its last reference also replaces the previous archive.
#[doc(hidden)]
pub fn import_plans(
    plan: MeshPlan,
    files: &[String],
    grouped_meshes: bool,
) -> io::Result<std::collections::BTreeMap<String, MeshPlan>> {
    use std::collections::{BTreeMap, BTreeSet};

    fn leaf(url: &str) -> io::Result<&str> {
        Path::new(url)
            .file_name()
            .and_then(|name| name.to_str())
            .ok_or_else(|| invalid("invalid native import URL"))
    }

    let mut plans = BTreeMap::new();
    let empty = || MeshPlan {
        entry: plan.entry.clone(),
        requests: BTreeMap::new(),
        textures: BTreeMap::new(),
        separate_meshes: false,
        separate_files: BTreeSet::new(),
    };
    let mut seen = BTreeSet::new();
    for file in files {
        let key = file.to_ascii_lowercase();
        if !key.ends_with(".png") && (!key.ends_with(".glb") || grouped_meshes)
            || file.contains(['/', '\\', ':', '\0', '\r', '\n'])
            || !seen.insert(key)
        {
            return Err(invalid(format!("invalid or repeated asset file {file:?}")));
        }
        plans.insert(file.clone(), empty());
    }
    if grouped_meshes {
        let mut group = empty();
        group.requests = plan.requests;
        plans.insert("meshes".into(), group);
    } else {
        for (key, mesh) in plan.requests {
            let name = glb_name(Path::new(&mesh.url))?;
            let output = plans
                .get_mut(name)
                .ok_or_else(|| invalid(format!("undeclared mesh {name}")))?;
            output.requests.insert(key, mesh);
        }
    }
    for (key, url) in plan.textures {
        let name = leaf(&url)?;
        let output = plans
            .get_mut(name)
            .ok_or_else(|| invalid(format!("undeclared texture {name}")))?;
        output.textures.insert(key, url);
    }
    Ok(plans)
}

pub fn write_mesh_pack(
    mut plan: MeshPlan,
    declared: &[PathBuf],
    file: &Path,
    single: bool,
) -> io::Result<()> {
    if single {
        let [input] = declared else {
            return Err(invalid("expected one mesh payload per shard"));
        };
        if input
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("png"))
        {
            return write_texture_pack(&plan, input, file);
        }
        let name = glb_name(input)?;
        plan.requests.retain(|_, value| {
            Path::new(&value.url).file_name().and_then(|s| s.to_str()) == Some(name)
        });
    }
    let mut output = Writer::create(file, pack_mesh_image)?;
    for (name, mesh) in plan.import(declared).map_err(invalid)? {
        output.mesh(&name, &mesh)?;
    }
    output.finish()?;
    Ok(())
}

// Resolve the authored path against the one declared image. Recognize
// aliases such as panels/../textures without reading a directory that
// may be absent from a one-input Bazel sandbox.
fn write_texture_pack(plan: &MeshPlan, input: &Path, file: &Path) -> io::Result<()> {
    use crate::assets::{local_path, read_asset};
    use xrack_runtime::scene3d::texture_resource_key;
    use xrack_syntax::texture_source::TextureMipmaps;
    let mut target = Writer::create(file, pack_mesh_image)?;
    let base = plan.entry.parent().unwrap_or(Path::new("."));
    let mut texture = None;
    for (key, url) in &plan.textures {
        let relative = local_path(url).map_err(invalid)?;
        if relative.file_name() != input.file_name() {
            continue;
        }
        let mut source = base.to_owned();
        for part in relative.components() {
            match part {
                std::path::Component::Normal(value) => source.push(value),
                std::path::Component::CurDir => {}
                std::path::Component::ParentDir if source.pop() => {}
                _ => return Err(invalid("invalid native texture path")),
            }
        }
        if source.canonicalize()? != input.canonicalize()?
            || texture_resource_key(url, TextureMipmaps::Authored) != *key
        {
            return Err(invalid(format!("texture input does not match {url}")));
        }
        let data = match &texture {
            Some(value) => value,
            None => {
                let bytes = read_asset(input, "3D texture").map_err(invalid)?;
                texture.insert(std::sync::Arc::new(
                    xrack_scene_import::prepare_scene_texture(&bytes).map_err(invalid)?,
                ))
            }
        };
        target.texture(key, data)?;
    }
    target.finish()?;
    Ok(())
}

pub fn write_values(path: &Path, values: &xrack_assets::native::AotValues) -> io::Result<()> {
    let mut archive = Writer::create(path, pack_mesh_image)?;
    archive.values(values)?;
    archive.finish()?;
    Ok(())
}
