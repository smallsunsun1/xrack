use super::*;

impl<'a> Scope<'a> {
    pub(super) fn check_group_read(&self, reference: &str, span: Span) -> Result<Option<ir::Expr>> {
        let Some((owner, "check-state")) = reference.split_once('.') else {
            return Ok(None);
        };
        let Some(group) = self
            .owners
            .get(owner)
            .filter(|group| group.kind == "ButtonGroup")
        else {
            return Ok(None);
        };
        if !crate::builtin_schema::ItemContext::group(non_exclusive_group(group.members))
            .permits_read(ItemKind::ButtonGroup, "check-state")
        {
            return fail(span, "ButtonGroup check-state requires exclusive: false");
        }
        Ok(Some(ir::Expr {
            value: "check-state".into(),
            owner: Some(owner.into()),
            ..ir::Expr::operation("check_group_read", Type::CheckState, vec![], span)
        }))
    }

    pub(super) fn action_group_read(
        &self,
        current: &str,
        reference: &str,
        span: Span,
    ) -> Result<Option<ir::Expr>> {
        let Some((owner, "current-value")) = reference.split_once('.') else {
            return Ok(None);
        };
        let owner = self.receiver(current, owner).unwrap_or(owner);
        let Some(group) = self
            .owners
            .get(owner)
            .filter(|group| group.kind == "ActionGroup")
        else {
            return Ok(None);
        };
        if !crate::builtin_schema::ItemContext::group(non_exclusive_group(group.members))
            .permits_read(ItemKind::ActionGroup, "current-value")
        {
            return fail(
                span,
                "ActionGroup current-value requires an exclusive group",
            );
        }
        Ok(Some(ir::Expr {
            op: "action_group_read".into(),
            owner: Some(owner.into()),
            value: "current-value".into(),
            ty: Type::String,
            args: vec![],
            span,
        }))
    }

    pub(super) fn window_read(
        &self,
        current: &str,
        reference: &str,
        span: Span,
    ) -> Option<ir::Expr> {
        let (owner, name) = self
            .member_owner(current, reference, "property", span, |element, name| {
                element.properties.contains_key(name)
                    || is_window(&element.kind)
                        && (window_status_property(name)
                            || window_observed_property(name).is_some())
            })
            .ok()?;
        if owner != "root" || !is_window(&self.owners[owner].kind) {
            return None;
        }
        let (op, ty) = if window_status_property(name) {
            ("window_read", Type::Bool)
        } else {
            if self.owners[owner].properties.contains_key(name) {
                return None;
            }
            let op = if name == builtins::APPLICATION_STATE_PROPERTY {
                "window_application_state"
            } else {
                "window_geometry_read"
            };
            (op, window_observed_property(name)?)
        };
        Some(ir::Expr {
            value: name.into(),
            ..ir::Expr::operation(op, ty, vec![], span)
        })
    }

    pub(super) fn mesh_loader_read(
        &self,
        current: &str,
        reference: &str,
        span: Span,
    ) -> Option<ir::Expr> {
        let (owner, property) = reference.split_once('.')?;
        let owner = self.receiver(current, owner).unwrap_or(owner);
        let ty = builtins::mesh_loader_output_type(&self.owners.get(owner)?.kind, property)?;
        let inputs = if matches!(property, "scene-model" | "world-bounds") {
            builtins::SCENE_MOUNT_PROPERTIES
                .iter()
                .map(|(name, ty)| {
                    ir::Expr::read(
                        ir::PropertyRef {
                            owner: owner.into(),
                            name: (*name).into(),
                        },
                        ty.clone(),
                        span,
                    )
                })
                .collect()
        } else {
            Vec::new()
        };
        Some(ir::Expr {
            owner: Some(owner.into()),
            value: property.into(),
            ..ir::Expr::operation("mesh_loader_read", ty, inputs, span)
        })
    }

    pub(super) fn native_dialog_read(
        &self,
        current: &str,
        reference: &str,
        span: Span,
    ) -> Option<ir::Expr> {
        let (owner, property) = reference.split_once('.')?;
        let owner = self.receiver(current, owner).unwrap_or(owner);
        let ty = native_dialog_property(&self.owners.get(owner)?.kind, property)?;
        Some(ir::Expr {
            owner: Some(owner.into()),
            value: property.into(),
            ..ir::Expr::operation("native_dialog_read", ty, vec![], span)
        })
    }

