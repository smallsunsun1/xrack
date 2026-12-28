use crate::{
    EmbeddedImage, EmbeddedPath,
    animated_image::{MAX_DECODED_BYTES, MAX_FRAMES, encode_gif_frames},
};
use std::{
    collections::{BTreeMap, BTreeSet},
    path::{Path, PathBuf},
    sync::Arc,
};
use xrack_assets::{
    ImageFormat, MAX_ASSET_BYTES, color_lut_size, image_size, parse_path, validate_image_size,
    vector_bounds, vector_segments,
};
use xrack_mlir::OperationKind;
use xrack_syntax::{builtins::ItemKind, texture_source::TextureMipmaps};

use crate::imports::{ImportCache, ImportSession, MeshPlan, MeshRequest};
pub(crate) use xrack_assets::files::{asset_path, local_path, read_asset};
use xrack_scene_import::{MeshSource, prepare_scene_texture};

use crate::scene_effect::EffectKind;
use xrack_mlir::{Module, OperationRef};
use xrack_runtime::{
    Image, ImageAsset,
    scene3d::{
        InstanceTable3D, MeshImportOptions, ParticlePointCloud, TextureAsset3D,
        environment_resource_key, mesh_resource_key, texture_resource_key,
    },
};

#[derive(Default)]
pub struct ResolvedAssets {
    pub images: BTreeMap<String, EmbeddedImage>,
    pub fonts: Vec<Vec<u8>>,
    pub paths: BTreeMap<String, EmbeddedPath>,
    pub scene: SceneAssets,
    /// Present only while emitting an AOT UI with an external mesh library.
    pub mesh_plan: Option<MeshPlan>,
    pub inputs: BTreeSet<PathBuf>,
}

pub use xrack_runtime::scene3d::SceneAssets;

pub(super) fn walk<'m>(
    op: OperationRef<'m>,
    visit: &mut impl FnMut(OperationRef<'m>) -> Result<(), String>,
) -> Result<(), String> {
    visit(op)?;
    for child in op.children() {
        walk(child, visit)?;
    }
    Ok(())
}

pub fn resolve_assets(
    module: &Module,
    filename: &Path,
    declared_assets: Option<&[PathBuf]>,
) -> Result<ResolvedAssets, String> {
    resolve(module, filename, declared_assets, None, None)
}

/// Live hosts keep a cache per loaded document. Always resolve paths and
/// validate the module again, even on a warm reload.
pub fn resolve_cached(
    module: &Module,
    filename: &Path,
    cache: &mut ImportCache,
) -> Result<ResolvedAssets, String> {
    resolve(module, filename, None, None, Some(cache))
}

#[doc(hidden)]
pub fn resolve_with_mesh_plan(
    module: &Module,
    filename: &Path,
    declared_assets: Option<&[PathBuf]>,
) -> Result<ResolvedAssets, String> {
    resolve_with_native_plan(module, filename, declared_assets, true, &[])
}

/// Independent cook actions own the file bytes. The view action sees
/// their logical names only, so editing an input cannot recompile the UI.
#[doc(hidden)]
pub fn resolve_with_native_plan(
    module: &Module,
    filename: &Path,
    declared_assets: Option<&[PathBuf]>,
    separate_meshes: bool,
    files: &[String],
) -> Result<ResolvedAssets, String> {
    let plan = MeshPlan {
        entry: filename.to_owned(),
        requests: BTreeMap::new(),
        textures: BTreeMap::new(),
        separate_meshes,
        separate_files: files.iter().cloned().collect(),
    };
    resolve(module, filename, declared_assets, Some(plan), None)
}

