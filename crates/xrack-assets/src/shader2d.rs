//! The shader interface shared by source validation and the 2D renderer.

use std::fmt::Write;
use xrack_runtime::shader_uniforms::{ShaderUniformField, uniform_interface};

pub const MAX_SOURCE_BYTES: usize = 64 * 1024;
const UNIFORM_SLOT_LIMIT: usize = 1024;

const FRAME_INTERFACE: &str = r#"
struct XrShaderVertex {
    @builtin(position) position: vec4<f32>,
    @location(0) uv: vec2<f32>,
}

@group(0) @binding(0) var<uniform> xrack_frame: vec4<f32>;
@group(0) @binding(2) var xrack_source_sampler: sampler;

fn source_size() -> vec2<u32> {
    return texture_size(0u);
}

fn sample_source(uv: vec2<f32>) -> vec4<f32> {
    return sample_texture(0u, uv);
}

@vertex fn xrack_vertex(@builtin(vertex_index) index: u32) -> XrShaderVertex {
    let corner = array<vec2<f32>, 3>(vec2(0.0, 0.0), vec2(2.0, 0.0), vec2(0.0, 2.0))[index];
    return XrShaderVertex(vec4(corner * vec2(2.0, -2.0) + vec2(-1.0, 1.0), 0.0, 1.0), corner);
}

@fragment fn xrack_fragment(input: XrShaderVertex) -> @location(0) vec4<f32> {
    let color = shade(input.uv, xrack_frame);
    return vec4(color.rgb * color.a, color.a);
}
"#;

pub fn texture_binding(index: usize) -> u32 {
    if index == 0 { 1 } else { index as u32 + 2 }
}

pub fn uniform_binding(textures: usize) -> u32 {
    textures as u32 + 2
}

fn texture_interface(textures: usize) -> String {
    let mut prelude = String::new();
    let mut sizes = String::new();
    let mut samples = String::new();
    for index in 0..textures {
        let name = if index == 0 {
            "xrack_source".to_string()
        } else {
            format!("xrack_source_{index}")
        };
        let binding = texture_binding(index);
        let _ = writeln!(
            prelude,
            "@group(0) @binding({binding}) var {name}: texture_2d<f32>;"
        );
        let _ = writeln!(
            sizes,
            "case {index}u: {{ return textureDimensions({name}); }}"
        );
        let _ = writeln!(
            samples,
            "case {index}u: {{ color = textureSampleLevel({name}, xrack_source_sampler, uv, 0.0); }}"
        );
    }
    let _ = write!(
        prelude,
        "fn texture_size(index: u32) -> vec2<u32> {{\n\
           switch index {{ {sizes} default: {{ return vec2(1u); }} }}\n\
         }}\n\
         fn sample_texture(index: u32, uv: vec2<f32>) -> vec4<f32> {{\n\
           var color = vec4(0.0);\n\
           switch index {{ {samples} default: {{}} }}\n\
           if color.a == 0.0 {{ return vec4(0.0); }}\n\
           return vec4(color.rgb / color.a, color.a);\n\
         }}\n"
    );
    prelude
}

pub struct ShaderSource {
    pub wgsl: String,
    pub uniforms: Vec<ShaderUniformField>,
}

/// Discover optional vertex processing from a parsed module. An author
/// supplies functions only. Resources and pipeline entry points belong to the painter.
pub fn mesh_hooks(source: &str) -> Result<String, String> {
    if source.len() > MAX_SOURCE_BYTES {
        return Err("mesh material exceeds 64 KiB".into());
    }
    let module = naga::front::wgsl::parse_str(source).map_err(|e| e.emit_to_string(source))?;
    if !module.entry_points.is_empty()
        || !module.global_variables.is_empty()
        || module.overrides.iter().any(|(_, v)| v.init.is_none())
    {
        return Err(
            "mesh materials cannot declare entry points, global variables or unbound overrides"
                .into(),
        );
    }
    let defines = |name: &str| {
        module
            .functions
            .iter()
            .any(|(_, f)| f.name.as_deref() == Some(name))
    };
    if !defines("mesh_fragment") {
        return Err("expected mesh_fragment(uv, base, data)".into());
    }
    let mut code = source.to_owned();
    if !defines("mesh_vertex") {
        code.push_str("\nfn mesh_vertex(p:vec2f, uv:vec2f)->vec2f{return p;}\n");
    }
    Ok(code)
}

