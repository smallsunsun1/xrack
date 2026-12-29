//! Interface shared by the material shader validator and 3D render passes.

use std::sync::Arc;

use crate::shader_uniforms::{ShaderUniformField, read_uniform_schema, write_uniform_schema};

pub fn resource_key(path: &str) -> String {
    format!("material-shader:{path}")
}

const CAPTURE_AUGMENT_HEADER: &str = "// XRack capture augment: ";
pub const CAPTURE_AUGMENT_PREFIX: &str = "xrack_augment_";
pub const CAPTURE_AUGMENT_ENTRY: &str = "xrack_augment_scene_capture_augment";
pub const CAPTURE_OUTPUT_HOOK: &str = "scene_capture_output_";
pub const CAPTURE_AUGMENT_UNIFORM_TYPE: &str = "CaptureAugmentUniforms";
pub const CAPTURE_AUGMENT_UNIFORM_ACCESSOR: &str = "capture_augment_uniforms";
pub const CAPTURE_AUGMENT_UNIFORM_SLOT_LIMIT: usize = 256;
#[doc(hidden)]
pub const CAPTURE_AUGMENT_UNIFORM_HEADER: &str = "// XRack capture augment uniforms: ";
#[doc(hidden)]
pub const SHADER_OVERRIDE_HEADER: &str = "// XRack shader override: ";

pub struct ShaderOverride<'a> {
    pub name: &'a str,
    pub key: &'a str,
    kind: &'a str,
}

impl ShaderOverride<'_> {
    pub fn convert(&self, value: f64) -> Option<f64> {
        match self.kind {
            "bool" if value == 0.0 || value == 1.0 => Some(value),
            "i32"
                if value.fract() == 0.0
                    && (f64::from(i32::MIN)..=f64::from(i32::MAX)).contains(&value) =>
            {
                Some(value)
            }
            "u32" if value.fract() == 0.0 && (0.0..=f64::from(u32::MAX)).contains(&value) => {
                Some(value)
            }
            "f32" if (value as f32).is_finite() => Some(f64::from(value as f32)),
            "f16" if value.abs() <= 65504.0 => Some(value),
            _ => None,
        }
    }
}

pub fn shader_overrides(source: &str) -> impl Iterator<Item = ShaderOverride<'_>> {
    source
        .lines()
        .skip(1)
        .map_while(|line| line.strip_prefix(SHADER_OVERRIDE_HEADER))
        .filter_map(|line| {
            let mut fields = line.split_ascii_whitespace();
            Some(ShaderOverride {
                name: fields.next()?,
                key: fields.next()?,
                kind: fields.next()?,
            })
        })
}

pub fn is_capture_output_identifier(name: &str) -> bool {
    let mut bytes = name.bytes();
    bytes
        .next()
        .is_some_and(|first| first.is_ascii_alphabetic() || first == b'_')
        && bytes.all(|byte| byte.is_ascii_alphanumeric() || byte == b'_')
}

pub const VALIDATION_AUGMENT_INPUTS: &str = r#"
fn capture_augment_parameters() -> vec3<f32> { return vec3(0.0); }
"#;

pub const EMPTY_AUGMENT_TEXTURES: &str = r#"
fn capture_augment_has_texture(index: u32) -> bool { return false; }
fn capture_augment_texture_size(index: u32) -> vec2<u32> { return vec2(0u); }
fn capture_augment_texture(index: u32, uv: vec2<f32>) -> vec4<f32> { return vec4(0.0); }
fn capture_augment_texture_lod(index: u32, uv: vec2<f32>, lod: f32) -> vec4<f32> { return vec4(0.0); }
fn capture_augment_texture_grad(index: u32, uv: vec2<f32>, dx: vec2<f32>, dy: vec2<f32>) -> vec4<f32> { return vec4(0.0); }
fn capture_augment_texture_project(index: u32, world: vec3<f32>) -> XrCaptureUv {
    return xr_invalid_capture_uv();
}
fn capture_augment_texture_world_position(index: u32, uv: vec2<f32>) -> XrCapturePosition {
    return xr_invalid_capture_position();
}
"#;

