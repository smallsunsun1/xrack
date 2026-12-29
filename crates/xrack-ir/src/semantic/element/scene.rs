//! Check scene declarations and the record schemas consumed by SceneView3D.
use super::super::{
    ExprKind, LoweredMember, Member, Result, Scope, Type, ast, builtins, expression, fail, ir,
    record_field_type, validate_animation_layers, validate_camera_projection,
    validate_capture_material, validate_capture_models, validate_capture_pipeline_state,
    validate_capture_shader_constants, validate_instance_channels, validate_model_selection,
    validate_random_instance_settings, validate_scene_effect_list, validate_scene_geometry_record,
    validate_scene_material, validate_scene_material_slots, validate_scene_model,
    validate_scene_record_fields, validate_scene_record_list_type, validate_scene_records,
    validate_shader_texture_inputs, validate_shader_uniform_record, validate_skin_joints,
};
use super::MemberContext;
impl<'a> MemberContext<'a, '_> {
    pub(super) fn lower_scene(
        self,
        b: &'a ast::Binding,
        scope: &Scope<'_>,
        lowered: &mut Vec<LoweredMember>,
    ) -> Result<bool> {
        if self.lower_scene_node(b, scope, lowered)? {
            return Ok(true);
        }
        let Self { kind, owner, .. } = self;
        if kind == "SceneView3D"
            && matches!(
                b.name.as_str(),
                "model"
                    | "render-models"
                    | "scissor-rect"
                    | "lights"
                    | "environment-sky"
                    | "skybox-sky"
                    | "reflection-probes"
                    | "fog-volumes"
                    | "section-planes"
                    | "scene-effects"
                    | "scene-captures"
                    | "particle-emitters"
                    | "particle-instance-models"
                    | "particle-affectors"
            )
        {
            let value = expression(&b.value, scope, owner)?;
            if b.name == "render-models" {
                let Type::Record(record) = &value.ty else {
                    return fail(value.span, "3D viewport render-models requires a record");
                };
                validate_model_selection(
                    record,
                    scope,
                    value.span,
                    "3D viewport render-models",
                    &[],
                )?;
            } else if b.name == "scissor-rect" {
                let Type::Record(record) = &value.ty else {
                    return fail(
                        value.span,
                        "3D viewport scissor requires a rectangle record",
                    );
                };
                for (field, expected) in builtins::SCENE_SCISSOR_FIELDS {
                    let actual = record_field_type(&scope.records, record, field);
                    if actual.as_ref() != Some(expected)
                        && !(*field == "enabled" && actual.is_none())
                    {
                        return fail(
                            value.span,
                            format!(
                                "3D viewport scissor requires a {} field named `{field}`",
                                expected.name()
                            ),
                        );
                    }
                }
            } else if matches!(b.name.as_str(), "environment-sky" | "skybox-sky") {
                validate_sky(&value, scope)?;
            } else if b.name == "lights" {
                validate_scene_records(
                    &value,
                    scope,
                    "3D lights",
                    builtins::SCENE_LIGHT_FIELDS,
                    builtins::SCENE_LIGHT_OPTIONAL_FIELDS,
                )?;
            } else if b.name == "particle-instance-models" {
                validate_scene_records(
                    &value,
                    scope,
                    "3D particle instance models",
                    builtins::SCENE_PARTICLE_INSTANCE_MODEL_FIELDS,
                    &[],
                )?;
            } else if b.name == "particle-emitters" {
                validate_emitters(&value, scope)?;
            } else if b.name == "particle-affectors" {
                validate_scene_records(
                    &value,
                    scope,
                    "3D particle affectors",
                    builtins::SCENE_PARTICLE_AFFECTOR_FIELDS,
                    builtins::SCENE_PARTICLE_AFFECTOR_OPTIONAL_FIELDS,
                )?;
            } else if b.name == "section-planes" {
                validate_scene_records(
                    &value,
                    scope,
                    "3D section planes",
                    builtins::SCENE_SECTION_PLANE_FIELDS,
                    builtins::SCENE_SECTION_PLANE_OPTIONAL_FIELDS,
                )?;
            } else if b.name == "fog-volumes" {
                validate_scene_records(
                    &value,
                    scope,
                    "3D fog volumes",
                    builtins::SCENE_FOG_VOLUME_FIELDS,
                    builtins::SCENE_FOG_VOLUME_OPTIONAL_FIELDS,
                )?;
            } else if b.name == "scene-captures" {
                validate_captures(&value, scope)?;
            } else if b.name == "scene-effects" {
                validate_scene_effect_list(&value.ty, value.span, scope, "3D effect passes")?;
            } else if b.name == "reflection-probes" {
                validate_scene_records(
                    &value,
                    scope,
                    "3D reflection probes",
                    builtins::SCENE_REFLECTION_FIELDS,
                    builtins::SCENE_REFLECTION_OPTIONAL_FIELDS,
                )?;
            } else {
                validate_scene_model(&value, scope)?;
            }
            lowered.push(LoweredMember::Binding(ir::Binding {
                initial: b.initial,
                name: b.name.clone(),
                value,
                span: b.span,
            }));
            return Ok(true);
        }
        Ok(false)
    }
    fn lower_scene_node(
        self,
        b: &'a ast::Binding,
        scope: &Scope<'_>,
        lowered: &mut Vec<LoweredMember>,
    ) -> Result<bool> {
        let Self {
            kind,
            members,
            owner,
            ..
        } = self;
        if kind == "ParticleEmitter3D"
            && matches!(b.name.as_str(), "emission-track" | "emission-animation")
        {
            let value = expression(&b.value, scope, owner)?;
            if b.name == "emission-track" {
                validate_birth_keys(value.ty.clone(), value.span, scope)?;
            } else {
                validate_birth_animation(value.ty.clone(), value.span, scope)?;
            }
            lowered.push(LoweredMember::Binding(ir::Binding {
                initial: b.initial,
                name: b.name.clone(),
                value,
                span: b.span,
            }));
            return Ok(true);
        }
        if kind == "Model3D"
            && matches!(
                b.name.as_str(),
                "animation-layers"
                    | "animation-node-overrides"
                    | "skin-joints"
                    | "imported-camera-overrides"
                    | "imported-light-overrides"
            )
        {
            let value = expression(&b.value, scope, owner)?;
            match b.name.as_str() {
                "animation-layers" => validate_animation_layers(&value.ty, value.span, scope)?,
                "animation-node-overrides" => validate_scene_record_list_type(
                    &value.ty,
                    value.span,
                    scope,
                    "Model3D animation-node-overrides",
                    &[("node", Type::String)],
                    builtins::SCENE_ANIMATION_NODE_OVERRIDE_OPTIONAL_FIELDS,
                )?,
                "imported-camera-overrides" => validate_scene_record_list_type(
                    &value.ty,
                    value.span,
                    scope,
                    "Model3D imported-camera-overrides",
                    &[("node", Type::String)],
                    builtins::SCENE_IMPORTED_CAMERA_OVERRIDE_OPTIONAL_FIELDS,
                )?,
                "imported-light-overrides" => validate_scene_record_list_type(
                    &value.ty,
                    value.span,
                    scope,
                    "Model3D imported-light-overrides",
                    &[("node", Type::String)],
                    builtins::SCENE_IMPORTED_LIGHT_OVERRIDE_OPTIONAL_FIELDS,
                )?,
                _ => {
                    validate_skin_joints(&value.ty, value.span, scope)?;
                    if !members.iter().any(|member| matches!(member, Member::Binding(binding) if binding.name == "geometry")) {
                                return fail(value.span, "Model3D skin-joints requires geometry.skin-weights");
                            }
                }
            }
            lowered.push(LoweredMember::Binding(ir::Binding {
                initial: b.initial,
                name: b.name.clone(),
                value,
                span: b.span,
            }));
            return Ok(true);
        }
        if kind == "Model3D" && matches!(b.name.as_str(), "geometry" | "morph-weights") {
            let value = expression(&b.value, scope, owner)?;
            if b.name == "geometry" {
                let has_joints = members.iter().any(|member| {
                    matches!(
                        member, Member::Binding(binding) if binding.name == "skin-joints"
                    )
                });
                let weighted =
                    validate_scene_geometry_record(&value.ty, value.span, scope, has_joints)?;
                if has_joints && !weighted {
                    return fail(
                        value.span,
                        "Model3D skin-joints requires geometry.skin-weights",
                    );
                }
            } else if !matches!(&value.ty, Type::Record(weights) if scope.records.get(weights.as_ref()).is_some_and(|schema| {
                schema.variants.is_empty() && schema.fields.iter().all(|field| field.ty == Type::Float)
            })) {
                return fail(
                    value.span,
                    "Model3D morph-weights requires a record with float fields",
                );
            }
            lowered.push(LoweredMember::Binding(ir::Binding {
                initial: b.initial,
                name: b.name.clone(),
                value,
                span: b.span,
            }));
            return Ok(true);
        }
        if kind == "Model3D" && b.name == "random-instances" {
            let value = expression(&b.value, scope, owner)?;
            validate_random_instance_settings(value.ty.clone(), value.span, scope)?;
            lowered.push(LoweredMember::Binding(ir::Binding {
                initial: b.initial,
                name: b.name.clone(),
                value,
                span: b.span,
            }));
            return Ok(true);
        }
        if kind == "Model3D" && b.name == "instance-data" {
            let value = expression(&b.value, scope, owner)?;
            validate_instance_channels(value.ty.clone(), scope, value.span, "instance-data")?;
            lowered.push(LoweredMember::Binding(ir::Binding {
                initial: b.initial,
                name: b.name.clone(),
                value,
                span: b.span,
            }));
            return Ok(true);
        }
        if kind == "Camera3D" && b.name == "camera-projection" {
            let value = expression(&b.value, scope, owner)?;
            validate_camera_projection(&value.ty, value.span, scope)?;
            lowered.push(LoweredMember::Binding(ir::Binding {
                initial: b.initial,
                name: b.name.clone(),
                value,
                span: b.span,
            }));
            return Ok(true);
        }
        if let Some((required, optional)) = match (kind, b.name.as_str()) {
            ("RigidBody3D", "inertia-matrix") => {
                Some((builtins::PHYSICS_INERTIA_MATRIX_FIELDS, &[][..]))
            }
            ("RigidBody3D" | "CharacterController3D", "physics-material") => {
                Some((&[][..], builtins::PHYSICS_MATERIAL_FIELDS))
            }
            _ => None,
        } {
            let value = expression(&b.value, scope, owner)?;
            let subject = format!("{kind} {}", b.name);
            let Type::Record(record) = &value.ty else {
                return fail(value.span, format!("{subject} requires a record"));
            };
            validate_scene_record_fields(record, value.span, scope, &subject, required, optional)?;
            lowered.push(LoweredMember::Binding(ir::Binding {
                initial: b.initial,
                name: b.name.clone(),
                value,
                span: b.span,
            }));
            return Ok(true);
        }
        if kind == "RigidBody3D"
            && b.name == "mass-mode"
            && let ExprKind::Literal {
                value,
                ty: Type::String,
            } = &b.value.kind
            && serde_json::from_str::<String>(value).is_ok_and(|mode| {
                !builtins::SCENE_PHYSICS_MASS_MODES
                    .iter()
                    .any(|(name, _)| *name == mode)
            })
        {
            return fail(b.value.span, "unknown RigidBody3D mass-mode");
        }
        if kind == "SceneView3D" && b.name == "environment-settings" {
            let value = expression(&b.value, scope, owner)?;
            let Type::Record(record) = &value.ty else {
                return fail(
                    value.span,
                    "SceneView3D environment-settings requires a record",
                );
            };
            let Some(schema) = scope
                .records
                .get(record.as_ref())
                .filter(|schema| schema.variants.is_empty())
            else {
                return fail(
                    value.span,
                    "SceneView3D environment-settings requires a record",
                );
            };
            for field in &schema.fields {
                let Some((_, expected)) = builtins::SCENE_ENVIRONMENT_FIELDS
                    .iter()
                    .find(|(name, _)| *name == field.name)
                else {
                    return fail(
                        value.span,
                        format!("unknown 3D environment field `{}`", field.name),
                    );
                };
                if &field.ty != expected {
                    return fail(
                        value.span,
                        format!(
                            "3D environment field `{}` requires type {}",
                            field.name,
                            expected.name()
                        ),
                    );
                }
            }
            lowered.push(LoweredMember::Binding(ir::Binding {
                initial: b.initial,
                name: b.name.clone(),
                value,
                span: b.span,
            }));
            return Ok(true);
        }
        if kind == "Model3D" && matches!(b.name.as_str(), "material" | "material-slots")
            || matches!(kind, "Path3D" | "Decal3D") && b.name == "material"
        {
            let value = expression(&b.value, scope, owner)?;
            match &value.ty {
                Type::MeshMaterial3D if b.name == "material" => {}
                Type::Record(record) if b.name == "material" => {
                    validate_scene_material(&value, scope, record)?;
                }
                Type::Record(record) => {
                    validate_scene_material_slots(&value, scope, record)?;
                }
                _ => {
                    return fail(
                        value.span,
                        format!(
                            "{kind} material bindings require a record or a meshmaterial3d material"
                        ),
                    );
                }
            }
            lowered.push(LoweredMember::Binding(ir::Binding {
                initial: b.initial,
                name: b.name.clone(),
                value,
                span: b.span,
            }));
            return Ok(true);
        }
        if kind == "Path3D" && b.name == "path-points" {
            let value = expression(&b.value, scope, owner)?;
            validate_scene_records(
                &value,
                scope,
                "3D path points",
                builtins::PATH3D_WAYPOINT_FIELDS,
                &[],
            )?;
            lowered.push(LoweredMember::Binding(ir::Binding {
                initial: b.initial,
                name: b.name.clone(),
                value,
                span: b.span,
            }));
            return Ok(true);
        }
        Ok(false)
    }
}
fn validate_sky(value: &ir::Expr, scope: &Scope<'_>) -> Result<()> {
    let Type::Record(sky) = &value.ty else {
        return fail(value.span, "3D sky input requires a sky record");
    };
    let Some(schema) = scope
        .records
        .get(sky.as_ref())
        .filter(|schema| schema.variants.is_empty())
    else {
        return fail(value.span, "3D sky input requires a sky record");
    };
    for (name, expected) in builtins::SCENE_SKY_FIELDS {
        if let Some(field) = schema.fields.iter().find(|field| field.name == *name)
            && field.ty != *expected
        {
            return fail(
                value.span,
                format!(
                    "3D sky record requires a {} field named `{name}`",
                    expected.name()
                ),
            );
        }
    }
    if let Some(uniforms) = schema
        .fields
        .iter()
        .find(|field| field.name == "shader-uniforms")
    {
        let Type::Record(record) = &uniforms.ty else {
            return fail(value.span, "3D sky shader-uniforms requires a record");
        };
        let Some(layout) = scope
            .records
            .get(record.as_ref())
            .filter(|record| record.variants.is_empty())
        else {
            return fail(value.span, "3D sky shader-uniforms requires a record");
        };
        for field in &layout.fields {
            if !builtins::SHADER_UNIFORM_TYPES.contains(&field.ty) {
                return fail(
                    value.span,
                    format!(
                        "3D sky uniform `{}` has unsupported type {}",
                        field.name,
                        field.ty.name()
                    ),
                );
            }
        }
    }
    if let Some(textures) = schema
        .fields
        .iter()
        .find(|field| field.name == "shader-textures")
    {
        validate_shader_texture_inputs(value, scope, &textures.ty, "sky shader-textures")?;
    }
    Ok(())
}
fn validate_emitters(value: &ir::Expr, scope: &Scope<'_>) -> Result<()> {
    validate_scene_records(
        value,
        scope,
        "3D particle emitters",
        builtins::SCENE_PARTICLE_FIELDS,
        builtins::SCENE_PARTICLE_OPTIONAL_FIELDS,
    )?;
    if let Type::RecordList(emitter) = &value.ty
        && let Some(lights) = record_field_type(&scope.records, emitter, "particle-lights")
    {
        validate_scene_record_list_type(
            &lights,
            value.span,
            scope,
            "3D particle-lights",
            builtins::SCENE_LIGHT_FIELDS,
            builtins::SCENE_LIGHT_OPTIONAL_FIELDS,
        )?;
    }
    if let Type::RecordList(emitter) = &value.ty
        && let Some(variation) = record_field_type(&scope.records, emitter, "color-variation")
    {
        let schema = match variation {
            Type::Record(name) => scope
                .records
                .get(name.as_ref())
                .filter(|schema| schema.variants.is_empty()),
            _ => None,
        };
        let Some(schema) = schema else {
            return fail(
                value.span,
                "3D particle color-variation requires an RGBA record",
            );
        };
        for (channel, expected) in builtins::SCENE_PARTICLE_COLOR_VARIATION_FIELDS {
            if let Some(field) = schema.fields.iter().find(|field| field.name == *channel)
                && field.ty != *expected
            {
                return fail(
                    value.span,
                    format!(
                        "3D particle color-variation requires a {} field named `{channel}`",
                        expected.name()
                    ),
                );
            }
        }
    }
    if let Type::RecordList(emitter) = &value.ty
        && let Some(bursts) = record_field_type(&scope.records, emitter, "bursts")
    {
        let schema = match bursts {
            Type::RecordList(name) => scope
                .records
                .get(name.as_ref())
                .filter(|schema| schema.variants.is_empty()),
            _ => None,
        };
        let Some(schema) = schema else {
            return fail(
                value.span,
                "3D bursts requires a list of emission event records",
            );
        };
        let declares = |name| schema.fields.iter().any(|field| field.name == name);
        if declares("orientation") && !declares("position") {
            return fail(value.span, "3D burst orientation requires a world position");
        }
        let required = builtins::SCENE_PARTICLE_BURST_FIELDS;
        let optional = builtins::SCENE_PARTICLE_BURST_OPTIONAL_FIELDS;
        for (name, expected) in required.iter().chain(optional) {
            let field = schema.fields.iter().find(|field| field.name == *name);
            if (required.iter().any(|(field, _)| field == name) || field.is_some())
                && field.map(|field| &field.ty) != Some(expected)
            {
                return fail(
                    value.span,
                    format!(
                        "3D bursts requires a {} field named `{name}`",
                        expected.name()
                    ),
                );
            }
        }
    }
    if let Type::RecordList(emitter) = &value.ty
        && let Some(track) = record_field_type(&scope.records, emitter, "emission-track")
    {
        validate_birth_keys(track, value.span, scope)?;
    }
    if let Type::RecordList(emitter) = &value.ty
        && let Some(animation) = record_field_type(&scope.records, emitter, "emission-animation")
    {
        validate_birth_animation(animation, value.span, scope)?;
    }
    Ok(())
}

