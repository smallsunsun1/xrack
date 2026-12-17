use std::{collections::BTreeSet, ops::Range, path::Path, sync::Arc};
use xrack_runtime::material_shader::{
    CAPTURE_AUGMENT_ENTRY, CAPTURE_AUGMENT_PREFIX, CAPTURE_AUGMENT_UNIFORM_ACCESSOR,
    CAPTURE_AUGMENT_UNIFORM_HEADER, CAPTURE_AUGMENT_UNIFORM_SLOT_LIMIT,
    CAPTURE_AUGMENT_UNIFORM_TYPE, CAPTURE_OUTPUT_HOOK, EMPTY_AUGMENT_TEXTURES, INTERFACE,
    MaterialHooks, SHADER_OVERRIDE_HEADER, VALIDATION_AUGMENT_INPUTS, VALIDATION_ENTRY,
    VALIDATION_TEXTURES, VALIDATION_VERTEX_ENTRY, VERTEX_APPLICATION, is_capture_output_identifier,
    prepare_capture_augment_with_outputs, write_capture_augment_uniforms,
};
use xrack_runtime::scene_effect::CAPTURE_POSITION;
use xrack_runtime::shader_uniforms::ShaderUniformField;

pub(super) fn load(path: &Path) -> Result<Arc<str>, String> {
    let source = crate::scene_effect::load_source(path, "material")?;
    prepare_material_shader(&source)
}