pub fn prepare_capture_augment(directives: &str, body: &str) -> String {
    prepare_capture_augment_with_outputs(directives, body, &[])
}

pub fn prepare_capture_augment_with_outputs(
    directives: &str,
    body: &str,
    outputs: &[&str],
) -> String {
    let names = if outputs.is_empty() {
        String::new()
    } else {
        format!("|{}", outputs.join(","))
    };
    format!(
        "{CAPTURE_AUGMENT_HEADER}{}{names}\n{directives}{body}\nconst XRACK_AUGMENT_UV_GRADIENTS: bool = {};\n",
        directives.len(),
        uses_uv_gradients(body)
    )
}

pub fn capture_augment_parts(source: &str) -> Option<(&str, &str)> {
    let (length, wgsl) = source
        .strip_prefix(CAPTURE_AUGMENT_HEADER)?
        .split_once('\n')?;
    let length = length.split('|').next()?;
    wgsl.split_at_checked(length.parse().ok()?)
}

#[doc(hidden)]
pub fn write_capture_augment_uniforms(result: &mut String, fields: &[ShaderUniformField]) {
    if !fields.is_empty() {
        result.push_str(CAPTURE_AUGMENT_UNIFORM_HEADER);
        write_uniform_schema(result, fields);
    }
}

pub fn capture_augment_uniform_fields(source: &str) -> Vec<ShaderUniformField> {
    capture_augment_parts(source)
        .and_then(|(prefix, _)| {
            prefix
                .lines()
                .find_map(|line| line.strip_prefix(CAPTURE_AUGMENT_UNIFORM_HEADER))
        })
        .map_or_else(Vec::new, |schema| {
            read_uniform_schema(schema, CAPTURE_AUGMENT_UNIFORM_SLOT_LIMIT)
        })
}

pub fn capture_augment_has_output(source: &str, output: &str) -> bool {
    source
        .strip_prefix(CAPTURE_AUGMENT_HEADER)
        .and_then(|source| source.split_once('\n'))
        .and_then(|(header, _)| header.split_once('|'))
        .is_some_and(|(_, names)| names.split(',').any(|name| name == output))
}

/// Link named WGSL hooks to the physical color slots of this capture.
pub fn link_capture_outputs<'a>(
    source: &Arc<str>,
    attachments: impl IntoIterator<Item = Option<&'a str>>,
) -> Arc<str> {
    use std::fmt::Write;
    let Some((header, wgsl)) = source
        .strip_prefix(CAPTURE_AUGMENT_HEADER)
        .and_then(|source| source.split_once('\n'))
    else {
        return source.clone();
    };
    let Some((length, names)) = header.split_once('|') else {
        return source.clone();
    };
    let mut linked = format!(
        "{CAPTURE_AUGMENT_HEADER}{length}\n{wgsl}\nfn {CAPTURE_AUGMENT_ENTRY}(input: XrMaterialInput, surface: XrMaterialSurface, index: u32) -> vec4<f32> {{\n switch index {{\n"
    );
    for (index, attachment) in attachments.into_iter().enumerate() {
        if let Some(name) = attachment.filter(|name| {
            is_capture_output_identifier(name) && names.split(',').any(|hook| hook == *name)
        }) {
            let _ = writeln!(
                linked,
                "case {index}u: {{ return {CAPTURE_AUGMENT_PREFIX}{CAPTURE_OUTPUT_HOOK}{name}(input, surface); }}"
            );
        }
    }
    linked.push_str("default: { return vec4(0.0); }\n }\n}\n");
    linked.into()
}

fn uses_uv_gradients(source: &str) -> bool {
    ["uv0_dx", "uv0_dy", "uv1_dx", "uv1_dy"]
        .into_iter()
        .any(|field| source.contains(field))
}

pub const INTERFACE: &str = r#"
struct XrVertexInput {
    position: vec3<f32>,
    parameters: vec3<f32>,
    instance_data: vec4<f32>,
    instance_index: u32,
    instance_color: vec4<f32>,
    instance_transform: mat4x4<f32>,
}

