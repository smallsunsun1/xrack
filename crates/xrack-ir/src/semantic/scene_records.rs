use super::*;

pub(super) fn validate_collision_shapes(ty: &Type, span: Span, scope: &Scope<'_>) -> Result<()> {
    let schema = match ty {
        Type::RecordList(name) => scope
            .records
            .get(name.as_ref())
            .filter(|schema| schema.variants.is_empty()),
        _ => None,
    };
    let Some(schema) = schema else {
        return fail(span, "3D collision-shapes requires a list of shape records");
    };
    for (name, expected) in builtins::SCENE_COLLISION_SHAPE_FIELDS {
        let field = schema.fields.iter().find(|field| field.name == *name);
        if (*name == "shape" || field.is_some()) && field.map(|field| &field.ty) != Some(expected) {
            return fail(
                span,
                format!(
                    "3D collision-shapes field `{name}` requires type {}",
                    expected.name()
                ),
            );
        }
    }
    Ok(())
}

pub(super) fn validate_instance_channels(
    ty: Type,
    scope: &Scope<'_>,
    span: Span,
    field: &str,
) -> Result<()> {
    let Type::Record(data) = ty else {
        return fail(span, format!("3D {field} requires a record"));
    };
    for name in builtins::SCENE_INSTANCE_DATA_FIELDS {
        if record_field_type(&scope.records, &data, name) != Some(Type::Float) {
            return fail(
                span,
                format!("3D {field} field `{name}` requires type float"),
            );
        }
    }
    Ok(())
}

pub(super) fn validate_random_instance_settings(
    ty: Type,
    span: Span,
    scope: &Scope<'_>,
) -> Result<()> {
    let Type::Record(random) = ty else {
        return fail(span, "3D random-instances requires a record");
    };
    for (field, expected) in builtins::SCENE_RANDOM_INSTANCE_FIELDS {
        let actual = record_field_type(&scope.records, &random, field);
        if (*field == "count" || actual.is_some()) && actual.as_ref() != Some(expected) {
            return fail(
                span,
                format!(
                    "3D random-instances field `{field}` requires type {}",
                    expected.name()
                ),
            );
        }
    }
    for field in ["data-min", "data-max"] {
        if let Some(ty) = record_field_type(&scope.records, &random, field) {
            validate_instance_channels(ty, scope, span, field)?;
        }
    }
    Ok(())
}

pub(super) fn validate_animation_layers(ty: &Type, span: Span, scope: &Scope<'_>) -> Result<()> {
    let schema = match ty {
        Type::RecordList(name) => scope
            .records
            .get(name.as_ref())
            .filter(|schema| schema.variants.is_empty()),
        _ => None,
    };
    let Some(schema) = schema else {
        return fail(span, "3D animation-layers requires a list of layer records");
    };
    for (name, expected) in builtins::SCENE_ANIMATION_LAYER_FIELDS {
        let field = schema.fields.iter().find(|field| field.name == *name);
        if (*name == "clip" || field.is_some()) && field.map(|field| &field.ty) != Some(expected) {
            return fail(
                span,
                format!(
                    "3D animation-layers field `{name}` requires type {}",
                    expected.name()
                ),
            );
        }
    }
    Ok(())
}

pub(super) fn validate_skin_joints(joints: &Type, span: Span, scope: &Scope<'_>) -> Result<()> {
    validate_scene_record_list_type(
        joints,
        span,
        scope,
        "3D skin-joints",
        &[("node", Type::String)],
        &[],
    )?;
    if let Type::RecordList(joint) = joints
        && let Some(bind) = record_field_type(&scope.records, joint, "inverse-bind")
    {
        let Type::Record(bind) = bind else {
            return fail(span, "3D inverse-bind requires a matrix record");
        };
        for row in 1..=4 {
            for column in 1..=4 {
                let name = format!("m{row}{column}");
                if record_field_type(&scope.records, &bind, &name) != Some(Type::Float) {
                    return fail(
                        span,
                        format!("3D inverse-bind requires a float field named `{name}`"),
                    );
                }
            }
        }
    }
    Ok(())
}