    pub(super) fn focus_read(
        &self,
        current: &str,
        reference: &str,
        span: Span,
    ) -> Result<Option<ir::Expr>> {
        let Ok((owner, property)) =
            self.member_owner(current, reference, "property", span, |element, name| {
                element.properties.contains_key(name)
                    || focus_property(&element.kind, name)
                    || text_selection_property(&element.kind, name).is_some()
                    || text_command_property(&element.kind, name)
                    || combo_popup_property(&element.kind, name).is_some()
            })
        else {
            return Ok(None);
        };
        let mut element = &self.owners[owner];
        if element.instance {
            return Ok(None);
        }
        let (op, ty) = if let Some(ty) = combo_popup_property(&element.kind, property) {
            ("combo_popup_read", ty)
        } else if let Some(ty) = text_selection_property(&element.kind, property) {
            ("text_selection_read", ty)
        } else if text_command_property(&element.kind, property) {
            ("text_command_available", Type::Bool)
        } else if property == "pressed" && focus_property(&element.kind, property) {
            ("button_pressed", Type::Bool)
        } else if focus_property(&element.kind, property) {
            ("focus_read", Type::Bool)
        } else {
            return Ok(None);
        };
        let property = if element.kind == "RadioGroup" && property == "has-focus" {
            "focus-within"
        } else {
            property
        };
        loop {
            if element.repeated {
                return fail(
                    span,
                    "focus bindings on repeated elements require a component delegate",
                );
            }
            let Some(parent) = &element.parent else {
                break;
            };
            element = &self.owners[parent];
        }
        Ok(Some(ir::Expr {
            op: op.into(),
            owner: Some(owner.into()),
            value: property.into(),
            ty,
            args: Vec::new(),
            span,
        }))
    }

    pub(super) fn control_state_read(
        &self,
        current: &str,
        reference: &str,
        span: Span,
    ) -> Result<Option<ir::Expr>> {
        let Ok((owner, property)) =
            self.member_owner(current, reference, "property", span, |element, name| {
                element.properties.contains_key(name)
                    || button_checked_property(&element.kind, name)
                    || radio_checked_property(&element.kind, name)
                    || navigation_active_property(&element.kind, name)
                    || builtins::navigation_group(&element.kind)
                        && matches!(name, "current-index" | "count")
                    || element.kind == "StackLayout" && name == "active-index"
                    || toggle_state_property(&element.kind, name).is_some()
                    || numeric_control_property(&element.kind, name).is_some()
                    || combo_state_property(&element.kind, name).is_some()
                    || range_position_property(&element.kind, name)
            })
        else {
            return Ok(None);
        };
        let element = &self.owners[owner];
        if element.instance {
            return Ok(None);
        }
        let (op, ty, value) = if button_checked_property(&element.kind, property) {
            ("button_checked", Type::Bool, property)
        } else if radio_checked_property(&element.kind, property) {
            if named_binding(element.members, "group").is_some() {
                ("button_checked", Type::Bool, property)
            } else if let Some(parent) = element.parent.as_deref() {
                ("radio_checked", Type::Bool, parent)
            } else {
                return Ok(None);
            }
        } else if navigation_active_property(&element.kind, property) {
            let Some(parent) = element.parent.as_deref() else {
                return Ok(None);
            };
            ("navigation_active", Type::Bool, parent)
        } else if builtins::navigation_group(&element.kind) && property == "count" {
            self.require_static_viewport(owner, span)?;
            ("navigation_count", Type::Int, property)
        } else if element.kind == "StackLayout" && property == "active-index" {
            self.require_static_viewport(owner, span)?;
            ("navigation_index", Type::Int, property)
        } else if builtins::navigation_group(&element.kind)
            && property == "current-index"
            && named_binding(element.members, "current-value").is_some()
        {
            self.require_static_viewport(owner, span)?;
            ("navigation_index", Type::Int, property)
        } else if let Some(ty) = toggle_state_property(&element.kind, property) {
            ("toggle_state_read", ty, property)
        } else if let Some(ty) = numeric_control_property(&element.kind, property) {
            ("numeric_value_read", ty, property)
        } else if let Some(mut ty) = combo_state_property(&element.kind, property) {
            let kind = ItemKind::from_name(&element.kind).unwrap_or(ItemKind::Other(""));
            let needs_record =
                !crate::builtin_schema::ItemContext::default().permits_read(kind, property);
            if property == "current-value" || needs_record {
                if !self.combo_type_stack.borrow_mut().insert(owner.into()) {
                    return fail(
                        span,
                        format!("cyclic {} model type dependency", element.kind),
                    );
                }
                let combo = record_combo(element.members, self, owner);
                self.combo_type_stack.borrow_mut().remove(owner);
                let combo = combo?;
                if needs_record && combo.is_none() {
                    if matches!(property, "current-index" | "count") {
                        return Ok(None);
                    }
                    return fail(
                        span,
                        format!("{property} requires a record {} model", element.kind),
                    );
                }
                if property == "current-value"
                    && let Some(combo) = combo
                {
                    ty = combo.value_type;
                }
            }
            if self.containing_repeat(owner).is_some() {
                return fail(
                    span,
                    format!(
                        "{} state on repeated controls requires a component delegate",
                        element.kind
                    ),
                );
            }
            ("combo_state_read", ty, property)
        } else if range_position_property(&element.kind, property) {
            if self.containing_repeat(owner).is_some() {
                return fail(
                    span,
                    "range positions on repeated controls require a component delegate",
                );
            }
            ("range_position_read", Type::Float, property)
        } else {
            return Ok(None);
        };
        self.require_control_row_scope(current, owner, span)?;
        Ok(Some(ir::Expr {
            owner: Some(owner.into()),
            value: value.into(),
            ..ir::Expr::operation(op, ty, vec![], span)
        }))
    }