fn resolve(
    module: &Module,
    filename: &Path,
    declared_assets: Option<&[PathBuf]>,
    plan: Option<MeshPlan>,
    cache: Option<&mut ImportCache>,
) -> Result<ResolvedAssets, String> {
    let declared = declared_paths(declared_assets)?;
    let base = filename.parent().unwrap_or_else(|| Path::new("."));
    let filename = filename.to_string_lossy();
    let mut assets = ResolvedAssets {
        mesh_plan: plan,
        ..ResolvedAssets::default()
    };
    let (fonts, font_inputs) = resolve_fonts_at(module, &filename, base, declared.as_ref())?;
    assets.fonts = fonts;
    assets.inputs.extend(font_inputs);
    let mut imports = ImportSession::new(cache);
    let mut lut_images = Vec::new();
    let mut effect_kinds = BTreeMap::new();
    let mut table_files = BTreeMap::<PathBuf, InstanceTable3D>::new();
    let mut point_files = BTreeMap::<PathBuf, ParticlePointCloud>::new();
    let mut texture_files = BTreeMap::<(PathBuf, TextureMipmaps), TextureAsset3D>::new();
    let mut cube_files = BTreeMap::<([PathBuf; 6], TextureMipmaps), TextureAsset3D>::new();
    let mut visit = |op: OperationRef<'_>| {
        if op.kind() == OperationKind::ImageUrl {
            let url = op.attr("value")?;
            if url.is_empty() || assets.images.contains_key(url) {
                return Ok(());
            }
            let (path, image) =
                load_image(base, url, declared.as_ref(), &mut imports).map_err(|error| {
                    let span = op.span();
                    let source = op.source_file().unwrap_or(&filename);
                    format!(
                        "{source}:{}:{}: image {url:?}: {error}",
                        span.line, span.column
                    )
                })?;
            assets.inputs.insert(path);
            assets.images.insert(url.to_owned(), image);
        } else if let Some(options) = MeshImportOptions::from_operation_kind(op.kind()) {
            let url = op.attr("value")?;
            let key = mesh_resource_key(url, options);
            if let std::collections::btree_map::Entry::Vacant(entry) =
                assets.scene.meshes.entry(key)
            {
                let error_at_mesh = |error: String| {
                    let span = op.span();
                    let source = op.source_file().unwrap_or(&filename);
                    format!(
                        "{source}:{}:{}: mesh {url:?}: {error}",
                        span.line, span.column
                    )
                };
                if let Some(plan) = assets.mesh_plan.as_mut().filter(|p| p.separate_meshes) {
                    let path = local_path(url).map_err(error_at_mesh)?;
                    let deferred = path
                        .file_name()
                        .and_then(|v| v.to_str())
                        .is_some_and(|name| {
                            name.to_ascii_lowercase().ends_with(".glb")
                                && plan.separate_files.contains(name)
                        });
                    // A deferred import resolves and checks the full path
                    // against its own declared input in MeshPlan::import.
                    if !deferred {
                        MeshSource::resolve(base, url, declared.as_ref()).map_err(error_at_mesh)?;
                    }
                    plan.requests.insert(
                        entry.key().clone(),
                        MeshRequest {
                            url: url.to_owned(),
                            automatic_lod: options.automatic_lod,
                            lightmap_uv: options.lightmap_uv,
                        },
                    );
                } else {
                    let resolved =
                        MeshSource::resolve(base, url, declared.as_ref()).map_err(error_at_mesh)?;
                    let mesh = imports
                        .import(resolved, options, declared.as_ref(), &mut assets.inputs)
                        .map_err(error_at_mesh)?;
                    entry.insert(mesh);
                }
            }
        } else if op.kind() == OperationKind::InstanceTableUrl {
            let url = op.attr("value")?;
            if let std::collections::btree_map::Entry::Vacant(entry) =
                assets.scene.instance_tables.entry(url.to_owned())
            {
                let mut resolve = || {
                    let path = asset_path(
                        base,
                        local_path(url)?,
                        declared.as_ref(),
                        "3D instance table",
                    )?;
                    let table = match table_files.entry(path.clone()) {
                        std::collections::btree_map::Entry::Occupied(table) => table.get().clone(),
                        std::collections::btree_map::Entry::Vacant(table) => {
                            let binary = match path.extension().and_then(|name| name.to_str()) {
                                Some(ext) if ext.eq_ignore_ascii_case("bin") => true,
                                Some(ext) if ext.eq_ignore_ascii_case("xml") => false,
                                _ => return Err("expected an XML or QtIR .bin table".into()),
                            };
                            let bytes = read_asset(&path, "3D instance table")?;
                            table
                                .insert(crate::instance_table::decode(&bytes, binary)?)
                                .clone()
                        }
                    };
                    Ok::<_, String>((path, table))
                };
                let (path, table) = resolve().map_err(|error| {
                    let span = op.span();
                    let source = op.source_file().unwrap_or(&filename);
                    format!(
                        "{source}:{}:{}: instance table {url:?}: {error}",
                        span.line, span.column
                    )
                })?;
                assets.inputs.insert(path);
                entry.insert(table);
            }
        } else if op.kind() == OperationKind::ParticleShapeUrl {
            let url = op.attr("value")?;
            if let std::collections::btree_map::Entry::Vacant(entry) =
                assets.scene.point_clouds.entry(url.into())
            {
                let mut resolve = || {
                    let path =
                        asset_path(base, local_path(url)?, declared.as_ref(), "particle shape")?;
                    let shape = match point_files.entry(path.clone()) {
                        std::collections::btree_map::Entry::Occupied(shape) => shape.get().clone(),
                        std::collections::btree_map::Entry::Vacant(shape) => {
                            let bytes = read_asset(&path, "particle shape")?;
                            shape.insert(crate::particle_shape::decode(&bytes)?).clone()
                        }
                    };
                    Ok::<_, String>((path, shape))
                };
                let (path, shape) = resolve().map_err(|error| {
                    let span = op.span();
                    let source = op.source_file().unwrap_or(&filename);
                    format!(
                        "{source}:{}:{}: particle shape {url:?}: {error}",
                        span.line, span.column
                    )
                })?;
                assets.inputs.insert(path);
                entry.insert(shape);
            }
        } else if let Some(mipmaps) = TextureMipmaps::from_operation_kind(op.kind()) {
            let url = op.attr("value")?;
            let key = texture_resource_key(url, mipmaps);
            if let std::collections::btree_map::Entry::Vacant(entry) =
                assets.scene.textures.entry(key)
            {
                let error_at_texture = |error: String| {
                    let span = op.span();
                    let source = op.source_file().unwrap_or(&filename);
                    format!(
                        "{source}:{}:{}: texture {url:?}: {error}",
                        span.line, span.column
                    )
                };
                if let Some(faces) = xrack_syntax::texture_source::cubemap_paths(url)
                    .map_err(|error| error_at_texture(error.into()))?
                {
                    let paths = faces
                        .into_iter()
                        .map(|face| {
                            let path = local_path(&face).and_then(|path| {
                                asset_path(base, path, declared.as_ref(), "cubemap face")
                            });
                            path.map_err(|error| {
                                error_at_texture(format!("face {face:?}: {error}"))
                            })
                        })
                        .collect::<Result<Vec<_>, _>>()?;
                    let paths: [PathBuf; 6] = paths
                        .try_into()
                        .map_err(|_| error_at_texture("expected six cubemap faces".into()))?;
                    let texture = match cube_files.entry((paths.clone(), mipmaps)) {
                        std::collections::btree_map::Entry::Occupied(texture) => {
                            texture.get().clone()
                        }
                        std::collections::btree_map::Entry::Vacant(texture) => texture
                            .insert(TextureAsset3D::Cubemap(
                                crate::environment::load_cubemap_faces(&paths, mipmaps)
                                    .map_err(error_at_texture)?,
                            ))
                            .clone(),
                    };
                    assets.inputs.extend(paths);
                    entry.insert(texture);
                    return Ok(());
                }
                if let Some(plan) = &mut assets.mesh_plan
                    && mipmaps == TextureMipmaps::Authored
                    && let Some(name) = local_path(url)
                        .map_err(error_at_texture)?
                        .file_name()
                        .and_then(|s| s.to_str())
                    && name.to_ascii_lowercase().ends_with(".png")
                    && plan.separate_files.contains(name)
                {
                    plan.textures.insert(entry.key().clone(), url.to_owned());
                    return Ok(());
                }
                let path = local_path(url)
                    .and_then(|path| asset_path(base, path, declared.as_ref(), "3D texture"))
                    .map_err(error_at_texture)?;
                let texture = match texture_files.entry((path.clone(), mipmaps)) {
                    std::collections::btree_map::Entry::Occupied(texture) => texture.get().clone(),
                    std::collections::btree_map::Entry::Vacant(texture) => {
                        let bytes = read_asset(&path, "3D texture").map_err(error_at_texture)?;
                        let extension = path.extension().and_then(|ext| ext.to_str());
                        let asset = if extension.is_some_and(|ext| {
                            ext.eq_ignore_ascii_case("ktx") || ext.eq_ignore_ascii_case("ktx2")
                        }) {
                            match crate::environment::decode_ktx_image(&bytes)
                                .map_err(error_at_texture)?
                            {
                                Some(image) if mipmaps == TextureMipmaps::Authored => {
                                    TextureAsset3D::Image(Arc::new(image))
                                }
                                Some(_) => {
                                    return Err(error_at_texture(
                                        "generate-mipmaps requires a cubemap".into(),
                                    ));
                                }
                                None => {
                                    let cube =
                                        crate::environment::decode_cubemap(&path, &bytes, mipmaps)
                                            .map_err(error_at_texture)?;
                                    TextureAsset3D::Cubemap(cube)
                                }
                            }
                        } else {
                            if mipmaps == TextureMipmaps::Generate {
                                return Err(error_at_texture(
                                    "generate-mipmaps requires a cubemap".into(),
                                ));
                            }
                            let image = prepare_scene_texture(&bytes).map_err(error_at_texture)?;
                            TextureAsset3D::Image(Arc::new(image))
                        };
                        texture.insert(asset).clone()
                    }
                };
                assets.inputs.insert(path);
                entry.insert(texture);
            }
        } else if matches!(
            op.kind(),
            OperationKind::ShaderUrl
                | OperationKind::MaterialShaderUrl
                | OperationKind::SkyShaderUrl
        ) {
            let url = op.attr("value")?;
            let path = || asset_path(base, local_path(url)?, declared.as_ref(), "WGSL shader");
            let report = |error| {
                let span = op.span();
                let source = op.source_file().unwrap_or(&filename);
                format!(
                    "{source}:{}:{}: shader {url:?}: {error}",
                    span.line, span.column
                )
            };
            if op.kind() == OperationKind::SkyShaderUrl {
                if let std::collections::btree_map::Entry::Vacant(entry) =
                    assets.scene.sky_shaders.entry(url.to_owned())
                {
                    let path = path().map_err(report)?;
                    let shader = load_sky_shader(&path).map_err(report)?;
                    entry.insert(shader);
                    assets.inputs.insert(path);
                }
            } else if op.kind() == OperationKind::MaterialShaderUrl {
                let key = xrack_runtime::material_shader::resource_key(url);
                if let std::collections::btree_map::Entry::Vacant(entry) =
                    assets.scene.material_shaders.entry(key)
                {
                    let path = path().map_err(report)?;
                    let shader = crate::material_shader::load(&path).map_err(report)?;
                    entry.insert(shader);
                    assets.inputs.insert(path);
                }
            } else if let std::collections::btree_map::Entry::Vacant(entry) =
                assets.scene.effects.entry(url.to_owned())
            {
                let path = path().map_err(report)?;
                let (shader, kind) = crate::scene_effect::load(&path).map_err(report)?;
                effect_kinds.insert(url.to_owned(), kind);
                entry.insert(shader);
                assets.inputs.insert(path);
            }
        } else if op.kind() == OperationKind::EnvironmentUrl {
            let url = op.attr("value")?;
            let key = environment_resource_key(url);
            if let std::collections::btree_map::Entry::Vacant(entry) =
                assets.scene.environments.entry(key)
            {
                let resolve = || {
                    let path = asset_path(
                        base,
                        local_path(url)?,
                        declared.as_ref(),
                        "environment probe",
                    )?;
                    let probe = crate::environment::load(&path)?;
                    Ok::<_, String>((path, probe))
                };
                let (path, probe) = resolve().map_err(|error| {
                    let span = op.span();
                    let source = op.source_file().unwrap_or(&filename);
                    format!(
                        "{source}:{}:{}: environment {url:?}: {error}",
                        span.line, span.column
                    )
                })?;
                assets.inputs.insert(path);
                entry.insert(probe);
            }
        } else {
            if op.kind() == OperationKind::Element
                && op.item_kind() == Some(ItemKind::SceneView3D)
                && let Some(check) = static_lut_check(op, &filename)?
            {
                lut_images.push(check);
            }
            collect_path(
                op,
                &filename,
                module.has_visual_cache_plan(),
                &|_| false,
                &mut assets.paths,
            )?;
        }
        Ok(())
    };
    for op in module.operations() {
        walk(op, &mut visit)?;
    }
    validate_shader_bindings(
        module,
        &effect_kinds,
        &assets.scene.material_shaders,
        &filename,
    )?;
    for (url, size, location) in lut_images {
        match assets.images.get(url.as_str()) {
            Some(EmbeddedImage::Static {
                format: ImageFormat::Png,
                size: dimensions,
                ..
            }) if color_lut_size(*dimensions, size).is_some() => {}
            Some(EmbeddedImage::Static {
                format: ImageFormat::Png,
                size: [width, height],
                ..
            }) => {
                return Err(format!(
                    "{location}: scene-lut {url:?} has dimensions {width}×{height}; expected a horizontal N²×N strip (2–64), matching scene-lut-size {size} (0 infers the size)"
                ));
            }
            _ => {
                return Err(format!(
                    "{location}: scene-lut {url:?} requires a static PNG"
                ));
            }
        }
    }
    imports.finish();
    Ok(assets)
}