pub(super) fn validate_camera_projection(ty: &Type, span: Span, scope: &Scope<'_>) -> Result<()> {
    let Type::Record(matrix) = ty else {
        return fail(span, "3D camera-projection requires a matrix record");
    };
    for row in 1..=4 {
        for column in 1..=4 {
            let name = format!("m{row}{column}");
            if record_field_type(&scope.records, matrix, &name) != Some(Type::Float) {
                return fail(
                    span,
                    format!("3D camera-projection requires a float field named `{name}`"),
                );
            }
        }
    }
    Ok(())
}

pub(super) fn validate_scene_model(value: &ir::Expr, scope: &Scope<'_>) -> Result<()> {
    if value.ty == Type::SceneModel3D {
        return Ok(());
    }
    validate_scene_records(
        value,
        scope,
        "3D model",
        builtins::SCENE_OBJECT_FIELDS,
        builtins::SCENE_OBJECT_OPTIONAL_FIELDS,
    )?;
    let Type::RecordList(record) = &value.ty else {
        return Ok(());
    };
    if let Some(ty) = record_field_type(&scope.records, record, "camera-projection") {
        validate_camera_projection(&ty, value.span, scope)?;
    }
    if let Some(ty) = record_field_type(&scope.records, record, "instance-data") {
        validate_instance_channels(ty, scope, value.span, "instance-data")?;
    }
    if let Some(ty) = record_field_type(&scope.records, record, "random-instances") {
        validate_random_instance_settings(ty, value.span, scope)?;
    }
    if let Some(ty) = record_field_type(&scope.records, record, "animation-layers") {
        validate_animation_layers(&ty, value.span, scope)?;
    }
    if let Some(ty) = record_field_type(&scope.records, record, "animation-node-overrides") {
        validate_scene_record_list_type(
            &ty,
            value.span,
            scope,
            "3D animation-node-overrides",
            &[("node", Type::String)],
            builtins::SCENE_ANIMATION_NODE_OVERRIDE_OPTIONAL_FIELDS,
        )?;
    }
    if let Some(ty) = record_field_type(&scope.records, record, "imported-camera-overrides") {
        validate_scene_record_list_type(
            &ty,
            value.span,
            scope,
            "3D imported-camera-overrides",
            &[("node", Type::String)],
            builtins::SCENE_IMPORTED_CAMERA_OVERRIDE_OPTIONAL_FIELDS,
        )?;
    }
    if let Some(ty) = record_field_type(&scope.records, record, "imported-light-overrides") {
        validate_scene_record_list_type(
            &ty,
            value.span,
            scope,
            "3D imported-light-overrides",
            &[("node", Type::String)],
            builtins::SCENE_IMPORTED_LIGHT_OVERRIDE_OPTIONAL_FIELDS,
        )?;
    }
    let collision_shapes = record_field_type(&scope.records, record, "collision-shapes");
    if let Some(ty) = &collision_shapes {
        validate_collision_shapes(ty, value.span, scope)?;
    }
    let joints = record_field_type(&scope.records, record, "skin-joints");
    if let Some(joints) = &joints {
        validate_skin_joints(joints, value.span, scope)?;
    }
    let mut weighted_geometry = false;
    if let Some(ty) = record_field_type(&scope.records, record, "geometry") {
        weighted_geometry =
            validate_scene_geometry_record(&ty, value.span, scope, joints.is_some())?;
    } else if record_field_type(&scope.records, record, "mesh").is_none()
        && record_field_type(&scope.records, record, "mesh-asset").is_none()
        && collision_shapes.is_none()
    {
        return fail(
            value.span,
            format!(
                "3D model record `{record}` requires `mesh`, `mesh-asset`, a geometry record, or a collision-shapes list",
            ),
        );
    }
    if joints.is_some()
        && !weighted_geometry
        && record_field_type(&scope.records, record, "instance-of").is_none()
    {
        return fail(
            value.span,
            "3D skin-joints requires geometry.skin-weights or instance-of",
        );
    }
    if let Some(ty) = record_field_type(&scope.records, record, "morph-weights")
        && !matches!(ty, Type::Record(weights) if scope.records.get(weights.as_ref()).is_some_and(|schema| {
            schema.variants.is_empty() && schema.fields.iter().all(|field| field.ty == Type::Float)
        }))
    {
        return fail(
            value.span,
            format!("3D model record `{record}` requires a morph-weights record with float fields"),
        );
    }
    if let Some(ty) = record_field_type(&scope.records, record, "material")
        && ty != Type::MeshMaterial3D
    {
        let Type::Record(material) = ty else {
            return fail(
                value.span,
                format!("3D model record `{record}` requires a material record or meshmaterial3d"),
            );
        };
        validate_scene_material(value, scope, &material)?;
    }
    if let Some(ty) = record_field_type(&scope.records, record, "material-slots") {
        let Type::Record(palette) = ty else {
            return fail(
                value.span,
                "3D model requires material-slots to be a record",
            );
        };
        validate_scene_material_slots(value, scope, &palette)?;
    }
    Ok(())
}