    pub(super) fn containing_repeat<'b>(&'b self, owner: &'b str) -> Option<&'b str> {
        std::iter::successors(Some(owner), |key| self.owners[*key].parent.as_deref())
            .find(|key| self.owners[*key].repeated)
    }

    pub(super) fn require_control_row_scope(
        &self,
        current: &str,
        owner: &str,
        span: Span,
    ) -> Result<()> {
        if let Some(repeat) = self.containing_repeat(owner)
            && !std::iter::successors(Some(current), |key| self.owners[*key].parent.as_deref())
                .any(|key| key == repeat)
        {
            return fail(
                span,
                "state of a repeated control requires its own row scope",
            );
        }
        Ok(())
    }

    pub(super) fn require_static_viewport(&self, owner: &str, span: Span) -> Result<()> {
        let mut current = Some(owner);
        while let Some(key) = current {
            let element = &self.owners[key];
            if element.repeated {
                return fail(
                    span,
                    "viewport access on repeated elements requires a component delegate",
                );
            }
            current = element.parent.as_deref();
        }
        Ok(())
    }

    pub(super) fn require_writable_navigation_model(
        &self,
        owner: &str,
        span: Span,
        use_site: &str,
    ) -> Result<()> {
        let target = &self.owners[owner];
        let template = match target.kind.as_str() {
            "TabBar" => "TabButton",
            "TabWidget" => "Tab",
            "SwipeView" => "SwipePage",
            _ => return fail(span, "expected TabBar, TabWidget or SwipeView"),
        };
        let reference = target.members.iter().find_map(|member| match member {
            Member::Element(item) if item.ty == template => {
                item.repeat.as_ref().map(|repeat| &repeat.model)
            }
            _ => None,
        });
        let Some(ast::Expr {
            kind: ExprKind::Reference(model),
            span: model_span,
            ..
        }) = reference
        else {
            return fail(
                span,
                format!("{use_site} requires a repeated {template} over a writable list property"),
            );
        };
        let (_, ty) = self.property(owner, model, true, *model_span)?;
        if !matches!(
            ty,
            Type::IntList
                | Type::DateList
                | Type::StringList
                | Type::Hit3DList
                | Type::PhysicsContact3DList
                | Type::PhysicsHit3DList
                | Type::RecordList(_)
        ) {
            return fail(
                *model_span,
                format!("{use_site} requires a writable list property"),
            );
        }
        Ok(())
    }

    pub(super) fn gesture_read(
        &self,
        current: &str,
        reference: &str,
        span: Span,
    ) -> Result<Option<ir::Expr>> {
        let Some((id, name)) = reference.split_once('.') else {
            return Ok(None);
        };
        let owner = self.receiver(current, id).unwrap_or(id);
        let Some(element) = self.owners.get(owner).filter(|element| !element.instance) else {
            return Ok(None);
        };
        let metric = scale_rotate_property(&element.kind, name)
            .map(|ty| ("scale_rotate_read", ty))
            .or_else(|| swipe_property(&element.kind, name).map(|ty| ("swipe_read", ty)))
            .or_else(|| hover_property(&element.kind, name).map(|ty| ("hover_read", ty)))
            .or_else(|| touch_area_property(&element.kind, name).map(|ty| ("touch_area_read", ty)));
        let Some((op, ty)) = metric else {
            return Ok(None);
        };
        let mut ancestor = Some(owner);
        while let Some(key) = ancestor {
            let element = &self.owners[key];
            if element.repeated {
                return fail(
                    span,
                    "gesture reads in repeated elements require a component delegate",
                );
            }
            ancestor = element.parent.as_deref();
        }
        Ok(Some(ir::Expr {
            op: op.into(),
            owner: Some(owner.into()),
            value: name.into(),
            ty,
            args: vec![],
            span,
        }))
    }

