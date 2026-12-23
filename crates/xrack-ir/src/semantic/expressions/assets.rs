use super::*;

pub(super) fn literal(value: &str, ty: &Type, span: Span) -> Result<ir::Expr> {
    match ty {
        Type::Int => {
            value.parse::<i64>().map_err(|_| Diagnostic {
                span,
                message: "integer literal is outside i64 range".into(),
            })?;
        }
        Type::Float | Type::Length | Type::Percent => {
            let number = value.parse::<f64>().map_err(|_| Diagnostic {
                span,
                message: "invalid number".into(),
            })?;
            if !number.is_finite() {
                return fail(span, "non-finite numeric literal");
            }
        }
        Type::String => {
            serde_json::from_str::<String>(value).map_err(|e| Diagnostic {
                span,
                message: format!("invalid string: {e}"),
            })?;
        }
        Type::Color if !matches!(value.len(), 4 | 5 | 7 | 9) => {
            return fail(
                span,
                "colors require 3, 4, 6 or 8 hexadecimal digits (RGBA)",
            );
        }
        _ => {}
    }
    Ok(ir::Expr::literal(ty.clone(), value.to_owned(), span))
}

pub(super) fn markdown(markdown: &str, span: Span) -> Result<ir::Expr> {
    let value = serde_json::from_str::<String>(markdown).map_err(|e| Diagnostic {
        span,
        message: format!("invalid Markdown string: {e}"),
    })?;
    Ok(ir::Expr {
        value,
        ..ir::Expr::operation("markdown", Type::StyledText, vec![], span)
    })
}

pub(super) fn text_file(path: &str, span: Span) -> Result<ir::Expr> {
    let value = serde_json::from_str::<String>(path).map_err(|error| Diagnostic {
        span,
        message: format!("invalid text file path: {error}"),
    })?;
    if value.is_empty() || std::path::Path::new(&value).is_absolute() || value.contains(':') {
        return fail(
            span,
            "@text-file requires a local path relative to the .xr file",
        );
    }
    Ok(ir::Expr {
        value,
        ..ir::Expr::operation("text_file", Type::String, vec![], span)
    })
}

pub(super) fn particle_shape(path: &str, span: Span) -> Result<ir::Expr> {
    let value = serde_json::from_str::<String>(path).map_err(|error| Diagnostic {
        span,
        message: format!("invalid particle-shape path: {error}"),
    })?;
    if value.is_empty() {
        return fail(span, "particle-shape URL requires a nonempty path");
    }
    Ok(ir::Expr {
        value,
        ..ir::Expr::operation("particle_shape_url", Type::String, vec![], span)
    })
}

pub(super) fn instance_table(path: &str, span: Span) -> Result<ir::Expr> {
    let value = serde_json::from_str::<String>(path).map_err(|error| Diagnostic {
        span,
        message: format!("invalid instance-table path: {error}"),
    })?;
    if value.is_empty() {
        return fail(span, "instance-table URL requires a nonempty path");
    }
    Ok(ir::Expr {
        value,
        ..ir::Expr::operation("instance_table_url", Type::InstanceTable3D, vec![], span)
    })
}

pub(super) fn shader(path: &str, kind: &ExprKind, span: Span) -> Result<ir::Expr> {
    let value = serde_json::from_str::<String>(path).map_err(|error| Diagnostic {
        span,
        message: format!("invalid shader path: {error}"),
    })?;
    if value.is_empty() {
        return fail(span, "shader URL requires a nonempty path");
    }
    Ok(ir::Expr {
        value,
        ..ir::Expr::operation(
            match kind {
                ExprKind::MaterialShaderUrl(_) => "material_shader_url",
                ExprKind::SkyShaderUrl(_) => "sky_shader_url",
                _ => "shader_url",
            },
            Type::String,
            vec![],
            span,
        )
    })
}