#[derive(serde::Deserialize)]
struct ShaderRecordField {
    name: String,
    ty: String,
}

fn shader_record_fields(
    declarations: &BTreeMap<&str, &str>,
    record: &str,
) -> Result<Vec<ShaderRecordField>, String> {
    declarations
        .get(record)
        .map_or(Ok(Vec::new()), |declaration| {
            serde_json::from_str(declaration)
                .map_err(|error| format!("invalid shader uniform record {record}: {error}"))
        })
}

struct ShaderBindingCheck<'a, 'm> {
    records: &'a BTreeMap<&'m str, &'m str>,
    initial: BTreeMap<&'m str, OperationRef<'m>>,
    kinds: &'a BTreeMap<String, EffectKind>,
    materials: &'a BTreeMap<String, Arc<str>>,
    filename: &'a str,
}

impl<'m> ShaderBindingCheck<'_, 'm> {
    fn operand(&self, op: OperationRef<'m>, index: usize) -> Option<OperationRef<'m>> {
        let value = op.operand(index)?.defining_operation()?;
        if value.kind() == OperationKind::Read
            && value.attribute("owner").unwrap_or("root") == "root"
        {
            self.initial
                .get(value.attribute("value")?)
                .copied()
                .or(Some(value))
        } else {
            Some(value)
        }
    }

    fn record_field(
        &self,
        item: OperationRef<'m>,
        field: &str,
    ) -> Result<Option<OperationRef<'m>>, String> {
        if item.kind() != OperationKind::MakeRecord {
            return Ok(None);
        }
        let xrack_syntax::ast::Type::Record(name) =
            item.result(0).ok_or("missing effect record")?.xr_type()?
        else {
            return Ok(None);
        };
        let fields = shader_record_fields(self.records, &name)?;
        Ok(fields
            .iter()
            .position(|entry| entry.name == field)
            .and_then(|index| self.operand(item, index)))
    }

    fn shader(
        &self,
        property: &str,
        shader: OperationRef<'m>,
        uniforms: Option<OperationRef<'m>>,
        fragment: bool,
    ) -> Result<(), String> {
        if shader.kind() != OperationKind::ShaderUrl {
            return Ok(());
        }
        let url = shader.attr("value")?;
        let Some(kind) = self.kinds.get(url) else {
            return Ok(());
        };
        let fields = match (kind, fragment) {
            (EffectKind::Fragment2D(fields), true) | (EffectKind::Scene(fields), false) => fields,
            (_, _) => {
                let entry_point = if fragment { "shade" } else { "scene_effect" };
                let source = shader.source_file().unwrap_or(self.filename);
                let span = shader.span();
                return Err(format!(
                    "{source}:{}:{}: {property} shader {url:?} requires {entry_point}",
                    span.line, span.column,
                ));
            }
        };
        self.uniforms(fields, uniforms, if fragment { "2D" } else { "3D" })
    }

    fn uniforms(
        &self,
        fields: &[xrack_runtime::shader_uniforms::ShaderUniformField],
        uniforms: Option<OperationRef<'m>>,
        subject: &str,
    ) -> Result<(), String> {
        let Some(uniforms) = uniforms else {
            return Ok(());
        };
        let Some(value) = uniforms.result(0) else {
            return Ok(());
        };
        let xrack_syntax::ast::Type::Record(name) = value.xr_type()? else {
            return Ok(());
        };
        for field in shader_record_fields(self.records, &name)? {
            if let Some(message) = fields.iter().find_map(|expected| {
                xrack_syntax::uniforms::type_mismatch(expected, &field.name, &field.ty)
            }) {
                let source = uniforms.source_file().unwrap_or(self.filename);
                let span = uniforms.span();
                return Err(format!(
                    "{source}:{}:{}: {subject} {message}",
                    span.line, span.column
                ));
            }
        }
        Ok(())
    }

    fn augment(
        &self,
        row: OperationRef<'m>,
        shader: Option<OperationRef<'m>>,
    ) -> Result<(), String> {
        use xrack_runtime::material_shader::{capture_augment_uniform_fields, resource_key};

        let Some(shader) =
            shader.filter(|shader| shader.kind() == OperationKind::MaterialShaderUrl)
        else {
            return Ok(());
        };
        let Some(source) = self.materials.get(&resource_key(shader.attr("value")?)) else {
            return Ok(());
        };
        self.uniforms(
            &capture_augment_uniform_fields(source),
            self.record_field(row, "augment-uniforms")?,
            "3D capture",
        )
    }

    fn capture(&self, row: OperationRef<'m>) -> Result<(), String> {
        let parent = self.record_field(row, "augment-shader")?;
        self.augment(row, parent)?;
        if let Some(passes) = self.record_field(row, "effects")? {
            self.passes(passes)?;
        }
        if let Some(subpasses) = self
            .record_field(row, "subpasses")?
            .filter(|value| value.kind() == OperationKind::RecordArray)
        {
            for index in 0..subpasses.operand_count() {
                let Some(pass) = self.operand(subpasses, index) else {
                    continue;
                };
                let mode = self.record_field(pass, "material-mode")?;
                let shader = match mode {
                    None => parent,
                    Some(mode) if mode.kind() == OperationKind::Literal => {
                        match mode.attribute("value") {
                            Some("augment") => self.record_field(pass, "augment-shader")?,
                            Some("original" | "override") => None,
                            _ => parent,
                        }
                    }
                    _ => None,
                };
                self.augment(pass, shader)?;
            }
        }
        Ok(())
    }

    fn passes(&self, model: OperationRef<'m>) -> Result<(), String> {
        if model.kind() == OperationKind::RecordArray {
            for index in 0..model.operand_count() {
                if let Some(pass) = self.operand(model, index)
                    && let Some(shader) = self.record_field(pass, "shader")?
                {
                    self.shader(
                        "scene-effects",
                        shader,
                        self.record_field(pass, "uniforms")?,
                        false,
                    )?;
                }
            }
        }
        Ok(())
    }
}