    pub(super) fn scroll_control_read(
        &self,
        current: &str,
        reference: &str,
        span: Span,
    ) -> Result<Option<ir::Expr>> {
        let Some((id, name)) = reference.split_once('.') else {
            return Ok(None);
        };
        let owner = self.receiver(current, id).unwrap_or(id);
        let Some(element) = self.owners.get(owner).filter(|element| !element.instance) else {
            return Ok(None);
        };
        let kind = &element.kind;
        let ty = if scroll_state_property(kind, name) {
            Type::Bool
        } else if scroll_control(kind)
            && matches!(
                name,
                "position" | "size" | "visual-position" | "visual-size"
            )
        {
            Type::Float
        } else {
            return Ok(None);
        };
        self.require_static_viewport(owner, span)?;
        Ok(Some(ir::Expr {
            op: "scroll_control_read".into(),
            owner: Some(owner.into()),
            value: name.into(),
            ty,
            args: vec![],
            span,
        }))
    }

    pub(super) fn viewport_read(
        &self,
        current: &str,
        reference: &str,
        span: Span,
    ) -> Result<Option<ir::Expr>> {
        let Ok((owner, property)) =
            self.member_owner(current, reference, "property", span, |element, name| {
                element.properties.contains_key(name)
                    || viewport_property(&element.kind, name)
                    || view_count_property(&element.kind, name)
                    || list_selection_property(&element.kind, name)
                    || flick_motion_property(&element.kind, name).is_some()
            })
        else {
            return Ok(None);
        };
        let element = &self.owners[owner];
        if element.instance {
            return Ok(None);
        }
        let (op, ty) = if let Some(ty) = flick_motion_property(&element.kind, property) {
            ("flick_motion_read", ty)
        } else if list_selection_property(&element.kind, property) {
            ("list_selection_read", Type::Int)
        } else if view_count_property(&element.kind, property) {
            ("view_count", Type::Int)
        } else if viewport_property(&element.kind, property) {
            ("viewport_read", Type::Length)
        } else {
            return Ok(None);
        };
        self.require_static_viewport(owner, span)?;
        Ok(Some(ir::Expr {
            op: op.into(),
            owner: Some(owner.into()),
            value: property.into(),
            ty,
            args: Vec::new(),
            span,
        }))
    }

    pub(super) fn spatial_base(&self, initial_kind: &str) -> Option<ItemKind> {
        let mut kind = initial_kind;
        while let Some(base) = self
            .definitions
            .and_then(|definitions| definitions.get::<str>(kind))
        {
            kind = base.base.as_str();
        }
        ItemKind::from_name(kind)
    }

    pub(super) fn has_spatial_pose(&self, kind: &str) -> bool {
        self.spatial_base(kind)
            .is_some_and(builtins::scene_node_pose_owner)
    }

    fn inherited_spatial_pose_property(&self, kind: &str, name: &str) -> Option<Type> {
        spatial_pose_property_for(self.spatial_base(kind)?, name)
    }

