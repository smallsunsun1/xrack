//! WGSL interface shared by asset validation and scene rendering.
use crate::shader_uniforms::{
    ShaderUniformField, read_uniform_schema, uniform_interface, write_uniform_schema,
};
use std::fmt::Write;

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
        shader.push_str(crate::sampling::TEXTURE_FOOTPRINT);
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
        shader.push_str(crate::sampling::CUBEMAP_SAMPLING);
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
    // Filtering a pixel center at odd resolutions can mix in a neighbor.
    // Repeated half-float stores then drift from the fused point effects.
    let dimensions = textureDimensions(xr_effect_color);
    let pixel = xr_effect_pixel(uv, dimensions);
    if all(uv == (vec2<f32>(pixel) + 0.5) / vec2<f32>(dimensions)) {
        return xr_effect_straight_color(textureLoad(xr_effect_color, pixel, 0));
    }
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
