use super::*;

fn scene_mount_arguments(
    values: &[ast::Expr],
    scope: &Scope<'_>,
    owner: &str,
    span: Span,
) -> Result<Vec<ir::Expr>> {
    if values.len() != builtins::SCENE_MOUNT_PROPERTIES.len() {
        return fail(span, "invalid 3D scene placement");
    }
    values
        .iter()
        .zip(builtins::SCENE_MOUNT_PROPERTIES)
        .map(|(value, (_, ty))| expression_as(value, scope, owner, ty.clone()))
        .collect()
}

pub(super) fn expression(e: &ast::Expr, scope: &Scope<'_>, owner: &str) -> Result<ir::Expr> {
    let span = e.span;
    Ok(match &e.kind {
        ExprKind::Literal { value, ty } => {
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
            ir::Expr::literal(ty.clone(), value.clone(), span)
        }
        ExprKind::Translation { id, arguments } => {
            let id = serde_json::from_str::<String>(id).map_err(|error| Diagnostic {
                span,
                message: format!("invalid translation ID: {error}"),
            })?;
            if !id.starts_with(|c: char| c.is_ascii_alphabetic())
                || !id
                    .bytes()
                    .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'-' | b'_'))
            {
                return fail(span, format!("invalid Fluent message ID `{id}`"));
            }
            let mut names = Vec::new();
            let mut args = Vec::new();
            for argument in arguments {
                if names.contains(&argument.name.as_str()) {
                    return fail(
                        argument.value.span,
                        format!("duplicate translation argument `{}`", argument.name),
                    );
                }
                let value = expression(&argument.value, scope, owner)?;
                if !matches!(value.ty, Type::String | Type::Int | Type::Float) {
                    return fail(
                        value.span,
                        "translation arguments require string, int or float values",
                    );
                }
                names.push(argument.name.as_str());
                args.push(value);
            }
            ir::Expr {
                value: serde_json::to_string(&(id, names)).map_err(|error| Diagnostic {
                    span,
                    message: error.to_string(),
                })?,
                ..ir::Expr::operation("translate", Type::String, args, span)
            }
        }
        ExprKind::Markdown(markdown) => {
            let value = serde_json::from_str::<String>(markdown).map_err(|e| Diagnostic {
                span,
                message: format!("invalid Markdown string: {e}"),
            })?;
            ir::Expr {
                value,
                ..ir::Expr::operation("markdown", Type::StyledText, vec![], span)
            }
        }
        ExprKind::TextFile(path) => {
            let value = serde_json::from_str::<String>(path).map_err(|error| Diagnostic {
                span,
                message: format!("invalid text file path: {error}"),
            })?;
            if value.is_empty() || std::path::Path::new(&value).is_absolute() || value.contains(':')
            {
                return fail(
                    span,
                    "@text-file requires a local path relative to the .xr file",
                );
            }
            ir::Expr {
                value,
                ..ir::Expr::operation("text_file", Type::String, vec![], span)
            }
        }
        ExprKind::ParticleShapeUrl(path) => {
            let value = serde_json::from_str::<String>(path).map_err(|error| Diagnostic {
                span,
                message: format!("invalid particle-shape path: {error}"),
            })?;
            if value.is_empty() {
                return fail(span, "particle-shape URL requires a nonempty path");
            }
            ir::Expr {
                value,
                ..ir::Expr::operation("particle_shape_url", Type::String, vec![], span)
            }
        }
        ExprKind::InstanceTableUrl(path) => {
            let value = serde_json::from_str::<String>(path).map_err(|error| Diagnostic {
                span,
                message: format!("invalid instance-table path: {error}"),
            })?;
            if value.is_empty() {
                return fail(span, "instance-table URL requires a nonempty path");
            }
            ir::Expr {
                value,
                ..ir::Expr::operation("instance_table_url", Type::InstanceTable3D, vec![], span)
            }
        }
        ExprKind::ShaderUrl(path)
        | ExprKind::MaterialShaderUrl(path)
        | ExprKind::SkyShaderUrl(path) => {
            let value = serde_json::from_str::<String>(path).map_err(|error| Diagnostic {
                span,
                message: format!("invalid shader path: {error}"),
            })?;
            if value.is_empty() {
                return fail(span, "shader URL requires a nonempty path");
            }
            ir::Expr {
                value,
                ..ir::Expr::operation(
                    match &e.kind {
                        ExprKind::MaterialShaderUrl(_) => "material_shader_url",
                        ExprKind::SkyShaderUrl(_) => "sky_shader_url",
                        _ => "shader_url",
                    },
                    Type::String,
                    vec![],
                    span,
                )
            }
        }
        ExprKind::TextureUrl { path, options } => {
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
            ir::Expr {
                value,
                ..ir::Expr::operation(op, Type::String, vec![], span)
            }
        }
        ExprKind::EnvironmentUrl(path) => {
            let value = serde_json::from_str::<String>(path).map_err(|error| Diagnostic {
                span,
                message: format!("invalid environment path: {error}"),
            })?;
            if value.is_empty() {
                return fail(span, "environment URL requires a nonempty path");
            }
            ir::Expr {
                value,
                ..ir::Expr::operation("environment_url", Type::String, vec![], span)
            }
        }
        ExprKind::MeshUrl(path) | ExprKind::MeshUrlWithOptions { path, .. } => {
            let mut modes = BTreeSet::new();
            if let ExprKind::MeshUrlWithOptions { options, .. } = &e.kind {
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
            ir::Expr {
                value,
                ..ir::Expr::operation(op, Type::String, vec![], span)
            }
        }
        ExprKind::ImageUrl(path) | ExprKind::SlicedImageUrl { path, .. } => {
            let value = serde_json::from_str::<String>(path).map_err(|e| Diagnostic {
                span,
                message: format!("invalid image path: {e}"),
            })?;
            let source = ir::Expr {
                value,
                ..ir::Expr::operation("image_url", Type::Image, vec![], span)
            };
            if let ExprKind::SlicedImageUrl { slice, edges, .. } = &e.kind {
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
            }
        }
        ExprKind::Array(items) => {
            let items = items
                .iter()
                .map(|item| expression(item, scope, owner))
                .collect::<Result<Vec<_>>>()?;
            let (op, ty, item_ty) = match items.first().map(|item| &item.ty) {
                Some(Type::PointerButton) => {
                    ("pointer_buttons", Type::PointerButtons, Type::PointerButton)
                }
                Some(Type::Record(name)) => (
                    "record_array",
                    Type::RecordList(name.clone()),
                    Type::Record(name.clone()),
                ),
                Some(Type::Int) => ("int_array", Type::IntList, Type::Int),
                Some(Type::Date) => ("date_array", Type::DateList, Type::Date),
                Some(Type::Hit3D) => ("hit3d_array", Type::Hit3DList, Type::Hit3D),
                Some(Type::PhysicsContact3D) => (
                    "physics_contact3d_array",
                    Type::PhysicsContact3DList,
                    Type::PhysicsContact3D,
                ),
                Some(Type::PhysicsHit3D) => (
                    "physics_hit3d_array",
                    Type::PhysicsHit3DList,
                    Type::PhysicsHit3D,
                ),
                _ => ("array", Type::StringList, Type::String),
            };
            let items = items
                .into_iter()
                .map(|item| coerce(item, item_ty.clone()))
                .collect::<Result<_>>()?;
            ir::Expr::operation(op, ty, items, span)
        }
        ExprKind::Record { name, fields, base } => {
            if scope
                .records
                .get(name.as_str())
                .is_some_and(|record| !record.variants.is_empty())
            {
                return fail(span, "construct enum values with EnumName::Variant");
            }
            if scope.records.contains_key("ExternalComponentHandle")
                && (name == "ExternalComponentHandle"
                    || name.strip_suffix("Handle").is_some_and(|base| {
                        scope
                            .definitions
                            .is_some_and(|definitions| definitions.contains_key(base))
                    }))
            {
                return fail(
                    span,
                    "component handles are returned by DynamicContainer mount methods",
                );
            }
            let builtin = match name.as_str() {
                "Date" => Some((
                    "make_date",
                    Type::Date,
                    &[
                        ("year", Type::Int),
                        ("month", Type::Int),
                        ("day", Type::Int),
                    ][..],
                )),
                "Time" => Some((
                    "make_time",
                    Type::Time,
                    &[
                        ("hour", Type::Int),
                        ("minute", Type::Int),
                        ("second", Type::Int),
                    ][..],
                )),
                "Font" => Some(("make_font", Type::Font, FONT_FIELDS)),
                _ => None,
            };
            let schema = if let Some((_, _, fields)) = &builtin {
                fields.to_vec()
            } else {
                scope
                    .records
                    .get(name.as_str())
                    .ok_or_else(|| Diagnostic {
                        span,
                        message: format!("unknown record `{name}`"),
                    })?
                    .fields
                    .iter()
                    .map(|field| (field.name.as_str(), field.ty.clone()))
                    .collect()
            };
            if let Some(record) = scope.records.get(name.as_str()) {
                scope.reference(span, "", 0, record.span, &record.name);
                for value in fields {
                    if let Some(field) = record.fields.iter().find(|field| field.name == value.name)
                    {
                        scope.reference(value.span, &value.name, 0, field.span, &field.name);
                    }
                }
            }
            let mut values = BTreeMap::new();
            for field in fields {
                if values.insert(field.name.as_str(), &field.value).is_some() {
                    return fail(
                        field.value.span,
                        format!("duplicate record field `{}`", field.name),
                    );
                }
            }
            if let Some(base) = base {
                if builtin.is_some() {
                    return fail(base.span, "record updates require a struct type");
                }
                let ty = Type::Record(name.as_str().into());
                let mut args = fields
                    .iter()
                    .map(|field| {
                        let (_, ty) = schema
                            .iter()
                            .find(|(name, _)| *name == field.name)
                            .ok_or_else(|| Diagnostic {
                                span: field.span,
                                message: format!("unknown record field `{}`", field.name),
                            })?;
                        expression_as(&field.value, scope, owner, ty.clone())
                    })
                    .collect::<Result<Vec<_>>>()?;
                args.push(expression_as(base, scope, owner, ty.clone())?);
                return Ok(ir::Expr {
                    value: fields
                        .iter()
                        .map(|field| field.name.as_str())
                        .collect::<Vec<_>>()
                        .join(","),
                    ..ir::Expr::operation("update_record", ty, args, span)
                });
            }
            let is_canvas_type = |name: &str, source_name: &str| {
                name == source_name
                    || name
                        .strip_prefix("XrImport")
                        .and_then(|name| name.split_once('-'))
                        .is_some_and(|(index, name)| {
                            index.parse::<usize>().is_ok() && name == source_name
                        })
            };
            let canvas_source = is_canvas_type(name, "CanvasSnapshotSource");
            let args = schema
                .into_iter()
                .map(|(field, ty)| {
                    if name == "Time" && !values.contains_key(field) {
                        return Ok(ir::Expr::literal(Type::Int, "0", span));
                    }
                    if canvas_source && !values.contains_key(field) {
                        let default_type = match field {
                            "item-bounds" => Some("CanvasSnapshotItemBounds"),
                            "layout-axes" => Some("CanvasSnapshotLayoutAxes"),
                            _ => None,
                        };
                        if let Type::Record(record) = &ty
                            && default_type.is_some_and(|name| is_canvas_type(record, name))
                        {
                            return Ok(ir::Expr::operation("default_record", ty, vec![], span));
                        }
                    }
                    let value = values.remove(field).ok_or_else(|| Diagnostic {
                        span,
                        message: format!("missing record field `{field}`"),
                    })?;
                    expression_as(value, scope, owner, ty)
                })
                .collect::<Result<Vec<_>>>()?;
            if let Some((unknown, value)) = values.into_iter().next() {
                return fail(value.span, format!("unknown record field `{unknown}`"));
            }
            let (op, ty) = builtin
                .map(|(op, ty, _)| (op, ty))
                .unwrap_or_else(|| ("make_record", Type::Record(name.as_str().into())));
            ir::Expr::operation(op, ty, args, span)
        }
        ExprKind::Call(call) if call.callee == REPEATER_3D_COUNT_CALL => ir::Expr {
            owner: Some(owner.into()),
            value: "count:scene".into(),
            ..ir::Expr::operation("dynamic_read", Type::Int, Vec::new(), span)
        },
        ExprKind::Call(call) if call.callee == REPEATER_3D_SCENE_CALL => {
            let inputs = if call.arguments.is_empty() {
                Vec::new()
            } else {
                scene_mount_arguments(&call.arguments, scope, owner, span)?
            };
            ir::Expr {
                owner: Some(owner.into()),
                ..ir::Expr::operation("repeater_3d_scene", Type::SceneModel3D, inputs, span)
            }
        }
        ExprKind::Call(call) if call.callee == LOADER_EXTERNAL_STATUS_CALL => {
            let [source] = call.arguments.as_slice() else {
                return fail(span, "invalid Loader source");
            };
            ir::Expr {
                owner: Some(owner.into()),
                ..ir::Expr::operation(
                    "loader_external_status",
                    Type::String,
                    vec![expression_as(source, scope, owner, Type::String)?],
                    span,
                )
            }
        }
        ExprKind::Call(call)
            if matches!(
                call.callee.as_str(),
                LOADER_SCENE_CALL | LOADER_EXTERNAL_SCENE_CALL
            ) =>
        {
            let [input] = call.arguments.as_slice() else {
                return fail(span, "invalid Loader scene selection");
            };
            let (op, input_type) = if call.callee == LOADER_SCENE_CALL {
                ("loader_scene", Type::Int)
            } else {
                ("loader_external_scene", Type::String)
            };
            ir::Expr {
                owner: Some(owner.into()),
                ..ir::Expr::operation(
                    op,
                    Type::SceneModel3D,
                    vec![expression_as(input, scope, owner, input_type)?],
                    span,
                )
            }
        }
        ExprKind::Call(call)
            if matches!(
                call.callee.as_str(),
                LOADER3D_SCENE_CALL | LOADER3D_EXTERNAL_SCENE_CALL
            ) =>
        {
            let [source, placement @ ..] = call.arguments.as_slice() else {
                return fail(span, "invalid Loader3D placement");
            };
            let external = call.callee == LOADER3D_EXTERNAL_SCENE_CALL;
            let (operation, source_type) = if external {
                ("loader_3d_external_scene", Type::String)
            } else {
                ("loader_3d_scene", Type::Int)
            };
            let mut inputs = vec![expression_as(source, scope, owner, source_type)?];
            inputs.extend(scene_mount_arguments(placement, scope, owner, span)?);
            ir::Expr {
                owner: Some(owner.into()),
                ..ir::Expr::operation(operation, Type::SceneModel3D, inputs, span)
            }
        }
        ExprKind::Call(call) if call.callee == LOADER3D_PROGRESS_CALL => {
            let [source] = call.arguments.as_slice() else {
                return fail(span, "invalid Loader3D progress source");
            };
            ir::Expr {
                owner: Some(owner.into()),
                ..ir::Expr::operation(
                    "loader_3d_progress",
                    Type::Float,
                    vec![expression_as(source, scope, owner, Type::String)?],
                    span,
                )
            }
        }
        ExprKind::Call(call) if call.callee == LOADER_MOUNTED_CALL => {
            let [selection] = call.arguments.as_slice() else {
                return fail(span, "invalid Loader selection");
            };
            ir::Expr {
                owner: Some(owner.into()),
                ..ir::Expr::operation(
                    "loader_mounted",
                    Type::Bool,
                    vec![expression_as(selection, scope, owner, Type::Int)?],
                    span,
                )
            }
        }
        ExprKind::Lambda { .. } => {
            return fail(span, "a lambda requires a supported Model operation");
        }
        ExprKind::Call(call) => {
            if let Some(method) = call.callee.strip_prefix("Model.")
                && !scope.owners.contains_key("Model")
                && !scope.parameters.contains_key("Model")
                && call
                    .arguments
                    .iter()
                    .any(|arg| matches!(arg.kind, ExprKind::Lambda { .. }))
            {
                return functions::model_lambda(call, method, scope, owner);
            }
            if let Some(value) = scope.dynamic_call(call, owner)? {
                return Ok(value);
            }
            if let Some(value) = scope.game_action_call(call, owner)? {
                return Ok(value);
            }
            if let Some(value) = scope.camera_2d_call(call, owner)? {
                return Ok(value);
            }
            if let Some(value) = scope.spatial_pose_call(call, owner)? {
                return Ok(value);
            }
            if let Some(value) = scope.scene_view_call(call, owner)? {
                return Ok(value);
            }
            if let Some(function) = scope.builtin_call(call)? {
                return match function.kind {
                    FunctionKind::Format => format_call(call, scope, owner),
                    FunctionKind::Math(kind) => math_call(call, scope, owner, function, kind),
                    FunctionKind::Geometry(kind) => {
                        if matches!(
                            kind,
                            builtins::GeometryFunction::CanvasTextWidth
                                | builtins::GeometryFunction::CanvasTextOutline
                        ) && !scope.effects_allowed
                        {
                            return fail(span, "Canvas text queries require an effectful callback");
                        }
                        let args = builtin_arguments(call, scope, owner, function)?;
                        if kind == builtins::GeometryFunction::CanvasImageData
                            && !scope.effects_allowed
                        {
                            return fail(
                                span,
                                "Canvas image decoding requires an effectful callback",
                            );
                        }
                        if matches!(
                            kind,
                            builtins::GeometryFunction::CanvasFrameHandle
                                | builtins::GeometryFunction::CanvasFrameTimestamp
                                | builtins::GeometryFunction::CanvasFrameCutoff
                                | builtins::GeometryFunction::CanvasPinSource
                                | builtins::GeometryFunction::CanvasSourceItemSize
                        ) && !scope.effects_allowed
                        {
                            return fail(
                                span,
                                "Canvas frame operations require an effectful callback",
                            );
                        }
                        if matches!(
                            kind,
                            builtins::GeometryFunction::CanvasPinSource
                                | builtins::GeometryFunction::CanvasSourceItemSize
                        ) {
                            let Type::Record(source) = &args[0].ty else {
                                return fail(
                                    span,
                                    "Canvas source operations require a snapshot source",
                                );
                            };
                            validate_canvas_snapshot_source(scope, source, span)?;
                        }
                        let canvas_read = matches!(
                            kind,
                            builtins::GeometryFunction::CanvasReadPixels
                                | builtins::GeometryFunction::CanvasReadViewportPixels
                        );
                        if canvas_read
                            || matches!(
                                kind,
                                builtins::GeometryFunction::CanvasDataUrl
                                    | builtins::GeometryFunction::CanvasSave
                            )
                        {
                            let action = if canvas_read {
                                "Canvas pixel reads"
                            } else {
                                "Canvas exports"
                            };
                            if !scope.effects_allowed {
                                return fail(
                                    span,
                                    format!("{action} require an effectful callback"),
                                );
                            }
                            let (Type::Record(drawing), Type::RecordList(sources)) =
                                (&args[0].ty, &args[1].ty)
                            else {
                                return fail(
                                    span,
                                    format!(
                                        "{action} require a snapshot source and a source model"
                                    ),
                                );
                            };
                            validate_canvas_snapshot_source(scope, drawing, span)?;
                            if drawing != sources {
                                validate_canvas_snapshot_source(scope, sources, span)?;
                            }
                            if record_field_type(&scope.records, drawing, "commands")
                                != record_field_type(&scope.records, sources, "commands")
                            {
                                return fail(
                                    span,
                                    format!(
                                        "{action} must use the same command model type for drawing and sources"
                                    ),
                                );
                            }
                        }
                        if kind.uses_mesh_asset()
                            && let Some(asset) = args.first()
                        {
                            if !matches!(asset.ty, Type::MeshAsset3D | Type::String) {
                                return fail(asset.span, "expected a meshasset3d or asset key");
                            }
                        }
                        if kind.uses_material_record() {
                            let Some(properties) = args.last() else {
                                return fail(span, "3D material properties require a record");
                            };
                            let Type::Record(record) = &properties.ty else {
                                return fail(
                                    properties.span,
                                    "3D material properties require a record",
                                );
                            };
                            validate_scene_material(properties, scope, record)?;
                        }
                        let selector = match kind {
                            builtins::GeometryFunction::MeshNode3D => args.get(1),
                            builtins::GeometryFunction::SceneNode3D => args.get(2),
                            _ => None,
                        };
                        if let Some(selector) = selector
                            && !matches!(selector.ty, Type::Int | Type::String)
                        {
                            return fail(
                                selector.span,
                                "expected a node name, path or integer index",
                            );
                        }
                        if kind == builtins::GeometryFunction::QuaternionTrack
                            && let Some(keys) = args.first()
                        {
                            validate_scene_records(
                                keys,
                                scope,
                                "Quaternion3D.track",
                                builtins::ROTATION_KEY_FIELDS,
                                &[],
                            )?;
                        }
                        if matches!(
                            kind,
                            builtins::GeometryFunction::FindNavigationPath3D
                                | builtins::GeometryFunction::PlanNavigationTraffic3D
                                | builtins::GeometryFunction::NearestReachableWaypoint3D
                        ) {
                            let method = match kind {
                                builtins::GeometryFunction::FindNavigationPath3D => {
                                    "Navigation3D.find-path"
                                }
                                builtins::GeometryFunction::PlanNavigationTraffic3D => {
                                    "Navigation3D.plan-traffic"
                                }
                                _ => "Navigation3D.nearest-reachable",
                            };
                            validate_scene_records(
                                &args[0],
                                scope,
                                &format!("{method} points"),
                                builtins::PATH3D_WAYPOINT_FIELDS,
                                &[],
                            )?;
                            validate_scene_records(
                                &args[1],
                                scope,
                                &format!("{method} links"),
                                builtins::NAVIGATION_LINK3D_FIELDS,
                                builtins::NAVIGATION_LINK3D_OPTIONS,
                            )?;
                        }
                        if kind == builtins::GeometryFunction::PrepareInstanceTable3D
                            && let Some(rows) = args.first()
                        {
                            if let Type::RecordList(name) = &rows.ty
                                && scope
                                    .records
                                    .get(name.as_ref())
                                    .is_some_and(|schema| !schema.variants.is_empty())
                            {
                                return fail(
                                    rows.span,
                                    "Scene3D.instance-table requires a list of struct records",
                                );
                            }
                            validate_scene_records(
                                rows,
                                scope,
                                "Scene3D.instance-table",
                                &[],
                                builtins::INSTANCE_TABLE_ROW_FIELDS,
                            )?;
                        }
                        if kind == builtins::GeometryFunction::RepeatRows3D
                            && let Some(rows) = args.get(1)
                        {
                            validate_scene_records(
                                rows,
                                scope,
                                "Scene3D.repeat-rows",
                                builtins::SCENE_REPEAT_POSITION_FIELDS,
                                builtins::SCENE_REPEAT_OPTIONAL_FIELDS,
                            )?;
                        }
                        if kind == builtins::GeometryFunction::RandomInstanceTable3D
                            && let Some(settings) = args.first()
                        {
                            validate_random_instance_settings(
                                settings.ty.clone(),
                                settings.span,
                                scope,
                            )?;
                        }
                        if kind.uses_scene_model()
                            && let Some(model) = args.first()
                        {
                            if matches!(
                                kind,
                                builtins::GeometryFunction::Prepare3D
                                    | builtins::GeometryFunction::Fragment3D
                            ) && !matches!(model.ty, Type::RecordList(_))
                            {
                                return fail(
                                    model.span,
                                    format!("{} requires a scene object record list", call.callee),
                                );
                            }
                            validate_scene_model(model, scope)?;
                        }
                        let result = if let Some((layouts, result)) = kind.world_layouts() {
                            use builtins::GeometryFunction::{
                                SpawnApply, SpawnBodies, SpawnSensors, WorldApply,
                            };
                            if (matches!(
                                kind,
                                WorldApply | SpawnApply | SpawnBodies | SpawnSensors
                            ) || matches!(kind, builtins::GeometryFunction::Native(op) if op.signature().mutates))
                                && !scope.effects_allowed
                            {
                                return fail(
                                    span,
                                    format!("{} requires an effectful callback", call.callee),
                                );
                            }
                            for (arg, schema) in args.iter().zip(layouts) {
                                if !schema.is_empty()
                                    && !xrack_syntax::world::check_layout(
                                        &arg.ty,
                                        schema,
                                        &scope.records,
                                    )
                                {
                                    return fail(
                                        arg.span,
                                        format!("{} requires a {schema} record", call.callee),
                                    );
                                }
                            }
                            result.map_or_else(|| kind.result(), |i| args[i].ty.clone())
                        } else {
                            kind.result()
                        };
                        Ok(ir::Expr {
                            value: kind.name().into(),
                            ..ir::Expr::operation("geometry_function", result, args, span)
                        })
                    }
                    FunctionKind::Physics(kind) => physics_call(call, scope, owner, function, kind),
                    FunctionKind::String(kind) => {
                        let args = builtin_arguments(call, scope, owner, function)?;
                        let operation = match kind {
                            builtins::StringFunction::Split => "string_split",
                            builtins::StringFunction::Join => "string_join",
                            _ => "string_function",
                        };
                        Ok(ir::Expr {
                            value: kind.name().into(),
                            ..ir::Expr::operation(operation, kind.result(), args, span)
                        })
                    }
                    FunctionKind::SceneMeasurePath => {
                        let args = builtin_arguments(call, scope, owner, function)?;
                        let Type::RecordList(record) = &args[1].ty else {
                            return fail(
                                args[1].span,
                                "Scene3D.measure-path requires a list of measurement records",
                            );
                        };
                        for (field, ty) in [
                            ("position", Type::Point3D),
                            ("follow", Type::Bool),
                            ("anchor", Type::SurfaceAnchor3D),
                            ("valid", Type::Bool),
                            ("segment", Type::Float),
                            ("distance", Type::Float),
                        ] {
                            if record_field_type(&scope.records, record, field).as_ref()
                                != Some(&ty)
                            {
                                return fail(
                                    args[1].span,
                                    format!(
                                        "Scene3D.measure-path field `{field}` requires type {}",
                                        ty.name(),
                                    ),
                                );
                            }
                        }
                        Ok(ir::Expr::operation(
                            "scene_measure_path",
                            args[1].ty.clone(),
                            args,
                            span,
                        ))
                    }
                    FunctionKind::ModelCount
                    | FunctionKind::ModelIsEmpty
                    | FunctionKind::ModelAt
                    | FunctionKind::ModelSumPrefix
                    | FunctionKind::ModelMinField
                    | FunctionKind::ModelMaxField
                    | FunctionKind::ModelNearestIndex
                    | FunctionKind::ModelIndexOf
                    | FunctionKind::ModelFilter
                    | FunctionKind::ModelLookup
                    | FunctionKind::ModelSortBy => model_call(call, scope, owner, function),
                    FunctionKind::ModelEdit(_) => fail(
                        span,
                        format!("{} requires a statement in an impure callback", call.callee),
                    ),
                    FunctionKind::Color(kind) => {
                        let args = builtin_arguments(call, scope, owner, function)?;
                        Ok(ir::Expr {
                            value: kind.name().into(),
                            ..ir::Expr::operation("color_function", Type::Color, args, span)
                        })
                    }
                    FunctionKind::DateIsValid
                    | FunctionKind::DateAddDays
                    | FunctionKind::DateAddMonths
                    | FunctionKind::DateWeekday
                    | FunctionKind::DateMonths
                    | FunctionKind::DateMonthIndex
                    | FunctionKind::DateParseIso
                    | FunctionKind::DateIsSelectable => {
                        let (op, result) = match function.kind {
                            FunctionKind::DateIsValid => ("date_is_valid", Type::Bool),
                            FunctionKind::DateAddDays => ("date_add_days", Type::Date),
                            FunctionKind::DateAddMonths => ("date_add_months", Type::Date),
                            FunctionKind::DateWeekday => ("date_weekday", Type::Int),
                            FunctionKind::DateMonths => ("date_months", Type::DateList),
                            FunctionKind::DateMonthIndex => ("date_month_index", Type::Int),
                            FunctionKind::DateParseIso => ("date_parse_iso", Type::Date),
                            FunctionKind::DateIsSelectable => ("date_is_selectable", Type::Bool),
                            _ => unreachable!(),
                        };
                        let args = builtin_arguments(call, scope, owner, function)?;
                        Ok(ir::Expr::operation(op, result, args, span))
                    }
                    FunctionKind::TimeParseIso
                    | FunctionKind::TimeIsValidIso
                    | FunctionKind::TimeFormatIso
                    | FunctionKind::TimeInRange => {
                        let (op, result) = match function.kind {
                            FunctionKind::TimeParseIso => ("time_parse_iso", Type::Time),
                            FunctionKind::TimeIsValidIso => ("time_is_valid_iso", Type::Bool),
                            FunctionKind::TimeFormatIso => ("time_format_iso", Type::String),
                            FunctionKind::TimeInRange => ("time_in_range", Type::Bool),
                            _ => unreachable!(),
                        };
                        let args = builtin_arguments(call, scope, owner, function)?;
                        Ok(ir::Expr::operation(op, result, args, span))
                    }
                    FunctionKind::Locale => Ok(ir::Expr::operation(
                        "locale",
                        Type::String,
                        builtin_arguments(call, scope, owner, function)?,
                        span,
                    )),
                    FunctionKind::SystemAppearance(property) => Ok(ir::Expr::operation(
                        property.operation(),
                        property.result(),
                        builtin_arguments(call, scope, owner, function)?,
                        span,
                    )),
                    FunctionKind::FormatNumber => {
                        let args = builtin_arguments(call, scope, owner, function)?;
                        if !matches!(args[0].ty, Type::Int | Type::Float) {
                            return fail(
                                args[0].span,
                                "I18n.format-number requires an int or float",
                            );
                        }
                        Ok(ir::Expr::operation(
                            "format_number",
                            Type::String,
                            args,
                            span,
                        ))
                    }
                    FunctionKind::ParseNumber => Ok(ir::Expr::operation(
                        "parse_number",
                        Type::Float,
                        builtin_arguments(call, scope, owner, function)?,
                        span,
                    )),
                    FunctionKind::Round => {
                        let [operand] = call.arguments.as_slice() else {
                            return fail(span, "Math.round expects one argument");
                        };
                        let operand = expression(operand, scope, owner)?;
                        match operand.ty {
                            Type::Int => Ok(operand),
                            Type::Float => {
                                Ok(ir::Expr::operation("round", Type::Int, vec![operand], span))
                            }
                            _ => fail(operand.span, "Math.round requires an int or float"),
                        }
                    }
                    FunctionKind::Log | FunctionKind::LogAt(_) => fail(
                        span,
                        format!(
                            "{} can only be used as a statement in an effectful handler",
                            call.callee
                        ),
                    ),
                };
            }
            if let Some(state) = scope.split_state_read(call, owner)? {
                return Ok(state);
            }
            if let Some(query) = scope.tree_query(call, owner)? {
                return Ok(query);
            }
            if let Some(query) = scope.view_index_query(call, owner)? {
                return Ok(query);
            }
            let (call, result) = scope.call(call, owner)?;
            let ty = result.ok_or_else(|| Diagnostic {
                span,
                message: format!("callback `{}` has no return value", call.name),
            })?;
            ir::Expr {
                op: "call".into(),
                value: call.name,
                owner: Some(call.owner),
                ty,
                args: call.args,
                span,
            }
        }
        ExprKind::LinearGradient { angle, stops } => {
            let degrees = angle
                .parse::<f64>()
                .ok()
                .filter(|v| v.is_finite())
                .ok_or_else(|| Diagnostic {
                    span,
                    message: "gradient angle must be finite".into(),
                })?;
            let mut args = vec![ir::Expr::literal(Type::Float, degrees.to_string(), span)];
            args.extend(gradient_stops(stops, scope, owner, span)?);
            ir::Expr::operation("linear_gradient", Type::Brush, args, span)
        }
        ExprKind::RadialGradient { stops } => {
            let args = gradient_stops(stops, scope, owner, span)?;
            ir::Expr::operation("radial_gradient", Type::Brush, args, span)
        }
        ExprKind::Reference(s) => {
            if let Some((namespace, member)) = s.split_once('.')
                && !scope.owners.contains_key(namespace)
                && !scope.parameters.contains_key(namespace)
                && builtins::NAMESPACES.contains(&namespace)
            {
                return match builtins::constant(namespace, member) {
                    Some(constant) => Ok(ir::Expr::literal(
                        Type::Float,
                        constant.value.to_string(),
                        span,
                    )),
                    None => fail(span, format!("unknown built-in value `{s}`")),
                };
            }
            if let Some((namespace, name)) = s.split_once('.')
                && matches!(
                    namespace,
                    "LogLevel"
                        | "ImageFit"
                        | "ImageTileMode"
                        | "ImageHorizontalAlignment"
                        | "ImageVerticalAlignment"
                        | "ImageRendering"
                        | "ButtonDisplay"
                        | "LayoutAlignment"
                        | "CrossAxisAlignment"
                        | "Orientation"
                        | "FlickDirection"
                        | "FlickBoundsBehavior"
                        | "FlickBoundsMovement"
                        | "LayoutDirection"
                        | "FlexboxLayoutDirection"
                        | "FlexboxLayoutWrap"
                        | "DialInputMode"
                        | "ScrollBarPolicy"
                        | "ScrollSnapMode"
                        | "ScrollAlignment"
                        | "TextWrap"
                        | "MouseSelectionMode"
                        | "InputValidity"
                        | "TextHorizontalAlignment"
                        | "TextVerticalAlignment"
                        | "TextOverflow"
                        | "InputType"
                        | "InputPurpose"
                        | "KeyboardCapitalization"
                        | "ReturnKey"
                        | "AccessibleLive"
                        | "CursorShape"
                        | "PointerEventKind"
                        | "PointerButton"
                        | "ColorScheme"
                        | "ApplicationState"
                        | "SceneToneMap"
                        | "FileDialogMode"
                        | "MessageLevel"
                        | "MessageButtons"
                        | "CheckState"
                        | "DialogRole"
                        | "StandardButtonKind"
                        | "SwipeSide"
                        | "DragAction"
                        | "EventResult"
                        | "FocusReason"
                        | "DrawerEdge"
                        | "PopupPlacement"
                        | "SelectionTarget"
                        | "SelectionGesture"
                )
            {
                let Some(ty) = Type::parse(namespace) else {
                    return fail(span, format!("unknown enum {namespace}"));
                };
                if !ty.enum_variants().contains(&name) {
                    return fail(span, format!("unknown {namespace} value `{name}`"));
                }
                return Ok(ir::Expr::literal(ty, name, span));
            }
            if let Some((base, field)) = s.rsplit_once('.') {
                let base_reference = ast::Expr {
                    kind: ExprKind::Reference(base.into()),
                    span,
                };
                let record = match expression(&base_reference, scope, owner) {
                    Ok(value)
                        if matches!(
                            value.ty,
                            Type::Record(_)
                                | Type::Date
                                | Type::Time
                                | Type::Font
                                | Type::Image
                                | Type::KeyEvent
                                | Type::KeyModifiers
                                | Type::WheelEvent
                                | Type::PointerEvent
                                | Type::TouchPoint
                                | Type::Point2D
                                | Type::Point3D
                                | Type::Vector3D
                                | Type::Quaternion3D
                                | Type::Transform3D
                                | Type::RotationTrack3D
                                | Type::Hit3D
                                | Type::PhysicsContact3D
                                | Type::PhysicsHit3D
                                | Type::Bounds2D
                                | Type::ViewRay3D
                                | Type::ProjectedPoint3D
                                | Type::SurfaceAnchor3D
                                | Type::RenderStats3D
                                | Type::Instance3D
                                | Type::InstanceTable3D
                                | Type::TextureData2D
                                | Type::TextureData3D
                                | Type::Bounds3D
                                | Type::MeshAsset3D
                                | Type::MeshNode3D
                                | Type::MeshMaterial3D
                                | Type::WalkResult3D
                                | Type::Vector2D
                        ) =>
                    {
                        Some(value)
                    }
                    Err(error)
                        if base.split_once('.').is_some_and(|(item, _)| {
                            matches!(scope.parameters.get(item), Some(Type::Record(_)))
                        }) =>
                    {
                        return Err(error);
                    }
                    _ => None,
                };
                if let Some(record) = record {
                    if record.ty == Type::Image {
                        if !matches!(field, "width" | "height") {
                            return fail(span, format!("image has no field `{field}`"));
                        }
                        return Ok(ir::Expr {
                            value: field.into(),
                            ..ir::Expr::operation("image_dimension", Type::Int, vec![record], span)
                        });
                    }
                    if !matches!(record.ty, Type::Record(_)) {
                        let Some((op, ty)) = record.ty.builtin_field(field) else {
                            let owner = match record.ty {
                                Type::Date => "Date".into(),
                                Type::Time => "Time".into(),
                                Type::Font => "Font".into(),
                                _ => record.ty.name(),
                            };
                            return fail(span, format!("{owner} has no field `{field}`"));
                        };
                        return Ok(ir::Expr {
                            value: field.into(),
                            ..ir::Expr::operation(op, ty, vec![record], span)
                        });
                    }
                    let Type::Record(name) = &record.ty else {
                        unreachable!()
                    };
                    let schema = scope.records[name.as_ref()];
                    if !schema.variants.is_empty() {
                        return fail(span, format!("enum {name} does not expose record fields"));
                    }
                    let definition = schema
                        .fields
                        .iter()
                        .find(|definition| definition.name == field)
                        .ok_or_else(|| Diagnostic {
                            span,
                            message: format!("record `{name}` has no field `{field}`"),
                        })?;
                    scope.reference(span, s, s.split('.').count() - 1, definition.span, field);
                    let ty = definition.ty.clone();
                    return Ok(ir::Expr {
                        value: field.into(),
                        ..ir::Expr::operation("get_field", ty, vec![record], span)
                    });
                }
            }
            if !s.contains('.')
                && let Some(value) = scope.enum_locals.get(s)
            {
                if let Some(declaration) = scope.parameter_sites.get(s) {
                    scope.reference(span, s, 0, *declaration, s);
                }
                return Ok(value.clone());
            }
            if !s.contains('.')
                && let Some(ty) = scope.parameters.get(s)
            {
                if let Some(declaration) = scope.parameter_sites.get(s) {
                    scope.reference(span, s, 0, *declaration, s);
                }
                return Ok(ir::Expr {
                    op: if scope.let_locals.contains_key(s) {
                        "local_read"
                    } else if scope.loop_locals.contains(s) {
                        "loop_param"
                    } else {
                        "param"
                    }
                    .into(),
                    value: scope
                        .let_locals
                        .get(s)
                        .or_else(|| scope.slot_aliases.get(s))
                        .unwrap_or(s)
                        .clone(),
                    owner: None,
                    ty: ty.clone(),
                    args: vec![],
                    span,
                });
            }
            if let Some(read) = scope
                .focus_read(owner, s, span)?
                .or(scope.control_state_read(owner, s, span)?)
                .or(scope.viewport_read(owner, s, span)?)
                .or(scope.scroll_control_read(owner, s, span)?)
                .or(scope.geometry_read(owner, s, span)?)
                .or_else(|| scope.game_clock_read(owner, s, span))
                .or(scope.area_2d_read(owner, s, span)?)
                .or(scope.gesture_read(owner, s, span)?)
                .or(scope.split_resizing(owner, s, span)?)
                .or(scope.check_group_read(s, span)?)
                .or(scope.action_group_read(owner, s, span)?)
                .or(scope.text_validation(owner, s, span)?)
            {
                return Ok(read);
            }
            if let Some(read) = scope.table_selection_read(owner, s, span)? {
                return Ok(read);
            }
            if let Some(read) = scope.table_sort_read(owner, s, span)? {
                return Ok(read);
            }
            if let Some(read) = scope.table_history_read(owner, s, span)? {
                return Ok(read);
            }
            if let Some(read) = scope
                .stack_read(owner, s, span)
                .or_else(|| scope.image_playback_read(owner, s, span))
                .or_else(|| scope.media_read(owner, s, span))
                .or_else(|| scope.window_read(owner, s, span))
                .or_else(|| scope.native_dialog_read(owner, s, span))
                .or_else(|| scope.mesh_loader_read(owner, s, span))
            {
                return Ok(read);
            }
            let (property, ty) = scope.property(owner, s, false, span)?;
            ir::Expr::read(property, ty, span)
        }
        ExprKind::Unary { op, value } => {
            let value = expression(value, scope, owner)?;
            let valid = if op == "!" {
                value.ty == Type::Bool
            } else {
                matches!(value.ty, Type::Int | Type::Float | Type::Length)
            };
            if !valid {
                return fail(
                    span,
                    format!("operator `{op}` cannot be applied to {}", value.ty.name()),
                );
            }
            ir::Expr {
                op: "unary".into(),
                value: op.clone(),
                owner: None,
                ty: value.ty.clone(),
                args: vec![value],
                span,
            }
        }
        ExprKind::Binary { op, left, right } => binary(
            op,
            expression(left, scope, owner)?,
            expression(right, scope, owner)?,
            span,
        )?,
        ExprKind::EnumValue {
            name,
            variant,
            shape,
            fields,
        } => {
            let definition = scope
                .records
                .get(name.as_str())
                .filter(|record| !record.variants.is_empty())
                .ok_or_else(|| Diagnostic {
                    span,
                    message: format!("unknown enum {name}"),
                })?;
            let (index, declaration) = enum_variant(scope, definition, variant)?;
            scope.reference(span, "", 0, definition.span, &definition.name);
            if *shape != declaration.shape || fields.len() != declaration.fields.len() {
                return fail(
                    variant.span,
                    format!(
                        "{} requires {} payload field(s) in the declared form",
                        declaration.name,
                        declaration.fields.len()
                    ),
                );
            }
            let mut values = Vec::new();
            let mut used = BTreeSet::new();
            for field in fields {
                if !used.insert(field.name.as_str()) {
                    return fail(
                        field.span,
                        format!("duplicate payload field {}", field.name),
                    );
                }
                let target = declaration
                    .fields
                    .iter()
                    .find(|target| target.name == field.name)
                    .ok_or_else(|| Diagnostic {
                        span: field.span,
                        message: format!("unknown payload field {}", field.name),
                    })?;
                if *shape == ast::EnumShape::Named {
                    scope.reference(field.span, &field.name, 0, target.span, &field.name);
                }
                values.push(expression_as(
                    &field.value,
                    scope,
                    owner,
                    target.ty.clone(),
                )?);
            }
            let field_order = fields
                .iter()
                .map(|field| field.name.as_str())
                .collect::<Vec<_>>();
            ir::Expr {
                value: serde_json::to_string(&(index, field_order)).map_err(|error| {
                    Diagnostic {
                        span,
                        message: error.to_string(),
                    }
                })?,
                ..ir::Expr::operation(
                    "enum_construct",
                    Type::Record(name.as_str().into()),
                    values,
                    span,
                )
            }
        }
        ExprKind::Match { selector, arms } => match_enum(selector, arms, span, scope, owner, None)?,
        ExprKind::Conditional { condition, yes, no } => {
            let condition = coerce(expression(condition, scope, owner)?, Type::Bool)?;
            let yes = expression(yes, scope, owner)?;
            let no = expression(no, scope, owner)?;
            let (yes, no) = promote(yes, no)?;
            if yes.ty != no.ty {
                return fail(span, "conditional branches must have the same type");
            }
            ir::Expr {
                op: "select".into(),
                value: "".into(),
                owner: None,
                ty: yes.ty.clone(),
                args: vec![condition, yes, no],
                span,
            }
        }
    })
}