fn validate_birth_keys(track: Type, span: ast::Span, scope: &Scope<'_>) -> Result<()> {
    let keys = match track {
        Type::RecordList(name) => scope
            .records
            .get(name.as_ref())
            .filter(|schema| schema.variants.is_empty()),
        _ => None,
    };
    let Some(keys) = keys else {
        return fail(
            span,
            "3D emission-track requires a list of keyframe records",
        );
    };
    for (name, expected) in builtins::SCENE_PARTICLE_EMISSION_KEY_FIELDS {
        let field = keys.fields.iter().find(|field| field.name == *name);
        if (*name != "orientation" || field.is_some())
            && field.map(|field| &field.ty) != Some(expected)
        {
            return fail(
                span,
                format!(
                    "3D emission-track requires a {} field named `{name}`",
                    expected.name()
                ),
            );
        }
    }
    Ok(())
}

fn validate_birth_animation(animation: Type, span: ast::Span, scope: &Scope<'_>) -> Result<()> {
    let schema = match animation {
        Type::Record(name) => scope
            .records
            .get(name.as_ref())
            .filter(|schema| schema.variants.is_empty()),
        _ => None,
    };
    let Some(schema) = schema else {
        return fail(span, "3D emission-animation requires a record");
    };
    if !schema
        .fields
        .iter()
        .any(|field| matches!(field.name.as_str(), "mesh" | "mesh-asset"))
    {
        return fail(span, "3D emission-animation requires mesh or mesh-asset");
    }
    for (name, expected) in builtins::SCENE_PARTICLE_EMISSION_ANIMATION_FIELDS {
        let field = schema.fields.iter().find(|field| field.name == *name);
        if (matches!(*name, "node" | "clip") || field.is_some())
            && field.map(|field| &field.ty) != Some(expected)
        {
            return fail(
                span,
                format!(
                    "3D emission-animation requires a {} field named `{name}`",
                    expected.name()
                ),
            );
        }
    }
    Ok(())
}