pub(super) fn validate_scene_geometry_record(
    ty: &Type,
    span: Span,
    scope: &Scope<'_>,
    has_joints: bool,
) -> Result<bool> {
    let mut weighted_geometry = false;
    let schema = match ty {
        Type::Record(geometry) => scope
            .records
            .get(geometry.as_ref())
            .filter(|schema| schema.variants.is_empty()),
        _ => None,
    };
    let Some(schema) = schema else {
        return fail(span, "3D model requires geometry to be a record");
    };
    if let Some(weights) = schema
        .fields
        .iter()
        .find(|field| field.name == "skin-weights")
    {
        if !schema.fields.iter().any(|field| field.name == "vertices") || !has_joints {
            return fail(span, "3D skin-weights requires vertices and skin-joints");
        }
        validate_scene_record_list_type(
            &weights.ty,
            span,
            scope,
            "3D skin-weights",
            builtins::SCENE_SKIN_WEIGHT_FIELDS,
            &[],
        )?;
        weighted_geometry = true;
    }
    if let Some(topology) = schema.fields.iter().find(|field| field.name == "topology") {
        if topology.ty != Type::String {
            return fail(span, "3D geometry field `topology` requires type string");
        }
        if !schema.fields.iter().any(|field| field.name == "vertices") {
            return fail(span, "3D geometry topology requires vertices");
        }
    }
    let mut tangent_morph = false;
    let mut binormal_morph = false;
    if let Some(deltas) = schema
        .fields
        .iter()
        .find(|field| field.name == "morph-deltas")
    {
        if !schema.fields.iter().any(|field| field.name == "vertices") {
            return fail(span, "3D morph-deltas requires geometry.vertices");
        }
        validate_scene_record_list_type(
            &deltas.ty,
            span,
            scope,
            "3D morph-deltas",
            builtins::SCENE_MORPH_DELTA_FIELDS,
            builtins::SCENE_MORPH_DELTA_CHANNELS,
        )?;
        if let Type::RecordList(record) = &deltas.ty {
            tangent_morph = record_field_type(&scope.records, record, "tangent").is_some();
            binormal_morph = record_field_type(&scope.records, record, "binormal").is_some();
        }
    }
    if let Some(vertices) = schema.fields.iter().find(|field| field.name == "vertices") {
        if schema.fields.iter().any(|field| field.name == "shape") {
            return fail(span, "3D geometry cannot declare both shape and vertices");
        }
        let Type::RecordList(vertices) = &vertices.ty else {
            return fail(
                span,
                "3D geometry requires vertices to be a list of vertex records",
            );
        };
        let Some(vertex_schema) = scope
            .records
            .get(vertices.as_ref())
            .filter(|schema| schema.variants.is_empty())
        else {
            return fail(
                span,
                "3D geometry requires vertices to be a list of vertex records",
            );
        };
        for (name, expected) in builtins::SCENE_MESH_VERTEX_FIELDS {
            let field = vertex_schema
                .fields
                .iter()
                .find(|field| field.name == *name);
            if field.map_or(*name == "position", |field| field.ty != *expected) {
                return fail(
                    span,
                    format!("3D vertex field `{name}` requires type {}", expected.name(),),
                );
            }
        }
        if !vertex_schema
            .fields
            .iter()
            .any(|field| field.name == "tangent")
        {
            if tangent_morph {
                return fail(span, "3D morph-deltas tangent requires a vertex tangent");
            }
            if binormal_morph {
                return fail(span, "3D morph-deltas binormal requires a vertex tangent");
            }
            if vertex_schema
                .fields
                .iter()
                .any(|field| field.name == "tangent-sign")
            {
                return fail(span, "3D tangent-sign requires a vertex tangent");
            }
        }
        if schema
            .fields
            .iter()
            .any(|field| field.name == "indices" && field.ty != Type::IntList)
        {
            return fail(span, "3D geometry field `indices` requires type [int]");
        }
        if let Some(subsets) = schema.fields.iter().find(|field| field.name == "subsets") {
            let Type::RecordList(subsets) = &subsets.ty else {
                return fail(
                    span,
                    "3D geometry requires subsets to be a list of subset records",
                );
            };
            let Some(subset_schema) = scope
                .records
                .get(subsets.as_ref())
                .filter(|schema| schema.variants.is_empty())
            else {
                return fail(
                    span,
                    "3D geometry requires subsets to be a list of subset records",
                );
            };
            for (name, expected) in builtins::SCENE_MESH_SUBSET_FIELDS {
                let field = subset_schema
                    .fields
                    .iter()
                    .find(|field| field.name == *name);
                if field.is_none_or(|field| field.ty != *expected) {
                    return fail(
                        span,
                        format!("3D subset field `{name}` requires type {}", expected.name()),
                    );
                }
            }
        }
    } else {
        if schema.fields.iter().any(|field| field.name == "subsets") {
            return fail(span, "3D geometry requires vertices when declaring subsets");
        }
        for (name, expected) in builtins::SCENE_PARAMETRIC_FIELDS {
            let field = schema.fields.iter().find(|field| field.name == *name);
            if field.map_or(*name == "shape", |field| field.ty != *expected) {
                return fail(
                    span,
                    format!(
                        "3D geometry field `{name}` requires type {}",
                        expected.name(),
                    ),
                );
            }
        }
    }
    Ok(weighted_geometry)
}