struct XrMaterialInput {
    uv0: vec2<f32>,
    uv1: vec2<f32>,
    uv0_dx: vec2<f32>,
    uv0_dy: vec2<f32>,
    uv1_dx: vec2<f32>,
    uv1_dy: vec2<f32>,
    world_position: vec3<f32>,
    view_direction: vec3<f32>,
    vertex_color: vec4<f32>,
    parameters: vec3<f32>,
    front_facing: bool,
    instance_data: vec4<f32>,
    instance_index: u32,
    instance_color: vec4<f32>,
}

// Per-invocation graph output, separate from the five-argument public
// surface constructor. A shader without a packed map leaves visibility at 1.
var<private> xr_graph_occlusion: f32 = 1.0;
fn xr_set_graph_occlusion(visibility: f32) {
    xr_graph_occlusion = clamp(visibility, 0.0, 1.0);
}

// Optional dielectric responses, kept outside the surface constructor.
// A shader can select one response per invocation, including by mask.
var<private> xr_tissue_profile: vec2f;
var<private> xr_fiber_profile: vec4f;
fn material_subsurface(amount: f32, radius_mm: f32) {
    xr_fiber_profile = vec4f(0.);
    xr_tissue_profile = vec2f(0.);
    if amount>0. && amount<=1e20 && radius_mm>0. && radius_mm<=1e20 {
        xr_tissue_profile = vec2f(min(amount,1.),clamp(radius_mm,.25,8.));
    }
}
fn material_hair(tangent: vec3f, strength: f32) {
    xr_tissue_profile = vec2f(0.);
    xr_fiber_profile = vec4f(0.);
    if strength>0. && strength<=1e20 && all(abs(tangent)<vec3f(1e10)) {
        xr_fiber_profile = vec4f(tangent,min(strength,1.));
    }
}

struct XrMaterialSurface {
    base_color: vec3<f32>,
    emissive: vec3<f32>,
    normal: vec3<f32>,
    roughness: f32,
    metallic: f32,
}

const XR_DIRECTIONAL_LIGHT: u32 = 0u;
const XR_POINT_LIGHT: u32 = 1u;
const XR_SPOT_LIGHT: u32 = 2u;

struct XrLightingInput {
    material: XrMaterialInput,
    surface: XrMaterialSurface,
    fresnel_f0: vec3<f32>,
}

struct XrLightInput {
    shading: XrLightingInput,
    kind: u32,
    light_index: u32,
    direction: vec3<f32>,
    color: vec3<f32>,
    attenuation: f32,
    shadow: f32,
    fresnel: vec3<f32>,
}

struct XrLightResponse {
    diffuse: vec3<f32>,
    specular: vec3<f32>,
}

struct XrAmbientInput {
    shading: XrLightingInput,
    irradiance: vec3<f32>,
    occlusion: f32,
}
"#;

pub use xrack_core::sampling::{CUBEMAP_SAMPLING, TEXTURE_FOOTPRINT};

pub const MAX_TEXTURES: usize = 4;

pub const VALIDATION_TEXTURES: &str = r#"
fn material_has_volume(index: u32) -> bool { return false; }
fn material_volume(index: u32, uvw: vec3<f32>) -> vec4<f32> { return vec4(0.0); }
fn material_volume_lod(index: u32, uvw: vec3<f32>, lod: f32) -> vec4<f32> { return vec4(0.0); }
fn material_volume_size(index: u32) -> vec3<u32> { return vec3(0u); }
fn material_has_cubemap(index: u32) -> bool { return false; }
fn material_cubemap(index: u32, direction: vec3<f32>) -> vec4<f32> { return vec4(0.0); }
fn material_cubemap_lod(index: u32, direction: vec3<f32>, lod: f32) -> vec4<f32> { return vec4(0.0); }
fn material_has_texture(index: u32) -> bool { return false; }
fn material_texture_size(index: u32) -> vec2<u32> { return vec2(0u); }
fn material_texture(index: u32, uv: vec2<f32>) -> vec4<f32> { return vec4(0.0); }
fn material_texture_lod(index: u32, uv: vec2<f32>, lod: f32) -> vec4<f32> { return vec4(0.0); }
fn material_texture_grad(index: u32, uv: vec2<f32>, dx: vec2<f32>, dy: vec2<f32>) -> vec4<f32> { return vec4(0.0); }
fn material_texture_project(index: u32, world: vec3<f32>) -> XrCaptureUv {
    return xr_invalid_capture_uv();
}
fn material_texture_world_position(index: u32, uv: vec2<f32>) -> XrCapturePosition {
    return xr_invalid_capture_position();
}
"#;

