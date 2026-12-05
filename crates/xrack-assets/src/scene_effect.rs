//! WGSL scene-effect validation shared by compilation and editor diagnostics.

use std::{borrow::Cow, collections::HashSet, fs::File, io::Read, path::Path, sync::Arc};
use xrack_runtime::scene_effect::{
    CAPTURE_POSITION_HEADER, DepthInput, EFFECT_CAMERA_FUNCTIONS, EFFECT_CAMERA_HEADER,
    EFFECT_CLOCK_FUNCTIONS, EFFECT_CLOCK_HEADER, EFFECT_UNIFORM_SLOT_LIMIT, EFFECT_VERTEX_HEADER,
    MAX_SOURCE_BYTES, SURFACE_HEADER, shader, shader_interface, write_effect_uniforms_header,
};

use xrack_runtime::shader_uniforms::ShaderUniformField;

pub fn prepare_scene_effect(source: &str) -> Result<(Arc<str>, Vec<ShaderUniformField>), String> {
    if source.len() > MAX_SOURCE_BYTES {
        return Err("shader effect exceeds 64 KiB".into());
    }
    let has_custom_interface =
        source.contains("scene_effect_vertex") || source.contains("EffectUniforms");
    let (vertex, fields) = if has_custom_interface {
        let interface = shader_interface(source, DepthInput::None, 0, 0, Default::default());
        let module = naga::front::wgsl::parse_str(&interface).or_else(|error| {
            let stub = format!(
                "{interface}\nfn effect_uniforms() -> EffectUniforms {{ return EffectUniforms(); }}"
            );
            naga::front::wgsl::parse_str(&stub).map_err(|_| error.emit_to_string(&interface))
        })?;
        let vertex = module
            .functions
            .iter()
            .any(|(_, function)| function.name.as_deref() == Some("scene_effect_vertex"));
        let fields = crate::shader_uniforms::uniform_fields(
            &module,
            "EffectUniforms",
            EFFECT_UNIFORM_SLOT_LIMIT,
        )?;
        (vertex, fields)
    } else {
        (false, Vec::new())
    };
    let prepared = if vertex || !fields.is_empty() {
        let mut result = String::new();
        if vertex {
            result.push_str(EFFECT_VERTEX_HEADER);
        }
        write_effect_uniforms_header(&mut result, &fields);
        result.push_str(source);
        Cow::Owned(result)
    } else {
        Cow::Borrowed(source)
    };
    let wgsl = shader(&prepared, DepthInput::None, 0, 0, Default::default());
    let module =
        naga::front::wgsl::parse_str(&wgsl).map_err(|error| error.emit_to_string(&wgsl))?;
    if module.entry_points.len() != 2
        || module
            .global_variables
            .iter()
            .filter(|(_, global)| global.binding.is_some())
            .count()
            != 4 + usize::from(!fields.is_empty())
    {
        return Err("scene effect must use the supplied entry points and resource bindings".into());
    }
    validate(&module, &wgsl)?;
    let needs = |functions: &[&str]| {
        module
            .entry_points
            .iter()
            .any(|entry| reaches_function(&module, &entry.function.body, functions))
    };
    let headers = [
        (needs(&["scene_surface"]), SURFACE_HEADER),
        (
            needs(&["scene_buffer_world_position"]),
            CAPTURE_POSITION_HEADER,
        ),
        (needs(EFFECT_CAMERA_FUNCTIONS), EFFECT_CAMERA_HEADER),
        (needs(EFFECT_CLOCK_FUNCTIONS), EFFECT_CLOCK_HEADER),
    ];
    if headers.iter().all(|(enabled, _)| !enabled) {
        return Ok((Arc::from(prepared.as_ref()), fields));
    }
    let mut result = String::new();
    for (enabled, header) in headers {
        if enabled {
            result.push_str(header);
        }
    }
    result.push_str(&prepared);
    Ok((result.into(), fields))
}

pub fn load_source(path: &Path, kind: &str) -> Result<String, String> {
    if path.extension().and_then(|ext| ext.to_str()) != Some("wgsl") {
        return Err(format!("{kind} requires a .wgsl file"));
    }
    if !std::fs::metadata(path)
        .map_err(|error| error.to_string())?
        .is_file()
    {
        return Err(format!("{kind} must be a regular file"));
    }
    let mut bytes = Vec::new();
    File::open(path)
        .map_err(|error| error.to_string())?
        .take(MAX_SOURCE_BYTES as u64 + 1)
        .read_to_end(&mut bytes)
        .map_err(|error| error.to_string())?;
    if bytes.len() > MAX_SOURCE_BYTES {
        return Err(format!("{kind} shader exceeds 64 KiB"));
    }
    String::from_utf8(bytes).map_err(|error| error.to_string())
}

pub fn validate(module: &naga::Module, wgsl: &str) -> Result<(), String> {
    naga::valid::Validator::new(
        naga::valid::ValidationFlags::all(),
        naga::valid::Capabilities::empty(),
    )
    .validate(module)
    .map(|_| ())
    .map_err(|error| error.emit_to_string(wgsl))
}

pub fn reaches_function(module: &naga::Module, body: &naga::Block, names: &[&str]) -> bool {
    visit(module, body, names, &mut HashSet::new())
}

fn visit(
    module: &naga::Module,
    body: &naga::Block,
    names: &[&str],
    visited: &mut HashSet<naga::Handle<naga::Function>>,
) -> bool {
    body.iter().any(|statement| match statement {
        naga::Statement::Call { function, .. } => {
            if !visited.insert(*function) {
                return false;
            }
            let function = &module.functions[*function];
            function
                .name
                .as_deref()
                .is_some_and(|name| names.contains(&name))
                || visit(module, &function.body, names, visited)
        }
        naga::Statement::Block(block) => visit(module, block, names, visited),
        naga::Statement::If { accept, reject, .. } => {
            visit(module, accept, names, visited) || visit(module, reject, names, visited)
        }
        naga::Statement::Switch { cases, .. } => cases
            .iter()
            .any(|case| visit(module, &case.body, names, visited)),
        naga::Statement::Loop {
            body, continuing, ..
        } => visit(module, body, names, visited) || visit(module, continuing, names, visited),
        _ => false,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use xrack_runtime::scene_effect::{has_effect_vertex, needs_effect_camera};

    #[test]
    fn a_vertex_function_enables_camera_inputs_only_if_reachable() {
        let source = r#"
struct XrEffectVertex {
    @builtin(position) position: vec4<f32>,
    @location(0) camera_x: f32,
}

fn scene_effect_vertex(position: vec4<f32>, uv: vec2<f32>) -> XrEffectVertex {
    return XrEffectVertex(position, scene_view_matrix()[3].x + uv.x);
}

fn scene_effect(vertex: XrEffectVertex) -> vec4<f32> {
    return vec4(vertex.camera_x);
}
"#;
        let (prepared, _) = prepare_scene_effect(source).expect("valid programmable effect");
        assert!(has_effect_vertex(&prepared));
        assert!(needs_effect_camera(&prepared));

        let invalid = source.replace("@builtin(position) ", "");
        assert!(prepare_scene_effect(&invalid).is_err());
    }

    #[test]
    fn mentioning_the_vertex_function_keeps_the_fullscreen_interface() {
        let source = r#"
// This effect has no scene_effect_vertex function.
fn scene_effect(uv: vec2<f32>) -> vec4<f32> {
    return vec4(uv, 0.0, 1.0);
}
"#;
        let (prepared, _) = prepare_scene_effect(source).expect("valid fullscreen effect");
        assert!(!has_effect_vertex(&prepared));
        assert_eq!(&*prepared, source);
    }
}