    pub(super) fn geometry_read(
        &self,
        current: &str,
        reference: &str,
        span: Span,
    ) -> Result<Option<ir::Expr>> {
        let Ok((owner, name)) =
            self.member_owner(current, reference, "property", span, |scope, name| {
                scope.properties.contains_key(name)
                    || geometry_property_for(&scope.kind, name).is_some()
                    || self
                        .inherited_spatial_pose_property(&scope.kind, name)
                        .is_some()
            })
        else {
            return Ok(None);
        };
        let element = &self.owners[owner];
        if element.nonvisual {
            return Ok(None);
        }
        let text = ItemKind::from_name(&element.kind)
            .and_then(|kind| xrack_syntax::text_query::property(kind, name));
        let text_query = text.is_some();
        let Some(ty) = self
            .inherited_spatial_pose_property(&element.kind, name)
            .or(text)
            .or_else(|| geometry_property(name))
        else {
            return Ok(None);
        };
        if matches!(name, "available-width" | "available-height")
            && !content_geometry_owner(&element.kind)
        {
            return Ok(None);
        }
        if !geometry_owner(&element.kind) {
            return fail(span, "layout geometry requires a visual target");
        }
        if builtins::scene_texture_size_axis(name).is_some() && element.kind != "SceneView3D" {
            return Ok(None);
        }
        let mut ancestor = Some(owner);
        while let Some(key) = ancestor {
            let target = &self.owners[key];
            if target.repeated {
                return fail(
                    span,
                    "geometry reads on repeated elements require a component delegate",
                );
            }
            ancestor = target.parent.as_deref();
        }
        Ok(Some(ir::Expr {
            op: if text_query {
                "text_query"
            } else if builtins::trigger_occupancy_property(name).is_some() {
                "trigger_3d_read"
            } else {
                "geometry_read"
            }
            .into(),
            owner: Some(owner.into()),
            value: name.into(),
            ty,
            args: vec![],
            span,
        }))
    }

    pub(super) fn game_clock_read(
        &self,
        current: &str,
        reference: &str,
        span: Span,
    ) -> Option<ir::Expr> {
        let (owner, name) = self
            .member_owner(current, reference, "property", span, |element, name| {
                element.properties.contains_key(name)
                    || element.kind == "GameClock" && name == "tick"
            })
            .ok()?;
        let element = &self.owners[owner];
        (element.kind == "GameClock" && !element.instance && name == "tick").then(|| ir::Expr {
            op: "game_clock_read".into(),
            owner: Some(owner.into()),
            value: name.into(),
            ty: Type::Int,
            args: Vec::new(),
            span,
        })
    }

    pub(super) fn area_2d_read(
        &self,
        current: &str,
        reference: &str,
        span: Span,
    ) -> Result<Option<ir::Expr>> {
        let Ok((owner, name)) =
            self.member_owner(current, reference, "property", span, |element, name| {
                element.properties.contains_key(name)
                    || builtins::area_2d_occupancy_property(&element.kind, name).is_some()
            })
        else {
            return Ok(None);
        };
        let element = &self.owners[owner];
        if element.instance {
            return Ok(None);
        }
        let Some(ty) = builtins::area_2d_occupancy_property(&element.kind, name) else {
            return Ok(None);
        };
        let mut ancestor = Some(owner);
        while let Some(key) = ancestor {
            let target = &self.owners[key];
            if target.repeated {
                return fail(
                    span,
                    "Area2D occupancy on repeated elements requires a component delegate",
                );
            }
            ancestor = target.parent.as_deref();
        }
        Ok(Some(ir::Expr {
            op: "area_2d_read".into(),
            owner: Some(owner.into()),
            value: name.into(),
            ty,
            args: Vec::new(),
            span,
        }))
    }

    pub(super) fn table_selection_read(
        &self,
        current: &str,
        reference: &str,
        span: Span,
    ) -> Result<Option<ir::Expr>> {
        let Some((receiver, name)) = reference.rsplit_once('.') else {
            return Ok(None);
        };
        let owner = self.receiver(current, receiver).unwrap_or(receiver);
        let Some(element) = self.owners.get(owner).filter(|element| !element.instance) else {
            return Ok(None);
        };
        let Some(ty) = table_selection_property(&element.kind, name) else {
            return Ok(None);
        };
        let op = match (name, element.kind.as_str()) {
            ("selected-keys", "TreeView") => "tree_selection_keys",
            ("selected-keys", kind) if keyed_row_view(kind, element.members) => {
                "list_selection_keys"
            }
            ("selected-keys", _) => return fail(span, "selected-keys requires row-key-field"),
            _ => "table_selection_read",
        };
        self.require_static_viewport(owner, span)?;
        Ok(Some(ir::Expr {
            op: op.into(),
            owner: Some(owner.into()),
            value: name.into(),
            ty,
            args: Vec::new(),
            span,
        }))
    }

    pub(super) fn table_sort_read(
        &self,
        current: &str,
        reference: &str,
        span: Span,
    ) -> Result<Option<ir::Expr>> {
        let Some((receiver, name)) = reference.rsplit_once('.') else {
            return Ok(None);
        };
        let owner = self.receiver(current, receiver).unwrap_or(receiver);
        let Some(element) = self.owners.get(owner).filter(|element| !element.instance) else {
            return Ok(None);
        };
        let Some(ty) = table_sort_property(&element.kind, name) else {
            return Ok(None);
        };
        self.require_static_viewport(owner, span)?;
        Ok(Some(ir::Expr {
            op: "table_sort_read".into(),
            owner: Some(owner.into()),
            value: name.into(),
            ty,
            args: Vec::new(),
            span,
        }))
    }