pub(super) fn validate_scene_material_slots(
    value: &ir::Expr,
    scope: &Scope<'_>,
    palette: &str,
) -> Result<()> {
    let Some(schema) = scope
        .records
        .get(palette)
        .filter(|schema| schema.variants.is_empty())
    else {
        return fail(
            value.span,
            "3D material-slots requires a record of material bindings",
        );
    };
    for field in &schema.fields {
        if field.ty == Type::MeshMaterial3D {
            continue;
        }
        let Type::Record(style) = &field.ty else {
            return fail(
                value.span,
                format!(
                    "3D material slot `{}` requires a material record or meshmaterial3d",
                    field.name
                ),
            );
        };
        validate_scene_material(value, scope, style)?;
        if let Some(ty) = record_field_type(&scope.records, style, "slot")
            && ty != Type::String
        {
            return fail(
                value.span,
                format!(
                    "3D material slot `{}` requires a string field named `slot`",
                    field.name
                ),
            );
        }
    }
    Ok(())
}

pub(super) fn validate_shader_texture_inputs(
    value: &ir::Expr,
    scope: &Scope<'_>,
    ty: &Type,
    property: &str,
) -> Result<()> {
    let input = match property {
        "shader-textures" => "material shader texture",
        "sky shader-textures" => "sky shader texture",
        "preload-textures" => "texture preload",
        _ => "capture augment texture",
    };
    let Type::RecordList(inputs) = ty else {
        return fail(value.span, format!("3D {property} requires a record list"));
    };
    let ty = |name| record_field_type(&scope.records, inputs, name);
    let volume = property != "augment-textures";
    let valid_data = |ty| ty == Type::TextureData2D || volume && ty == Type::TextureData3D;
    if ty("data").is_some_and(|ty| !valid_data(ty)) {
        let expected = if volume {
            "texturedata2d or texturedata3d"
        } else {
            "texturedata2d"
        };
        return fail(
            value.span,
            format!("3D {input} field `data` requires {expected}"),
        );
    }
    let static_only = matches!(property, "sky shader-textures" | "preload-textures");
    if static_only
        && ["item", "capture"]
            .into_iter()
            .any(|name| ty(name).is_some())
    {
        return fail(
            value.span,
            format!("3D {input} uses texture assets or direct texture data"),
        );
    }
    let sources: &[_] = if static_only {
        &["texture"]
    } else {
        &["texture", "item", "capture"]
    };
    let volume_data = (property == "preload-textures")
        .then(|| ty("volume-data"))
        .flatten();
    if volume_data
        .as_ref()
        .is_some_and(|ty| *ty != Type::TextureData3D)
    {
        return fail(
            value.span,
            "3D texture preload field `volume-data` requires texturedata3d",
        );
    }
    if volume_data.is_none()
        && !ty("data").is_some_and(valid_data)
        && sources.iter().all(|name| ty(name) != Some(Type::String))
    {
        return fail(
            value.span,
            format!(
                "3D {input} requires a shader texture data field or a string field named {}",
                if static_only {
                    "texture"
                } else {
                    "texture, item or capture"
                }
            ),
        );
    }
    for (name, expected) in [
        "texture",
        "item",
        "capture",
        "attachment",
        "filter",
        "min-filter",
        "mag-filter",
        "mip-filter",
        "wrap-u",
        "wrap-v",
        "wrap-w",
        "color-space",
    ]
    .map(|name| (name, Type::String))
    .into_iter()
    .chain([("enabled", Type::Bool), ("max-anisotropy", Type::Int)])
    {
        if ty(name).is_some_and(|actual| actual != expected) {
            return fail(
                value.span,
                format!("3D {input} field `{name}` requires {}", expected.name()),
            );
        }
    }
    Ok(())
}