/// Validate an in-memory material against the same XRack shader interface,
/// texture stubs and Naga validation rules as imported material files.
pub fn prepare_material_shader(source: &str) -> Result<Arc<str>, String> {
    if source
        .lines()
        .any(|line| line.starts_with(CAPTURE_AUGMENT_UNIFORM_HEADER))
    {
        return Err("the XRack capture uniform metadata comment is reserved".into());
    }
    let library = format!(
        "{source}\n{INTERFACE}\n{CAPTURE_POSITION}\n{VALIDATION_TEXTURES}\n{VALIDATION_AUGMENT_INPUTS}\n{EMPTY_AUGMENT_TEXTURES}"
    );
    let module = parse(&library).or_else(|error| {
        if !source.contains(CAPTURE_AUGMENT_UNIFORM_TYPE) {
            return Err(error);
        }
        let stub = augment_uniform_validation_stub("");
        parse(&format!("{library}\n{stub}")).map_err(|_| error)
    })?;
    let uniforms = xrack_assets::shader_uniforms::uniform_fields(
        &module,
        CAPTURE_AUGMENT_UNIFORM_TYPE,
        CAPTURE_AUGMENT_UNIFORM_SLOT_LIMIT,
    )?;
    if !module.entry_points.is_empty()
        || module
            .global_variables
            .iter()
            .any(|(_, global)| global.binding.is_some())
    {
        return Err("material shader must use the supplied material functions and inputs".into());
    }
    if module
        .functions
        .iter()
        .any(|(_, function)| discards(&function.body))
    {
        return Err("material shader cannot discard fragments because coverage is shared with depth, shadows and picking".into());
    }
    let find = |name| {
        module
            .functions
            .iter()
            .find(|(_, function)| function.name.as_deref() == Some(name))
            .map(|(handle, _)| handle)
    };
    let indexed_augment = find("scene_capture_augment").is_some();
    let outputs: Vec<_> = module
        .functions
        .iter()
        .filter_map(|(_, function)| function.name.as_deref()?.strip_prefix(CAPTURE_OUTPUT_HOOK))
        .collect();
    if outputs
        .iter()
        .any(|name| !is_capture_output_identifier(name))
    {
        return Err(
            "capture output hooks require a non-empty ASCII identifier after scene_capture_output_"
                .into(),
        );
    }
    if indexed_augment && !outputs.is_empty() {
        return Err(
            "use either scene_capture_augment or scene_capture_output_ hooks in a capture shader"
                .into(),
        );
    }
    let augment = indexed_augment || !outputs.is_empty();
    let tokens = if augment || source.contains(CAPTURE_AUGMENT_PREFIX) {
        wgsl_tokens(source)
    } else {
        Vec::new()
    };
    if tokens
        .iter()
        .any(|range| source[range.clone()].starts_with(CAPTURE_AUGMENT_PREFIX))
    {
        return Err("the xrack_augment_ prefix is reserved for linked capture shaders".into());
    }
    if augment {
        if [
            "scene_vertex",
            "scene_material",
            "scene_light",
            "scene_ambient",
            "scene_material_data",
            "scene_material_data_at",
        ]
        .into_iter()
        .any(|name| find(name).is_some())
        {
            return Err("a capture augment shader must define scene_capture_augment separately from model material hooks".into());
        }
        return load_augment(
            source,
            &tokens,
            &outputs,
            &override_metadata(&module, true),
            &uniforms,
        );
    }
    if !uniforms.is_empty() {
        return Err("CaptureAugmentUniforms requires a capture augment shader".into());
    }
    let vertex = find("scene_vertex");
    let hooks = MaterialHooks {
        vertex: vertex.is_some(),
        surface: find("scene_material").is_some(),
        light: find("scene_light").is_some(),
        ambient: find("scene_ambient").is_some(),
        data: find("scene_material_data").is_some(),
        indexed_data: find("scene_material_data_at").is_some(),
        capture_position: [
            "scene_material",
            "scene_light",
            "scene_ambient",
            "scene_material_data",
            "scene_material_data_at",
        ]
        .into_iter()
        .filter_map(find)
        .any(|entry| {
            crate::scene_effect::reaches_function(
                &module,
                &module.functions[entry].body,
                &[
                    "material_texture_world_position",
                    "material_texture_project",
                ],
            )
        }),
    };
    if !hooks.fragment() && !hooks.vertex {
        return Err("material shader must define scene_material, scene_vertex, scene_light, scene_ambient, scene_material_data or scene_material_data_at".into());
    }
    let mut prepared = hooks.prepare(source);
    let metadata = override_metadata(&module, false);
    if let Some(end) = prepared.find('\n') {
        prepared.insert_str(end + 1, metadata_prefix(source, &metadata));
    }
    let wgsl = format!(
        "{prepared}\n{INTERFACE}\n{CAPTURE_POSITION}\n{VALIDATION_TEXTURES}\n{VERTEX_APPLICATION}\n{VALIDATION_ENTRY}\n{VALIDATION_VERTEX_ENTRY}"
    );
    let validated = parse(&wgsl)
        .map_err(|error| format!("invalid material hook interface (scene_material, scene_vertex, scene_light, scene_ambient, scene_material_data, scene_material_data_at)\n{error}"))?;
    crate::scene_effect::validate(&validated, &wgsl)?;
    if let Some(vertex) = vertex
        && crate::scene_effect::reaches_function(
            &module,
            &module.functions[vertex].body,
            &[
                "material_texture",
                "material_texture_lod",
                "material_texture_grad",
                "material_has_texture",
                "material_texture_size",
                "material_texture_world_position",
                "material_texture_project",
                "material_has_cubemap",
                "material_has_volume",
                "material_volume",
                "material_volume_size",
                "material_cubemap",
                "material_cubemap_lod",
            ],
        )
    {
        return Err("scene_vertex cannot sample fragment material textures".into());
    }
    Ok(prepared.into())
}

fn override_metadata(module: &naga::Module, augment: bool) -> String {
    use std::fmt::Write;
    let mut metadata = String::new();
    for (_, definition) in module.overrides.iter() {
        let Some(name) = definition.name.as_deref() else {
            continue;
        };
        let naga::TypeInner::Scalar(scalar) = module.types[definition.ty].inner else {
            continue;
        };
        let kind = match (scalar.kind, scalar.width) {
            (naga::ScalarKind::Bool, _) => "bool",
            (naga::ScalarKind::Sint, 4) => "i32",
            (naga::ScalarKind::Uint, 4) => "u32",
            (naga::ScalarKind::Float, 4) => "f32",
            (naga::ScalarKind::Float, 2) => "f16",
            _ => continue,
        };
        if augment {
            let _ = writeln!(
                metadata,
                "{SHADER_OVERRIDE_HEADER}{name} {CAPTURE_AUGMENT_PREFIX}{name} {kind}"
            );
        } else if let Some(id) = definition.id {
            let _ = writeln!(metadata, "{SHADER_OVERRIDE_HEADER}{name} {id} {kind}");
        } else {
            let _ = writeln!(metadata, "{SHADER_OVERRIDE_HEADER}{name} {name} {kind}");
        }
    }
    // A blank line separates generated metadata from user-authored comments.
    if !metadata.is_empty() {
        metadata.push('\n');
    }
    metadata
}