/// Check the complete painter shader so material type errors are reported
/// at registration and cannot surface later in the render worker.
pub fn validate_mesh_module(source: &str) -> Result<(), String> {
    let module = naga::front::wgsl::parse_str(source).map_err(|e| e.emit_to_string(source))?;
    naga::valid::Validator::new(
        naga::valid::ValidationFlags::all(),
        naga::valid::Capabilities::empty(),
    )
    .validate(&module)
    .map_err(|e| e.emit_to_string(source))?;
    Ok(())
}

/// Assemble and validate the WGSL module before passing it to a GPU device.
/// The renderer can specialize the layout to its number of input slots.
pub fn validated_source(source: &str, textures: usize) -> Result<ShaderSource, String> {
    assemble(source, textures, false)
}
/// Built-in layered lighting appends a non-filterable float data texture.
/// User effects keep the regular resource interface and validation rules.
pub fn validated_layer_source(source: &str, textures: usize) -> Result<ShaderSource, String> {
    if textures >= xrack_runtime::SHADER_EFFECT_TEXTURE_LIMIT {
        return Err("No texture slot left for the light table".into());
    }
    assemble(source, textures, true)
}
fn assemble(source: &str, textures: usize, layer: bool) -> Result<ShaderSource, String> {
    if source.len() > MAX_SOURCE_BYTES {
        return Err("2D shader effect exceeds 64 KiB".into());
    }
    if !(1..=xrack_runtime::SHADER_EFFECT_TEXTURE_LIMIT).contains(&textures) {
        return Err("invalid 2D shader texture slot count".into());
    }
    let mut input = texture_interface(textures);
    if layer {
        let binding = uniform_binding(textures) + 1;
        let _ = writeln!(
            input,
            "@group(0) @binding({binding}) var xrack_light_table: texture_2d<f32>;"
        );
    }
    let inspection = format!("{FRAME_INTERFACE}\n{input}\n{source}");
    let module = naga::front::wgsl::parse_str(&inspection).or_else(|error| {
        let stub = format!(
            "{inspection}\nfn effect_uniforms() -> EffectUniforms {{ return EffectUniforms(); }}"
        );
        naga::front::wgsl::parse_str(&stub).map_err(|_| error.emit_to_string(&inspection))
    })?;
    if module.entry_points.len() != 2
        || module
            .global_variables
            .iter()
            .filter(|(_, global)| global.binding.is_some())
            .count()
            != textures + 2 + usize::from(layer)
    {
        return Err(
            "2D shader effect must use the supplied entry points and resource bindings".into(),
        );
    }
    if module
        .overrides
        .iter()
        .any(|(_, value)| value.init.is_none())
    {
        return Err("2D shader overrides require defaults".into());
    }
    let uniforms =
        super::shader_uniforms::uniform_fields(&module, "EffectUniforms", UNIFORM_SLOT_LIMIT)?;
    let (wgsl, module) = if uniforms.is_empty() {
        (inspection, module)
    } else {
        let interface = uniform_interface(
            &uniforms,
            uniform_binding(textures),
            "xrack_effect_uniforms",
            "effect_uniforms",
            "EffectUniforms",
        );
        let wgsl = format!("{inspection}\n{interface}");
        let module =
            naga::front::wgsl::parse_str(&wgsl).map_err(|error| error.emit_to_string(&wgsl))?;
        (wgsl, module)
    };
    naga::valid::Validator::new(
        naga::valid::ValidationFlags::all(),
        naga::valid::Capabilities::empty(),
    )
    .validate(&module)
    .map_err(|error| error.emit_to_string(&wgsl))?;
    Ok(ShaderSource { wgsl, uniforms })
}