pub(super) fn validate_capture_material(
    value: &ir::Expr,
    scope: &Scope<'_>,
    material: &Type,
) -> Result<()> {
    match material {
        Type::Record(material) => validate_scene_material(value, scope, material),
        Type::MeshMaterial3D => Ok(()),
        _ => fail(
            value.span,
            "3D capture `override-material` requires a material record or meshmaterial3d",
        ),
    }
}

pub(super) fn validate_scene_material(
    value: &ir::Expr,
    scope: &Scope<'_>,
    material: &str,
) -> Result<()> {
    let Some(schema) = scope
        .records
        .get(material)
        .filter(|schema| schema.variants.is_empty())
    else {
        return fail(
            value.span,
            "3D material requires a record of material factors",
        );
    };
    let texture_channels = builtins::SCENE_MATERIAL_CHANNEL_FIELDS
        .iter()
        .map(|(name, _)| (*name, Type::String));
    for (name, expected) in builtins::SCENE_MATERIAL_FIELDS
        .iter()
        .cloned()
        .chain(texture_channels)
        .chain(
            builtins::SCENE_VERTEX_MASK_FIELDS
                .iter()
                .map(|name| (*name, Type::String)),
        )
    {
        if let Some(field) = schema.fields.iter().find(|field| field.name == name)
            && field.ty != expected
        {
            return fail(
                value.span,
                format!(
                    "3D material record `{material}` requires a {} field named `{name}`",
                    expected.name()
                ),
            );
        }
    }
    if let Some(field) = schema
        .fields
        .iter()
        .find(|field| field.name == "shader-textures")
    {
        validate_shader_texture_inputs(value, scope, &field.ty, "shader-textures")?;
    }
    for name in builtins::SCENE_MATERIAL_MAP_FIELDS
        .iter()
        .copied()
        .chain(["base-item", "specular-reflection-item"])
    {
        let Some(field) = schema.fields.iter().find(|field| field.name == name) else {
            continue;
        };
        let item_source = matches!(name, "base-item" | "specular-reflection-item");
        if field.ty == Type::String || (!item_source && field.ty == Type::TextureData2D) {
            continue;
        }
        let Type::Record(texture) = &field.ty else {
            return fail(
                value.span,
                format!(
                    "3D material field `{name}` requires a texture key, texturedata2d, or sampler record"
                ),
            );
        };
        let Some(texture_fields) = scope
            .records
            .get(texture.as_ref())
            .filter(|schema| schema.variants.is_empty())
        else {
            return fail(
                value.span,
                format!("3D texture `{texture}` requires a record"),
            );
        };
        let has_data = !item_source
            && texture_fields
                .fields
                .iter()
                .any(|field| field.name == "data" && field.ty == Type::TextureData2D);
        for (setting, expected) in builtins::SCENE_TEXTURE_FIELDS {
            let field = texture_fields
                .fields
                .iter()
                .find(|field| field.name == *setting);
            if *setting == "data" && item_source && field.is_some() {
                return fail(
                    value.span,
                    format!("3D {name} requires a named 2D texture source"),
                );
            }
            if ((*setting == "source" && !has_data) || field.is_some())
                && !field.is_some_and(|field| field.ty == *expected)
            {
                return fail(
                    value.span,
                    format!(
                        "3D texture record `{texture}` requires a {} field named `{setting}`",
                        expected.name()
                    ),
                );
            }
        }
    }
    Ok(())
}