#[derive(Clone, Copy, Default)]
pub struct MaterialHooks {
    pub vertex: bool,
    pub surface: bool,
    pub light: bool,
    pub ambient: bool,
    pub capture_position: bool,
    pub data: bool,
    pub indexed_data: bool,
}

impl MaterialHooks {
    const HEADER: &str = "// XRack material hooks: ";

    fn mask(source: &str) -> u16 {
        source
            .strip_prefix(Self::HEADER)
            .and_then(|rest| rest.split_once('\n'))
            .and_then(|(mask, _)| u16::from_str_radix(mask, 16).ok())
            .unwrap_or(0)
    }

    /// Conservative shader capabilities, independent of the current pose.
    pub fn optical_profiles(source: &str) -> (bool, bool) {
        let mask = Self::mask(source);
        (mask & 128 != 0, mask & 256 != 0)
    }

    pub fn from_source(source: &str) -> Self {
        let mask = Self::mask(source);
        Self {
            vertex: mask & 1 != 0,
            surface: mask & 2 != 0,
            light: mask & 4 != 0,
            ambient: mask & 8 != 0,
            capture_position: mask & 16 != 0,
            data: mask & 32 != 0,
            indexed_data: mask & 64 != 0,
        }
    }

    pub fn fragment(self) -> bool {
        self.uses_fragment(true)
    }

    pub fn uses_fragment(self, data: bool) -> bool {
        self.surface || self.light || self.ambient || (data && self.has_data())
    }

    pub fn has_data(self) -> bool {
        self.data || self.indexed_data
    }

    pub fn prepare(self, source: &str) -> String {
        let mask = u8::from(self.vertex)
            | (u8::from(self.surface) << 1)
            | (u8::from(self.light) << 2)
            | (u8::from(self.ambient) << 3)
            | (u8::from(self.capture_position) << 4)
            | (u8::from(self.data) << 5)
            | (u8::from(self.indexed_data) << 6);
        // Inspect source only at preparation time. Masks can change
        // dynamically without reclassifying a scene or rebuilding a BLAS.
        let mask = u16::from(mask)
            | (u16::from(self.surface && source.contains("material_subsurface")) << 7)
            | (u16::from(self.surface && source.contains("material_hair")) << 8);
        let mut prepared = format!(
            "{}{mask:x}\n{source}\nconst XRACK_VERTEX_PROGRAM: bool = {};\nconst XRACK_DIRECT_LIGHT_PROGRAM: bool = {};\nconst XRACK_AMBIENT_PROGRAM: bool = {};\nconst XRACK_MATERIAL_UV_GRADIENTS: bool = {};\n",
            Self::HEADER,
            self.vertex,
            self.light,
            self.ambient,
            uses_uv_gradients(source)
        );
        for (present, identity) in [
            (self.vertex, IDENTITY_VERTEX),
            (self.surface, IDENTITY_SURFACE),
            (self.light, IDENTITY_LIGHT),
            (self.ambient, IDENTITY_AMBIENT),
            (self.data, IDENTITY_DATA),
            (self.indexed_data, DEFAULT_INDEXED_DATA),
        ] {
            if !present {
                prepared.push_str(identity);
            }
        }
        prepared
    }
}

const IDENTITY_SURFACE: &str = r#"
fn scene_material(input: XrMaterialInput, surface: XrMaterialSurface) -> XrMaterialSurface {
    return surface;
}
"#;