fn validate_shader_bindings(
    module: &Module,
    kinds: &BTreeMap<String, EffectKind>,
    materials: &BTreeMap<String, Arc<str>>,
    filename: &str,
) -> Result<(), String> {
    if kinds.is_empty() && materials.is_empty() {
        return Ok(());
    }
    let records: BTreeMap<_, _> = module
        .operations()
        .filter_map(|op| {
            (op.kind() == OperationKind::RecordDecl)
                .then(|| Some((op.attribute("sym_name")?, op.attribute("fields")?)))
                .flatten()
        })
        .collect();
    for component in module.operations() {
        // Colon initialization is lowered to an anonymous once property.
        let initial = component
            .children()
            .filter_map(|property| {
                let name = property.attribute("name")?;
                if property.kind() != OperationKind::Property
                    || property.attribute("mode") != Some("once")
                    || !name.starts_with("xrack-initial-value-")
                {
                    return None;
                }
                Some((name, property.operand(0)?.defining_operation()?))
            })
            .collect();
        let check = ShaderBindingCheck {
            records: &records,
            initial,
            kinds,
            materials,
            filename,
        };
        walk(component, &mut |element| {
            if element.kind() != OperationKind::Element {
                return Ok(());
            }
            let binding = |name| {
                let binding = element.children().find(|op| {
                    op.kind() == OperationKind::Bind && op.attribute("name") == Some(name)
                })?;
                check.operand(binding, 0)
            };
            if let Some(shader) = binding("fragment-shader") {
                check.shader("fragment-shader", shader, binding("shader-uniforms"), true)?;
            }
            if let Some(shader) = binding("scene-effect") {
                check.shader(
                    "scene-effect",
                    shader,
                    binding("scene-effect-uniforms"),
                    false,
                )?;
            }
            if let Some(passes) = binding("scene-effects") {
                check.passes(passes)?;
            }
            if let Some(captures) =
                binding("scene-captures").filter(|value| value.kind() == OperationKind::RecordArray)
            {
                for index in 0..captures.operand_count() {
                    if let Some(row) = check.operand(captures, index) {
                        check.capture(row)?;
                    }
                }
            }
            Ok(())
        })?;
    }
    Ok(())
}