pub(super) fn validate_scene_records(
    value: &ir::Expr,
    scope: &Scope<'_>,
    subject: &str,
    fields: &[(&str, Type)],
    optional_fields: &[(&str, Type)],
) -> Result<()> {
    validate_scene_record_list_type(
        &value.ty,
        value.span,
        scope,
        subject,
        fields,
        optional_fields,
    )
}

pub(super) fn validate_capture_pipeline_state(
    state: Type,
    scope: &Scope<'_>,
    span: Span,
    shared_projection: bool,
) -> Result<()> {
    let Type::Record(state) = state else {
        return fail(
            span,
            "3D scene captures requires a record field named `pipeline-state`",
        );
    };
    for (field, expected) in builtins::SCENE_CAPTURE_PIPELINE_FIELDS {
        if let Some(actual) = record_field_type(&scope.records, &state, field)
            && actual != *expected
        {
            return fail(
                span,
                format!(
                    "3D capture pipeline state requires a {} field named `{field}`",
                    expected.name()
                ),
            );
        }
    }
    for (name, state_fields) in [
        ("stencil", builtins::SCENE_CAPTURE_STENCIL_FIELDS),
        ("target-blend", builtins::SCENE_CAPTURE_TARGET_BLEND_FIELDS),
    ] {
        let Some(nested) = record_field_type(&scope.records, &state, name) else {
            continue;
        };
        let Type::Record(nested) = nested else {
            return fail(
                span,
                format!("3D capture pipeline state requires a record field named `{name}`"),
            );
        };
        for (field, expected) in state_fields {
            if record_field_type(&scope.records, &nested, field).is_some_and(|ty| ty != *expected) {
                return fail(
                    span,
                    format!(
                        "3D capture {name} state requires a {} field named `{field}`",
                        expected.name()
                    ),
                );
            }
        }
    }
    if let Some(targets) = record_field_type(&scope.records, &state, "target-blends") {
        let Type::RecordList(target) = targets else {
            return fail(span, "3D capture target-blends requires a record list");
        };
        validate_scene_record_list_type(
            &Type::RecordList(target.clone()),
            span,
            scope,
            "3D capture target-blends",
            &[("attachment", Type::String)],
            builtins::SCENE_CAPTURE_TARGET_BLEND_FIELDS,
        )?;
        if record_field_type(&scope.records, &target, "constant").is_some() {
            return fail(
                span,
                "3D capture target-blends uses a shared pipeline blend-constant",
            );
        }
    }
    if shared_projection
        && ["viewport", "scissor"]
            .into_iter()
            .any(|field| record_field_type(&scope.records, &state, field).is_some())
    {
        return fail(
            span,
            "3D capture subpasses use the parent viewport and scissor",
        );
    }
    for region in ["viewport", "scissor"] {
        let Some(rect) = record_field_type(&scope.records, &state, region) else {
            continue;
        };
        let Type::Record(rect) = rect else {
            return fail(
                span,
                format!("3D capture pipeline state requires a record field named `{region}`"),
            );
        };
        for field in builtins::SCENE_CAPTURE_RECT_FIELDS {
            if record_field_type(&scope.records, &rect, field) != Some(Type::Float) {
                return fail(
                    span,
                    format!("3D capture {region} requires a float field named `{field}`"),
                );
            }
        }
        if record_field_type(&scope.records, &rect, "enabled").is_some_and(|ty| ty != Type::Bool) {
            return fail(
                span,
                format!("3D capture {region} requires a bool field named `enabled`"),
            );
        }
    }
    Ok(())
}