pub(super) fn texture(path: &str, options: &[String], span: Span) -> Result<ir::Expr> {
    for option in options {
        if !builtins::TEXTURE_URL_OPTIONS
            .iter()
            .any(|(name, _)| *name == option)
        {
            return fail(span, format!("unknown texture URL option `{option}`"));
        }
    }
    if options.len() > 1 {
        return fail(span, "duplicate generate-mipmaps texture URL option");
    }
    let op = if options.is_empty() {
        "texture_url"
    } else {
        "texture_mip_url"
    };
    let value = serde_json::from_str::<String>(path).map_err(|error| Diagnostic {
        span,
        message: format!("invalid texture path: {error}"),
    })?;
    if value.is_empty() {
        return fail(span, "texture URL requires a nonempty path");
    }
    xrack_syntax::texture_source::cubemap_paths(&value).map_err(|error| Diagnostic {
        span,
        message: error.into(),
    })?;
    Ok(ir::Expr {
        value,
        ..ir::Expr::operation(op, Type::String, vec![], span)
    })
}

pub(super) fn environment(path: &str, span: Span) -> Result<ir::Expr> {
    let value = serde_json::from_str::<String>(path).map_err(|error| Diagnostic {
        span,
        message: format!("invalid environment path: {error}"),
    })?;
    if value.is_empty() {
        return fail(span, "environment URL requires a nonempty path");
    }
    Ok(ir::Expr {
        value,
        ..ir::Expr::operation("environment_url", Type::String, vec![], span)
    })
}

pub(super) fn mesh(path: &str, kind: &ExprKind, span: Span) -> Result<ir::Expr> {
    let mut modes = BTreeSet::new();
    if let ExprKind::MeshUrlWithOptions { options, .. } = kind {
        for option in options {
            if !builtins::MESH_URL_OPTIONS
                .iter()
                .any(|(name, _)| *name == option)
            {
                return fail(
                    span,
                    format!(
                        "unknown mesh URL option `{option}`; expected `auto-lod` or `lightmap-uv`"
                    ),
                );
            }
            if !modes.insert(option.as_str()) {
                return fail(span, format!("duplicate mesh URL option `{option}`"));
            }
        }
    }
    let op = match (modes.contains("auto-lod"), modes.contains("lightmap-uv")) {
        (false, false) => "mesh_url",
        (true, false) => "mesh_lod_url",
        (false, true) => "mesh_lightmap_url",
        (true, true) => "mesh_lod_lightmap_url",
    };
    let value = serde_json::from_str::<String>(path).map_err(|error| Diagnostic {
        span,
        message: format!("invalid mesh path: {error}"),
    })?;
    if value.is_empty() {
        return fail(span, "mesh URL requires a nonempty path");
    }
    Ok(ir::Expr {
        value,
        ..ir::Expr::operation(op, Type::String, vec![], span)
    })
}

pub(super) fn image(path: &str, kind: &ExprKind, span: Span) -> Result<ir::Expr> {
    let value = serde_json::from_str::<String>(path).map_err(|e| Diagnostic {
        span,
        message: format!("invalid image path: {e}"),
    })?;
    let source = ir::Expr {
        value,
        ..ir::Expr::operation("image_url", Type::Image, vec![], span)
    };
    Ok(
        if let ExprKind::SlicedImageUrl { slice, edges, .. } = kind {
            if slice != "nine-slice" {
                return fail(span, format!("unknown image modifier `{slice}`"));
            }
            if source.value.is_empty() {
                return fail(span, "nine-slice requires a nonempty image path");
            }
            let edges = match edges.as_slice() {
                [all] => [all, all, all, all],
                [vertical, horizontal] => [vertical, horizontal, vertical, horizontal],
                [top, right, bottom, left] => [top, right, bottom, left],
                _ => return fail(span, "nine-slice expects one, two or four edges"),
            };
            let mut operands = vec![source];
            for edge in edges {
                let value = edge.parse::<u32>().map_err(|_| Diagnostic {
                    span,
                    message: "nine-slice edges must be nonnegative integers".into(),
                })?;
                operands.push(ir::Expr::literal(Type::Int, value.to_string(), span));
            }
            ir::Expr::operation("nine_slice", Type::Image, operands, span)
        } else {
            source
        },
    )
}