const IDENTITY_LIGHT: &str = r#"
fn scene_light(input: XrLightInput, response: XrLightResponse) -> XrLightResponse {
    return response;
}
"#;

const IDENTITY_AMBIENT: &str = r#"
fn scene_ambient(input: XrAmbientInput, diffuse: vec3<f32>) -> vec3<f32> {
    return diffuse;
}
"#;

const IDENTITY_VERTEX: &str = r#"
fn scene_vertex(input: XrVertexInput) -> vec3<f32> {
    return vec3(0.0);
}
"#;

const IDENTITY_DATA: &str = r#"
fn scene_material_data(input: XrMaterialInput, surface: XrMaterialSurface) -> vec4<f32> {
    return vec4(0.0);
}
"#;

const DEFAULT_INDEXED_DATA: &str = r#"
fn scene_material_data_at(input: XrMaterialInput, surface: XrMaterialSurface, index: u32) -> vec4<f32> {
    if index == 0u {
        return scene_material_data(input, surface);
    }
    return vec4(0.0);
}
"#;

pub const VERTEX_APPLICATION: &str = r#"
fn xr_displaced_vertex(position: vec3<f32>, parameters: vec4<f32>, data: vec4<f32>,
                       index: u32, tint: vec4<f32>, rows: mat3x4<f32>) -> vec3<f32> {
    if !XRACK_VERTEX_PROGRAM || parameters.w <= 0.0 {
        return position;
    }
    let transform = transpose(mat4x4(rows[0], rows[1], rows[2], vec4(0.0, 0.0, 0.0, 1.0)));
    let offset: vec3<f32> = scene_vertex(XrVertexInput(position, parameters.xyz, data, index, tint, transform));
    let bound = vec3(parameters.w);
    // Non-finite displacements must not enter clip position.
    let finite_offset = select(vec3(0.0), offset, abs(offset) <= vec3(3.402823e38));
    return position + clamp(finite_offset, -bound, bound);
}
"#;

pub const VALIDATION_VERTEX_ENTRY: &str = r#"
@vertex fn xr_vertex_check(@builtin(vertex_index) index: u32) -> @builtin(position) vec4<f32> {
    let position = vec3(f32(index), 0.0, 0.0);
    let rows = mat3x4<f32>(vec4(1.0, 0.0, 0.0, 0.0), vec4(0.0, 1.0, 0.0, 0.0), vec4(0.0, 0.0, 1.0, 0.0));
    return vec4(xr_displaced_vertex(position, vec4(1.0), vec4(0.0), index, vec4(1.0), rows), 1.0);
}
"#;

pub const VALIDATION_ENTRY: &str = r#"
@fragment fn xr_material_check(@builtin(position) at: vec4<f32>) -> @location(0) vec4<f32> {
    let input = XrMaterialInput(at.xy, at.xy, vec2(0.0), vec2(0.0), vec2(0.0), vec2(0.0), at.xyz, vec3(0.0, 0.0, 1.0),
        vec4(1.0), vec3(0.0), true, vec4(0.0), 0u, vec4(1.0));
    let surface = XrMaterialSurface(vec3(1.0), vec3(0.0), vec3(0.0, 0.0, 1.0), 0.5, 0.0);
    let result: XrMaterialSurface = scene_material(input, surface);
    let data: vec4<f32> = scene_material_data(input, result)
        + scene_material_data_at(input, result, 1u);
    let shading = XrLightingInput(input, result, vec3(0.04));
    let light = XrLightInput(shading, XR_DIRECTIONAL_LIGHT, 0u, vec3(0.0, 0.0, 1.0),
        vec3(1.0), 1.0, 1.0, vec3(0.04));
    let response: XrLightResponse = scene_light(light, XrLightResponse(vec3(1.0), vec3(0.0)));
    let ambient: vec3<f32> = scene_ambient(XrAmbientInput(shading, vec3(0.5), 1.0), vec3(0.25));
    return vec4(result.base_color + result.emissive + result.normal + response.diffuse
        + response.specular + ambient, result.roughness + result.metallic) + data;
}
"#;