pub(super) fn validate_capture_models(record: &str, scope: &Scope<'_>, span: Span) -> Result<()> {
    let Some(models) = record_field_type(&scope.records, record, "models") else {
        return Ok(());
    };
    let Type::Record(models) = models else {
        return fail(span, "3D capture requires a record field named `models`");
    };
    validate_model_selection(
        &models,
        scope,
        span,
        "3D capture models",
        &[("scale", Type::Float)],
    )
}

pub(super) fn validate_capture_shader_constants(
    record: &str,
    scope: &Scope<'_>,
    span: Span,
) -> Result<()> {
    let Some(constants) = record_field_type(&scope.records, record, "shader-constants") else {
        return Ok(());
    };
    validate_scene_record_list_type(
        &constants,
        span,
        scope,
        "3D capture shader-constants",
        &[("name", Type::String)],
        &[("enabled", Type::Bool)],
    )?;
    if let Type::RecordList(constant) = constants
        && record_field_type(&scope.records, &constant, "value")
            .is_some_and(|value| !matches!(value, Type::Int | Type::Float | Type::Bool))
    {
        return fail(
            span,
            "3D capture shader-constants `value` requires int, float or bool",
        );
    }
    Ok(())
}

pub(super) fn validate_model_selection(
    record: &str,
    scope: &Scope<'_>,
    span: Span,
    subject: &str,
    extra: &[(&str, Type)],
) -> Result<()> {
    for (name, expected) in builtins::SCENE_MODEL_SELECTION_FIELDS.iter().chain(extra) {
        if record_field_type(&scope.records, record, name).is_some_and(|actual| actual != *expected)
        {
            return fail(
                span,
                format!(
                    "{subject} requires a {} field named `{name}`",
                    expected.name()
                ),
            );
        }
    }
    Ok(())
}

pub(super) fn validate_shader_uniform_record(
    ty: &Type,
    scope: &Scope<'_>,
    span: Span,
    property: &str,
) -> Result<()> {
    let Type::Record(record) = ty else {
        return fail(span, format!("{property} requires a record"));
    };
    let Some(layout) = scope
        .records
        .get(record.as_ref())
        .filter(|record| record.variants.is_empty())
    else {
        return fail(span, format!("{property} requires a struct record"));
    };
    for uniform in &layout.fields {
        if property == "xrack.lit-layer-2d" && matches!(uniform.name.as_str(), "lamps" | "edges") {
            let schema: &[(&str, Type)] = if uniform.name == "lamps" {
                &[
                    ("pose", Type::Vector3D),
                    ("limits", Type::Vector3D),
                    ("cone", Type::Vector3D),
                    ("tint", Type::Color),
                    ("mask", Type::Float),
                    ("region", Type::Vector3D),
                    ("slot", Type::Int),
                ]
            } else {
                &[("a", Type::Point2D), ("b", Type::Point2D)]
            };
            validate_scene_record_list_type(&uniform.ty, span, scope, &uniform.name, schema, &[])?;
            if let Type::RecordList(name) = &uniform.ty
                && scope
                    .records
                    .get(name.as_ref())
                    .is_none_or(|row| !row.variants.is_empty() || row.fields.len() != schema.len())
            {
                return fail(span, "Invalid light table row");
            }
            continue;
        }
        if !builtins::SHADER_UNIFORM_TYPES.contains(&uniform.ty) {
            return fail(
                span,
                format!(
                    "shader uniform `{}` has unsupported type {}",
                    uniform.name,
                    uniform.ty.name()
                ),
            );
        }
    }
    Ok(())
}

