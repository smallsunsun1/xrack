//! Binding validation and ordered dispatch. A specialized binding consumes the declaration once.
use super::super::{
    Diagnostic, ExprKind, ItemKind, LoweredMember, Member, Result, Scope, Type, anchor_reference,
    ast, builtin_property, builtins, check_standard_column, check_table_display_field, coerce,
    combo_popup_property, expression, expression_as, fail, flick_motion_property, focus_property,
    geometry_property, hover_property, ir, is_record_projection, is_window, layout_item_property,
    list_selection_property, lower_model_columns, media_object_read_type, named_binding,
    non_exclusive_group, playback_property, range_position_property, record_field_type,
    relative_size, scale_rotate_property, scroll_state_property, scroll_visual_property,
    spatial_pose_property_for, stack_page_read_type, stack_read_type, swipe_property,
    table_history_property, table_selection_property, table_sort_property, text_command_property,
    text_selection_property, touch_area_property, validate_canvas_commands,
    validate_canvas_snapshot_source, validate_scene_record_list_type,
    validate_shader_texture_inputs, validate_shader_uniform_record, view_count_property,
    viewport_offset_property, viewport_property, window_observed_property, window_status_property,
};
use super::{BindingTargets, MemberContext};
impl<'a> MemberContext<'a, '_> {
    pub(super) fn lower_binding(
        self,
        b: &'a ast::Binding,
        scope: &Scope<'_>,
        targets: &mut BindingTargets<'a>,
        lowered: &mut Vec<LoweredMember<'a>>,
    ) -> Result<()> {
        let caller = scope.for_caller(self.owner, &b.name);
        let scope = caller.as_ref().unwrap_or(scope);
        self.check_binding(b, scope)?;
        if self.lower_control(b, scope, targets, lowered)?
            || self.lower_reference(b, scope, targets, lowered)?
        {
            return Ok(());
        }
        if b.two_way {
            return self.lower_link(b, scope, targets, lowered);
        }
        if self.lower_model(b, scope, lowered)?
            || self.lower_scene(b, scope, lowered)?
            || self.lower_view(b, scope, lowered)?
        {
            return Ok(());
        }
        self.lower_property(b, scope, lowered)
    }
    fn check_binding(self, b: &'a ast::Binding, scope: &Scope<'_>) -> Result<()> {
        let Self {
            kind,
            members,
            owner,
            virtual_delegate,
            ..
        } = self;
        if virtual_delegate && kind == "RadioButton" && b.name == "checked" {
            return fail(
                b.span,
                "virtual RadioDelegate checked state follows the view's current-index",
            );
        }
        if kind == "ButtonGroup" {
            if b.name == "check-state" {
                return fail(
                    b.span,
                    "ButtonGroup check-state is read-only; use set-check-state()",
                );
            }
            if non_exclusive_group(members)
                && matches!(b.name.as_str(), "current-index" | "current-value")
            {
                return fail(
                    b.span,
                    "current-index and current-value require an exclusive ButtonGroup",
                );
            }
        }
        if kind == "StackPage" && b.name == "visible" {
            return fail(b.span, "StackView manages StackPage visibility");
        }
        let viewport_offset = viewport_offset_property(kind, &b.name);
        if geometry_property(&b.name).is_some()
            || kind == "GameClock" && b.name == "tick"
            || builtins::area_2d_occupancy_property(kind, &b.name).is_some()
            || spatial_pose_property_for(
                ItemKind::from_name(kind).unwrap_or(ItemKind::Other("")),
                &b.name,
            )
            .is_some()
            || scale_rotate_property(kind, &b.name).is_some()
            || swipe_property(kind, &b.name).is_some()
            || hover_property(kind, &b.name).is_some()
            || touch_area_property(kind, &b.name).is_some()
            || kind == "SplitView" && b.name == "resizing"
            || flick_motion_property(kind, &b.name).is_some()
            || focus_property(kind, &b.name)
            || scroll_visual_property(kind, &b.name)
            || scroll_state_property(kind, &b.name)
            || range_position_property(kind, &b.name)
            || text_selection_property(kind, &b.name).is_some()
            || text_command_property(kind, &b.name)
            || view_count_property(kind, &b.name)
            || list_selection_property(kind, &b.name)
            || builtins::navigation_group(kind) && b.name == "count"
            || kind == "StackLayout" && b.name == "active-index"
            || is_window(kind)
                && (window_status_property(&b.name)
                    || window_observed_property(&b.name).is_some()
                        && !scope.owners[owner].properties.contains_key(b.name.as_str()))
            || viewport_property(kind, &b.name) && !viewport_offset
        {
            return fail(b.span, format!("property `{kind}.{}` is read-only", b.name));
        }
        if viewport_offset {
            scope.require_static_viewport(owner, b.span)?;
        }
        if kind == "AnimatedImage" && playback_property(&b.name) {
            return fail(
                b.span,
                format!("property `AnimatedImage.{}` is read-only", b.name),
            );
        }
        if media_object_read_type(kind, &b.name).is_some()
            || (builtins::text_submission_editor(kind)
                && matches!(b.name.as_str(), "acceptable-input" | "input-validity"))
            || combo_popup_property(kind, &b.name).is_some()
        {
            return fail(b.span, format!("property `{kind}.{}` is read-only", b.name));
        }
        if table_sort_property(kind, &b.name).is_some()
            || table_selection_property(kind, &b.name).is_some()
            || table_history_property(kind, &b.name).is_some()
        {
            return fail(b.span, format!("property `{kind}.{}` is read-only", b.name));
        }
        if kind == "StackView" && stack_read_type(&b.name).is_some()
            || kind == "StackPage" && stack_page_read_type(&b.name).is_some()
        {
            return fail(b.span, format!("property `{kind}.{}` is read-only", b.name));
        }
        if b.name == "input-mask"
            && builtins::text_mask_editor(kind)
            && let ExprKind::Literal {
                value,
                ty: Type::String,
            } = &b.value.kind
            && let Ok(mask) = serde_json::from_str::<String>(value)
            && !mask.is_empty()
        {
            let mut escaped = false;
            let mut slot = false;
            for character in mask.chars() {
                if !escaped {
                    slot |= matches!(character, '9' | 'A' | 'N' | 'H' | 'X');
                }
                escaped = !escaped && character == '\\';
            }
            if !slot || escaped || mask.chars().any(char::is_control) {
                return fail(
                    b.value.span,
                    "input-mask requires at least one slot (9, A, N, H or X) and complete escapes",
                );
            }
        }
        if b.name == "input-pattern"
            && builtins::text_submission_editor(kind)
            && let ExprKind::Literal {
                value,
                ty: Type::String,
            } = &b.value.kind
            && let Ok(pattern) = serde_json::from_str::<String>(value)
            && !pattern.is_empty()
        {
            use regex_automata::{
                MatchKind,
                dfa::{StartKind, dense},
                nfa::thompson,
            };
            let result = dense::Builder::new()
                .thompson(thompson::Config::new().nfa_size_limit(Some(1024 * 1024)))
                .configure(
                    dense::Config::new()
                        .start_kind(StartKind::Anchored)
                        .match_kind(MatchKind::All)
                        .dfa_size_limit(Some(1024 * 1024))
                        .determinize_size_limit(Some(4 * 1024 * 1024)),
                )
                .build(&pattern);
            if let Err(error) = result {
                let detail = std::error::Error::source(&error)
                    .map_or_else(|| error.to_string(), ToString::to_string);
                return fail(b.value.span, format!("invalid input-pattern: {detail}"));
            }
        }
        Ok(())
    }
    fn lower_model(
        self,
        b: &'a ast::Binding,
        scope: &Scope<'_>,
        lowered: &mut Vec<LoweredMember<'a>>,
    ) -> Result<bool> {
        let Self {
            kind, owner, combo, ..
        } = self;
        if b.name == "model"
            && let Some(combo) = &combo
        {
            lowered.push(LoweredMember::Binding(ir::Binding {
                initial: b.initial,
                name: b.name.clone(),
                value: combo.model.clone(),
                span: b.span,
            }));
            return Ok(true);
        }
        if kind == "FocusScope" && b.name == "game-actions" {
            scope.require_static_viewport(owner, b.span)?;
            let value = expression(&b.value, scope, owner)?;
            validate_scene_record_list_type(
                &value.ty,
                value.span,
                scope,
                "FocusScope.game-actions",
                builtins::GAME_ACTION_FIELDS,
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
        if b.name == "preload-textures" && builtin_property(kind, &b.name).is_some() {
            let value = expression(&b.value, scope, owner)?;
            validate_shader_texture_inputs(&value, scope, &value.ty, &b.name)?;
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
    fn lower_view(
        self,
        b: &'a ast::Binding,
        scope: &Scope<'_>,
        lowered: &mut Vec<LoweredMember<'a>>,
    ) -> Result<bool> {
        let Self {
            kind,
            members,
            owner,
            text_role,
            ..
        } = self;
        if matches!(
            (kind, b.name.as_str()),
            ("CustomRender", "shader-uniforms") | ("SceneView3D", "scene-effect-uniforms")
        ) {
            if b.two_way {
                return fail(
                    b.span,
                    format!("{} requires a one-way record binding", b.name),
                );
            }
            let value = expression(&b.value, scope, owner)?;
            validate_shader_uniform_record(&value.ty, scope, value.span, &b.name)?;
            lowered.push(LoweredMember::Binding(ir::Binding {
                initial: b.initial,
                name: b.name.clone(),
                value,
                span: b.span,
            }));
            return Ok(true);
        }
        if kind == "Rectangle"
            && matches!(
                b.name.as_str(),
                "canvas-commands"
                    | "canvas-request-commands"
                    | "canvas-request-sources"
                    | "canvas-image-requests"
            )
        {
            if b.two_way {
                return fail(
                    b.span,
                    format!("{} requires a one-way model binding", b.name),
                );
            }
            let value = expression(&b.value, scope, owner)?;
            let Type::RecordList(outer) = &value.ty else {
                return fail(b.span, format!("{} requires a record model", b.name));
            };
            match b.name.as_str() {
                "canvas-image-requests" => {
                    for (field, ty) in builtins::CANVAS_IMAGE_REQUEST_FIELDS {
                        if record_field_type(&scope.records, outer, field).as_ref() != Some(ty) {
                            return fail(
                                b.span,
                                format!(
                                    "Canvas image request requires a {} field named `{field}`",
                                    ty.name()
                                ),
                            );
                        }
                    }
                }
                "canvas-request-sources" => validate_canvas_snapshot_source(scope, outer, b.span)?,
                _ => validate_canvas_commands(scope, outer, b.span)?,
            }
            lowered.push(LoweredMember::Binding(ir::Binding {
                initial: b.initial,
                name: b.name.clone(),
                value,
                span: b.span,
            }));
            return Ok(true);
        }
        if kind == "StandardTableView" && b.name == "columns-model" {
            // Lowered together with the row schema from the model binding.
            return Ok(true);
        }
        if kind == "StandardTableView" && b.name == "model" {
            let value = expression(&b.value, scope, owner)?;
            let Type::RecordList(name) = &value.ty else {
                return fail(b.span, "StandardTableView model requires a record list");
            };
            let mut editable = false;
            for member in members {
                if let Member::Binding(field) = member
                    && field.name == "row-header-field"
                {
                    check_table_display_field(field, &scope.records, name, "row-header-field")?;
                }
                let Member::Element(column) = member else {
                    continue;
                };
                if column.ty != "TableColumn" {
                    continue;
                }
                check_standard_column(column, &scope.records, name)?;
                editable |= column.members.iter().any(|member| {
                            matches!(member, Member::Binding(binding) if binding.name == "editable")
                        });
            }
            if let Some(columns) = named_binding(members, "columns-model") {
                editable |= lower_model_columns(columns, name, scope, owner, lowered)?;
            }
            if editable {
                let ExprKind::Reference(reference) = &b.value.kind else {
                    return fail(b.span, "editable columns require a writable model property");
                };
                scope.property(owner, reference, true, b.value.span)?;
            }
            lowered.push(LoweredMember::Binding(ir::Binding {
                initial: b.initial,
                name: b.name.clone(),
                value,
                span: b.span,
            }));
            return Ok(true);
        }
        if kind == "StandardListView" && b.name == "model" {
            let value = expression(&b.value, scope, owner)?;
            match &value.ty {
                Type::StringList if text_role.is_none() => {}
                Type::RecordList(name) => {
                    let field = text_role.unwrap_or("text");
                    if record_field_type(&scope.records, name, field) != Some(Type::String) {
                        return fail(
                            b.span,
                            format!(
                                "StandardListView model requires a string field named `{field}`"
                            ),
                        );
                    }
                }
                Type::StringList => {
                    return fail(b.span, "StandardListView text-role requires a record model");
                }
                _ => {
                    return fail(
                        b.span,
                        "StandardListView model requires [string] or a record list",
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
        Ok(false)
    }
    fn lower_property(
        self,
        b: &'a ast::Binding,
        scope: &Scope<'_>,
        lowered: &mut Vec<LoweredMember<'a>>,
    ) -> Result<()> {
        let Self {
            source_kind,
            kind,
            owner,
            instance,
            secondary_content,
            combo,
            ..
        } = self;
        let placement = if instance && !secondary_content {
            layout_item_property(&b.name)
        } else {
            None
        };
        let ty = if b.name == "current-value"
            && let Some(combo) = &combo
        {
            combo.value_type.clone()
        } else if let Some(ty) = &placement {
            ty.clone()
        } else if instance {
            let (_, ty) = scope.property(owner, &format!("self.{}", b.name), false, b.span)?;
            if let Some(declaration) = scope.owners[owner].properties.get(b.name.as_str()) {
                if !matches!(declaration.visibility.as_str(), "in" | "in-out")
                    || declaration.mode == ast::PropertyMode::Formula
                {
                    return fail(b.span, format!("property `{}` is read-only", b.name));
                }
                scope.reference(b.span, &b.name, 0, declaration.span, &b.name);
            }
            ty
        } else {
            builtin_property(source_kind, &b.name).ok_or_else(|| Diagnostic {
                span: b.span,
                message: format!("unknown property `{}.{}`", kind, b.name),
            })?
        };
        let value = if let Some(value) = anchor_reference(&b.name, &b.value, scope, owner)? {
            value
        } else if relative_size(kind, &b.name, &ty) {
            let value = expression(&b.value, scope, owner)?;
            if value.ty == Type::Percent {
                value
            } else {
                coerce(value, ty)?
            }
        } else {
            expression_as(&b.value, scope, owner, ty)?
        };
        if kind == "StackView" && b.name == "initial-page" {
            scope.check_stack_route(owner, &value)?;
        }
        if kind == "Area2D"
            && b.name == "area-shape"
            && value.op == "literal"
            && !serde_json::from_str::<String>(&value.value).is_ok_and(|name| {
                builtins::AREA_2D_SHAPES
                    .iter()
                    .any(|(shape, _)| *shape == name)
            })
        {
            return fail(
                b.value.span,
                "Area2D area-shape requires rectangle, ellipse, or capsule",
            );
        }
        if kind == "TreeRow"
            && matches!(b.name.as_str(), "key" | "parent-key")
            && !scope.repeat_source.as_ref().is_some_and(|repeat| {
                value.op == "get_field" && is_record_projection(&value, &repeat.item)
            })
        {
            return fail(
                b.span,
                format!(
                    "TreeRow {} requires an integer field of the repeated record",
                    b.name
                ),
            );
        }
        if b.name == "cross-axis-alignment" && value.op == "literal" && value.value == "auto" {
            return fail(b.span, "`auto` is only valid for cross-axis-self-alignment");
        }
        let binding = ir::Binding {
            initial: b.initial,
            name: b.name.clone(),
            value,
            span: b.span,
        };
        lowered.push(if placement.is_some() {
            LoweredMember::InstanceLayout(binding)
        } else {
            LoweredMember::Binding(binding)
        });
        Ok(())
    }
}