fn metadata_prefix<'a>(source: &str, metadata: &'a str) -> &'a str {
    if metadata.is_empty() && source.starts_with(SHADER_OVERRIDE_HEADER) {
        "\n"
    } else {
        metadata
    }
}

fn load_augment(
    source: &str,
    ranges: &[Range<usize>],
    outputs: &[&str],
    metadata: &str,
    uniforms: &[ShaderUniformField],
) -> Result<Arc<str>, String> {
    let tokens: Vec<_> = ranges.iter().map(|range| &source[range.clone()]).collect();
    let mut names = BTreeSet::new();
    let mut depth = 0usize;
    let mut directives = 0;
    let mut at_directive = false;
    let mut leading = true;
    for (i, &token) in tokens.iter().enumerate() {
        if depth == 0 {
            if leading {
                if at_directive && token == ";" {
                    directives = ranges[i].end;
                    at_directive = false;
                } else if !at_directive {
                    at_directive = matches!(token, "enable" | "requires" | "diagnostic");
                    leading = at_directive;
                }
            }
            if matches!(
                token,
                "fn" | "struct" | "alias" | "const" | "override" | "var"
            ) {
                let mut name = i + 1;
                if tokens.get(name) == Some(&"<") {
                    name += tokens[name..]
                        .iter()
                        .position(|&token| token == ">")
                        .unwrap_or(0)
                        + 1;
                }
                if let Some(&name) = tokens.get(name) {
                    names.insert(name);
                }
            }
        }
        match token {
            "{" => depth += 1,
            "}" => depth = depth.saturating_sub(1),
            _ => {}
        }
    }

    let mut body = String::with_capacity(source.len());
    if names.contains(CAPTURE_AUGMENT_UNIFORM_ACCESSOR) {
        return Err("capture_augment_uniforms is supplied by XRack".into());
    }
    let mut last = directives;
    let mut depth = 0usize;
    let mut in_struct = false;
    for (i, range) in ranges.iter().enumerate() {
        if range.start < last {
            continue;
        }
        let token = tokens[i];
        // The linked material and augment share one WGSL module. Its IDs
        // belong to the material; augment overrides use their scoped names.
        if depth == 0
            && tokens.get(i..i + 3) == Some(&["@", "id", "("])
            && let Some(close) = attribute_end(&tokens, i + 2)
        {
            body.push_str(&source[last..range.start]);
            last = ranges[close].end;
            continue;
        }
        if depth == 0 && token == "struct" {
            in_struct = true;
        }
        let member = i.checked_sub(1).and_then(|previous| tokens.get(previous)) == Some(&".")
            || in_struct && tokens.get(i + 1) == Some(&":");
        if !member && names.contains(token) {
            body.push_str(&source[last..range.start]);
            body.push_str(CAPTURE_AUGMENT_PREFIX);
            body.push_str(token);
            last = range.end;
        }
        match token {
            "{" => depth += 1,
            "}" => {
                depth = depth.saturating_sub(1);
                in_struct &= depth != 0;
            }
            _ => {}
        }
    }
    body.push_str(&source[last..]);

    let directives = &source[..directives];
    let calls = if outputs.is_empty() {
        format!("return {CAPTURE_AUGMENT_ENTRY}(input, surface, 0u);")
    } else {
        let checks: String = outputs
            .iter()
            .enumerate()
            .map(|(index, name)| {
                format!("let value_{index}: vec4<f32> = {CAPTURE_AUGMENT_PREFIX}{CAPTURE_OUTPUT_HOOK}{name}(input, surface);\n")
            })
            .collect();
        format!("{checks}return vec4(0.0);")
    };
    let uniform_stub = if uniforms.is_empty() {
        String::new()
    } else {
        augment_uniform_validation_stub(CAPTURE_AUGMENT_PREFIX)
    };
    let wgsl = format!(
        "{directives}\n{INTERFACE}\n{CAPTURE_POSITION}\n{VALIDATION_AUGMENT_INPUTS}\n{EMPTY_AUGMENT_TEXTURES}\n{body}\n{uniform_stub}\n
        @fragment fn xr_capture_check(@builtin(position) at: vec4<f32>) -> @location(0) vec4<f32> {{
            let input = XrMaterialInput(at.xy, at.xy, vec2(0.0), vec2(0.0), vec2(0.0), vec2(0.0), at.xyz, vec3(0.0, 0.0, 1.0),
                vec4(1.0), vec3(0.0), true, vec4(0.0), 0u, vec4(1.0));
            let surface = XrMaterialSurface(vec3(1.0), vec3(0.0), vec3(0.0, 0.0, 1.0), 0.5, 0.0);
            {calls}
        }}"
    );
    let module =
        parse(&wgsl).map_err(|error| format!("invalid capture augment shader\n{error}"))?;
    crate::scene_effect::validate(&module, &wgsl)?;
    let prefix = metadata_prefix(
        if directives.is_empty() {
            &body
        } else {
            directives
        },
        metadata,
    );
    let mut header = prefix.to_owned();
    write_capture_augment_uniforms(&mut header, uniforms);
    header.push_str(directives);
    Ok(prepare_capture_augment_with_outputs(&header, &body, outputs).into())
}