fn validate_captures(value: &ir::Expr, scope: &Scope<'_>) -> Result<()> {
    validate_scene_records(
        value,
        scope,
        "3D scene captures",
        builtins::SCENE_CAPTURE_FIELDS,
        builtins::SCENE_CAPTURE_OPTIONAL_FIELDS,
    )?;
    if let Type::RecordList(capture) = &value.ty
        && let Some(effects) = record_field_type(&scope.records, capture, "effects")
    {
        validate_scene_effect_list(&effects, value.span, scope, "3D capture effects")?;
    }
    if let Type::RecordList(capture) = &value.ty
        && let Some(material) = record_field_type(&scope.records, capture, "override-material")
    {
        validate_capture_material(value, scope, &material)?;
    }
    if let Type::RecordList(capture) = &value.ty
        && let Some(textures) = record_field_type(&scope.records, capture, "augment-textures")
    {
        validate_shader_texture_inputs(value, scope, &textures, "augment-textures")?;
    }
    if let Type::RecordList(capture) = &value.ty {
        if let Some(outputs) = record_field_type(&scope.records, capture, "color-attachments") {
            validate_scene_record_list_type(
                &outputs,
                value.span,
                scope,
                "3D capture color attachments",
                &[("name", Type::String)],
                &[("format", Type::String), ("main", Type::Bool)],
            )?;
        }
        if let Some(attachment) =
            record_field_type(&scope.records, capture, "depth-stencil-attachment")
        {
            let Type::Record(record) = attachment else {
                return fail(
                    value.span,
                    "3D capture depth-stencil-attachment requires a record",
                );
            };
            validate_scene_record_fields(
                &record,
                value.span,
                scope,
                "3D capture depth-stencil-attachment",
                &[],
                &[
                    ("depth-name", Type::String),
                    ("stencil-name", Type::String),
                    ("format", Type::String),
                ],
            )?;
        }
        validate_capture_models(capture, scope, value.span)?;
        validate_capture_shader_constants(capture, scope, value.span)?;
        if let Some(uniforms) = record_field_type(&scope.records, capture, "augment-uniforms") {
            validate_shader_uniform_record(
                &uniforms,
                scope,
                value.span,
                "3D capture augment-uniforms",
            )?;
        }
        if let Some(state) = record_field_type(&scope.records, capture, "pipeline-state") {
            validate_capture_pipeline_state(state, scope, value.span, false)?;
        }
        if let Some(subpasses) = record_field_type(&scope.records, capture, "subpasses") {
            validate_scene_record_list_type(
                &subpasses,
                value.span,
                scope,
                "3D capture subpasses",
                &[],
                builtins::SCENE_CAPTURE_SUBPASS_FIELDS,
            )?;
            if let Type::RecordList(subpass) = subpasses {
                validate_capture_models(&subpass, scope, value.span)?;
                validate_capture_shader_constants(&subpass, scope, value.span)?;
                if let Some(uniforms) =
                    record_field_type(&scope.records, &subpass, "augment-uniforms")
                {
                    validate_shader_uniform_record(
                        &uniforms,
                        scope,
                        value.span,
                        "3D capture subpass augment-uniforms",
                    )?;
                }
                if let Some(textures) =
                    record_field_type(&scope.records, &subpass, "augment-textures")
                {
                    validate_shader_texture_inputs(value, scope, &textures, "augment-textures")?;
                }
                if let Some(state) = record_field_type(&scope.records, &subpass, "pipeline-state") {
                    validate_capture_pipeline_state(state, scope, value.span, true)?;
                }
                if let Some(material) =
                    record_field_type(&scope.records, &subpass, "override-material")
                {
                    validate_capture_material(value, scope, &material)?;
                }
            }
        }
    }
    Ok(())
}