fn static_lut_check<'m>(
    element: OperationRef<'m>,
    filename: &str,
) -> Result<Option<(String, i64, String)>, String> {
    let binding = |name| {
        element
            .children()
            .find(|op| op.kind() == OperationKind::Bind && op.attribute("name") == Some(name))
    };
    let definition =
        |bind: OperationRef<'m>| bind.operand(0).and_then(|value| value.defining_operation());
    let Some(image) = binding("scene-lut").and_then(definition) else {
        return Ok(None);
    };
    let span = image.span();
    let source = image.source_file().unwrap_or(filename);
    let location = || format!("{source}:{}:{}", span.line, span.column);
    if image.kind() == OperationKind::NineSlice {
        return Err(format!(
            "{}: scene-lut requires an unsliced PNG",
            location()
        ));
    }
    if image.kind() != OperationKind::ImageUrl {
        return Ok(None);
    }
    let url = image.attr("value")?;
    if url.is_empty() {
        return Ok(None);
    }
    let size = binding("scene-lut-size")
        .and_then(definition)
        .filter(|op| op.kind() == OperationKind::Literal)
        .and_then(|op| op.attribute("value"))
        .and_then(|value| value.parse::<i64>().ok())
        .unwrap_or(0);
    Ok(Some((url.into(), size, location())))
}

