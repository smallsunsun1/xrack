//! Index component members and visual bindings before emitting methods.

use super::*;

impl<'a> Generator<'a> {
    pub(super) fn declared_callbacks(
        &self,
        component: OperationRef<'a>,
    ) -> Vec<(&'a str, OperationRef<'a>)> {
        children(component, "xr.callback")
            .map(|callback| ("root", callback))
            .chain(self.elements.iter().flat_map(|(&key, &element)| {
                children(element, "xr.callback").map(move |callback| (key, callback))
            }))
            .collect()
    }

    pub(super) fn index(
        &mut self,
        op: OperationRef<'a>,
        enclosing_repeat: Option<OperationRef<'a>>,
    ) -> Result<(), String> {
        if self.empty_repeat(op) {
            return Ok(());
        }
        let repeat = children(op, "xr.repeat").next().or(enclosing_repeat);
        match op.name() {
            "xr.instance" => {
                if repeat.is_none() {
                    self.instances.insert(element_key(op)?, op);
                }
                if children(op, "xr.callback").next().is_some() {
                    self.instance_handlers.push((op, repeat));
                }
            }
            "xr.element" => {
                let key = element_key(op)?;
                if repeat.is_some() && op.item_kind().is_some_and(ItemKind::is_push_button) {
                    self.repeated_buttons.insert(key);
                }
                self.elements.insert(key, op);
                if navigation_selects_by_value(op)
                    || repeated_navigation_page(op).is_some()
                    || op.item_kind() == Some(ItemKind::StackLayout)
                {
                    self.navigation_read_groups.insert(key);
                }
                if repeat.is_none()
                    && matches!(
                        op.require_item_kind(),
                        Ok(ItemKind::TouchArea | ItemKind::CustomItem)
                    )
                {
                    self.pointer_targets.insert(key);
                }
                if op.require_item_kind() == Ok(ItemKind::CustomItem) {
                    self.geometry_targets.insert(key);
                    self.focus_targets.insert(key);
                }
                if matches!(
                    op.require_item_kind(),
                    Ok(ItemKind::TableView | ItemKind::StandardTableView)
                ) && table_option_configured(op, "edit-on-tab")
                {
                    self.viewport_targets.insert(key);
                }
                if op.require_item_kind() == Ok(ItemKind::Flickable)
                    && children(op, "xr.bind")
                        .any(|bind| bind.attr("name") == Ok("bounds-behavior"))
                {
                    self.viewport_targets.insert(key);
                }
                if let Some(slot) = empty_state(op) {
                    self.view_empty_state_owners.insert(element_key(slot)?, key);
                    self.view_count_targets.insert(key);
                }
                if row_height_binding(op).is_some() {
                    self.row_height_views.insert(key);
                }
                if children(op, "xr.bind")
                    .any(|binding| binding.attr("name") == Ok("section-field"))
                {
                    self.sectioned_lists.insert(key);
                }
                if let Some(header) = children(op, "xr.element")
                    .find(|child| child.item_kind() == Some(ItemKind::SectionHeader))
                {
                    self.section_headers.insert(key, header);
                }
                if let Some(option) = children(op, "xr.element").find(|child| {
                    matches!(
                        child.item_kind(),
                        Some(
                            ItemKind::ComboOption
                                | ItemKind::TumblerOption
                                | ItemKind::PathViewOption
                        )
                    )
                }) {
                    self.combo_options.insert(key, option);
                }
                if viewport_bindings(op).next().is_some() {
                    self.viewport_targets.insert(key);
                    self.bound_viewports.push(op);
                    for property in viewport_bindings(op) {
                        if control_link(op, property).is_none() {
                            self.unlinked_controls.push((key, property, Type::Length));
                        }
                    }
                }
                if children(op, "xr.handler")
                    .any(|handler| matches!(handler.attr("name"), Ok("scrolled" | "flicked")))
                {
                    self.viewport_targets.insert(key);
                    self.scroll_observers.insert(key);
                }
                if children(op, "xr.bind")
                    .any(|binding| binding.attribute("name") == Some("pull-to-refresh"))
                    || children(op, "xr.handler")
                        .any(|handler| handler.attribute("name") == Some("refresh-requested"))
                {
                    self.viewport_targets.insert(key);
                }
                if has_editing_finished(op)
                    || children(op, "xr.bind").any(|bind| {
                        matches!(
                            bind.attr("name"),
                            Ok("persistent-selection" | "game-actions")
                        )
                    })
                    || children(op, "xr.handler").any(|handler| {
                        handler
                            .attribute("name")
                            .is_some_and(xrack_runtime::is_focus_handler)
                    })
                {
                    self.focus_targets.insert(key);
                }
                if matches!(
                    op.item_kind(),
                    Some(ItemKind::Button | ItemKind::ToolButton | ItemKind::RoundButton)
                ) && children(op, "xr.handler").any(|handler| {
                    matches!(
                        handler.attribute("name"),
                        Some("pressed" | "released" | "canceled")
                    )
                }) {
                    self.button_press_targets.insert(key);
                }
                if let Some(combo) = RecordComboRef::from_operation(op)? {
                    self.record_combos.insert(key, combo);
                }
                if let Some((_, ty)) = op.item_kind().and_then(picker_value) {
                    self.picker_popups.push((key, ty));
                }
                if matches!(
                    op.require_item_kind(),
                    Ok(ItemKind::TableView | ItemKind::StandardTableView)
                ) {
                    self.tables.push(op);
                }
                if op.require_item_kind() == Ok(ItemKind::StandardTableView) {
                    self.standard_tables
                        .insert(key, StandardTableRef::from_operation(op)?);
                }
                if op.require_item_kind() == Ok(ItemKind::SplitView) {
                    self.splits.push(key);
                }
                if op.require_item_kind() == Ok(ItemKind::TreeView) {
                    self.trees.insert(key, TreeViewRef::from_operation(op)?);
                }
                if op.require_item_kind() == Ok(ItemKind::StackView) {
                    self.stacks.insert(key, op);
                }
                if op.require_item_kind() == Ok(ItemKind::Action) {
                    self.actions.insert(key, op);
                }
                if op.require_item_kind() == Ok(ItemKind::AnimatedImage) {
                    self.animated_images.push(op);
                }
                if matches!(
                    op.item_kind(),
                    Some(ItemKind::MediaPlayer | ItemKind::SoundEffect)
                ) {
                    self.media_players.push(op);
                }
                if matches!(
                    op.require_item_kind(),
                    Ok(ItemKind::Timer | ItemKind::FrameAnimation | ItemKind::GameClock)
                ) {
                    self.timers.push(op);
                }
                if op.require_item_kind() == Ok(ItemKind::MeshLoader3D) {
                    self.mesh_loaders.push(op);
                }
                if native_dialog(op) {
                    self.native_dialogs.push(op);
                }
                if op.require_item_kind() == Ok(ItemKind::SecondaryWindow) {
                    self.secondary_windows.push(op);
                }
                if op.require_item_kind() == Ok(ItemKind::PopupWindow) {
                    self.popups.push(op);
                }
                for (property, ty) in controlled_properties(op) {
                    if op.require_item_kind() != Ok(ItemKind::Action)
                        && control_link(op, property).is_none()
                        && !(repeat.is_some() && has_repeated_check_state(op))
                    {
                        self.unlinked_controls.push((key, property, ty));
                    }
                }
                self.element_properties
                    .extend(children(op, "xr.property").map(|p| (key, p)));
            }
            _ => {}
        }
        for child in op.children() {
            match child.name() {
                "xr.element" | "xr.instance" => self.index(child, repeat)?,
                "xr.focus_target" => {
                    self.focus_targets.insert(child.attr("target")?);
                }
                "xr.focus_read" | "xr.game_action_read" => {
                    self.focus_targets.insert(child.attr("owner")?);
                }
                "xr.button_pressed" => {
                    self.button_press_targets.insert(child.attr("owner")?);
                }
                "xr.button_checked" => {
                    self.button_checked_targets.insert(child.attr("owner")?);
                }
                "xr.toggle_state_read" => {
                    self.toggle_state_targets.insert(child.attr("owner")?);
                }
                "xr.numeric_value_read" => {
                    self.numeric_read_targets
                        .insert((child.attr("owner")?, child.attr("value")?));
                }
                "xr.combo_state_read" => {
                    self.combo_state_targets
                        .insert((child.attr("owner")?, child.attr("value")?));
                }
                "xr.combo_popup_read" => {
                    self.combo_popup_targets.insert(child.attr("owner")?);
                }
                "xr.range_position_read" => {
                    self.range_position_targets
                        .entry(child.attr("owner")?)
                        .or_default()
                        .insert(child.attr("value")?);
                }
                "xr.radio_checked" => {
                    self.radio_read_groups.insert(child.attr("value")?);
                }
                "xr.navigation_active" => {
                    self.navigation_read_groups.insert(child.attr("value")?);
                }
                "xr.text_selection_read" | "xr.text_command_available" => {
                    self.index_editor_state(child)?;
                }
                "xr.text_accepts" | "xr.text_validity" => {
                    self.text_validation_targets
                        .insert((child.attr("owner")?, child.name() == "xr.text_validity"));
                }
                "xr.view_count" => {
                    self.view_count_targets.insert(child.attr("owner")?);
                }
                "xr.list_selection_read" => {
                    let owner = child.attr("owner")?;
                    self.list_selection_targets.insert(owner);
                    self.view_count_targets.insert(owner);
                }
                "xr.table_selection_read" | "xr.list_row_selected" => {
                    self.list_selection_info_targets
                        .insert(child.attr("owner")?);
                }
                "xr.viewport_read" | "xr.flick_motion_read" => {
                    self.viewport_targets.insert(child.attr("owner")?);
                }
                "xr.scroll_target" => {
                    self.viewport_targets.insert(child.attr("target")?);
                }
                "xr.scene_view_query" => {
                    let owner = child.attr("owner")?;
                    self.geometry_targets.insert(owner);
                    let method = child.attr("value")?;
                    if method == "render-stats" {
                        self.render_stats_targets.insert(owner);
                    } else {
                        self.scene_view_targets.insert(owner);
                        if xrack_syntax::builtins::scene_view_reads_item_sources(method) {
                            self.scene_item_targets.insert(owner);
                        }
                    }
                }
                "xr.camera_2d_query" => {
                    let owner = child.attr("owner")?;
                    self.geometry_targets.insert(owner);
                    self.camera_2d_targets.insert(owner);
                }
                "xr.spatial_pose_query" => {
                    let owner = child.attr("owner")?;
                    self.geometry_targets.insert(owner);
                    self.spatial_pose_targets.insert(owner);
                }
                "xr.geometry_read" | "xr.trigger_3d_read" => {
                    self.register_geometry_read(child)?;
                }
                "xr.area_2d_read" => {
                    self.area_2d_targets.insert(child.attr("owner")?);
                }
                "xr.scroll_control_read" if observed_scroll_read(child) => {
                    self.geometry_targets.insert(child.attr("owner")?);
                }
                "xr.callback" | "xr.handler" | "xr.clipboard_paste" => {
                    let mut effects: Vec<_> = child.children().collect();
                    while let Some(effect) = effects.pop() {
                        effects.extend(effect.children());
                        match effect.name() {
                            "xr.focus_command" => {
                                self.focus_targets.insert(effect.attr("target")?);
                            }
                            "xr.button_click" => {
                                let owner = effect.attr("owner")?;
                                self.focus_targets.insert(owner);
                                self.button_press_targets.insert(owner);
                                if effect.attribute("animated") == Some("true") {
                                    self.button_animation_targets.insert(owner);
                                }
                            }
                            "xr.focus_read" | "xr.game_action_read" | "xr.text_command" => {
                                self.focus_targets.insert(effect.attr("owner")?);
                            }
                            "xr.button_pressed" => {
                                self.button_press_targets.insert(effect.attr("owner")?);
                            }
                            "xr.button_checked" => {
                                self.button_checked_targets.insert(effect.attr("owner")?);
                            }
                            "xr.toggle_state_read" => {
                                self.toggle_state_targets.insert(effect.attr("owner")?);
                            }
                            "xr.numeric_value_read" => {
                                self.numeric_read_targets
                                    .insert((effect.attr("owner")?, effect.attr("value")?));
                            }
                            "xr.combo_state_read" => {
                                self.combo_state_targets
                                    .insert((effect.attr("owner")?, effect.attr("value")?));
                            }
                            "xr.combo_popup_read" => {
                                self.combo_popup_targets.insert(effect.attr("owner")?);
                            }
                            "xr.range_position_read" => {
                                self.range_position_targets
                                    .entry(effect.attr("owner")?)
                                    .or_default()
                                    .insert(effect.attr("value")?);
                            }
                            "xr.radio_checked" => {
                                self.radio_read_groups.insert(effect.attr("value")?);
                            }
                            "xr.navigation_active" => {
                                self.navigation_read_groups.insert(effect.attr("value")?);
                            }
                            "xr.text_selection_read" | "xr.text_command_available" => {
                                self.index_editor_state(effect)?;
                            }
                            "xr.text_accepts" | "xr.text_validity" => {
                                self.text_validation_targets.insert((
                                    effect.attr("owner")?,
                                    effect.name() == "xr.text_validity",
                                ));
                            }
                            "xr.viewport_read"
                            | "xr.scroll_command"
                            | "xr.flick_motion_read"
                            | "xr.cancel_flick"
                            | "xr.return_to_bounds" => {
                                let owner = effect.attr("owner")?;
                                let method = effect
                                    .attribute("method")
                                    .and_then(xrack_runtime::ScrollCommandMethod::parse);
                                if method.is_none_or(|method| method.bar_step().is_none()) {
                                    self.viewport_targets.insert(owner);
                                }
                                if effect.name() == "xr.scroll_command"
                                    && let Some(method) = method
                                {
                                    if method.uses_source_row() {
                                        self.source_scroll_targets.insert(owner);
                                    }
                                    if method.uses_business_key() {
                                        self.key_scroll_targets.insert(owner);
                                    }
                                }
                            }
                            "xr.view_count" => {
                                self.view_count_targets.insert(effect.attr("owner")?);
                            }
                            "xr.list_selection_read" => {
                                let owner = effect.attr("owner")?;
                                self.list_selection_targets.insert(owner);
                                self.view_count_targets.insert(owner);
                            }
                            "xr.table_selection_read" | "xr.list_row_selected" => {
                                self.list_selection_info_targets
                                    .insert(effect.attr("owner")?);
                            }
                            "xr.table_selection_command" => {
                                self.list_selection_command_targets
                                    .insert(effect.attr("owner")?);
                            }
                            "xr.scene_view_query" => {
                                let owner = effect.attr("owner")?;
                                self.geometry_targets.insert(owner);
                                let method = effect.attr("value")?;
                                if method == "render-stats" {
                                    self.render_stats_targets.insert(owner);
                                } else {
                                    self.scene_view_targets.insert(owner);
                                    if xrack_syntax::builtins::scene_view_reads_item_sources(method)
                                    {
                                        self.scene_item_targets.insert(owner);
                                    }
                                }
                            }
                            "xr.camera_2d_query" => {
                                let owner = effect.attr("owner")?;
                                self.geometry_targets.insert(owner);
                                self.camera_2d_targets.insert(owner);
                            }
                            "xr.spatial_pose_query" => {
                                let owner = effect.attr("owner")?;
                                self.geometry_targets.insert(owner);
                                self.spatial_pose_targets.insert(owner);
                            }
                            "xr.geometry_read" | "xr.trigger_3d_read" => {
                                self.register_geometry_read(effect)?;
                            }
                            "xr.area_2d_read" => {
                                self.area_2d_targets.insert(effect.attr("owner")?);
                            }
                            "xr.scene_touch" | "xr.scene_hit_touch" => {
                                self.geometry_targets.insert(effect.attr("owner")?);
                            }
                            "xr.position_child" => {
                                self.viewport_targets.insert(effect.attr("owner")?);
                                self.geometry_targets.insert(effect.attr("target")?);
                            }
                            "xr.scroll_control_read" if observed_scroll_read(effect) => {
                                self.geometry_targets.insert(effect.attr("owner")?);
                            }
                            _ => {}
                        }
                    }
                }
                "xr.bind" | "xr.layout_bind" | "xr.show_if"
                    if self.use_visual_plan
                        && matches!(
                            VisualCacheGroup::for_binding(child),
                            Some(VisualCacheGroup::RepeatInvariant(_))
                        ) =>
                {
                    self.repeat_invariants.push(child);
                }
                _ if self.use_visual_plan => {
                    if let Some(group) = VisualCacheGroup::for_subexpression(child) {
                        self.repeat_subexpressions.push((group, child));
                    }
                }
                _ => {}
            }
        }
        Ok(())
    }

