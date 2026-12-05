//! WGSL interface shared by asset validation and scene rendering.
use crate::{
    Color, Node, RecordList, Value, VecModel, Vector3D,
    scene3d::mesh::material::{MeshImage, TextureColorSpace, TextureFilter, TextureWrap},
    scene3d::{CubeTexture3D, TextureAsset3D, TextureData2D, TextureData3D, VolumeImage3D},
    shader_uniforms::{
        ShaderUniformField, pack_uniforms_over, read_uniform_schema, uniform_interface,
        write_uniform_schema,
    },
};
use std::{collections::BTreeMap, fmt::Write, sync::Arc};

pub const MAX_SOURCE_BYTES: usize = 64 * 1024;
pub const MAX_BUFFERS: usize = 8;
pub const FIRST_BUFFER_BINDING: u32 = 5;

pub const SURFACE_BINDING: u32 = FIRST_BUFFER_BINDING + 2 * MAX_BUFFERS as u32;
pub const SURFACE_CAMERA_BINDING: u32 = SURFACE_BINDING + 1;
pub const CAPTURE_CAMERA_BINDING: u32 = SURFACE_CAMERA_BINDING + 1;
pub const EFFECT_CAMERA_BINDING: u32 = CAPTURE_CAMERA_BINDING + 1;
pub const EFFECT_UNIFORMS_BINDING: u32 = EFFECT_CAMERA_BINDING + 1;
pub const EFFECT_UNIFORM_SLOT_LIMIT: usize = 1024;
const EFFECT_UNIFORM_HEADER: &str = "// XRack effect uniform fields: ";
pub const SURFACE_HEADER: &str = "// XRack effect needs opaque surfaces\n";
pub const CAPTURE_POSITION_HEADER: &str = "// XRack effect needs capture projection\n";
pub const EFFECT_CAMERA_HEADER: &str = "// XRack effect needs camera matrices\n";
pub const EFFECT_CLOCK_HEADER: &str = "// XRack effect needs frame timing\n";
pub const EFFECT_CLOCK_FUNCTIONS: &[&str] = &[
    "scene_effect_frame",
    "scene_effect_time",
    "scene_effect_delta_time",
];
pub const EFFECT_VERTEX_HEADER: &str = "// XRack effect has a vertex function\n";
pub const EFFECT_CAMERA_FUNCTIONS: &[&str] = &[
    "scene_has_camera",
    "scene_view_matrix",
    "scene_projection_matrix",
    "scene_inverse_projection_matrix",
];

#[doc(hidden)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct ShaderTextureKinds {
    pub cubemaps: u8,
    pub volumes: u8,
}

impl ShaderTextureKinds {
    pub const PLANAR: Self = Self {
        cubemaps: 0,
        volumes: 0,
    };

    pub fn nonplanar(self) -> u8 {
        self.cubemaps | self.volumes
    }

    pub fn wgsl(self, slot: usize) -> &'static str {
        let bit = 1 << slot;
        if self.cubemaps & bit != 0 {
            "cube"
        } else if self.volumes & bit != 0 {
            "3d"
        } else {
            "2d"
        }
    }
}

const MATERIAL_VOLUME_SAMPLING: &str = r#"
fn xr_volume_coordinate(uvw: vec3<f32>, wrap: vec3<u32>) -> vec3<f32> {
    let mirror = 1.0 - abs(1.0 - (uvw - 2.0 * floor(0.5 * uvw)));
    let clamped = select(clamp(uvw, vec3(0.0), vec3(1.0)), mirror, wrap == vec3(2u));
    return select(clamped, fract(uvw), wrap == vec3(1u));
}

fn xr_volume_address(index: vec3<i32>, size: vec3<i32>, wrap: vec3<u32>) -> vec3<i32> {
    let clamped = clamp(index, vec3(0), size - 1);
    let repeated = (index + size) % size;
    return select(clamped, repeated, wrap == vec3(1u));
}

fn xr_volume_level(image: texture_3d<f32>, uvw: vec3<f32>, level: i32,
                    wrap: vec3<u32>, linear: bool) -> vec4<f32> {
    let size = vec3<i32>(textureDimensions(image, level));
    let position = uvw * vec3<f32>(size);
    if !linear {
        let texel = xr_volume_address(vec3<i32>(floor(position)), size, wrap);
        return textureLoad(image, texel, level);
    }
    let at = position - 0.5;
    let low = vec3<i32>(floor(at));
    let a = xr_volume_address(low, size, wrap);
    let b = xr_volume_address(low + 1, size, wrap);
    let t = fract(at);
    let z0 = mix(
        mix(textureLoad(image, a, level), textureLoad(image, vec3(b.x, a.yz), level), t.x),
        mix(textureLoad(image, vec3(a.x, b.y, a.z), level), textureLoad(image, vec3(b.xy, a.z), level), t.x),
        t.y);
    let z1 = mix(
        mix(textureLoad(image, vec3(a.xy, b.z), level), textureLoad(image, vec3(b.x, a.y, b.z), level), t.x),
        mix(textureLoad(image, vec3(a.x, b.yz), level), textureLoad(image, b, level), t.x),
        t.y);
    return mix(z0, z1, t.z);
}

fn xr_sample_material_volume(image: texture_3d<f32>, filtering: sampler, uvw: vec3<f32>,
                             lod: f32, flags: u32) -> vec4<f32> {
    let wrap = (vec3(flags) >> vec3(2u, 4u, 14u)) & vec3(3u);
    let linear = (flags & select(2u, 512u, lod > 0.0)) != 0u;
    let mip_linear = (flags & 256u) != 0u;
    let highest = i32(textureNumLevels(image)) - 1;
    let level = clamp(lod, 0.0, f32(highest));
    let selected = select(floor(level + 0.5), level, mip_linear);
    if linear && all(wrap == vec3(0u)) {
        return textureSampleLevel(image, filtering, uvw, selected);
    }
    let normalized = xr_volume_coordinate(uvw, wrap);
    let lower = i32(floor(selected));
    let a = xr_volume_level(image, normalized, lower, wrap, linear);
    if selected == f32(lower) {
        return a;
    }
    return mix(a, xr_volume_level(image, normalized, lower + 1, wrap, linear), fract(selected));
}
"#;