fn load_sky_shader(path: &Path) -> Result<Arc<xrack_runtime::scene3d::SkyShader>, String> {
    use xrack_runtime::{
        material_shader::MAX_TEXTURES,
        scene3d::{SkyShader, SkyTextureKind, sky_texture_interface},
    };
    let source = crate::scene_effect::load_source(path, "sky")?;
    let inspection = format!("{source}\n{}", sky_texture_interface([None; MAX_TEXTURES]));
    let module = naga::front::wgsl::parse_str(&inspection).or_else(|error| {
        let stub =
            format!("{inspection}\nfn sky_uniforms() -> SkyUniforms {{ return SkyUniforms(); }}");
        naga::front::wgsl::parse_str(&stub).map_err(|_| error.emit_to_string(&inspection))
    })?;
    if !module.entry_points.is_empty()
        || module
            .global_variables
            .iter()
            .any(|(_, global)| global.binding.is_some())
    {
        return Err(
            "sky shaders use scene_sky and cannot declare entry points or resource bindings".into(),
        );
    }
    if module
        .overrides
        .iter()
        .any(|(_, value)| value.init.is_none())
    {
        return Err("sky shader overrides require defaults".into());
    }
    // Validate both GPU wrappers with an input of each supported dimension.
    // The absent-input interface above resolves the public helpers without
    // allowing arbitrary resources in the application snippet.
    let mut kinds = [Some(SkyTextureKind::Image); MAX_TEXTURES];
    kinds[1] = Some(SkyTextureKind::Cubemap);
    kinds[2] = Some(SkyTextureKind::Volume);
    let textures = sky_texture_interface(kinds);
    let fields = xrack_assets::shader_uniforms::uniform_fields(
        &module,
        "SkyUniforms",
        xrack_runtime::scene3d::MAX_SKY_UNIFORM_SLOTS,
    )?;
    let shader = SkyShader::new(Arc::from(source), fields);
    let source = &shader.source;
    let uniforms = &shader.uniform_interface;
    let wgsl = format!(
        "{source}\nfn xr_cube_direction(face: u32, u: f32, v: f32) -> vec3<f32> {{ return vec3(u, v, 1.0); }}\n{}\n{textures}\n{uniforms}",
        xrack_runtime::scene3d::SKY_PROGRAM_ENTRY,
    );
    let screen = format!(
        "{source}\n{}\n{}\n{textures}\n{uniforms}",
        xrack_runtime::scene3d::SKY_RAY_WGSL,
        xrack_runtime::scene3d::SKY_SCREEN_ENTRY,
    );
    for wrapper in [wgsl, screen] {
        let validated = naga::front::wgsl::parse_str(&wrapper).map_err(|error| {
            format!(
                "expected scene_sky(direction: vec3<f32>, parameters: vec3<f32>) -> vec3<f32>\n{}",
                error.emit_to_string(&wrapper)
            )
        })?;
        crate::scene_effect::validate(&validated, &wrapper)?;
    }
    Ok(Arc::new(shader))
}

/// Check that the caller resolved all 3D assets referenced by the module.
pub fn require_scene_assets(module: &Module, scene: &SceneAssets) -> Result<(), String> {
    require_scene_assets_with_meshes(module, scene, |_| false)
}

#[doc(hidden)]
pub fn require_scene_assets_with_meshes(
    module: &Module,
    scene: &SceneAssets,
    external: impl Fn(&str) -> bool,
) -> Result<(), String> {
    for op in module.operations() {
        walk(op, &mut |op| {
            if let Some(options) = MeshImportOptions::from_operation_kind(op.kind()) {
                let url = op.attr("value")?;
                let key = mesh_resource_key(url, options);
                if !scene.meshes.contains_key(&key) && !external(&key) {
                    return Err(format!("unresolved mesh {url:?}"));
                }
            } else if op.kind() == OperationKind::ParticleShapeUrl {
                let url = op.attr("value")?;
                if !scene.point_clouds.contains_key(url) {
                    return Err(format!("unresolved particle shape {url:?}"));
                }
            } else if let Some(mipmaps) = TextureMipmaps::from_operation_kind(op.kind()) {
                let url = op.attr("value")?;
                let key = texture_resource_key(url, mipmaps);
                if !scene.textures.contains_key(&key) && !external(&key) {
                    return Err(format!("unresolved texture {url:?}"));
                }
            } else if op.kind() == OperationKind::InstanceTableUrl {
                let url = op.attr("value")?;
                if !scene.instance_tables.contains_key(url) {
                    return Err(format!("unresolved instance table {url:?}"));
                }
            } else if op.kind() == OperationKind::MaterialShaderUrl {
                let url = op.attr("value")?;
                if !scene
                    .material_shaders
                    .contains_key(&xrack_runtime::material_shader::resource_key(url))
                {
                    return Err(format!("unresolved material shader {url:?}"));
                }
            } else if op.kind() == OperationKind::SkyShaderUrl {
                let url = op.attr("value")?;
                if !scene.sky_shaders.contains_key(url) {
                    return Err(format!("unresolved sky shader {url:?}"));
                }
            } else if op.kind() == OperationKind::ShaderUrl {
                let url = op.attr("value")?;
                if !scene.effects.contains_key(url) {
                    return Err(format!("unresolved shader {url:?}"));
                }
            } else if op.kind() == OperationKind::EnvironmentUrl {
                let url = op.attr("value")?;
                if !scene
                    .environments
                    .contains_key(&environment_resource_key(url))
                {
                    return Err(format!("unresolved environment {url:?}"));
                }
            }
            Ok(())
        })?;
    }
    Ok(())
}