    pub(super) fn table_history_read(
        &self,
        current: &str,
        reference: &str,
        span: Span,
    ) -> Result<Option<ir::Expr>> {
        let Some((receiver, name)) = reference.rsplit_once('.') else {
            return Ok(None);
        };
        let owner = self.receiver(current, receiver).unwrap_or(receiver);
        let Some(element) = self.owners.get(owner).filter(|element| !element.instance) else {
            return Ok(None);
        };
        let Some(ty) = table_history_property(&element.kind, name) else {
            return Ok(None);
        };
        self.require_static_viewport(owner, span)?;
        Ok(Some(ir::Expr {
            op: "table_history_read".into(),
            owner: Some(owner.into()),
            value: name.into(),
            ty,
            args: Vec::new(),
            span,
        }))
    }

    pub(super) fn stack_read(
        &self,
        current: &str,
        reference: &str,
        span: Span,
    ) -> Option<ir::Expr> {
        let (receiver, name) = reference.rsplit_once('.')?;
        let owner = self.receiver(current, receiver).unwrap_or(receiver);
        let element = self.owners.get(owner)?;
        let (stack, ty, args) = match element.kind.as_str() {
            "StackView" => (
                owner,
                ItemKind::StackView.declaration().read_only_type(name)?,
                Vec::new(),
            ),
            "StackPage" => (
                element.parent.as_deref()?,
                ItemKind::StackPage.declaration().read_only_type(name)?,
                vec![ir::Expr::literal(
                    Type::String,
                    string_literal_spelling(owner),
                    span,
                )],
            ),
            _ => return None,
        };
        Some(ir::Expr {
            op: "stack_read".into(),
            owner: Some(stack.into()),
            value: name.into(),
            ty,
            args,
            span,
        })
    }

    pub(super) fn text_validation(
        &self,
        current: &str,
        reference: &str,
        span: Span,
    ) -> Result<Option<ir::Expr>> {
        let Ok((owner, property)) =
            self.member_owner(current, reference, "property", span, |element, name| {
                element.properties.contains_key(name)
                    || (builtins::text_submission_editor(&element.kind)
                        && matches!(name, "acceptable-input" | "input-validity"))
            })
        else {
            return Ok(None);
        };
        let mut element = &self.owners[owner];
        if element.instance
            || !builtins::text_submission_editor(&element.kind)
            || !matches!(property, "acceptable-input" | "input-validity")
        {
            return Ok(None);
        }
        loop {
            if element.repeated {
                return fail(
                    span,
                    format!("{property} in a repetition requires a component delegate"),
                );
            }
            let Some(parent) = &element.parent else {
                break;
            };
            element = &self.owners[parent];
        }
        let (op, ty) = if property == "input-validity" {
            ("text_validity", Type::InputValidity)
        } else {
            ("text_accepts", Type::Bool)
        };
        Ok(Some(ir::Expr {
            owner: Some(owner.into()),
            value: property.into(),
            ..ir::Expr::operation(op, ty, vec![], span)
        }))
    }

    pub(super) fn media_read(
        &self,
        current: &str,
        reference: &str,
        span: Span,
    ) -> Option<ir::Expr> {
        let (receiver, name) = reference.rsplit_once('.')?;
        let owner = self.receiver(current, receiver).unwrap_or(receiver);
        let kind = &self.owners.get(owner)?.kind;
        Some(ir::Expr {
            op: "media_read".into(),
            owner: Some(owner.into()),
            value: name.into(),
            ty: media_object_read_type(kind, name)?,
            args: Vec::new(),
            span,
        })
    }

    pub(super) fn image_playback_read(
        &self,
        current: &str,
        reference: &str,
        span: Span,
    ) -> Option<ir::Expr> {
        let (receiver, name) = reference.rsplit_once('.')?;
        let owner = self.receiver(current, receiver).unwrap_or(receiver);
        if self.owners.get(owner)?.kind != "AnimatedImage" || !playback_property(name) {
            return None;
        }
        Some(ir::Expr {
            op: "image_playback_read".into(),
            owner: Some(owner.into()),
            value: name.into(),
            ty: Type::Int,
            args: Vec::new(),
            span,
        })
    }
}