#[doc(hidden)]
pub fn write_volume_interface(shader: &mut String, volumes: u8, material: bool) {
    let (present, available, sample, image) = if material {
        (
            "material_has_volume",
            "material_has_texture",
            "material_volume",
            "xr_material_image",
        )
    } else {
        (
            "scene_has_volume",
            "scene_has_buffer",
            "scene_buffer_volume",
            "xr_effect_buffer",
        )
    };
    if material && volumes != 0 {
        shader.push_str(MATERIAL_VOLUME_SAMPLING);
    }
    let _ = writeln!(
        shader,
        "
        fn {present}(index: u32) -> bool {{
            return {available}(index) && ({volumes}u & (1u << (index & 31u))) != 0u;
        }}
        fn {sample}(index: u32, uvw: vec3<f32>) -> vec4<f32> {{
            return {sample}_lod(index, uvw, 0.0);
        }}
        fn {sample}_lod(index: u32, uvw: vec3<f32>, lod: f32) -> vec4<f32> {{
            if !{present}(index) || !all(abs(uvw) <= vec3(1e20)) || !(abs(lod) <= 1e20) {{
                return vec4(0.0);
            }}
            switch index {{"
    );
    let slots = (0..8).filter(|index| volumes & (1 << index) != 0);
    for index in slots.clone() {
        let sample = if material {
            format!(
                "xr_sample_material_volume({image}_{index}, xr_material_spatial_sampler, uvw, lod, material.shader_texture_flags[index])"
            )
        } else {
            format!(
                "textureSampleLevel({image}_{index}, xr_effect_buffer_sampler_{index}, uvw, lod)"
            )
        };
        let _ = writeln!(shader, "case {index}u: {{ return {sample}; }}");
    }
    shader.push_str("default: { return vec4(0.0); }\n}\n}\n");
    let _ = writeln!(
        shader,
        "
        fn {sample}_size(index: u32) -> vec3<u32> {{
            if !{present}(index) {{ return vec3(0u); }}
            switch index {{"
    );
    for index in slots {
        let _ = writeln!(
            shader,
            "case {index}u: {{ return textureDimensions({image}_{index}); }}"
        );
    }
    shader.push_str("default: { return vec3(0u); }\n}\n}\n");
}

fn without_surface_header(source: &str) -> &str {
    source.strip_prefix(SURFACE_HEADER).unwrap_or(source)
}

fn without_capture_position_header(source: &str) -> &str {
    let source = without_surface_header(source);
    source
        .strip_prefix(CAPTURE_POSITION_HEADER)
        .unwrap_or(source)
}

fn without_effect_camera_header(source: &str) -> &str {
    let source = without_capture_position_header(source);
    source.strip_prefix(EFFECT_CAMERA_HEADER).unwrap_or(source)
}

pub fn needs_effect_clock(source: &str) -> bool {
    without_effect_camera_header(source).starts_with(EFFECT_CLOCK_HEADER)
}

fn without_effect_clock_header(source: &str) -> &str {
    let source = without_effect_camera_header(source);
    source.strip_prefix(EFFECT_CLOCK_HEADER).unwrap_or(source)
}

fn without_effect_vertex_header(source: &str) -> &str {
    let source = without_effect_clock_header(source);
    source.strip_prefix(EFFECT_VERTEX_HEADER).unwrap_or(source)
}

fn uniform_header(source: &str) -> Option<(&str, &str)> {
    without_effect_vertex_header(source)
        .strip_prefix(EFFECT_UNIFORM_HEADER)?
        .split_once('\n')
}

fn without_headers(source: &str) -> &str {
    uniform_header(source).map_or_else(
        || without_effect_vertex_header(source),
        |(_, shader)| shader,
    )
}

/// Keep the schema with the validated shader through AOT serialization and preview.
#[doc(hidden)]
pub fn write_effect_uniforms_header(result: &mut String, fields: &[ShaderUniformField]) {
    if fields.is_empty() {
        return;
    }
    result.push_str(EFFECT_UNIFORM_HEADER);
    write_uniform_schema(result, fields);
}

#[doc(hidden)]
pub fn effect_uniform_fields(source: &str) -> Vec<ShaderUniformField> {
    let Some((header, _)) = uniform_header(source) else {
        return Vec::new();
    };
    read_uniform_schema(header, EFFECT_UNIFORM_SLOT_LIMIT)
}

pub fn has_effect_vertex(source: &str) -> bool {
    without_effect_clock_header(source).starts_with(EFFECT_VERTEX_HEADER)
}

pub fn needs_effect_camera(source: &str) -> bool {
    without_capture_position_header(source).starts_with(EFFECT_CAMERA_HEADER)
}

pub fn source_is_valid(source: &str) -> bool {
    let snippet = without_headers(source);
    !snippet.is_empty() && snippet.len() <= MAX_SOURCE_BYTES
}

pub fn needs_surface(source: &str) -> bool {
    source.starts_with(SURFACE_HEADER)
}

pub fn needs_capture_position(source: &str) -> bool {
    without_surface_header(source).starts_with(CAPTURE_POSITION_HEADER)
}

/// Depth is stored in R32Float. Negative samples mark clear pixels and keep
/// the clear value exact, even when it equals a rendered surface's depth.
pub const CAPTURE_DEPTH_READ: &str = r#"
fn xr_capture_depth_value(raw: f32) -> f32 {
    return select(abs(raw), 0.0, raw == -2.0);
}
"#;

pub fn encode_capture_depth_clear(depth: f32) -> f64 {
    match depth {
        0.0 => -2.0,
        _ => -f64::from(depth),
    }
}

/// Returns a decoded position or the same invalid sentinel for both shader APIs.
pub const CAPTURE_POSITION: &str = r#"
struct XrCapturePosition {
    position: vec3<f32>,
    valid: bool,
}

struct XrCaptureUv {
    uv: vec2<f32>,
    valid: bool,
}

struct XrCaptureMatrices {
    inverse: mat4x4<f32>,
    clip: mat4x4<f32>,
}

fn xr_invalid_capture_uv() -> XrCaptureUv {
    return XrCaptureUv(vec2(0.0), false);
}

fn xr_capture_project(world: vec3<f32>, rows: mat4x4<f32>) -> XrCaptureUv {
    let point = vec4(world, 1.0);
    let clip = vec4(dot(rows[0], point), dot(rows[1], point), dot(rows[2], point), dot(rows[3], point));
    if !(clip.w > 1e-8) || !all(abs(clip) <= vec4(1e20)) {
        return xr_invalid_capture_uv();
    }
    let ndc = clip.xyz / clip.w;
    let uv = ndc.xy * vec2(0.5, -0.5) + vec2(0.5);
    let valid = all(uv >= vec2(0.0)) && all(uv <= vec2(1.0)) && ndc.z >= 0.0 && ndc.z <= 1.0;
    return XrCaptureUv(uv, valid);
}

fn xr_invalid_capture_position() -> XrCapturePosition {
    return XrCapturePosition(vec3(0.0), false);
}

fn xr_capture_unproject(pixel: vec2<i32>, size: vec2<u32>, depth: f32,
                        inverse_clip_rows: mat4x4<f32>) -> XrCapturePosition {
    if !(depth >= 0.0 && depth <= 1.0) {
        return xr_invalid_capture_position();
    }
    let center = (vec2<f32>(pixel) + 0.5) / vec2<f32>(size);
    let clip = vec4(center * vec2(2.0, -2.0) + vec2(-1.0, 1.0), depth, 1.0);
    // CPU rows are uploaded as WGSL columns, so use row-vector multiplication.
    let world = clip * inverse_clip_rows;
    if !(abs(world.w) > 1e-12 && all(abs(world) <= vec4(3.402823e38))) {
        return xr_invalid_capture_position();
    }
    let position = world.xyz / world.w;
    if !all(abs(position) <= vec3(3.402823e38)) {
        return xr_invalid_capture_position();
    }
    return XrCapturePosition(position, true);
}
"#;

/// The linked capture shader and its pass-local uniform values.
#[derive(Clone, Debug, PartialEq)]
pub struct CaptureAugment {
    pub source: Arc<str>,
    pub parameters: [f32; 3],
    pub textures: Vec<BufferInput>,
    pub uniform_words: Arc<[[u32; 4]]>,
    pub writes_color: bool,
}

impl CaptureAugment {
    fn new(
        source: Option<Arc<str>>,
        parameters: Vector3D,
        textures: Vec<BufferInput>,
    ) -> Option<Self> {
        let source = source?;
        crate::scene3d::material_shader::capture_augment_parts(&source)?;
        let slots = crate::scene3d::material_shader::capture_augment_uniform_fields(&source)
            .iter()
            .map(|field| field.kind.slots())
            .sum();
        Some(Self {
            source,
            parameters: shader_parameters(parameters),
            textures,
            uniform_words: vec![[0; 4]; slots].into(),
            writes_color: false,
        })
    }

    /// Apply values that are present, leaving inherited words for missing members.
    pub fn apply_uniforms(&mut self, values: &crate::RecordValue) {
        if self.uniform_words.is_empty() {
            return;
        }
        let fields = crate::scene3d::material_shader::capture_augment_uniform_fields(&self.source);
        let rgba = |color: Color| {
            let [r, g, b] = crate::scene3d::linear_color(color);
            [r, g, b, f32::from(color.0 as u8) / 255.0]
        };
        if let Ok(words) =
            pack_uniforms_over(&fields, Some(values), rgba, false, &self.uniform_words)
        {
            self.uniform_words = words.into();
        }
    }

    pub fn item_sources(&self, slots: usize) -> impl Iterator<Item = &str> {
        self.textures.iter().take(slots).filter_map(|input| {
            if let Some(ExternalTexture::Item(name)) = input.external_texture() {
                Some(name)
            } else {
                None
            }
        })
    }

    pub fn capture_sources(&self, slots: usize) -> impl Iterator<Item = &CaptureRequest> {
        self.textures.iter().take(slots).filter_map(|input| {
            if let Some(ExternalTexture::Capture(read)) = input.external_texture() {
                Some(read)
            } else {
                None
            }
        })
    }
}

/// A model selection and local uniform scale for one draw stage.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct CaptureModels(Option<Arc<CaptureModelSettings>>);

#[derive(Debug, PartialEq)]
struct CaptureModelSettings {
    include: Vec<String>,
    exclude: Vec<String>,
    recursive: bool,
    scale: f32,
}

impl CaptureModels {
    #[doc(hidden)]
    pub fn new(include: Vec<String>, exclude: Vec<String>, recursive: bool, scale: f64) -> Self {
        let ordered = |mut names: Vec<String>| {
            names.sort_unstable();
            names.dedup();
            names
        };
        let (include, exclude) = (ordered(include), ordered(exclude));
        let scale = if (0.0001..=200.0).contains(&scale) {
            scale as f32
        } else {
            1.0
        };
        let has_names = !include.is_empty() || !exclude.is_empty();
        if !has_names && scale == 1.0 {
            return Self::default();
        }
        Self(Some(Arc::new(CaptureModelSettings {
            include,
            exclude,
            recursive: recursive && has_names,
            scale,
        })))
    }

    pub fn is_default(&self) -> bool {
        self.0.is_none()
    }

    pub(crate) fn includes(
        &self,
        id: Option<&str>,
        resolved_include: bool,
        resolved_exclude: bool,
    ) -> bool {
        self.0.as_deref().is_none_or(|models| {
            let has = |list: &[String]| {
                id.is_some_and(|id| list.binary_search_by(|name| name.as_str().cmp(id)).is_ok())
            };
            (models.include.is_empty() || resolved_include || has(&models.include))
                && !resolved_exclude
                && !has(&models.exclude)
        })
    }

    pub(crate) fn roots(&self) -> (&[String], &[String], bool) {
        self.0.as_deref().map_or((&[], &[], false), |models| {
            (&models.include, &models.exclude, models.recursive)
        })
    }

    pub fn includes_particles(&self) -> bool {
        self.0
            .as_deref()
            .is_none_or(|models| models.include.is_empty())
    }

    pub(crate) fn scale(&self) -> f32 {
        self.0.as_deref().map_or(1.0, |models| models.scale)
    }

    fn from_record(record: &crate::RecordValue, scale: f64) -> Self {
        let strings = |key| match record.field(key) {
            Some(Value::StringList(names)) => names.clone(),
            Some(Value::StringModel(names)) => names.clone().into_snapshot(),
            _ => Vec::new(),
        };
        let recursive = record.field("recursive") == Some(&Value::Bool(true));
        Self::new(strings("include"), strings("exclude"), recursive, scale)
    }

    fn from_row(row: &crate::RecordValue) -> Option<Self> {
        let Some(Value::Record(record)) = row.field("models") else {
            return None;
        };
        let scale = match record.field("scale") {
            Some(Value::Float(value)) => *value,
            _ => 1.0,
        };
        Some(Self::from_record(record, scale))
    }

    #[doc(hidden)]
    pub fn from_view_record(record: &crate::RecordValue) -> Self {
        Self::from_record(record, 1.0)
    }
}

#[doc(hidden)]
pub fn viewport_models(view: &crate::Node) -> Option<&CaptureModels> {
    match view.properties.get("render-models") {
        Some(Value::SceneRenderModels(models)) => Some(models),
        _ => None,
    }
}

/// How a capture subpass selects materials on shared attachments.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum CaptureMaterialMode {
    #[default]
    Inherit,
    Original,
    Override,
    Augment,
}

/// An additional draw stage using its parent capture's attachments and projection.
#[derive(Clone, Debug, PartialEq)]
pub struct CaptureSubpass {
    pub layers: Option<i64>,
    pub renderables: CaptureRenderables,
    pub pipeline_state: CapturePipelineState,
    pub attachment_blends: Arc<[CaptureAttachmentBlend]>,
    pub models: Option<CaptureModels>,
    pub override_material: Option<Arc<crate::scene3d::CaptureMaterial>>,
    pub material_mode: CaptureMaterialMode,
    pub shader_constants: CaptureShaderConstants,
    augment: Option<CaptureAugment>,
    augment_uniforms: Option<crate::RecordValue>,
}

impl CaptureSubpass {
    pub fn new(
        layers: Option<i64>,
        renderables: &str,
        pipeline_state: CapturePipelineState,
        attachment_blends: Arc<[CaptureAttachmentBlend]>,
        models: Option<CaptureModels>,
        override_material: Option<crate::scene3d::SceneMaterial>,
    ) -> Self {
        Self {
            layers,
            renderables: CaptureRenderables::parse(renderables),
            pipeline_state,
            attachment_blends,
            models,
            override_material: override_material.map(crate::scene3d::CaptureMaterial::new),
            material_mode: CaptureMaterialMode::default(),
            shader_constants: CaptureShaderConstants::default(),
            augment: None,
            augment_uniforms: None,
        }
    }

    #[doc(hidden)]
    pub fn with_material_mode(mut self, mode: &str) -> Self {
        self.material_mode = match mode {
            "original" => CaptureMaterialMode::Original,
            "override" => CaptureMaterialMode::Override,
            "augment" => CaptureMaterialMode::Augment,
            _ => CaptureMaterialMode::Inherit,
        };
        self
    }

    #[doc(hidden)]
    pub fn with_augment(
        mut self,
        source: Option<Arc<str>>,
        parameters: Vector3D,
        textures: Vec<BufferInput>,
    ) -> Self {
        self.augment = CaptureAugment::new(source, parameters, textures);
        self
    }

    pub fn local_augment(&self) -> Option<&CaptureAugment> {
        self.augment
            .as_ref()
            .filter(|_| self.material_mode == CaptureMaterialMode::Augment)
    }

    #[doc(hidden)]
    pub fn with_augment_uniforms(mut self, values: Option<crate::RecordValue>) -> Self {
        self.augment_uniforms = values;
        self
    }

    pub fn augment_uniforms(&self) -> Option<&crate::RecordValue> {
        self.augment_uniforms.as_ref()
    }

    pub fn writes_geometry(&self) -> bool {
        self.renderables.includes(false) && self.pipeline_state.depth_write != Some(false)
    }

    // The renderer compares effective augmentation inputs separately from draw state.
    #[doc(hidden)]
    pub fn same_draw_configuration(&self, other: &Self) -> bool {
        self.layers == other.layers
            && self.renderables == other.renderables
            && self.pipeline_state == other.pipeline_state
            && self.attachment_blends == other.attachment_blends
            && self.models == other.models
            && self.material_override(None) == other.material_override(None)
            && self.material_mode == other.material_mode
            && self.shader_constants == other.shader_constants
            && self.augment_uniforms == other.augment_uniforms
    }

    pub fn material_override<'a>(
        &'a self,
        parent: Option<&'a Arc<crate::scene3d::CaptureMaterial>>,
    ) -> Option<&'a Arc<crate::scene3d::CaptureMaterial>> {
        match self.material_mode {
            CaptureMaterialMode::Inherit => self.override_material.as_ref().or(parent),
            CaptureMaterialMode::Original | CaptureMaterialMode::Augment => None,
            CaptureMaterialMode::Override => self.override_material.as_ref(),
        }
    }

    pub fn inherits_augment(&self) -> bool {
        self.material_mode == CaptureMaterialMode::Inherit
    }

    #[doc(hidden)]
    pub fn with_shader_constants(mut self, constants: CaptureShaderConstants) -> Self {
        self.shader_constants = constants;
        self
    }
}

/// Values supplied to declared WGSL overrides for a single capture draw.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct CaptureShaderConstants(Arc<[(Arc<str>, u64)]>);

impl CaptureShaderConstants {
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub fn get(&self, name: &str) -> Option<f64> {
        let at = self
            .0
            .binary_search_by(|(key, _)| key.as_ref().cmp(name))
            .ok()?;
        Some(f64::from_bits(self.0[at].1))
    }

    fn inherit(&mut self, parent: &Self) {
        if self.is_empty() {
            *self = parent.clone();
        } else if !parent.is_empty() {
            let values: BTreeMap<_, _> = parent.0.iter().chain(self.0.iter()).cloned().collect();
            self.0 = values.into_iter().collect();
        }
    }
}

#[doc(hidden)]
pub fn model_capture_shader_constants<T: Clone>(
    model: crate::VecModel<T>,
    mut project: impl FnMut(T) -> Option<(String, f64)>,
) -> CaptureShaderConstants {
    let values: BTreeMap<_, _> = model
        .into_rows(32)
        .filter_map(|row| {
            let (name, value) = project(row?)?;
            (!name.is_empty() && value.is_finite())
                .then(|| (Arc::<str>::from(name), value.to_bits()))
        })
        .collect();
    CaptureShaderConstants(values.into_iter().collect())
}

fn record_capture_shader_constants(row: &crate::RecordValue) -> CaptureShaderConstants {
    let Some(Value::RecordList(constants)) = row.field("shader-constants") else {
        return CaptureShaderConstants::default();
    };
    model_capture_shader_constants(constants.model().clone(), |row| {
        if row.field("enabled") == Some(&Value::Bool(false)) {
            return None;
        }
        let Value::String(name) = row.field("name")? else {
            return None;
        };
        let value = match row.field("value") {
            Some(Value::Int(value)) => *value as f64,
            Some(Value::Float(value)) => *value,
            Some(Value::Bool(value)) => f64::from(*value),
            _ => 1.0,
        };
        Some((name.to_string(), value))
    })
}

#[doc(hidden)]
pub fn model_capture_subpasses<T: Clone>(
    model: crate::VecModel<T>,
    mut project: impl FnMut(T) -> Option<CaptureSubpass>,
) -> Arc<[CaptureSubpass]> {
    model
        .into_rows(32)
        .filter_map(|row| project(row?))
        .collect()
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CaptureRetention {
    pub color: bool,
    pub depth_stencil: bool,
    pub reset_revision: i64,
}

impl CaptureRetention {
    pub fn enabled(self) -> bool {
        self.color || self.depth_stencil
    }
}

/// A scene-linear color target rendered from a viewport's scene.
#[derive(Clone, Debug, PartialEq)]
pub struct Capture {
    pub camera: String,
    pub reflection_plane: String,
    pub layers: Option<i64>,
    pub scale: f64,
    pub background: Color,
    pub color_format: OutputFormat,
    pub mipmaps: bool,
    pub material_data_formats: [OutputFormat; MATERIAL_DATA_ATTACHMENTS.len()],
    pub color_attachments: CaptureColorAttachments,
    pub depth_stencil_attachment: CaptureDepthStencilAttachment,
    pub combine_attachments: bool,
    pub skybox: Option<bool>,
    pub retention: CaptureRetention,
    pub discard_depth_stencil: bool,
    pub multisample_count: u8,
    pub depth_clear: f32,
    pub stencil_clear: u8,
    pub inputs: CaptureInputs,
    pub renderables: CaptureRenderables,
    pub models: CaptureModels,
    pub subpasses: Arc<[CaptureSubpass]>,
    pub shader_constants: CaptureShaderConstants,
    pub override_material: Option<Arc<crate::scene3d::CaptureMaterial>>,
    pub augment: Option<CaptureAugment>,
    pub effects: Option<Arc<Chain>>,
    pub render_extensions: Arc<[String]>,
    pub render_extension_revision: i64,
    pub pipeline_state: CapturePipelineState,
    pub attachment_blends: Arc<[CaptureAttachmentBlend]>,
    pub raster: CaptureRasterSettings,
}

impl Capture {
    #[doc(hidden)]
    pub fn with_multisample_count(mut self, count: i64) -> Self {
        self.multisample_count = match count {
            2 | 4 | 8 => count as u8,
            _ => 1,
        };
        self
    }

    #[doc(hidden)]
    pub fn with_augment_uniforms(mut self, values: &crate::RecordValue) -> Self {
        if let Some(augment) = &mut self.augment {
            augment.apply_uniforms(values);
        }
        self
    }

    pub fn output_name(&self, attachment: CaptureAttachment) -> Option<&Arc<str>> {
        match attachment {
            CaptureAttachment::Depth => self.depth_stencil_attachment.depth.as_ref(),
            CaptureAttachment::Stencil => self.depth_stencil_attachment.stencil.as_ref(),
            _ => self.color_attachments.name(attachment),
        }
    }

    fn output_attachment(&self, name: &str) -> Option<CaptureAttachment> {
        if self.depth_stencil_attachment.depth.as_deref() == Some(name) {
            Some(CaptureAttachment::Depth)
        } else if self.depth_stencil_attachment.stencil.as_deref() == Some(name) {
            Some(CaptureAttachment::Stencil)
        } else {
            self.color_attachments.attachment(name)
        }
    }

    #[doc(hidden)]
    pub fn uses_view_camera(
        &self,
        view: &Node,
        model: Option<&crate::scene3d::SceneModel>,
    ) -> bool {
        if self.camera.is_empty() {
            return true;
        }
        let configured = view.text("camera").unwrap_or_default();
        if !configured.is_empty() {
            return configured == self.camera;
        }
        view.boolean("auto-camera", false)
            && model
                .and_then(crate::scene3d::SceneModel::automatic_camera)
                .and_then(|camera| camera.name)
                .is_some_and(|name| name.as_ref() == self.camera)
    }

    /// The configured camera before applying the capture's raster rectangle.
    #[doc(hidden)]
    pub fn camera_for_view(
        &self,
        model: Option<&crate::scene3d::SceneModel>,
        view_camera: Option<crate::scene3d::SceneCamera>,
        view: &Node,
        name: &str,
        size: [f64; 2],
    ) -> Option<crate::scene3d::SceneCamera> {
        let inherit = self.uses_view_camera(view, model);
        let mirror = !self.reflection_plane.is_empty();
        let frame_capture = view.properties.contains_key(super::PREVIEW_CAMERA_FIT)
            && (view.text("input-capture") == Some(name)
                || view.text("scene-color-capture") == Some(name));
        let camera = if inherit {
            if frame_capture && mirror {
                super::SceneCamera::authored_for_view(view, size)?
            } else {
                view_camera?
            }
        } else {
            model?.camera(&self.camera, size)?
        };
        let camera = camera
            .with_layer_mask(self.layers)
            .with_view_section(view, model);
        let camera = if mirror {
            let plane = model?.planar_reflection(&self.reflection_plane, &camera)?;
            camera.reflected(plane)?
        } else {
            camera
        };
        Some(if frame_capture && (!inherit || mirror) {
            camera.with_preview_fit(view)
        } else {
            camera
        })
    }
}

pub struct CaptureDefinition<'a> {
    pub name: &'a str,
    pub camera: &'a str,
    pub reflection_plane: &'a str,
    pub layers: Option<i64>,
    pub scale: f64,
    pub background: Color,
    pub color_format: OutputFormat,
    pub mipmaps: bool,
    pub material_data_formats: [OutputFormat; MATERIAL_DATA_ATTACHMENTS.len()],
    pub color_attachments: CaptureColorAttachments,
    pub depth_stencil_attachment: CaptureDepthStencilAttachment,
    pub combine_attachments: bool,
    pub skybox: Option<bool>,
    pub retention: CaptureRetention,
    pub depth_clear: f64,
    pub stencil_clear: i64,
    pub enabled: bool,
    pub color_source: &'a str,
    pub depth_source: &'a str,
    pub stencil_source: &'a str,
    pub renderables: &'a str,
    pub models: CaptureModels,
    pub subpasses: Arc<[CaptureSubpass]>,
    pub shader_constants: CaptureShaderConstants,
    pub override_material: Option<crate::scene3d::SceneMaterial>,
    pub augment_shader: Option<Arc<str>>,
    pub augment_parameters: Vector3D,
    pub augment_textures: Vec<BufferInput>,
    pub effects: Option<Arc<Chain>>,
    pub render_extensions: Arc<[String]>,
    pub render_extension_revision: i64,
    pub pipeline_state: CapturePipelineState,
    pub attachment_blends: Arc<[CaptureAttachmentBlend]>,
    pub raster: CaptureRasterSettings,
}

impl CaptureDefinition<'_> {
    pub fn prepare(self) -> Option<(String, Capture)> {
        self.prepare_with_depth_stencil_discard(false)
    }

    #[doc(hidden)]
    pub fn prepare_with_depth_stencil_discard(
        mut self,
        discard_depth_stencil: bool,
    ) -> Option<(String, Capture)> {
        (self.enabled && !self.name.is_empty()).then(|| {
            if !self.shader_constants.is_empty() {
                for subpass in Arc::make_mut(&mut self.subpasses) {
                    subpass.shader_constants.inherit(&self.shader_constants);
                }
            }
            let depth_stencil_attachment = self
                .depth_stencil_attachment
                .without_conflicts(&self.color_attachments);
            let mut material_data_formats = self.material_data_formats;
            for (index, format) in self
                .color_attachments
                .data
                .iter()
                .map(|output| output.format)
                .enumerate()
            {
                if let Some(format) = format {
                    material_data_formats[index] = format;
                }
            }
            (
                self.name.to_owned(),
                Capture {
                    camera: self.camera.to_owned(),
                    reflection_plane: self.reflection_plane.to_owned(),
                    layers: self.layers,
                    scale: effect_scale(self.scale),
                    background: self.background,
                    color_format: self
                        .color_attachments
                        .main
                        .as_ref()
                        .and_then(|output| output.format)
                        .unwrap_or(self.color_format),
                    mipmaps: self.mipmaps,
                    material_data_formats,
                    color_attachments: self.color_attachments,
                    depth_stencil_attachment,
                    combine_attachments: self.combine_attachments,
                    skybox: self.skybox,
                    retention: self.retention,
                    discard_depth_stencil,
                    multisample_count: 1,
                    depth_clear: if self.depth_clear.is_finite() {
                        self.depth_clear.clamp(0.0, 1.0) as f32
                    } else {
                        1.0
                    },
                    stencil_clear: self.stencil_clear.clamp(0, 255) as u8,
                    inputs: CaptureInputs::new(
                        self.color_source,
                        self.depth_source,
                        self.stencil_source,
                    ),
                    renderables: CaptureRenderables::parse(self.renderables),
                    models: self.models,
                    subpasses: self.subpasses,
                    shader_constants: self.shader_constants,
                    override_material: self
                        .override_material
                        .map(crate::scene3d::CaptureMaterial::new),
                    augment: CaptureAugment::new(
                        self.augment_shader,
                        self.augment_parameters,
                        self.augment_textures,
                    ),
                    effects: self.effects.filter(|effects| !effects.passes().is_empty()),
                    render_extensions: self.render_extensions,
                    render_extension_revision: self.render_extension_revision,
                    pipeline_state: self.pipeline_state,
                    attachment_blends: self.attachment_blends,
                    raster: self.raster,
                },
            )
        })
    }
}

#[derive(Clone, Copy, Debug, Default, Eq, Hash, PartialEq, Ord, PartialOrd)]
pub enum CaptureAttachment {
    #[default]
    Color,
    Depth,
    NormalRoughness,
    BaseColorMetalness,
    EmissiveOcclusion,
    Stencil,
    MaterialData,
    MaterialData1,
    MaterialData2,
}

pub const MATERIAL_DATA_ATTACHMENTS: [CaptureAttachment; 3] = [
    CaptureAttachment::MaterialData,
    CaptureAttachment::MaterialData1,
    CaptureAttachment::MaterialData2,
];
pub const MATERIAL_DATA_FORMAT_FIELDS: [&str; MATERIAL_DATA_ATTACHMENTS.len()] = [
    "material-data-format",
    "material-data-1-format",
    "material-data-2-format",
];

impl CaptureAttachment {
    pub const ALL: [Self; 9] = [
        Self::Color,
        Self::Depth,
        Self::NormalRoughness,
        Self::BaseColorMetalness,
        Self::EmissiveOcclusion,
        Self::Stencil,
        Self::MaterialData,
        Self::MaterialData1,
        Self::MaterialData2,
    ];

    pub fn parse(name: &str) -> Self {
        Self::from_texture_name(name).unwrap_or_default()
    }

    /// Float-sampled attachments that can be published as window textures.
    pub fn from_texture_name(name: &str) -> Option<Self> {
        Some(match name {
            "color" => Self::Color,
            "depth" => Self::Depth,
            "normal-roughness" => Self::NormalRoughness,
            "base-color-metalness" => Self::BaseColorMetalness,
            "emissive-occlusion" => Self::EmissiveOcclusion,
            "material-data" => Self::MaterialData,
            "material-data-1" => Self::MaterialData1,
            "material-data-2" => Self::MaterialData2,
            _ => return None,
        })
    }

    pub const fn index(self) -> usize {
        self as usize
    }

    pub const fn material_data_slot(self) -> Option<usize> {
        match self {
            Self::MaterialData => Some(0),
            Self::MaterialData1 => Some(1),
            Self::MaterialData2 => Some(2),
            _ => None,
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Ord, PartialOrd)]
pub struct CaptureRead {
    pub name: Arc<str>,
    pub attachment: CaptureAttachment,
}

impl CaptureRead {
    /// Resolve a typed local path such as `pass/view_depth`, or keep a bare
    /// capture name or a published window path for the existing lookup.
    pub fn resolve_input(&self, captures: &Captures) -> Option<Self> {
        if self.name.starts_with(crate::CAPTURE_TEXTURE_PREFIX)
            || captures.contains_key(self.name.as_ref())
        {
            return Some(self.clone());
        }
        let Some((capture, output)) = self.name.rsplit_once('/') else {
            return Some(self.clone());
        };
        (captures.get(capture)?.output_attachment(output)? == self.attachment).then(|| Self {
            name: capture.into(),
            attachment: self.attachment,
        })
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Ord, PartialOrd)]
pub enum CaptureOutput {
    Builtin(CaptureAttachment),
    Named(Arc<str>),
}

#[derive(Clone, Debug, Eq, PartialEq, Ord, PartialOrd)]
pub struct CaptureRequest {
    pub name: Arc<str>,
    pub output: CaptureOutput,
}

impl CaptureRequest {
    pub fn builtin_read(&self) -> Option<CaptureRead> {
        let CaptureOutput::Builtin(attachment) = self.output else {
            return None;
        };
        Some(CaptureRead {
            name: self.name.clone(),
            attachment,
        })
    }

    pub fn resolve(&self, captures: &Captures) -> Option<CaptureRead> {
        let attachment = match &self.output {
            CaptureOutput::Builtin(attachment) => *attachment,
            CaptureOutput::Named(output) => captures
                .get(self.name.as_ref())?
                .output_attachment(output)?,
        };
        Some(CaptureRead {
            name: self.name.clone(),
            attachment,
        })
    }

    pub fn resolve_sampled(&self, captures: &Captures) -> Option<CaptureRead> {
        self.resolve(captures)
            .filter(|read| read.attachment != CaptureAttachment::Stencil)
    }
}

impl From<CaptureRead> for CaptureRequest {
    fn from(read: CaptureRead) -> Self {
        Self {
            name: read.name,
            output: CaptureOutput::Builtin(read.attachment),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct CaptureColorAttachment {
    name: Arc<str>,
    format: Option<OutputFormat>,
    main: bool,
}

impl CaptureColorAttachment {
    #[doc(hidden)]
    pub fn new(name: &str, format: &str) -> Option<Self> {
        if !crate::material_shader::is_capture_output_identifier(name)
            || CaptureAttachment::from_texture_name(name).is_some()
            || name == "stencil"
        {
            return None;
        }
        Some(Self {
            name: name.into(),
            format: (!format.is_empty()).then(|| OutputFormat::parse(format)),
            main: false,
        })
    }

    #[doc(hidden)]
    pub fn with_main(mut self, main: bool) -> Self {
        self.main = main;
        self
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct CaptureColorAttachments {
    main: Option<CaptureColorAttachment>,
    data: Arc<[CaptureColorAttachment]>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct CaptureDepthStencilAttachment {
    depth: Option<Arc<str>>,
    stencil: Option<Arc<str>>,
    pub format: CaptureDepthFormat,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum CaptureDepthFormat {
    #[default]
    Auto,
    Depth16,
    Depth24,
    Depth32,
    Depth24Stencil8,
}

impl CaptureDepthFormat {
    pub fn parse(name: &str) -> Self {
        match name {
            "depth16" => Self::Depth16,
            "depth24" => Self::Depth24,
            "depth32" => Self::Depth32,
            "depth24-stencil8" => Self::Depth24Stencil8,
            _ => Self::Auto,
        }
    }
}

impl CaptureDepthStencilAttachment {
    #[doc(hidden)]
    pub fn new(depth: &str, stencil: &str) -> Self {
        let name = |name: &str| {
            (crate::material_shader::is_capture_output_identifier(name)
                && CaptureAttachment::from_texture_name(name).is_none()
                && name != "stencil")
                .then(|| Arc::from(name))
        };
        Self {
            depth: name(depth),
            stencil: (depth != stencil).then(|| name(stencil)).flatten(),
            format: CaptureDepthFormat::Auto,
        }
    }

    #[doc(hidden)]
    pub fn with_format(mut self, format: &str) -> Self {
        self.format = CaptureDepthFormat::parse(format);
        self
    }

    fn without_conflicts(self, colors: &CaptureColorAttachments) -> Self {
        Self {
            depth: self.depth.filter(|name| colors.attachment(name).is_none()),
            stencil: self
                .stencil
                .filter(|name| colors.attachment(name).is_none()),
            format: self.format,
        }
    }
}

impl CaptureColorAttachments {
    pub fn name(&self, attachment: CaptureAttachment) -> Option<&Arc<str>> {
        if attachment == CaptureAttachment::Color {
            self.main.as_ref().map(|output| &output.name)
        } else {
            self.data
                .get(attachment.material_data_slot()?)
                .map(|output| &output.name)
        }
    }

    fn attachment(&self, name: &str) -> Option<CaptureAttachment> {
        if self
            .main
            .as_ref()
            .is_some_and(|output| output.name.as_ref() == name)
        {
            return Some(CaptureAttachment::Color);
        }
        self.data
            .iter()
            .position(|output| output.name.as_ref() == name)
            .map(|index| MATERIAL_DATA_ATTACHMENTS[index])
    }
}

#[doc(hidden)]
pub fn model_capture_color_attachments<T: Clone>(
    model: crate::VecModel<T>,
    mut project: impl FnMut(T) -> Option<CaptureColorAttachment>,
) -> CaptureColorAttachments {
    let mut main: Option<CaptureColorAttachment> = None;
    let mut data = Vec::<CaptureColorAttachment>::new();
    for output in model.into_rows(32).flatten().filter_map(&mut project) {
        if main
            .as_ref()
            .is_some_and(|previous| previous.name == output.name)
            || data.iter().any(|previous| previous.name == output.name)
        {
            continue;
        }
        if output.main {
            main.get_or_insert(output);
        } else if data.len() < MATERIAL_DATA_ATTACHMENTS.len() {
            data.push(output);
        }
        if main.is_some() && data.len() == MATERIAL_DATA_ATTACHMENTS.len() {
            break;
        }
    }
    CaptureColorAttachments {
        main,
        data: data.into(),
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CaptureInputs {
    pub color: Option<CaptureRead>,
    pub depth: Option<CaptureRead>,
    pub stencil: Option<CaptureRead>,
}

impl CaptureInputs {
    pub fn new(color: &str, depth: &str, stencil: &str) -> Self {
        let read = |name: &str, attachment| {
            (!name.is_empty()).then(|| CaptureRead {
                name: Arc::from(name),
                attachment,
            })
        };
        Self {
            color: read(color, CaptureAttachment::Color),
            depth: read(depth, CaptureAttachment::Depth),
            stencil: read(stencil, CaptureAttachment::Stencil),
        }
    }

    pub fn iter(&self) -> impl Iterator<Item = &CaptureRead> {
        self.color
            .iter()
            .chain(self.depth.iter())
            .chain(self.stencil.iter())
    }

    pub fn resolve(&self, captures: &Captures) -> Self {
        let resolve = |read: &Option<CaptureRead>| read.as_ref()?.resolve_input(captures);
        Self {
            color: resolve(&self.color),
            depth: resolve(&self.depth),
            stencil: resolve(&self.stencil),
        }
    }

    pub fn is_empty(&self) -> bool {
        self.color.is_none() && self.depth.is_none() && self.stencil.is_none()
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum CaptureRenderables {
    #[default]
    All,
    Opaque,
    Transparent,
    None,
    All3D,
    Transparent3D,
    Item2D,
    Skybox,
}

impl CaptureRenderables {
    pub fn parse(value: &str) -> Self {
        match value {
            "opaque" => Self::Opaque,
            "transparent" => Self::Transparent,
            "none" => Self::None,
            "all-3d" => Self::All3D,
            "transparent-3d" => Self::Transparent3D,
            "item2d" => Self::Item2D,
            "skybox" => Self::Skybox,
            _ => Self::All,
        }
    }

    pub fn includes(self, blended: bool) -> bool {
        match self {
            Self::All | Self::All3D => true,
            Self::Opaque => !blended,
            Self::Transparent | Self::Transparent3D => blended,
            Self::None | Self::Item2D | Self::Skybox => false,
        }
    }

    pub fn includes_3d(self) -> bool {
        !matches!(self, Self::None | Self::Item2D | Self::Skybox)
    }

    pub fn includes_item_2d(self) -> bool {
        matches!(self, Self::All | Self::Transparent | Self::Item2D)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct CapturePipelineState {
    pub depth_compare: Option<CaptureDepthCompare>,
    pub depth_write: Option<bool>,
    pub cull: Option<crate::scene3d::MeshCullMode>,
    pub blend: Option<CaptureBlend>,
    pub blend_constant: Option<crate::Color>,
    pub stencil: Option<CaptureStencilState>,
    pub color_write_mask: u8,
    pub wireframe: bool,
}

impl Default for CapturePipelineState {
    fn default() -> Self {
        Self {
            depth_compare: None,
            depth_write: None,
            cull: None,
            blend: None,
            blend_constant: None,
            stencil: None,
            color_write_mask: 15,
            wireframe: false,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum CaptureDepthCompare {
    Never,
    Less,
    LessEqual,
    Equal,
    NotEqual,
    GreaterEqual,
    Greater,
    Always,
}

impl CaptureDepthCompare {
    fn named(value: &str) -> Option<Self> {
        Some(match value {
            "never" => Self::Never,
            "less" => Self::Less,
            "less-equal" => Self::LessEqual,
            "equal" => Self::Equal,
            "not-equal" => Self::NotEqual,
            "greater-equal" => Self::GreaterEqual,
            "greater" => Self::Greater,
            "always" => Self::Always,
            _ => return None,
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum CaptureStencilOp {
    Keep,
    Zero,
    Replace,
    Invert,
    IncrementClamp,
    DecrementClamp,
    IncrementWrap,
    DecrementWrap,
}

impl CaptureStencilOp {
    fn named(value: &str) -> Self {
        match value {
            "zero" => Self::Zero,
            "replace" => Self::Replace,
            "invert" => Self::Invert,
            "increment-clamp" => Self::IncrementClamp,
            "decrement-clamp" => Self::DecrementClamp,
            "increment-wrap" => Self::IncrementWrap,
            "decrement-wrap" => Self::DecrementWrap,
            _ => Self::Keep,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct CaptureStencilState {
    pub reference: u8,
    pub read_mask: u8,
    pub write_mask: u8,
    pub compare: CaptureDepthCompare,
    pub fail: CaptureStencilOp,
    pub depth_fail: CaptureStencilOp,
    pub pass: CaptureStencilOp,
}

impl CaptureStencilState {
    pub fn new(
        [reference, read_mask, write_mask]: [i64; 3],
        compare: &str,
        [fail, depth_fail, pass]: [&str; 3],
    ) -> Self {
        Self {
            reference: reference.clamp(0, 255) as u8,
            read_mask: read_mask.clamp(0, 255) as u8,
            write_mask: write_mask.clamp(0, 255) as u8,
            compare: CaptureDepthCompare::named(compare).unwrap_or(CaptureDepthCompare::Always),
            fail: CaptureStencilOp::named(fail),
            depth_fail: CaptureStencilOp::named(depth_fail),
            pass: CaptureStencilOp::named(pass),
        }
    }

    fn from_record(record: &crate::RecordValue) -> Option<Self> {
        if record.field("enabled") == Some(&Value::Bool(false)) {
            return None;
        }
        let number = |field, default| match record.field(field) {
            Some(Value::Int(value)) => *value,
            _ => default,
        };
        let text = |field| match record.field(field) {
            Some(Value::String(value)) => value.as_str(),
            _ => "",
        };
        Some(Self::new(
            [
                number("reference", 0),
                number("read-mask", 255),
                number("write-mask", 255),
            ],
            text("compare"),
            [text("fail"), text("depth-fail"), text("pass")],
        ))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum CaptureBlend {
    Replace,
    SourceOver,
    Additive,
    Multiply,
    Screen,
    Custom {
        color: CaptureBlendComponent,
        alpha: CaptureBlendComponent,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum CaptureBlendFactor {
    Zero,
    One,
    Src,
    OneMinusSrc,
    SrcAlpha,
    OneMinusSrcAlpha,
    Dst,
    OneMinusDst,
    DstAlpha,
    OneMinusDstAlpha,
    SrcAlphaSaturated,
    Constant,
    OneMinusConstant,
}

impl CaptureBlendFactor {
    fn named(name: &str, default: Self) -> Self {
        match name {
            "zero" => Self::Zero,
            "one" => Self::One,
            "src" => Self::Src,
            "one-minus-src" => Self::OneMinusSrc,
            "src-alpha" => Self::SrcAlpha,
            "one-minus-src-alpha" => Self::OneMinusSrcAlpha,
            "dst" => Self::Dst,
            "one-minus-dst" => Self::OneMinusDst,
            "dst-alpha" => Self::DstAlpha,
            "one-minus-dst-alpha" => Self::OneMinusDstAlpha,
            "src-alpha-saturated" => Self::SrcAlphaSaturated,
            "constant" => Self::Constant,
            "one-minus-constant" => Self::OneMinusConstant,
            _ => default,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum CaptureBlendOp {
    Add,
    Subtract,
    ReverseSubtract,
    Min,
    Max,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct CaptureBlendComponent {
    pub source: CaptureBlendFactor,
    pub destination: CaptureBlendFactor,
    pub operation: CaptureBlendOp,
}

impl CaptureBlendComponent {
    fn new([source, destination, operation]: [&str; 3]) -> Self {
        use CaptureBlendFactor::{One, OneMinusSrcAlpha};
        let operation = match operation {
            "subtract" => CaptureBlendOp::Subtract,
            "reverse-subtract" => CaptureBlendOp::ReverseSubtract,
            "min" => CaptureBlendOp::Min,
            "max" => CaptureBlendOp::Max,
            _ => CaptureBlendOp::Add,
        };
        // WebGPU min/max compare the unscaled values and require unit factors.
        let (source, destination) =
            if matches!(operation, CaptureBlendOp::Min | CaptureBlendOp::Max) {
                (One, One)
            } else {
                (
                    CaptureBlendFactor::named(source, One),
                    CaptureBlendFactor::named(destination, OneMinusSrcAlpha),
                )
            };
        Self {
            source,
            destination,
            operation,
        }
    }

    fn uses_constant(self) -> bool {
        [self.source, self.destination].into_iter().any(|factor| {
            matches!(
                factor,
                CaptureBlendFactor::Constant | CaptureBlendFactor::OneMinusConstant
            )
        })
    }
}

#[derive(Clone, Copy)]
pub struct CaptureTargetBlend {
    blend: CaptureBlend,
    constant: Option<crate::Color>,
    write_mask: u8,
}

impl CaptureTargetBlend {
    pub fn new(
        blend_enabled: bool,
        write_mask: i64,
        color: [&str; 3],
        alpha: [&str; 3],
        constant: crate::Color,
    ) -> Self {
        let color = CaptureBlendComponent::new(color);
        let alpha = CaptureBlendComponent::new(alpha);
        Self {
            blend: if blend_enabled {
                CaptureBlend::Custom { color, alpha }
            } else {
                CaptureBlend::Replace
            },
            constant: (blend_enabled && (color.uses_constant() || alpha.uses_constant()))
                .then_some(constant),
            write_mask: write_mask.clamp(0, 15) as u8,
        }
    }

    fn from_record(record: &crate::RecordValue) -> Option<Self> {
        if record.field("enabled") == Some(&Value::Bool(false)) {
            return None;
        }
        let text = |field| match record.field(field) {
            Some(Value::String(value)) => value.as_str(),
            _ => "",
        };
        Some(Self::new(
            record.field("blend-enabled") != Some(&Value::Bool(false)),
            match record.field("write-mask") {
                Some(Value::Int(mask)) => *mask,
                _ => 15,
            },
            ["source-color", "destination-color", "color-operation"].map(text),
            ["source-alpha", "destination-alpha", "alpha-operation"].map(text),
            match record.field("constant") {
                Some(Value::Color(color)) => *color,
                _ => crate::Color(0),
            },
        ))
    }
}

/// A named auxiliary color target's fixed blend function and write mask.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct CaptureAttachmentBlend {
    pub attachment: CaptureAttachment,
    pub blend: CaptureBlend,
    pub write_mask: u8,
}

impl CaptureAttachmentBlend {
    pub fn new(attachment: &str, target: CaptureTargetBlend) -> Option<Self> {
        let attachment = CaptureAttachment::from_texture_name(attachment)?;
        if attachment == CaptureAttachment::Color {
            return None;
        }
        Self::for_attachment(attachment, target)
    }

    #[doc(hidden)]
    pub fn for_output(
        outputs: &CaptureColorAttachments,
        attachment: &str,
        target: CaptureTargetBlend,
    ) -> Option<Self> {
        let attachment = CaptureAttachment::from_texture_name(attachment)
            .or_else(|| outputs.attachment(attachment))?;
        Self::for_attachment(attachment, target)
    }

    fn for_attachment(attachment: CaptureAttachment, target: CaptureTargetBlend) -> Option<Self> {
        if matches!(
            attachment,
            CaptureAttachment::Depth | CaptureAttachment::Stencil
        ) {
            return None;
        }
        Some(Self {
            attachment,
            blend: target.blend,
            write_mask: target.write_mask,
        })
    }

    pub fn blending(self) -> bool {
        self.blend != CaptureBlend::Replace && self.write_mask != 0
    }

    pub fn uses_constant(self) -> bool {
        matches!(self.blend, CaptureBlend::Custom { color, alpha } if color.uses_constant() || alpha.uses_constant())
            && self.write_mask != 0
    }
}

/// Route the main color rule to the ordinary color pipeline, preserving the
/// legacy target's shared blend constant and leaving the auxiliary rules intact.
#[doc(hidden)]
pub fn split_capture_color_blend(
    targets: Arc<[CaptureAttachmentBlend]>,
    fallback: Option<CaptureTargetBlend>,
) -> (Option<CaptureTargetBlend>, Arc<[CaptureAttachmentBlend]>) {
    let Some(main) = targets
        .iter()
        .find(|target| target.attachment == CaptureAttachment::Color)
    else {
        return (fallback, targets);
    };
    let color = CaptureTargetBlend {
        blend: main.blend,
        write_mask: main.write_mask,
        constant: fallback.and_then(|target| target.constant),
    };
    let auxiliary = targets
        .iter()
        .copied()
        .filter(|target| target.attachment != CaptureAttachment::Color)
        .collect();
    (Some(color), auxiliary)
}

#[doc(hidden)]
pub fn model_attachment_blends<T: Clone>(
    model: crate::VecModel<T>,
    mut project: impl FnMut(T) -> Option<CaptureAttachmentBlend>,
) -> Arc<[CaptureAttachmentBlend]> {
    let mut attachments = [None; CaptureAttachment::ALL.len()];
    for value in model.into_rows(32).filter_map(|row| project(row?)) {
        attachments[value.attachment.index()] = Some(value);
    }
    attachments.into_iter().flatten().collect()
}

impl CapturePipelineState {
    pub fn new(
        depth_test: Option<bool>,
        depth_write: Option<bool>,
        depth_compare: &str,
        cull: &str,
        blend: &str,
    ) -> Self {
        let depth_compare = if depth_test == Some(false) {
            Some(CaptureDepthCompare::Always)
        } else {
            CaptureDepthCompare::named(depth_compare)
        };
        Self {
            depth_compare,
            depth_write,
            cull: crate::scene3d::MeshCullMode::named(cull),
            blend: match blend {
                "replace" => Some(CaptureBlend::Replace),
                "source-over" => Some(CaptureBlend::SourceOver),
                "additive" => Some(CaptureBlend::Additive),
                "multiply" => Some(CaptureBlend::Multiply),
                "screen" => Some(CaptureBlend::Screen),
                _ => None,
            },
            ..Self::default()
        }
    }

    pub fn with_stencil(mut self, stencil: Option<CaptureStencilState>, color_write: bool) -> Self {
        self.stencil = stencil;
        if !color_write {
            self.color_write_mask = 0;
        }
        self
    }

    pub fn with_target_blend(mut self, target: Option<CaptureTargetBlend>) -> Self {
        if let Some(target) = target {
            self.blend = Some(target.blend);
            self.blend_constant = target.constant;
            self.color_write_mask &= target.write_mask;
        }
        self
    }

    pub fn with_blend_constant(mut self, constant: Option<Color>) -> Self {
        self.blend_constant = constant.or(self.blend_constant);
        self
    }

    pub fn with_polygon_mode(mut self, mode: &str) -> Self {
        self.wireframe = mode == "line";
        self
    }

    fn from_record(
        record: &crate::RecordValue,
        outputs: &CaptureColorAttachments,
    ) -> (Self, CaptureRasterSettings, Arc<[CaptureAttachmentBlend]>) {
        let boolean = |field| match record.field(field) {
            Some(Value::Bool(value)) => Some(*value),
            _ => None,
        };
        let text = |field| match record.field(field) {
            Some(Value::String(value)) => value.as_str(),
            _ => "",
        };
        if boolean("enabled") == Some(false) {
            return Default::default();
        }
        let rect = |name| match record.field(name) {
            Some(Value::Record(rect)) => CaptureRect::from_record(rect),
            _ => None,
        };
        let targets = match record.field("target-blends") {
            Some(Value::RecordList(records)) => {
                model_attachment_blends(records.model().clone(), |row| {
                    let Value::String(attachment) = row.field("attachment")? else {
                        return None;
                    };
                    CaptureAttachmentBlend::for_output(
                        outputs,
                        attachment,
                        CaptureTargetBlend::from_record(&row)?,
                    )
                })
            }
            _ => Arc::default(),
        };
        let (color, attachments) = split_capture_color_blend(
            targets,
            match record.field("target-blend") {
                Some(Value::Record(target)) => CaptureTargetBlend::from_record(target),
                _ => None,
            },
        );
        (
            Self::new(
                boolean("depth-test"),
                boolean("depth-write"),
                text("depth-compare"),
                text("cull-mode"),
                text("blend-mode"),
            )
            .with_stencil(
                match record.field("stencil") {
                    Some(Value::Record(stencil)) => CaptureStencilState::from_record(stencil),
                    _ => None,
                },
                boolean("color-write") != Some(false),
            )
            .with_target_blend(color)
            .with_blend_constant(match record.field("blend-constant") {
                Some(Value::Color(constant)) => Some(*constant),
                _ => None,
            })
            .with_polygon_mode(text("polygon-mode")),
            CaptureRasterSettings {
                viewport: rect("viewport"),
                scissor: rect("scissor"),
            },
            attachments,
        )
    }
}

/// Rectangles in normalized capture coordinates, with a top-left origin.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct CaptureRasterSettings {
    pub viewport: Option<CaptureRect>,
    pub scissor: Option<CaptureRect>,
}

impl CaptureRasterSettings {
    #[doc(hidden)]
    pub fn clip_rect(self) -> CaptureRect {
        self.viewport
            .unwrap_or(CaptureRect::FULL)
            .intersect(self.scissor.unwrap_or(CaptureRect::FULL))
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CaptureRect([f32; 4]);

impl CaptureRect {
    pub const FULL: Self = Self([0.0, 0.0, 1.0, 1.0]);

    pub fn new(x: f64, y: f64, width: f64, height: f64) -> Self {
        if ![x, y, width, height].into_iter().all(f64::is_finite) || width <= 0.0 || height <= 0.0 {
            return Self([0.0; 4]);
        }
        Self([x, y, x + width, y + height].map(|edge| edge.clamp(0.0, 1.0) as f32))
    }

    pub const fn bounds(self) -> [f32; 4] {
        self.0
    }

    pub fn intersect(self, other: Self) -> Self {
        let [left, top, right, bottom] = self.0;
        let [x0, y0, x1, y1] = other.0;
        Self([left.max(x0), top.max(y0), right.min(x1), bottom.min(y1)])
    }

    fn from_record(record: &crate::RecordValue) -> Option<Self> {
        if record.field("enabled") == Some(&Value::Bool(false)) {
            return None;
        }
        let number = |field| match record.field(field) {
            Some(Value::Float(value)) => *value,
            _ => 0.0,
        };
        Some(Self::new(
            number("x"),
            number("y"),
            number("width"),
            number("height"),
        ))
    }
}

/// A viewport-local scissor in logical pixels, measured from the top left.
#[derive(Clone, Copy, PartialEq)]
pub struct SceneScissor([f64; 4]);

impl SceneScissor {
    pub(super) fn from_corners(min: crate::Point2D, max: crate::Point2D) -> Self {
        Self([min.x.0, min.y.0, max.x.0, max.y.0])
    }

    pub(super) fn for_capture(
        node: &Node,
        [x, y, width, height]: [f64; 4],
        rect: CaptureRect,
    ) -> Self {
        let [left, top, right, bottom] = rect.bounds().map(f64::from);
        let mut edges = [
            x + left * width,
            y + top * height,
            x + right * width,
            y + bottom * height,
        ];
        if let Some(Self([x0, y0, x1, y1])) = Self::for_view(node) {
            edges = [
                edges[0].max(x0),
                edges[1].max(y0),
                edges[2].min(x1),
                edges[3].min(y1),
            ];
        }
        Self(edges)
    }
    pub fn for_view(node: &Node) -> Option<Self> {
        let Value::Record(record) = node.properties.get("scissor-rect")? else {
            return None;
        };
        if record.field("enabled") == Some(&Value::Bool(false)) {
            return None;
        }
        let length = |field| match record.field(field) {
            Some(Value::Length(value)) => value.0,
            _ => 0.0,
        };
        let (x, y) = (length("x"), length("y"));
        let edges = [x, y, x + length("width"), y + length("height")];
        Some(Self(if edges.into_iter().all(f64::is_finite) {
            edges
        } else {
            [0.0; 4]
        }))
    }

    pub fn contains(self, [x, y]: [f64; 2]) -> bool {
        let [left, top, right, bottom] = self.0;
        x >= left && x < right && y >= top && y < bottom
    }

    pub(crate) fn intersect_selection(
        self,
        [a, b]: [crate::Point2D; 2],
    ) -> Option<[crate::Point2D; 2]> {
        if ![a.x.0, a.y.0, b.x.0, b.y.0].into_iter().all(f64::is_finite) {
            return None;
        }
        let [left, top, right, bottom] = self.0;
        let low = [a.x.0.min(b.x.0).max(left), a.y.0.min(b.y.0).max(top)];
        let high = [a.x.0.max(b.x.0).min(right), a.y.0.max(b.y.0).min(bottom)];
        if low[0] >= high[0] || low[1] >= high[1] {
            return None;
        }
        Some([low, high].map(|[x, y]| crate::Point2D::new(crate::Length(x), crate::Length(y))))
    }

    /// Normalize against the camera's drawable content, including letterbox offsets.
    pub fn relative_to(self, [x, y, width, height]: [f64; 4]) -> [f64; 4] {
        if ![x, y, width, height].into_iter().all(f64::is_finite) || width <= 0.0 || height <= 0.0 {
            return [0.0; 4];
        }
        let [left, top, right, bottom] = self.0;
        [
            (left - x) / width,
            (top - y) / height,
            (right - x) / width,
            (bottom - y) / height,
        ]
        .map(|edge| edge.clamp(0.0, 1.0))
    }
}

pub type Captures = BTreeMap<String, Capture>;

pub fn model_captures<T: Clone>(
    model: VecModel<T>,
    project: impl Fn(T) -> Option<(String, Capture)>,
) -> Arc<Captures> {
    Arc::new(
        model
            .into_rows(usize::MAX)
            .filter_map(|row| project(row?))
            .collect(),
    )
}

pub fn record_captures(
    model: &RecordList,
    textures: impl Fn(&str) -> Option<TextureAsset3D>,
    shaders: impl Fn(&str) -> Option<Arc<str>>,
    probes: impl Fn(&str) -> Option<Arc<crate::scene3d::EnvironmentProbe>>,
) -> Arc<Captures> {
    model_captures(model.model().clone(), |row| {
        let color_attachments = match row.field("color-attachments") {
            Some(Value::RecordList(outputs)) => {
                model_capture_color_attachments(outputs.model().clone(), |output| {
                    let field = |name| match output.field(name) {
                        Some(Value::String(value)) => value.as_str(),
                        _ => "",
                    };
                    Some(
                        CaptureColorAttachment::new(field("name"), field("format"))?
                            .with_main(output.field("main") == Some(&Value::Bool(true))),
                    )
                })
            }
            _ => CaptureColorAttachments::default(),
        };
        let (pipeline_state, raster, attachment_blends) = match row.field("pipeline-state") {
            Some(Value::Record(state)) => {
                CapturePipelineState::from_record(state, &color_attachments)
            }
            _ => Default::default(),
        };
        let text = |field| match row.field(field) {
            Some(Value::String(value)) => value.as_str(),
            _ => "",
        };
        let (augment_shader, augment_parameters, augment_textures) =
            record_capture_augment(&row, &shaders, &textures);
        CaptureDefinition {
            name: text("name"),
            camera: text("camera"),
            reflection_plane: text("reflection-plane"),
            layers: match row.field("layers") {
                Some(Value::Int(value)) => Some(*value),
                _ => None,
            },
            scale: match row.field("scale") {
                Some(Value::Float(value)) => *value,
                _ => 1.0,
            },
            background: match row.field("background") {
                Some(Value::Color(value)) => *value,
                _ => Color(0),
            },
            color_format: OutputFormat::parse(text("color-format")),
            mipmaps: row.field("mipmaps") == Some(&Value::Bool(true)),
            material_data_formats: MATERIAL_DATA_FORMAT_FIELDS
                .map(|name| OutputFormat::parse(text(name))),
            depth_stencil_attachment: match row.field("depth-stencil-attachment") {
                Some(Value::Record(attachment)) => {
                    let field = |name| match attachment.field(name) {
                        Some(Value::String(value)) => value.as_str(),
                        _ => "",
                    };
                    CaptureDepthStencilAttachment::new(field("depth-name"), field("stencil-name"))
                        .with_format(field("format"))
                }
                _ => CaptureDepthStencilAttachment::default(),
            },
            combine_attachments: row.field("combine-attachments") == Some(&Value::Bool(true)),
            skybox: match row.field("skybox") {
                Some(Value::Bool(value)) => Some(*value),
                _ => None,
            },
            retention: CaptureRetention {
                color: row.field("preserve-color") == Some(&Value::Bool(true)),
                depth_stencil: row.field("preserve-depth-stencil") == Some(&Value::Bool(true)),
                reset_revision: match row.field("attachment-reset-revision") {
                    Some(Value::Int(value)) => *value,
                    _ => 0,
                },
            },
            depth_clear: match row.field("depth-clear") {
                Some(Value::Float(value)) => *value,
                _ => 1.0,
            },
            stencil_clear: match row.field("stencil-clear") {
                Some(Value::Int(value)) => *value,
                _ => 0,
            },
            enabled: row.field("enabled") != Some(&Value::Bool(false)),
            color_source: text("color-source"),
            depth_source: text("depth-source"),
            stencil_source: text("stencil-source"),
            renderables: text("renderables"),
            models: CaptureModels::from_row(&row).unwrap_or_default(),
            subpasses: match row.field("subpasses") {
                Some(Value::RecordList(subpasses)) => {
                    model_capture_subpasses(subpasses.model().clone(), |pass| {
                        if pass.field("enabled") == Some(&Value::Bool(false)) {
                            return None;
                        }
                        let layers = match pass.field("layers") {
                            Some(Value::Int(layers)) => Some(*layers),
                            _ => None,
                        };
                        let renderables = match pass.field("renderables") {
                            Some(Value::String(renderables)) => renderables,
                            _ => "",
                        };
                        let (state, _, target_blends) = match pass.field("pipeline-state") {
                            Some(Value::Record(state)) => {
                                CapturePipelineState::from_record(state, &color_attachments)
                            }
                            _ => Default::default(),
                        };
                        let mode = match pass.field("material-mode") {
                            Some(Value::String(mode)) => mode,
                            _ => "",
                        };
                        let material = pass.field("override-material").and_then(|value| {
                            crate::scene3d::SceneMaterial::from_value(
                                value, &textures, &shaders, &probes,
                            )
                        });
                        let (shader, parameters, inputs) =
                            record_capture_augment(&pass, &shaders, &textures);
                        Some(
                            CaptureSubpass::new(
                                layers,
                                renderables,
                                state,
                                target_blends,
                                CaptureModels::from_row(&pass),
                                material,
                            )
                            .with_material_mode(mode)
                            .with_shader_constants(record_capture_shader_constants(&pass))
                            .with_augment_uniforms(match pass.field("augment-uniforms") {
                                Some(Value::Record(values)) => Some(values.clone()),
                                _ => None,
                            })
                            .with_augment(shader, parameters, inputs),
                        )
                    })
                }
                _ => Arc::default(),
            },
            shader_constants: record_capture_shader_constants(&row),
            color_attachments,
            override_material: row.field("override-material").and_then(|value| {
                crate::scene3d::SceneMaterial::from_value(value, &textures, &shaders, &probes)
            }),
            augment_shader,
            augment_parameters,
            augment_textures,
            effects: match row.field("effects") {
                Some(Value::RecordList(effects)) => Some(record_passes(effects, &textures)),
                _ => None,
            },
            render_extensions: match row.field("render-extensions") {
                Some(Value::StringList(names)) => names.as_slice().into(),
                Some(Value::StringModel(names)) => names.snapshot().into(),
                _ => Arc::default(),
            },
            render_extension_revision: match row.field("render-extension-revision") {
                Some(Value::Int(revision)) => *revision,
                _ => 0,
            },
            pipeline_state,
            attachment_blends,
            raster,
        }
        .prepare_with_depth_stencil_discard(
            row.field("discard-depth-stencil") == Some(&Value::Bool(true)),
        )
        .map(|(name, capture)| {
            let capture = match row.field("multisample-count") {
                Some(Value::Int(count)) => capture.with_multisample_count(*count),
                _ => capture,
            };
            let capture = match row.field("augment-uniforms") {
                Some(Value::Record(values)) => capture.with_augment_uniforms(values),
                _ => capture,
            };
            (name, capture)
        })
    })
}

fn record_capture_augment(
    row: &crate::RecordValue,
    shaders: &impl Fn(&str) -> Option<Arc<str>>,
    textures: &impl Fn(&str) -> Option<TextureAsset3D>,
) -> (Option<Arc<str>>, Vector3D, Vec<BufferInput>) {
    let shader = match row.field("augment-shader") {
        Some(Value::String(name)) => shaders(name),
        _ => None,
    };
    let parameters = match row.field("augment-parameters") {
        Some(Value::Vector3D(parameters)) => *parameters,
        _ => Vector3D::default(),
    };
    let inputs = match row.field("augment-textures") {
        Some(Value::RecordList(inputs)) if shader.is_some() => record_buffer_inputs(
            inputs,
            crate::scene3d::material_shader::MAX_TEXTURES,
            textures,
        ),
        _ => Vec::new(),
    };
    (shader, parameters, inputs)
}

fn shader_parameters(parameters: Vector3D) -> [f32; 3] {
    [parameters.x, parameters.y, parameters.z].map(|value| {
        let value = value as f32;
        if value.is_finite() { value } else { 0.0 }
    })
}

fn effect_scale(scale: f64) -> f64 {
    if scale.is_finite() {
        scale.clamp(0.25, 1.0)
    } else {
        1.0
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum OutputFormat {
    R8,
    R16,
    R16Float,
    R32Float,
    Rg8,
    Rg16Float,
    Rg32Float,
    Rgba8,
    #[default]
    Rgba16Float,
    Rgba32Float,
}

impl OutputFormat {
    pub fn parse(name: &str) -> Self {
        match name {
            "r8" => Self::R8,
            "r16" => Self::R16,
            "r16f" => Self::R16Float,
            "r32f" => Self::R32Float,
            "rg8" => Self::Rg8,
            "rg16f" => Self::Rg16Float,
            "rg32f" => Self::Rg32Float,
            "rgba8" => Self::Rgba8,
            "rgba32f" => Self::Rgba32Float,
            _ => Self::Rgba16Float,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct BufferSampling {
    pub min_filter: TextureFilter,
    pub mag_filter: TextureFilter,
    pub wrap: [TextureWrap; 2],
    pub wrap_w: TextureWrap,
    pub mip_filter: Option<TextureFilter>,
    pub max_anisotropy: u8,
}

impl BufferSampling {
    pub const DEFAULT: Self = Self {
        min_filter: TextureFilter::Linear,
        mag_filter: TextureFilter::Linear,
        wrap: [TextureWrap::Clamp; 2],
        wrap_w: TextureWrap::Clamp,
        mip_filter: None,
        max_anisotropy: 1,
    };

    pub fn new(filter: &str, wrap_u: &str, wrap_v: &str) -> Self {
        let filter = TextureFilter::parse(filter);
        Self {
            min_filter: filter,
            mag_filter: filter,
            wrap: [wrap_u, wrap_v]
                .map(|mode| TextureWrap::parse(mode).unwrap_or(TextureWrap::Clamp)),
            wrap_w: TextureWrap::Clamp,
            mip_filter: None,
            max_anisotropy: 1,
        }
    }
    pub fn with_filters(mut self, minimum: &str, maximum: &str) -> Self {
        if let Some(filter) = sampling_filter(minimum) {
            self.min_filter = filter;
        }
        if let Some(filter) = sampling_filter(maximum) {
            self.mag_filter = filter;
        }
        self
    }

    pub fn with_mip_filter(mut self, value: &str) -> Self {
        self.mip_filter = sampling_filter(value);
        self
    }

    pub fn with_wrap_w(mut self, value: &str) -> Self {
        self.wrap_w = TextureWrap::parse(value).unwrap_or(TextureWrap::Clamp);
        self
    }
    pub fn with_max_anisotropy(mut self, maximum: i64) -> Self {
        self.max_anisotropy = maximum.clamp(1, 16) as u8;
        self
    }

    #[doc(hidden)]
    pub fn anisotropy_bits(self) -> u32 {
        u32::from(self.max_anisotropy.saturating_sub(1).min(15))
    }
}

fn sampling_filter(value: &str) -> Option<TextureFilter> {
    match value {
        "nearest" => Some(TextureFilter::Nearest),
        "linear" => Some(TextureFilter::Linear),
        _ => None,
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Pass {
    pub source: Arc<str>,
    pub strength: f32,
    pub depth: bool,
    pub scale: f64,
    pub parameters: [f32; 3],
    pub uniforms: Option<crate::RecordValue>,
    pub format: OutputFormat,
    output: String,
    input: String,
    buffers: Vec<BufferInput>,
    history: bool,
}

impl Pass {
    pub fn new(
        source: String,
        strength: f64,
        depth: bool,
        scale: f64,
        parameters: Vector3D,
    ) -> Option<Self> {
        let strength = strength.clamp(0.0, 1.0) as f32;
        if !source_is_valid(&source) || strength <= 0.0 || strength.is_nan() {
            return None;
        }
        Some(Self {
            source: source.into(),
            strength,
            depth,
            scale: effect_scale(scale),
            parameters: shader_parameters(parameters),
            uniforms: None,
            format: OutputFormat::default(),
            output: String::new(),
            input: String::new(),
            buffers: Vec::new(),
            history: false,
        })
    }

    pub fn with_buffers(
        mut self,
        output: String,
        input: String,
        mut buffers: Vec<BufferInput>,
    ) -> Self {
        buffers.truncate(MAX_BUFFERS);
        self.output = output;
        self.input = input;
        self.buffers = buffers;
        self
    }

    pub fn with_uniforms(mut self, uniforms: crate::RecordValue) -> Self {
        self.uniforms = Some(uniforms);
        self
    }

    pub fn with_history(mut self, history: bool) -> Self {
        self.history = history;
        self
    }

    pub fn with_output_format(mut self, name: &str) -> Self {
        self.format = OutputFormat::parse(name);
        self
    }

    pub fn output(&self) -> &str {
        &self.output
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct BufferInput {
    source: BufferInputSource,
    pub sampling: BufferSampling,
}

pub enum ExternalTexture<'a> {
    Image(&'a EffectImage),
    Cubemap(&'a Arc<CubeTexture3D>),
    Volume(&'a EffectVolume),
    Item(&'a str),
    Capture(&'a CaptureRequest),
}

impl BufferInput {
    pub fn external_texture(&self) -> Option<ExternalTexture<'_>> {
        match &self.source {
            BufferInputSource::Image(image) => Some(ExternalTexture::Image(image)),
            BufferInputSource::Cubemap(texture) => Some(ExternalTexture::Cubemap(texture)),
            BufferInputSource::Volume(texture) => Some(ExternalTexture::Volume(texture)),
            BufferInputSource::Item(item) => Some(ExternalTexture::Item(item)),
            BufferInputSource::Capture(name) => Some(ExternalTexture::Capture(name)),
            _ => None,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum BufferInputSource {
    Named { name: String, previous_frame: bool },
    Image(EffectImage),
    Cubemap(Arc<CubeTexture3D>),
    Volume(EffectVolume),
    Item(Arc<str>),
    Capture(CaptureRequest),
    Unavailable,
}

#[derive(Clone, Debug)]
pub struct EffectImage {
    pub image: Arc<MeshImage>,
    pub color: TextureColorSpace,
}

impl PartialEq for EffectImage {
    fn eq(&self, other: &Self) -> bool {
        self.color == other.color && Arc::ptr_eq(&self.image, &other.image)
    }
}
impl Eq for EffectImage {}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EffectVolume {
    pub image: Arc<VolumeImage3D>,
    pub color: TextureColorSpace,
}

pub enum ShaderInputData<'a> {
    Plane(&'a TextureData2D),
    Volume(&'a TextureData3D),
}

impl ShaderInputData<'_> {
    fn prepare(self, color: TextureColorSpace) -> Option<BufferInputSource> {
        Some(match self {
            Self::Plane(data) => BufferInputSource::Image(EffectImage {
                image: data.image()?,
                color,
            }),
            Self::Volume(data) => BufferInputSource::Volume(EffectVolume {
                image: data.image()?,
                color,
            }),
        })
    }
}

pub struct BufferInputDefinition<'a> {
    pub name: String,
    pub previous_frame: bool,
    pub texture: &'a str,
    pub data: Option<ShaderInputData<'a>>,
    pub item: &'a str,
    pub capture: &'a str,
    pub attachment: CaptureAttachment,
    pub color_space: &'a str,
    pub enabled: bool,
    pub sampling: BufferSampling,
}

impl BufferInputDefinition<'_> {
    pub fn prepare(self, resolve: impl FnOnce(&str) -> Option<TextureAsset3D>) -> BufferInput {
        let attachment = CaptureOutput::Builtin(self.attachment);
        self.prepare_input(attachment, resolve)
    }

    #[doc(hidden)]
    pub fn prepare_with_capture_output(
        self,
        output: &str,
        resolve: impl FnOnce(&str) -> Option<TextureAsset3D>,
    ) -> BufferInput {
        let attachment = if output.is_empty() || self.capture.is_empty() {
            CaptureOutput::Builtin(self.attachment)
        } else if let Some(attachment) = CaptureAttachment::from_texture_name(output) {
            CaptureOutput::Builtin(attachment)
        } else {
            CaptureOutput::Named(output.into())
        };
        self.prepare_input(attachment, resolve)
    }

    fn prepare_input(
        self,
        attachment: CaptureOutput,
        resolve: impl FnOnce(&str) -> Option<TextureAsset3D>,
    ) -> BufferInput {
        let color = if self.color_space == "linear" {
            TextureColorSpace::Linear
        } else {
            TextureColorSpace::Srgb
        };
        let source = if !self.enabled {
            BufferInputSource::Unavailable
        } else if !self.capture.is_empty() {
            BufferInputSource::Capture(CaptureRequest {
                name: self.capture.into(),
                output: attachment,
            })
        } else if let Some(source) = self.data.and_then(|data| data.prepare(color)) {
            source
        } else if !self.texture.is_empty() {
            match resolve(self.texture) {
                Some(TextureAsset3D::Image(image)) => {
                    BufferInputSource::Image(EffectImage { image, color })
                }
                Some(TextureAsset3D::Cubemap(texture)) => BufferInputSource::Cubemap(texture),
                None => BufferInputSource::Unavailable,
            }
        } else if !self.item.is_empty() {
            BufferInputSource::Item(self.item.into())
        } else {
            BufferInputSource::Named {
                name: self.name,
                previous_frame: self.previous_frame,
            }
        };
        BufferInput {
            source,
            sampling: self.sampling,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Chain {
    passes: Box<[Pass]>,
    routes: Box<[Route]>,
    history_writers: Box<[usize]>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Input {
    Previous,
    Original,
    Named(usize),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum BufferSource {
    Current(usize),
    History(usize),
    Image(EffectImage),
    Cubemap(Arc<CubeTexture3D>),
    Volume(EffectVolume),
    Item(Arc<str>),
    Capture(CaptureRequest),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BufferBinding {
    pub source: Option<BufferSource>,
    pub sampling: BufferSampling,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Route {
    pub input: Input,
    pub buffers: Box<[BufferBinding]>,
    pub last_read: usize,
}

impl Chain {
    fn new(passes: Box<[Pass]>) -> Self {
        let history: BTreeMap<_, _> = passes
            .iter()
            .enumerate()
            .filter_map(|(index, pass)| {
                (pass.history && !pass.output.is_empty()).then_some((pass.output.as_str(), index))
            })
            .collect();
        let mut writers: Vec<_> = history.values().copied().collect();
        writers.sort_unstable();
        if passes
            .iter()
            .all(|pass| pass.input.is_empty() && pass.buffers.is_empty())
        {
            return Self {
                passes,
                routes: Box::default(),
                history_writers: writers.into_boxed_slice(),
            };
        }
        let mut producers = BTreeMap::<&str, usize>::new();
        let mut routes = Vec::<Route>::with_capacity(passes.len());
        for (index, pass) in passes.iter().enumerate() {
            let mut resolve = |name: &str| {
                let producer = *producers.get(name)?;
                routes[producer].last_read = index;
                Some(producer)
            };
            let input = if pass.input.is_empty() {
                Input::Previous
            } else {
                resolve(&pass.input).map_or(Input::Original, Input::Named)
            };
            let buffers = pass
                .buffers
                .iter()
                .map(|buffer| BufferBinding {
                    source: match &buffer.source {
                        BufferInputSource::Named {
                            name,
                            previous_frame: true,
                        } => history
                            .get(name.as_str())
                            .copied()
                            .map(BufferSource::History),
                        BufferInputSource::Named {
                            name,
                            previous_frame: false,
                        } => resolve(name).map(BufferSource::Current),
                        BufferInputSource::Image(image) => Some(BufferSource::Image(image.clone())),
                        BufferInputSource::Cubemap(texture) => {
                            Some(BufferSource::Cubemap(texture.clone()))
                        }
                        BufferInputSource::Volume(texture) => {
                            Some(BufferSource::Volume(texture.clone()))
                        }
                        BufferInputSource::Item(item) => Some(BufferSource::Item(item.clone())),
                        BufferInputSource::Capture(name) => {
                            Some(BufferSource::Capture(name.clone()))
                        }
                        BufferInputSource::Unavailable => None,
                    },
                    sampling: buffer.sampling,
                })
                .collect();
            routes.push(Route {
                input,
                buffers,
                last_read: index,
            });
            if !pass.output.is_empty() {
                producers.insert(&pass.output, index);
            }
        }
        Self {
            passes,
            routes: routes.into_boxed_slice(),
            history_writers: writers.into_boxed_slice(),
        }
    }

    pub fn passes(&self) -> &[Pass] {
        &self.passes
    }

    pub fn route(&self, index: usize) -> Option<&Route> {
        self.routes.get(index)
    }

    pub fn uses_effect_clock(&self) -> bool {
        self.passes()
            .iter()
            .any(|pass| needs_effect_clock(&pass.source))
    }

    pub fn history_writers(&self) -> &[usize] {
        &self.history_writers
    }

    pub fn capture_sources(&self) -> impl Iterator<Item = &CaptureRequest> {
        self.routes
            .iter()
            .flat_map(|route| route.buffers.iter())
            .filter_map(|buffer| match buffer.source.as_ref() {
                Some(BufferSource::Capture(read)) => Some(read),
                _ => None,
            })
    }

    pub fn item_sources(&self) -> impl Iterator<Item = &str> {
        self.routes
            .iter()
            .flat_map(|route| route.buffers.iter())
            .filter_map(|buffer| match buffer.source.as_ref() {
                Some(BufferSource::Item(name)) => Some(name.as_ref()),
                _ => None,
            })
    }
}

pub fn model_passes<T: Clone>(
    model: VecModel<T>,
    project: impl Fn(T) -> Option<Pass>,
) -> Arc<Chain> {
    Arc::new(Chain::new(
        model
            .into_rows(usize::MAX)
            .filter_map(|row| project(row?))
            .collect(),
    ))
}

pub fn model_buffer_inputs<T: Clone>(
    model: VecModel<T>,
    limit: usize,
    input: impl Fn(T) -> BufferInput,
) -> Vec<BufferInput> {
    model
        .into_rows(limit)
        .map(|row| {
            row.map_or_else(
                || BufferInput {
                    source: BufferInputSource::Unavailable,
                    sampling: BufferSampling::DEFAULT,
                },
                &input,
            )
        })
        .collect()
}

/// Static texture descriptors held by a mounted preload request.
#[derive(Debug, PartialEq)]
pub struct PreloadTextures(Vec<BufferInput>);

impl PreloadTextures {
    pub fn new(mut textures: Vec<BufferInput>) -> Arc<Self> {
        textures.retain(|texture| {
            matches!(
                texture.external_texture(),
                Some(
                    ExternalTexture::Image(_)
                        | ExternalTexture::Volume(_)
                        | ExternalTexture::Cubemap(_)
                )
            )
        });
        Arc::new(Self(textures))
    }

    pub fn inputs(&self) -> &[BufferInput] {
        &self.0
    }
}

pub fn record_preload_textures(
    buffers: &RecordList,
    resolve: &impl Fn(&str) -> Option<TextureAsset3D>,
) -> Arc<PreloadTextures> {
    PreloadTextures::new(record_inputs(buffers, usize::MAX, resolve, true))
}

pub fn record_buffer_inputs(
    buffers: &RecordList,
    limit: usize,
    resolve: &impl Fn(&str) -> Option<TextureAsset3D>,
) -> Vec<BufferInput> {
    record_inputs(buffers, limit, resolve, false)
}

fn record_inputs(
    buffers: &RecordList,
    limit: usize,
    resolve: &impl Fn(&str) -> Option<TextureAsset3D>,
    preload: bool,
) -> Vec<BufferInput> {
    model_buffer_inputs(buffers.model().clone(), limit, |item| {
        let text = |field| match item.field(field) {
            Some(Value::String(value)) => value.as_str(),
            _ => "",
        };
        BufferInputDefinition {
            name: text("name").to_owned(),
            previous_frame: item.field("previous-frame") == Some(&Value::Bool(true)),
            texture: text("texture"),
            data: if preload
                && let Some(Value::TextureData3D(volume)) = item.field("volume-data")
                && volume.image().is_some()
            {
                Some(ShaderInputData::Volume(volume))
            } else {
                match item.field("data") {
                    Some(Value::TextureData2D(data)) => Some(ShaderInputData::Plane(data)),
                    Some(Value::TextureData3D(data)) => Some(ShaderInputData::Volume(data)),
                    _ => None,
                }
            },
            item: if preload { "" } else { text("item") },
            capture: if preload { "" } else { text("capture") },
            attachment: CaptureAttachment::parse(text("attachment")),
            color_space: text("color-space"),
            enabled: item.field("enabled") != Some(&Value::Bool(false)),
            sampling: BufferSampling::new(text("filter"), text("wrap-u"), text("wrap-v"))
                .with_filters(text("min-filter"), text("mag-filter"))
                .with_wrap_w(text("wrap-w"))
                .with_mip_filter(if preload && item.field("mip-filter").is_none() {
                    "linear"
                } else {
                    text("mip-filter")
                })
                .with_max_anisotropy(match item.field("max-anisotropy") {
                    Some(Value::Int(maximum)) => *maximum,
                    _ => 1,
                }),
        }
        .prepare_with_capture_output(text("attachment"), resolve)
    })
}

pub fn record_passes(
    model: &RecordList,
    resolve: impl Fn(&str) -> Option<TextureAsset3D>,
) -> Arc<Chain> {
    model_passes(model.model().clone(), |row| {
        let Value::String(source) = row.field("shader")? else {
            return None;
        };
        let number = |name| match row.field(name) {
            Some(Value::Float(value)) => *value,
            _ => 1.0,
        };
        let parameters = match row.field("parameters") {
            Some(Value::Vector3D(parameters)) => *parameters,
            _ => Vector3D::default(),
        };
        let pass = Pass::new(
            source.clone(),
            number("strength"),
            row.field("depth") == Some(&Value::Bool(true)),
            number("scale"),
            parameters,
        )?;
        let text = |field| match row.field(field) {
            Some(Value::String(value)) => value.clone(),
            _ => String::new(),
        };
        let buffers = match row.field("buffers") {
            Some(Value::RecordList(buffers)) => {
                record_buffer_inputs(buffers, MAX_BUFFERS, &resolve)
            }
            _ => Vec::new(),
        };
        let pass = match row.field("uniforms") {
            Some(Value::Record(values)) => pass.with_uniforms(values.clone()),
            _ => pass,
        };
        Some(
            pass.with_buffers(text("output"), text("input"), buffers)
                .with_history(row.field("history") == Some(&Value::Bool(true)))
                .with_output_format(&text("output-format")),
        )
    })
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum DepthInput {
    None,
    Single,
    Multisampled,
    Surface,
}

pub fn shader(
    source: &str,
    depth: DepthInput,
    buffers: usize,
    nearest_buffers: u8,
    kinds: ShaderTextureKinds,
) -> String {
    let mut module = shader_interface(source, depth, buffers, nearest_buffers, kinds);
    module.push_str(if has_effect_vertex(source) {
        PROGRAMMABLE_INTERFACE
    } else {
        FULLSCREEN_INTERFACE
    });
    module
}

/// Compose the functions and resource declarations before selecting entry points.
#[doc(hidden)]
pub fn shader_interface(
    source: &str,
    depth: DepthInput,
    buffers: usize,
    nearest_buffers: u8,
    kinds: ShaderTextureKinds,
) -> String {
    // Keep the application's snippet first so WGSL errors retain file line numbers.
    let surface = depth == DepthInput::Surface;
    let depth = match depth {
        DepthInput::None => "fn scene_depth(uv: vec2<f32>) -> f32 { return 1.0; }",
        DepthInput::Single | DepthInput::Surface => {
            r#"
@group(0) @binding(3) var xr_effect_depth: texture_depth_2d;
fn scene_depth(uv: vec2<f32>) -> f32 {
    return textureLoad(xr_effect_depth, xr_effect_pixel(uv, textureDimensions(xr_effect_depth)), 0);
}
"#
        }
        DepthInput::Multisampled => {
            r#"
@group(0) @binding(3) var xr_effect_depth: texture_depth_multisampled_2d;
fn scene_depth(uv: vec2<f32>) -> f32 {
    let pixel = xr_effect_pixel(uv, textureDimensions(xr_effect_depth));
    var nearest = select(1.0, 0.0, XR_EFFECT_REVERSE_DEPTH);
    for (var i = 0u; i < textureNumSamples(xr_effect_depth); i++) {
        let value = textureLoad(xr_effect_depth, pixel, i32(i));
        nearest = select(min(nearest, value), max(nearest, value), XR_EFFECT_REVERSE_DEPTH);
    }
    return nearest;
}
"#
        }
    };
    let positions = needs_capture_position(source) && nearest_buffers != 0;
    let camera = needs_effect_camera(source);
    let uniforms = effect_uniform_fields(source);
    let source = without_headers(source);
    let mut shader = format!("{source}\n{INTERFACE}\n{depth}\n{CAPTURE_POSITION}\n");
    shader.push_str(&uniform_interface(
        &uniforms,
        EFFECT_UNIFORMS_BINDING,
        "xr_effect_named_uniforms",
        "effect_uniforms",
        "EffectUniforms",
    ));
    let buffers = buffers.min(MAX_BUFFERS);
    if buffers != 0 {
        shader.push_str(crate::scene3d::material_shader::TEXTURE_FOOTPRINT);
    }
    write_buffer_interface(&mut shader, buffers, nearest_buffers, kinds);
    write_capture_positions(
        &mut shader,
        buffers,
        if positions { nearest_buffers } else { 0 },
    );
    if camera {
        let _ = writeln!(
            shader,
            "@group(0) @binding({EFFECT_CAMERA_BINDING}) var<uniform> xr_effect_camera: XrEffectCamera;"
        );
        shader.push_str(EFFECT_CAMERA_INTERFACE);
    } else {
        shader.push_str(EFFECT_CAMERA_FALLBACK);
    }
    shader.push_str(SURFACE_TYPE);
    if surface {
        let _ = writeln!(
            shader,
            "struct XrEffectProjection {{ inverse_clip: mat4x4<f32>, depth_clear: vec4<f32>, }}\n@group(0) @binding({SURFACE_BINDING}) var xr_effect_surface: texture_2d<f32>;\n@group(0) @binding({SURFACE_CAMERA_BINDING}) var<uniform> xr_effect_projection: XrEffectProjection;"
        );
        shader.push_str(SURFACE_INTERFACE);
    } else {
        shader.push_str(SURFACE_FALLBACK);
    }
    shader
}

fn write_buffer_interface(
    shader: &mut String,
    count: usize,
    nearest_buffers: u8,
    kinds: ShaderTextureKinds,
) {
    let cubemaps = kinds.cubemaps;
    if nearest_buffers != 0 {
        shader.push_str(CAPTURE_DEPTH_READ);
    }
    for index in 0..count {
        let (texture, sampler) = buffer_bindings(index);
        let dimension = kinds.wgsl(index);
        let _ = writeln!(
            shader,
            "@group(0) @binding({texture}) var xr_effect_buffer_{index}: texture_{dimension}<f32>;\n@group(0) @binding({sampler}) var xr_effect_buffer_sampler_{index}: sampler;"
        );
    }
    let _ = writeln!(
        shader,
        "fn scene_has_buffer(index: u32) -> bool {{ return index < {count}u && (xr_effect_uniform.buffers & (1u << (index & 31u))) != 0u; }}"
    );
    shader.push_str(
        "fn scene_buffer_color(index: u32, uv: vec2<f32>) -> vec4<f32> {
        return scene_buffer_color_lod(index, uv, 0.0);
    }\n",
    );
    shader.push_str(
        "fn scene_buffer_color_lod(index: u32, uv: vec2<f32>, lod: f32) -> vec4<f32> {\n",
    );
    shader.push_str("  if !scene_has_buffer(index) { return vec4(0.0); }\n  switch index {\n");
    for index in (0..count).filter(|index| kinds.nonplanar() & (1 << index) == 0) {
        let texture = format!("xr_effect_buffer_{index}");
        if nearest_buffers & (1 << index) != 0 {
            let _ = writeln!(shader, "    case {index}u: {{
                let sample = textureLoad({texture}, xr_effect_pixel(uv, textureDimensions({texture})), 0);
                return vec4(xr_capture_depth_value(sample.x), sample.yzw);
            }}");
        } else {
            let _ = writeln!(shader, "    case {index}u: {{
                let finite_lod = select(0.0, lod, abs(lod) <= 1e20);
                return xr_effect_decode_buffer(index, textureSampleLevel({texture}, xr_effect_buffer_sampler_{index}, uv, max(finite_lod, 0.0)));
            }}");
        }
    }
    shader.push_str("    default: { return vec4(0.0); }\n  }\n}\n");
    shader.push_str(
        "fn scene_buffer_color_grad(index: u32, uv: vec2<f32>, dx: vec2<f32>, dy: vec2<f32>) -> vec4<f32> {
            if !scene_has_buffer(index) { return vec4(0.0); }
            if !all(abs(vec4(dx, dy)) <= vec4(1e20)) { return scene_buffer_color(index, uv); }
            let slope_x = clamp(dx, vec2(-1e12), vec2(1e12));
            let slope_y = clamp(dy, vec2(-1e12), vec2(1e12));
            switch index {\n",
    );
    for index in (0..count).filter(|index| kinds.nonplanar() & (1 << index) == 0) {
        if nearest_buffers & (1 << index) != 0 {
            let _ = writeln!(
                shader,
                "case {index}u: {{ return scene_buffer_color({index}u, uv); }}"
            );
        } else {
            let _ = writeln!(shader, "case {index}u: {{
                let maximum = 1u + ((xr_effect_uniform.anisotropy >> (4u * {index}u)) & 15u);
                return xr_effect_decode_buffer({index}u, xr_sample_texture_footprint(
                    xr_effect_buffer_{index}, xr_effect_buffer_sampler_{index}, uv, slope_x, slope_y, maximum));
            }}");
        }
    }
    shader.push_str("default: { return vec4(0.0); }\n}\n}\n");
    shader.push_str("fn scene_buffer_size(index: u32) -> vec2<f32> {\n");
    shader.push_str("  if !scene_has_buffer(index) { return vec2(0.0); }\n  switch index {\n");
    for index in 0..count {
        let _ = writeln!(
            shader,
            "    case {index}u: {{ return vec2<f32>(textureDimensions(xr_effect_buffer_{index}).xy); }}"
        );
    }
    shader.push_str("    default: { return vec2(0.0); }\n  }\n}\n");

    if cubemaps != 0 {
        shader.push_str(crate::scene3d::material_shader::CUBEMAP_SAMPLING);
    }
    let _ = writeln!(
        shader,
        "fn scene_has_cubemap(index: u32) -> bool {{
            return scene_has_buffer(index) && ({cubemaps}u & (1u << (index & 31u))) != 0u;
        }}"
    );
    shader.push_str(
        "fn scene_buffer_cubemap(index: u32, direction: vec3<f32>) -> vec4<f32> {
            return scene_buffer_cubemap_lod(index, direction, 0.0);
        }
        fn scene_buffer_cubemap_lod(index: u32, direction: vec3<f32>, lod: f32) -> vec4<f32> {
            if !scene_has_cubemap(index) { return vec4(0.0); }
            switch index {\n",
    );
    for index in (0..count).filter(|index| cubemaps & (1 << index) != 0) {
        let _ = writeln!(
            shader,
            "case {index}u: {{ return xr_sample_cubemap(
                xr_effect_buffer_{index}, xr_effect_buffer_sampler_{index}, direction, lod); }}"
        );
    }
    shader.push_str("default: { return vec4(0.0); }\n}\n}\n");
    write_volume_interface(shader, kinds.volumes, false);
}

fn write_capture_positions(shader: &mut String, count: usize, mask: u8) {
    if mask == 0 {
        shader.push_str(
            r#"
fn scene_buffer_world_position(index: u32, uv: vec2<f32>) -> XrCapturePosition {
    return xr_invalid_capture_position();
}
"#,
        );
        return;
    }
    let _ = writeln!(
        shader,
        "@group(0) @binding({CAPTURE_CAMERA_BINDING}) var<uniform> xr_buffer_inverse_clip: array<mat4x4<f32>, {count}>;"
    );
    shader.push_str(
        r#"
fn scene_buffer_world_position(index: u32, uv: vec2<f32>) -> XrCapturePosition {
    if !scene_has_buffer(index) || !all(abs(uv) <= vec2(1e20)) {
        return xr_invalid_capture_position();
    }
    switch index {
"#,
    );
    for index in (0..count).filter(|&i| mask & (1 << i) != 0) {
        let texture = format!("xr_effect_buffer_{index}");
        let _ = writeln!(shader, "case {index}u: {{
            let size = textureDimensions({texture});
            let pixel = xr_effect_pixel(uv, size);
            return xr_capture_unproject(pixel, size, textureLoad({texture}, pixel, 0).x, xr_buffer_inverse_clip[{index}]);
        }}");
    }
    shader.push_str("    default: { return xr_invalid_capture_position(); }\n    }\n}\n");
}

pub const fn buffer_bindings(index: usize) -> (u32, u32) {
    let texture = FIRST_BUFFER_BINDING + 2 * index as u32;
    (texture, texture + 1)
}

const SURFACE_TYPE: &str = r#"
struct XrEffectSurface {
    position: vec3<f32>,
    normal: vec3<f32>,
    roughness: f32,
    depth: f32,
    valid: bool,
}
"#;

const SURFACE_FALLBACK: &str = r#"
fn scene_surface(uv: vec2<f32>) -> XrEffectSurface {
    return XrEffectSurface(vec3(0.0), vec3(0.0), 1.0, 1.0, false);
}
"#;

const SURFACE_INTERFACE: &str = r#"
fn scene_surface(uv: vec2<f32>) -> XrEffectSurface {
    let dimensions = textureDimensions(xr_effect_surface);
    let pixel = xr_effect_pixel(uv, dimensions);
    let depth = textureLoad(xr_effect_depth, pixel, 0);
    if depth == xr_effect_projection.depth_clear.x {
        return XrEffectSurface(vec3(0.0), vec3(0.0), 1.0, depth, false);
    }
    let point = xr_capture_unproject(pixel, dimensions, depth, xr_effect_projection.inverse_clip);
    if !point.valid {
        return XrEffectSurface(vec3(0.0), vec3(0.0), 1.0, depth, false);
    }
    let encoded = textureLoad(xr_effect_surface, pixel, 0);
    return XrEffectSurface(point.position, normalize(encoded.xyz), encoded.w, depth, true);
}
"#;

const EFFECT_CAMERA_INTERFACE: &str = r#"
struct XrEffectCamera {
    view: mat4x4<f32>,
    projection: mat4x4<f32>,
    inverse_projection: mat4x4<f32>,
    available: vec4<f32>,
}

fn scene_has_camera() -> bool { return xr_effect_camera.available.x > 0.0; }
fn scene_view_matrix() -> mat4x4<f32> { return xr_effect_camera.view; }
fn scene_projection_matrix() -> mat4x4<f32> { return xr_effect_camera.projection; }
fn scene_inverse_projection_matrix() -> mat4x4<f32> { return xr_effect_camera.inverse_projection; }
"#;

const EFFECT_CAMERA_FALLBACK: &str = r#"
fn xr_effect_identity_matrix() -> mat4x4<f32> {
    return mat4x4<f32>(vec4(1.0, 0.0, 0.0, 0.0), vec4(0.0, 1.0, 0.0, 0.0),
        vec4(0.0, 0.0, 1.0, 0.0), vec4(0.0, 0.0, 0.0, 1.0));
}

fn scene_has_camera() -> bool { return false; }
fn scene_view_matrix() -> mat4x4<f32> { return xr_effect_identity_matrix(); }
fn scene_projection_matrix() -> mat4x4<f32> { return xr_effect_identity_matrix(); }
fn scene_inverse_projection_matrix() -> mat4x4<f32> { return xr_effect_identity_matrix(); }
"#;

const INTERFACE: &str = r#"
override XR_EFFECT_DATA: bool = false;
override XR_EFFECT_REVERSE_DEPTH: bool = false;

struct XrEffectUniform {
    size: vec2<f32>,
    strength: f32,
    buffers: u32,
    parameters: vec3<f32>,
    elapsed: f32,
    encoding: u32,
    anisotropy: u32,
    frame: u32,
    delta: f32,
}

@group(0) @binding(0) var xr_effect_color: texture_2d<f32>;
@group(0) @binding(1) var xr_effect_sampler: sampler;
@group(0) @binding(2) var<uniform> xr_effect_uniform: XrEffectUniform;
@group(0) @binding(4) var xr_effect_original: texture_2d<f32>;

fn scene_size() -> vec2<f32> {
    return xr_effect_uniform.size;
}

fn scene_uv_dx() -> vec2<f32> {
    return vec2(1.0 / max(scene_size().x, 1.0), 0.0);
}

fn scene_uv_dy() -> vec2<f32> {
    return vec2(0.0, 1.0 / max(scene_size().y, 1.0));
}

fn scene_input_size() -> vec2<f32> {
    return vec2<f32>(textureDimensions(xr_effect_color));
}

fn scene_effect_parameters() -> vec3<f32> {
    return xr_effect_uniform.parameters;
}

fn scene_effect_frame() -> u32 {
    return xr_effect_uniform.frame;
}

fn scene_effect_time() -> f32 {
    return xr_effect_uniform.elapsed;
}

fn scene_effect_delta_time() -> f32 {
    return xr_effect_uniform.delta;
}

fn xr_effect_straight_color(rgba: vec4<f32>) -> vec4<f32> {
    return vec4(rgba.rgb / max(rgba.a, 0.000001), rgba.a);
}

fn xr_effect_decode_buffer(index: u32, rgba: vec4<f32>) -> vec4<f32> {
    let encoding = (xr_effect_uniform.encoding >> (2u * index)) & 3u;
    if encoding == 1u { return rgba; }
    let straight = xr_effect_straight_color(rgba);
    if encoding != 2u { return straight; }
    let encoded = clamp(straight.rgb, vec3(0.0), vec3(1.0));
    let linear = select(encoded / 12.92, pow((encoded + 0.055) / 1.055, vec3(2.4)),
                        encoded > vec3(0.04045));
    return vec4(linear, straight.a);
}

fn scene_color(uv: vec2<f32>) -> vec4<f32> {
    return xr_effect_straight_color(textureSampleLevel(xr_effect_color, xr_effect_sampler, uv, 0.0));
}

fn scene_original_color(uv: vec2<f32>) -> vec4<f32> {
    return xr_effect_straight_color(textureSampleLevel(xr_effect_original, xr_effect_sampler, uv, 0.0));
}

fn xr_effect_pixel(uv: vec2<f32>, dimensions: vec2<u32>) -> vec2<i32> {
    let last = vec2<i32>(dimensions) - vec2(1);
    return clamp(vec2<i32>(uv * vec2<f32>(dimensions)), vec2(0), last);
}

fn xr_effect_output(position: vec4<f32>, filtered: vec4<f32>) -> vec4<f32> {
    let uv = position.xy / scene_size();
    let alpha = clamp(filtered.a, 0.0, 1.0);
    let output = select(
        vec4(max(filtered.rgb, vec3(0.0)) * alpha, alpha), filtered, XR_EFFECT_DATA
    );
    if xr_effect_uniform.strength >= 1.0 {
        return output;
    }
    var input: vec4<f32>;
    if all(scene_input_size() == scene_size()) {
        input = textureLoad(xr_effect_color, vec2<i32>(position.xy), 0);
    } else {
        input = textureSampleLevel(xr_effect_color, xr_effect_sampler, uv, 0.0);
    }
    return mix(input, output, xr_effect_uniform.strength);
}
"#;

const FULLSCREEN_INTERFACE: &str = r#"
@vertex fn xr_effect_vertex(@builtin(vertex_index) index: u32) -> @builtin(position) vec4<f32> {
    let vertex = array(vec2(-1.0, -1.0), vec2(3.0, -1.0), vec2(-1.0, 3.0))[index];
    return vec4(vertex, 0.0, 1.0);
}

@fragment fn xr_effect_fragment(@builtin(position) position: vec4<f32>) -> @location(0) vec4<f32> {
    return xr_effect_output(position, scene_effect(position.xy / scene_size()));
}
"#;

const PROGRAMMABLE_INTERFACE: &str = r#"
@vertex fn xr_effect_vertex(@builtin(vertex_index) index: u32) -> XrEffectVertex {
    let uv = vec2(f32(index & 1u), f32(index >> 1u));
    let position = vec4(uv * vec2(2.0, -2.0) + vec2(-1.0, 1.0), 0.0, 1.0);
    return scene_effect_vertex(position, uv);
}

@fragment fn xr_effect_fragment(vertex: XrEffectVertex) -> @location(0) vec4<f32> {
    return xr_effect_output(vertex.position, scene_effect(vertex));
}
"#;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn named_effect_routes_track_the_previous_version_and_last_read() {
        let pass = |output: &str, input: &str, buffers: &[&str]| {
            Pass::new("effect".into(), 1.0, false, 1.0, Vector3D::default())
                .expect("enabled pass")
                .with_buffers(
                    output.into(),
                    input.into(),
                    buffers
                        .iter()
                        .map(|name| BufferInput {
                            source: BufferInputSource::Named {
                                name: (*name).into(),
                                previous_frame: false,
                            },
                            sampling: BufferSampling::DEFAULT,
                        })
                        .collect(),
                )
        };
        let chain = Chain::new(Box::new([
            pass("soft", "", &[]),
            pass("soft", "soft", &[]),
            pass("unused", "later", &["soft", "missing", "soft"]),
            pass("later", "", &[]),
        ]));
        assert_eq!(chain.routes[0].last_read, 1);
        assert_eq!(chain.routes[1].input, Input::Named(0));
        assert_eq!(chain.routes[1].last_read, 2);
        assert_eq!(chain.routes[2].input, Input::Original);
        assert_eq!(
            chain.routes[2]
                .buffers
                .iter()
                .map(|binding| binding.source.clone())
                .collect::<Vec<_>>(),
            [
                Some(BufferSource::Current(1)),
                None,
                Some(BufferSource::Current(1))
            ]
        );
        assert_eq!(chain.routes[2].last_read, 2);
        assert_eq!(chain.routes[3].input, Input::Previous);
    }
}