/// Validate literal SVG commands and collect the plans selected by MLIR.
pub fn collect_vector_paths(module: &Module) -> Result<BTreeMap<String, EmbeddedPath>, String> {
    collect_missing_vector_paths(module, |_| false)
}

/// Validate literal SVG commands and prepare missing plans. The supplied plans
/// are expected to have been validated when they were built.
pub fn collect_missing_vector_paths(
    module: &Module,
    has_plan: impl Fn(&str) -> bool,
) -> Result<BTreeMap<String, EmbeddedPath>, String> {
    let mut paths = BTreeMap::new();
    let mut visit = |op| {
        collect_path(
            op,
            "<MLIR>",
            module.has_visual_cache_plan(),
            &has_plan,
            &mut paths,
        )
    };
    for op in module.operations() {
        walk(op, &mut visit)?;
    }
    Ok(paths)
}

fn collect_path(
    op: OperationRef<'_>,
    filename: &str,
    use_visual_plan: bool,
    has_plan: &impl Fn(&str) -> bool,
    paths: &mut BTreeMap<String, EmbeddedPath>,
) -> Result<(), String> {
    if op.kind() != OperationKind::Element {
        return Ok(());
    }
    let kind = op.require_item_kind()?;
    let property = match kind {
        ItemKind::Path => "commands",
        ItemKind::PathView => "path",
        _ => return Ok(()),
    };
    for binding in op.children() {
        if binding.kind() != OperationKind::Bind || binding.attr("name")? != property {
            continue;
        }
        let Some(literal) = binding
            .operand(0)
            .and_then(|value| value.defining_operation())
            .filter(|literal| literal.kind() == OperationKind::Literal)
        else {
            continue;
        };
        let commands: String =
            serde_json::from_str(literal.attr("value")?).map_err(|error| error.to_string())?;
        let planned = use_visual_plan && binding.has_precompiled_path();
        if paths.contains_key(&commands) || planned && has_plan(&commands) {
            continue;
        }
        let path = parse_path(&commands).map_err(|error| {
            let span = binding.span();
            let source = binding.source_file().unwrap_or(filename);
            format!(
                "{source}:{}:{}: invalid {kind} {property}: {error}",
                span.line, span.column
            )
        })?;
        if planned {
            let plan = match path {
                Some(path) => EmbeddedPath {
                    bounds: vector_bounds(&path),
                    segments: vector_segments(&path).collect(),
                },
                None => EmbeddedPath {
                    bounds: [0.0; 4],
                    segments: Vec::new(),
                },
            };
            paths.insert(commands, plan);
        }
    }
    Ok(())
}

fn resolve_fonts_at(
    module: &Module,
    filename: &str,
    base: &Path,
    declared: Option<&BTreeSet<PathBuf>>,
) -> Result<(Vec<Vec<u8>>, BTreeSet<PathBuf>), String> {
    let mut fonts = Vec::new();
    let mut seen_fonts = BTreeSet::new();
    for op in module
        .operations()
        .filter(|op| op.kind() == OperationKind::Font)
    {
        let url = op.attr("path")?;
        let span = op.span();
        let source = op.source_file().unwrap_or(filename);
        let error_at_import = |error| {
            format!(
                "{source}:{}:{}: font {url:?}: {error}",
                span.line, span.column
            )
        };
        let relative = local_path(url).map_err(error_at_import)?;
        let extension = relative
            .extension()
            .and_then(|ext| ext.to_str())
            .unwrap_or_default();
        if !["ttf", "otf", "ttc"]
            .iter()
            .any(|format| extension.eq_ignore_ascii_case(format))
        {
            return Err(error_at_import("expected a .ttf, .otf or .ttc font".into()));
        }
        let path = asset_path(base, relative, declared, "font").map_err(error_at_import)?;
        if seen_fonts.insert(path.clone()) {
            let bytes = read_asset(&path, "font").map_err(error_at_import)?;
            validate_font(&bytes).map_err(error_at_import)?;
            fonts.push(bytes);
        }
    }
    Ok((fonts, seen_fonts))
}

fn load_image(
    base: &Path,
    url: &str,
    declared: Option<&BTreeSet<PathBuf>>,
    imports: &mut ImportSession<'_>,
) -> Result<(PathBuf, EmbeddedImage), String> {
    let relative = local_path(url)?;
    let extension = relative
        .extension()
        .and_then(|ext| ext.to_str())
        .unwrap_or_default();
    if !["png", "svg", "gif"]
        .iter()
        .any(|format| extension.eq_ignore_ascii_case(format))
    {
        return Err("expected a .png, .svg or .gif image".into());
    }
    let path = asset_path(base, relative, declared, "image")?;
    let bytes = read_asset(&path, "image")?;
    let image = if extension.eq_ignore_ascii_case("gif") {
        let animation = encode_gif_frames(&bytes)?;
        EmbeddedImage::Animated {
            size: animation.size,
            frames: animation.frames,
            plays: animation.plays,
        }
    } else {
        let format = if extension.eq_ignore_ascii_case("png") {
            ImageFormat::Png
        } else {
            ImageFormat::Svg
        };
        let size = imports.image_size(&path, &bytes, || image_size(format, &bytes))?;
        EmbeddedImage::Static {
            format,
            size,
            bytes,
        }
    };
    Ok((path, image))
}

