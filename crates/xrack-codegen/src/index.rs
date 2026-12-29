//! Index component members and visual bindings before emitting methods.

use super::*;
use xrack_syntax::property::PropertyId as Prop;

impl<'a> Generator<'a> {
    pub(super) fn declared_callbacks(
        &self,
        component: OperationRef<'a>,
    ) -> Vec<(&'a str, OperationRef<'a>)> {
        component
            .children_of(OperationKind::Callback)
            .map(|callback| ("root", callback))
            .chain(self.elements.iter().flat_map(|(&key, &element)| {
                element
                    .children_of(OperationKind::Callback)
                    .map(move |callback| (key, callback))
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
        let repeat = op
            .children_of(OperationKind::Repeat)
            .next()
            .or(enclosing_repeat);
        match op.kind() {
            OperationKind::Instance => {
                if repeat.is_none() {
                    self.instances.insert(element_key(op)?, op);
                }
                if op.children_of(OperationKind::Callback).next().is_some() {
                    self.instance_handlers.push((op, repeat));
                }
            }
            OperationKind::Element => {
                let key = element_key(op)?;
                if repeat.is_some() && op.item_kind().is_some_and(ItemKind::is_push_button) {
                    self.repeated_buttons.insert(key);
                }
                if xrack_mlir::has_combo_popup_content(op) {
                    self.combo_popup_targets.insert(key);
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
                    && op
                        .children_of(OperationKind::Bind)
                        .any(|bind| bind.property_id() == Some(Prop::BOUNDS_BEHAVIOR))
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
                if op
                    .children_of(OperationKind::Bind)
                    .any(|binding| binding.property_id() == Some(Prop::SECTION_FIELD))
                {
                    self.sectioned_lists.insert(key);
                }
                if let Some(header) = op
                    .children_of(OperationKind::Element)
                    .find(|child| child.item_kind() == Some(ItemKind::SectionHeader))
                {
                    self.section_headers.insert(key, header);
                }
                if let Some(option) = op.children_of(OperationKind::Element).find(|child| {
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
                if op
                    .children_of(OperationKind::Handler)
                    .any(|handler| matches!(handler.attr("name"), Ok("scrolled" | "flicked")))
                {
                    self.viewport_targets.insert(key);
                    self.scroll_observers.insert(key);
                }
                if op
                    .children_of(OperationKind::Bind)
                    .any(|binding| binding.property_id() == Some(Prop::PULL_TO_REFRESH))
                    || op
                        .children_of(OperationKind::Handler)
                        .any(|handler| handler.attribute("name") == Some("refresh-requested"))
                {
                    self.viewport_targets.insert(key);
                }
                if has_editing_finished(op)
                    || op.children_of(OperationKind::Bind).any(|bind| {
                        matches!(
                            bind.property_id(),
                            Some(Prop::PERSISTENT_SELECTION | Prop::GAME_ACTIONS)
                        )
                    })
                    || op.children_of(OperationKind::Handler).any(|handler| {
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
                ) && op.children_of(OperationKind::Handler).any(|handler| {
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
                    .extend(op.children_of(OperationKind::Property).map(|p| (key, p)));
            }
            _ => {}
        }
        for child in op.children() {
            match child.kind() {
                OperationKind::Element | OperationKind::Instance => self.index(child, repeat)?,
                OperationKind::AccessibleLabel => {
                    self.geometry_targets.insert(child.attr("target")?);
                }
                OperationKind::FocusTarget => {
                    self.focus_targets.insert(child.attr("target")?);
                }
                OperationKind::FocusRead | OperationKind::GameActionRead => {
                    self.focus_targets.insert(child.attr("owner")?);
                }
                OperationKind::ButtonPressed => {
                    self.button_press_targets.insert(child.attr("owner")?);
                }
                OperationKind::ButtonChecked => {
                    self.button_checked_targets.insert(child.attr("owner")?);
                }
                OperationKind::ToggleStateRead => {
                    self.toggle_state_targets.insert(child.attr("owner")?);
                }
                OperationKind::NumericValueRead => {
                    self.numeric_read_targets
                        .insert((child.attr("owner")?, child.attr("value")?));
                }
                OperationKind::ComboStateRead => {
                    self.combo_state_targets
                        .insert((child.attr("owner")?, child.attr("value")?));
                }
                OperationKind::ComboPopupRead => {
                    self.combo_popup_targets.insert(child.attr("owner")?);
                }
                OperationKind::RangePositionRead => {
                    self.range_position_targets
                        .entry(child.attr("owner")?)
                        .or_default()
                        .insert(child.attr("value")?);
                }
                OperationKind::RadioChecked => {
                    self.radio_read_groups.insert(child.attr("value")?);
                }
                OperationKind::NavigationActive => {
                    self.navigation_read_groups.insert(child.attr("value")?);
                }
                OperationKind::TextSelectionRead | OperationKind::TextCommandAvailable => {
                    self.index_editor_state(child)?;
                }
                OperationKind::TextAccepts | OperationKind::TextValidity => {
                    self.text_validation_targets.insert((
                        child.attr("owner")?,
                        child.kind() == OperationKind::TextValidity,
                    ));
                }
                OperationKind::ViewCount => {
                    self.view_count_targets.insert(child.attr("owner")?);
                }
                OperationKind::ListSelectionRead => {
                    let owner = child.attr("owner")?;
                    self.list_selection_targets.insert(owner);
                    self.view_count_targets.insert(owner);
                }
                OperationKind::TableSelectionRead | OperationKind::ListRowSelected => {
                    self.list_selection_info_targets
                        .insert(child.attr("owner")?);
                }
                OperationKind::ViewportRead | OperationKind::FlickMotionRead => {
                    self.viewport_targets.insert(child.attr("owner")?);
                }
                OperationKind::ScrollTarget => {
                    self.viewport_targets.insert(child.attr("target")?);
                }
                OperationKind::SceneViewQuery => {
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
                OperationKind::Camera2DQuery => {
                    let owner = child.attr("owner")?;
                    self.geometry_targets.insert(owner);
                    self.camera_2d_targets.insert(owner);
                }
                OperationKind::SpatialPoseQuery => {
                    let owner = child.attr("owner")?;
                    self.geometry_targets.insert(owner);
                    self.spatial_pose_targets.insert(owner);
                }
                OperationKind::GeometryRead
                | OperationKind::Trigger3DRead
                | OperationKind::TextQuery => {
                    self.register_geometry_read(child)?;
                }
                OperationKind::Area2DRead => {
                    self.area_2d_targets.insert(child.attr("owner")?);
                }
                OperationKind::ScrollControlRead if observed_scroll_read(child) => {
                    self.geometry_targets.insert(child.attr("owner")?);
                }
                OperationKind::Callback
                | OperationKind::Handler
                | OperationKind::ClipboardPaste => {
                    let mut effects: Vec<_> = child.children().collect();
                    while let Some(effect) = effects.pop() {
                        effects.extend(effect.children());
                        match effect.kind() {
                            OperationKind::FocusCommand => {
                                self.focus_targets.insert(effect.attr("target")?);
                            }
                            OperationKind::ButtonClick => {
                                let owner = effect.attr("owner")?;
                                self.focus_targets.insert(owner);
                                self.button_press_targets.insert(owner);
                                if effect.attribute("animated") == Some("true") {
                                    self.button_animation_targets.insert(owner);
                                }
                            }
                            OperationKind::FocusRead
                            | OperationKind::GameActionRead
                            | OperationKind::TextCommand => {
                                self.focus_targets.insert(effect.attr("owner")?);
                            }
                            OperationKind::ButtonPressed => {
                                self.button_press_targets.insert(effect.attr("owner")?);
                            }
                            OperationKind::ButtonChecked => {
                                self.button_checked_targets.insert(effect.attr("owner")?);
                            }
                            OperationKind::ToggleStateRead => {
                                self.toggle_state_targets.insert(effect.attr("owner")?);
                            }
                            OperationKind::NumericValueRead => {
                                self.numeric_read_targets
                                    .insert((effect.attr("owner")?, effect.attr("value")?));
                            }
                            OperationKind::ComboStateRead => {
                                self.combo_state_targets
                                    .insert((effect.attr("owner")?, effect.attr("value")?));
                            }
                            OperationKind::ComboPopupRead => {
                                self.combo_popup_targets.insert(effect.attr("owner")?);
                            }
                            OperationKind::RangePositionRead => {
                                self.range_position_targets
                                    .entry(effect.attr("owner")?)
                                    .or_default()
                                    .insert(effect.attr("value")?);
                            }
                            OperationKind::RadioChecked => {
                                self.radio_read_groups.insert(effect.attr("value")?);
                            }
                            OperationKind::NavigationActive => {
                                self.navigation_read_groups.insert(effect.attr("value")?);
                            }
                            OperationKind::TextSelectionRead
                            | OperationKind::TextCommandAvailable => {
                                self.index_editor_state(effect)?;
                            }
                            OperationKind::TextAccepts | OperationKind::TextValidity => {
                                self.text_validation_targets.insert((
                                    effect.attr("owner")?,
                                    effect.kind() == OperationKind::TextValidity,
                                ));
                            }
                            OperationKind::ViewportRead
                            | OperationKind::ScrollCommand
                            | OperationKind::FlickMotionRead
                            | OperationKind::CancelFlick
                            | OperationKind::ReturnToBounds => {
                                let owner = effect.attr("owner")?;
                                let method = effect
                                    .attribute("method")
                                    .and_then(xrack_runtime::ScrollCommandMethod::parse);
                                if method.is_none_or(|method| method.bar_step().is_none()) {
                                    self.viewport_targets.insert(owner);
                                }
                                if effect.kind() == OperationKind::ScrollCommand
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
                            OperationKind::ViewCount => {
                                self.view_count_targets.insert(effect.attr("owner")?);
                            }
                            OperationKind::ListSelectionRead => {
                                let owner = effect.attr("owner")?;
                                self.list_selection_targets.insert(owner);
                                self.view_count_targets.insert(owner);
                            }
                            OperationKind::TableSelectionRead | OperationKind::ListRowSelected => {
                                self.list_selection_info_targets
                                    .insert(effect.attr("owner")?);
                            }
                            OperationKind::TableSelectionCommand => {
                                self.list_selection_command_targets
                                    .insert(effect.attr("owner")?);
                            }
                            OperationKind::SceneViewQuery => {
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
                            OperationKind::Camera2DQuery => {
                                let owner = effect.attr("owner")?;
                                self.geometry_targets.insert(owner);
                                self.camera_2d_targets.insert(owner);
                            }
                            OperationKind::SpatialPoseQuery => {
                                let owner = effect.attr("owner")?;
                                self.geometry_targets.insert(owner);
                                self.spatial_pose_targets.insert(owner);
                            }
                            OperationKind::GeometryRead
                            | OperationKind::Trigger3DRead
                            | OperationKind::TextQuery => {
                                self.register_geometry_read(effect)?;
                            }
                            OperationKind::Area2DRead => {
                                self.area_2d_targets.insert(effect.attr("owner")?);
                            }
                            OperationKind::SceneTouch | OperationKind::SceneHitTouch => {
                                self.geometry_targets.insert(effect.attr("owner")?);
                            }
                            OperationKind::PositionChild => {
                                self.viewport_targets.insert(effect.attr("owner")?);
                                self.geometry_targets.insert(effect.attr("target")?);
                            }
                            OperationKind::ScrollControlRead if observed_scroll_read(effect) => {
                                self.geometry_targets.insert(effect.attr("owner")?);
                            }
                            _ => {}
                        }
                    }
                }
                OperationKind::Bind | OperationKind::LayoutBind | OperationKind::ShowIf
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
        if read.kind() == OperationKind::TextSelectionRead {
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
        if let Some(repeat) = element.children_of(OperationKind::Repeat).next() {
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
            if element
                .children_of(OperationKind::Bind)
                .any(|bind| bind.property_id() == Some(Prop::SOURCE_URL))
            {
                scope.external_loaders.insert(owner);
            }
        }
        for child in element.children_of(OperationKind::Element).filter(|child| {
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
        let value = if let Some(call) = self.root_call(binding, receiver) {
            call
        } else {
            self.visual_expr_in(self.operand(binding, 0)?, scope, receiver)?
        };
        let key = self.visual_cache_key(binding);
        let cache = if key.uses_component_scope() {
            &self.visuals
        } else {
            scope
        };
        if let Some(&id) = cache.bindings.get(&key) {
            let field = visual_field(id);
            let receiver = cache.binding_owner(receiver, id);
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
                projected_row: scope.projected_item.zip(scope.row_index),
                hoist_repeat_subexpressions: scope.row_index.is_some(),
                row_toggle_owner: None,
                row_delegates: Some(&scope.row_delegates),
                row_context: false,
                combo_option: scope.combo_option,
            },
        )
    }

    fn register_geometry_read(&mut self, op: OperationRef<'a>) -> Result<(), String> {
        let owner = op.attr("owner")?;
        let property = op.attr("value")?;
        self.geometry_targets.insert(owner);
        if op.kind() == OperationKind::TextQuery {
            let needs =
                xrack_syntax::text_query::requirements(property).ok_or("unknown text query")?;
            *self.text_view_targets.entry(owner).or_default() |= needs;
        } else if property == "screen-center" {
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