fn augment_uniform_validation_stub(prefix: &str) -> String {
    format!(
        "fn {CAPTURE_AUGMENT_UNIFORM_ACCESSOR}() -> {prefix}{CAPTURE_AUGMENT_UNIFORM_TYPE} {{
            return {prefix}{CAPTURE_AUGMENT_UNIFORM_TYPE}();
        }}"
    )
}

fn attribute_end(tokens: &[&str], open: usize) -> Option<usize> {
    let mut depth = 0usize;
    for (index, token) in tokens.iter().enumerate().skip(open) {
        match *token {
            "(" => depth += 1,
            ")" => {
                depth = depth.checked_sub(1)?;
                if depth == 0 {
                    return Some(index);
                }
            }
            _ => {}
        }
    }
    None
}

// Naga has already parsed this source. Keep tokens and source ranges so user
// declarations can be prefixed while preserving field names, comments and layout.
fn wgsl_tokens(source: &str) -> Vec<Range<usize>> {
    let bytes = source.as_bytes();
    let mut ranges = Vec::new();
    let mut index = 0;
    let blank = |ch: char| {
        matches!(
            ch,
            ' ' | '\u{0009}'
                ..='\u{000d}' | '\u{0085}' | '\u{200e}' | '\u{200f}' | '\u{2028}' | '\u{2029}'
        )
    };
    let word = |ch: char| ch.is_ascii_alphanumeric() || ch == '_' || !ch.is_ascii() && !blank(ch);
    while index < bytes.len() {
        match bytes.get(index..index + 2) {
            Some(b"//") => {
                index += bytes[index..]
                    .iter()
                    .position(|&byte| byte == b'\n')
                    .unwrap_or(bytes.len() - index);
            }
            Some(b"/*") => {
                index += 2;
                let mut depth = 1;
                while depth > 0 && index < bytes.len() {
                    match bytes.get(index..index + 2) {
                        Some(b"/*") => {
                            depth += 1;
                            index += 2;
                        }
                        Some(b"*/") => {
                            depth -= 1;
                            index += 2;
                        }
                        _ => index += 1,
                    }
                }
            }
            _ => {
                let start = index;
                let Some(ch) = source[index..].chars().next() else {
                    break;
                };
                index += ch.len_utf8();
                if blank(ch) {
                    continue;
                }
                if word(ch) {
                    index += source[index..]
                        .chars()
                        .take_while(|&next| word(next))
                        .map(char::len_utf8)
                        .sum::<usize>();
                }
                ranges.push(start..index);
            }
        }
    }
    ranges
}

fn parse(wgsl: &str) -> Result<naga::Module, String> {
    naga::front::wgsl::parse_str(wgsl).map_err(|error| error.emit_to_string(wgsl))
}

fn discards(block: &naga::Block) -> bool {
    block.iter().any(|statement| match statement {
        naga::Statement::Kill => true,
        naga::Statement::Block(block) => discards(block),
        naga::Statement::If { accept, reject, .. } => discards(accept) || discards(reject),
        naga::Statement::Switch { cases, .. } => cases.iter().any(|case| discards(&case.body)),
        naga::Statement::Loop {
            body, continuing, ..
        } => discards(body) || discards(continuing),
        _ => false,
    })
}