    fn index_editor_state(&mut self, read: OperationRef<'a>) -> Result<(), String> {
        let owner = read.attr("owner")?;
        self.focus_targets.insert(owner);
        if read.name() == "xr.text_selection_read" {
            self.text_selection_targets.insert(owner);
        } else {
            self.text_command_targets.insert(owner);
        }
        Ok(())
    }

    pub(super) fn operand(
        &self,
        op: OperationRef<'a>,
        index: usize,
    ) -> Result<OperationRef<'a>, String> {
        let value = op
            .operand(index)
            .ok_or_else(|| format!("{} missing operand {index}", op.name()))?;
        value
            .defining_operation()
            .ok_or_else(|| format!("{} operand {index} is a block argument", op.name()))
    }

    pub(super) fn index_visual_bindings(
        &self,
        element: OperationRef<'a>,
        scope: &mut VisualScope<'a>,
        next: &mut usize,
        loader: Option<(&'a str, usize)>,
    ) -> Result<(), String> {
        if self.static_subtree(element) || self.empty_repeat(element) {
            return Ok(());
        }
        if let Some(repeat) = children(element, "xr.repeat").next() {
            let model = value_type(self.operand(repeat, 0)?)?;
            if model.repeat_item().is_none() {
                return Err("repeat requires a supported model".into());
            }
            let key = element_key(element)?;
            let uses_row_identity =
                xrack_mlir::repeat_uses_row_identity(element, self.use_visual_plan);
            let mut row = VisualScope {
                mounted_row: uses_row_identity,
                row_index: Some(*next),
                ..VisualScope::default()
            };
            *next += 1;
            self.index_visual_element(element, &mut row, next)?;
            let mut delegates = Vec::new();
            row_delegate_paths(element, &mut Vec::new(), &mut delegates);
            for (slot, (_, delegate)) in delegates.iter().enumerate() {
                row.row_delegates.insert(element_key(*delegate)?, slot);
            }
            scope.repeats.insert(
                key,
                RepeatScope {
                    model,
                    row,
                    delegates,
                    loader,
                    table: element.require_item_kind() == Ok(ItemKind::TableRow),
                    uses_row_identity,
                },
            );
        } else {
            self.index_visual_element(element, scope, next)?;
        }
        Ok(())
    }

    fn index_visual_element(
        &self,
        element: OperationRef<'a>,
        scope: &mut VisualScope<'a>,
        next: &mut usize,
    ) -> Result<(), String> {
        if scope.row_index.is_some() && has_repeated_check_state(element) {
            scope.row_checks.insert(element_key(element)?, element);
        }
        for binding in indexed_visual_bindings(element) {
            self.index_visual_binding(binding, scope)?;
        }
        let loader = element
            .item_kind()
            .is_some_and(ItemKind::is_component_loader)
            .then(|| element_key(element))
            .transpose()?;
        if let Some(owner) = loader {
            scope.loaders.insert(owner);
            if children(element, "xr.bind").any(|bind| bind.attribute("name") == Some("source-url"))
            {
                scope.external_loaders.insert(owner);
            }
        }
        for child in children(element, "xr.element").filter(|child| {
            matches!(
                child.item_kind(),
                Some(ItemKind::Repeater3D | ItemKind::Loader3D)
            )
        }) {
            self.index_visual_element(child, scope, next)?;
        }
        for (index, child) in scene_children(element).enumerate() {
            self.index_visual_bindings(child, scope, next, loader.map(|owner| (owner, index)))?;
        }
        Ok(())
    }

    pub(super) fn index_visual_binding(
        &self,
        binding: OperationRef<'a>,
        scope: &mut VisualScope<'a>,
    ) -> Result<(), String> {
        if let Some(definition) = visual_cache_operand(binding, self.use_visual_plan) {
            let key = self.visual_cache_key(binding);
            if !key.uses_component_scope() || scope.row_index.is_none() {
                scope.index_value(key, definition)?;
            }
        }
        Ok(())
    }

    #[expect(clippy::expect_used, reason = "the verified binding has one operand")]
    fn visual_cache_key(&self, binding: OperationRef<'a>) -> VisualCacheKey<'a> {
        VisualCacheKey::for_binding(binding, self.use_visual_plan)
            .expect("verified binding operand")
    }

    pub(super) fn scene_record_fields(&self, ty: &Type) -> &[Parameter] {
        let Type::RecordList(record) = ty else {
            return &[];
        };
        self.records.get(record.as_ref()).map_or(&[], Vec::as_slice)
    }

    pub(super) fn visual_value(
        &self,
        binding: OperationRef<'a>,
        scope: &VisualScope<'_>,
    ) -> Result<TokenStream, String> {
        self.visual_value_in(binding, scope, &quote!(self))
    }

    pub(super) fn visual_value_in(
        &self,
        binding: OperationRef<'a>,
        scope: &VisualScope<'_>,
        receiver: &TokenStream,
    ) -> Result<TokenStream, String> {
        let value = self.visual_expr_in(self.operand(binding, 0)?, scope, receiver)?;
        let key = self.visual_cache_key(binding);
        let cache = if key.uses_component_scope() {
            &self.visuals
        } else {
            scope
        };
        if let Some(&id) = cache.bindings.get(&key) {
            let field = visual_field(id);
            let receiver = cache.receiver_in(receiver);
            if matches!(key, VisualCacheKey::Initializer(_)) {
                Ok(quote!(#receiver.#field.get_once(|| #value)))
            } else {
                Ok(quote!(#receiver.#field.get(|| #value)))
            }
        } else {
            Ok(value)
        }
    }

    // Emit at the use site so bindings stay lazy and reads in each assignment
    // observe the mutations made by preceding statements.
    pub(super) fn expr(&self, op: OperationRef<'a>) -> Result<TokenStream, String> {
        self.expr_in(op, ExpressionContext::new(&quote!(self)))
    }

    pub(super) fn visual_expr(
        &self,
        op: OperationRef<'a>,
        scope: &VisualScope<'_>,
    ) -> Result<TokenStream, String> {
        self.visual_expr_in(op, scope, &quote!(self))
    }

    fn visual_expr_in(
        &self,
        op: OperationRef<'a>,
        scope: &VisualScope<'_>,
        receiver: &TokenStream,
    ) -> Result<TokenStream, String> {
        self.expr_in(
            op,
            ExpressionContext {
                receiver,
                repeat_parameters: scope.row_index.is_some(),
                hoist_repeat_subexpressions: scope.row_index.is_some(),
                row_toggle_owner: None,
                row_context: false,
                combo_option: scope.combo_option,
            },
        )
    }

    fn register_geometry_read(&mut self, op: OperationRef<'a>) -> Result<(), String> {
        let owner = op.attr("owner")?;
        let property = op.attr("value")?;
        self.geometry_targets.insert(owner);
        if property == "screen-center" {
            self.camera_2d_targets.insert(owner);
        } else if xrack_syntax::builtins::scene_texture_size_axis(property).is_some() {
            self.scene_texture_size_targets.insert(owner);
        } else if let Some(bounds) = SpatialBoundsProperty::from_name(property) {
            self.spatial_bounds_targets
                .entry(owner)
                .or_default()
                .insert(bounds);
        } else if xrack_syntax::builtins::scene_node_pose_property(property).is_some() {
            self.spatial_pose_targets.insert(owner);
        } else if xrack_syntax::builtins::character_state_property(property).is_some()
            || xrack_syntax::builtins::trigger_occupancy_property(property).is_some()
        {
            self.physics_body_targets.insert(owner);
        }
        Ok(())
    }
}