pub(super) fn validate_scene_effect_list(
    ty: &Type,
    span: Span,
    scope: &Scope<'_>,
    subject: &str,
) -> Result<()> {
    validate_scene_record_list_type(
        ty,
        span,
        scope,
        subject,
        builtins::SCENE_EFFECT_FIELDS,
        builtins::SCENE_EFFECT_OPTIONAL_FIELDS,
    )?;
    if let Type::RecordList(pass) = ty
        && let Some(uniforms) = record_field_type(&scope.records, pass, "uniforms")
    {
        validate_shader_uniform_record(&uniforms, scope, span, "3D effect pass uniforms")?;
    }
    if let Type::RecordList(pass) = ty
        && let Some(buffers) = record_field_type(&scope.records, pass, "buffers")
        && !matches!(buffers, Type::RecordList(buffer)
            if (["name", "texture", "item", "capture"].iter().any(|field|
                    record_field_type(&scope.records, &buffer, field) == Some(Type::String))
                || matches!(record_field_type(&scope.records, &buffer, "data"), Some(Type::TextureData2D | Type::TextureData3D)))
                && record_field_type(&scope.records, &buffer, "data").is_none_or(|ty| matches!(ty, Type::TextureData2D | Type::TextureData3D))
                && ["previous-frame", "enabled"].iter().all(|field|
                    record_field_type(&scope.records, &buffer, field).is_none_or(|ty| ty == Type::Bool))
                && record_field_type(&scope.records, &buffer, "max-anisotropy").is_none_or(|ty| ty == Type::Int)
                && ["name", "texture", "item", "capture", "attachment", "filter", "min-filter", "mag-filter", "mip-filter", "wrap-u", "wrap-v", "wrap-w", "color-space"].into_iter().all(|field|
                    record_field_type(&scope.records, &buffer, field)
                        .is_none_or(|ty| ty == Type::String)))
    {
        return fail(
            span,
            "3D effect pass buffers requires a record list with a string field named `name`, `texture`, `item` or `capture` or a texturedata2d or texturedata3d field named `data`, optional bool fields `previous-frame` and `enabled`, and optional string fields including `filter`, `wrap-u`, `wrap-v` and `wrap-w`, string settings for mip and texel filters, and an optional int field `max-anisotropy`",
        );
    }
    Ok(())
}

pub(super) fn validate_scene_record_list_type(
    ty: &Type,
    span: Span,
    scope: &Scope<'_>,
    subject: &str,
    fields: &[(&str, Type)],
    optional_fields: &[(&str, Type)],
) -> Result<()> {
    let Type::RecordList(record) = ty else {
        return fail(span, format!("{subject} requires a record list"));
    };
    validate_scene_record_fields(record, span, scope, subject, fields, optional_fields)
}

pub(super) fn validate_scene_record_fields(
    record: &str,
    span: Span,
    scope: &Scope<'_>,
    subject: &str,
    fields: &[(&str, Type)],
    optional_fields: &[(&str, Type)],
) -> Result<()> {
    for ((name, ty), required) in fields
        .iter()
        .map(|field| (field, true))
        .chain(optional_fields.iter().map(|field| (field, false)))
    {
        let actual = record_field_type(&scope.records, record, name);
        if (required || actual.is_some()) && actual.as_ref() != Some(ty) {
            return fail(
                span,
                format!(
                    "{subject} record `{record}` requires a {} field named `{name}`",
                    ty.name()
                ),
            );
        }
    }
    Ok(())
}