/// Validate the source bytes and dimensions supplied for code generation.
pub fn check_image_sources(images: &BTreeMap<String, EmbeddedImage>) -> Result<(), String> {
    for (url, image) in images {
        match image {
            EmbeddedImage::Static {
                format,
                size,
                bytes,
            } => validate_image(*format, *size, bytes),
            EmbeddedImage::Animated { size, frames, .. } => validate_animation(
                *size,
                frames.iter().map(|(end, png)| (*end, png.as_slice())),
            ),
        }
        .map_err(|error| format!("image {url:?}: {error}"))?;
    }
    Ok(())
}

/// Validate the same constraints for images supplied to the interpreter.
pub fn check_loaded_image_sources(images: &BTreeMap<String, ImageAsset>) -> Result<(), String> {
    for (url, image) in images {
        match image {
            ImageAsset::Embedded(Image::Empty) => Ok(()),
            ImageAsset::Embedded(Image::Animated(animation)) => {
                validate_animation(image.size(), animation.frames())
            }
            ImageAsset::Embedded(Image::LoadedAnimation(animation)) => {
                validate_animation(image.size(), animation.frames())
            }
            ImageAsset::Animated(animation) => validate_animation(image.size(), animation.frames()),
            _ => {
                let pixels = image
                    .pixels()
                    .ok_or_else(|| format!("image {url:?}: no image data"))?;
                validate_image(pixels.format, pixels.size, pixels.bytes).and_then(|()| {
                    if pixels.edges.is_some_and(|edges| !edges.fits(pixels.size)) {
                        return Err("nine-slice edges must leave a nonempty center".into());
                    }
                    Ok(())
                })
            }
        }
        .map_err(|error| format!("image {url:?}: {error}"))?;
    }
    Ok(())
}

fn validate_image(format: ImageFormat, size: [u32; 2], bytes: &[u8]) -> Result<(), String> {
    if bytes.len() as u64 > MAX_ASSET_BYTES {
        return Err("image file exceeds 16 MiB".into());
    }
    validate_image_size(size)?;
    let actual = image_size(format, bytes)?;
    if actual != size {
        return Err(format!(
            "declared dimensions {} × {} do not match decoded dimensions {} × {}",
            size[0], size[1], actual[0], actual[1]
        ));
    }
    Ok(())
}

fn validate_animation<'a>(
    size: [u32; 2],
    frames: impl ExactSizeIterator<Item = (u32, &'a [u8])>,
) -> Result<(), String> {
    let [width, height] = validate_image_size(size)?;
    if frames.len() == 0 {
        return Err("animation contains no frames".into());
    }
    if frames.len() > MAX_FRAMES
        || frames.len() as u64 * u64::from(width) * u64::from(height) * 4 > MAX_DECODED_BYTES
    {
        return Err(format!(
            "animation exceeds {MAX_FRAMES} frames or 64 MiB of composited pixels"
        ));
    }
    let mut previous_end = 0;
    let mut encoded_bytes = 0;
    for (index, (end, png)) in frames.enumerate() {
        let frame = index + 1;
        if end <= previous_end {
            return Err(format!("frame {frame} must end after {previous_end} ms"));
        }
        previous_end = end;
        encoded_bytes += png.len() as u64;
        if encoded_bytes > MAX_ASSET_BYTES {
            return Err("animation exceeds 16 MiB of PNG frames".into());
        }
        validate_image(ImageFormat::Png, size, png)
            .map_err(|error| format!("frame {frame}: {error}"))?;
    }
    Ok(())
}

pub(crate) fn declared_paths(
    paths: Option<&[PathBuf]>,
) -> Result<Option<BTreeSet<PathBuf>>, String> {
    paths
        .map(|paths| {
            paths
                .iter()
                .map(|path| {
                    path.canonicalize()
                        .map_err(|error| format!("{}: {error}", path.display()))
                })
                .collect()
        })
        .transpose()
}

/// Validate each supplied font, including any extra fonts added by the host.
pub fn check_font_sources<'a>(sources: impl IntoIterator<Item = &'a [u8]>) -> Result<(), String> {
    for (index, bytes) in sources.into_iter().enumerate() {
        validate_font(bytes).map_err(|error| format!("supplied font {}: {error}", index + 1))?;
    }
    Ok(())
}

fn validate_font(bytes: &[u8]) -> Result<(), String> {
    if bytes.len() as u64 > MAX_ASSET_BYTES {
        return Err("font file exceeds 16 MiB".into());
    }
    let count = ttf_parser::fonts_in_collection(bytes).unwrap_or(1);
    if !(1..=256).contains(&count) {
        return Err("a font file must contain between 1 and 256 faces".into());
    }
    for index in 0..count {
        let face = ttf_parser::Face::parse(bytes, index)
            .map_err(|error| format!("invalid font face {index}: {error}"))?;
        let named = |names: &[u16]| {
            face.names().into_iter().any(|name| {
                names.contains(&name.name_id)
                    && (name.to_string().is_some_and(|name| !name.trim().is_empty())
                        || name.platform_id == ttf_parser::PlatformId::Macintosh
                            && name.encoding_id == 0
                            && !name.name.is_empty())
            })
        };
        use ttf_parser::name_id;
        if !named(&[name_id::FAMILY, name_id::TYPOGRAPHIC_FAMILY])
            || !named(&[name_id::POST_SCRIPT_NAME])
            || face.tables().cmap.is_none()
        {
            return Err(format!(
                "font face {index} requires family and PostScript names and a character map"
            ));
        }
    }
    Ok(())
}
