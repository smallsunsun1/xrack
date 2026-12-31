use super::*;

impl Interaction {
    pub fn pointer_move(&mut self, scene: &Node, layout: &LayoutNode, point: Point) -> bool {
        if self.pointer != Some(point) {
            self.tooltip.source = TooltipSource::Pointer;
        }
        if self.editor_press.as_ref().is_some_and(|press| {
            let start = press.sample.0;
            (point.x - start.x).hypot(point.y - start.y)
                > crate::pointer_events::PRESS_AND_HOLD_SLOP
        }) {
            self.editor_press = None;
        }
        if let Some((start, target)) = self.press_origin.zip(self.pressed.as_ref())
            && target.text_link_index().is_some()
            && target.node_in(scene).is_some_and(|node| {
                node.selectable_styled_text()
                    || matches!(node.kind, ItemKind::TextEdit | ItemKind::TextArea)
            })
            && (point.x - start.x).hypot(point.y - start.y)
                > crate::pointer_events::PRESS_AND_HOLD_SLOP
        {
            self.pointer_activation_claimed = true;
        }
        self.pointer = Some(point);
        if self.wheel_steps.as_ref().is_some_and(|steps| {
            self.pointer_hover_target(scene, layout)
                .is_none_or(|target| {
                    !target.path.starts_with(&steps.path) || target.row_key != steps.row
                })
        }) {
            self.reset_wheel_adjustment();
        }
        let (hit, projection) = self.hit_at_for_position(
            scene,
            layout,
            point,
            HitPurpose::Button(xrack_runtime::PointerButton::Primary),
        );
        if self.wheel_steps.as_ref().is_some_and(|steps| {
            steps.texture.as_ref() != projection.as_ref().map(|projection| &projection.capture)
        }) {
            self.reset_wheel_adjustment();
        }
        self.scene_texture_pointer = projection;
        let cancelled_delay = self.delay_hold.as_ref().is_some_and(|hold| {
            matches!(hold.source, DelaySource::Pointer)
                && !matches!(&hit, Hit::Target(target) if *target == hold.target)
        });
        if cancelled_delay {
            self.cancel_delay();
        }
        if self.button_hold.as_ref().is_some_and(|repeat| {
            matches!(repeat.source, DelaySource::Pointer)
                && (repeat.moved_too_far(point)
                    || !matches!(&hit, Hit::Target(target) if *target == repeat.target))
        }) {
            self.button_hold = None;
        }
        self.pointer_on_stack_slide = matches!(hit, Hit::StackSlide);
        if self.menu.is_some() || self.choice.is_some() {
            self.set_split_hover(None);
        }
        if let Some(popup) = &mut self.menu {
            return popup.hover(scene, layout, point);
        }
        if let Some(popup) = &mut self.choice {
            return popup.hover(scene, layout, point);
        }
        let (next, scroll_bar, control_part, row_grip) = match hit {
            Hit::Target(target) => (Some(target), None, None, None),
            Hit::ScrollBar(target) => (None, Some(target), None, None),
            Hit::ControlPart(target, action) => (Some(target), None, Some(action), None),
            Hit::TableRowGrip(target, slot) => {
                let grip = scene
                    .at_path(&target.path)
                    .zip(layout.at_path(&target.path))
                    .and_then(|(node, item)| {
                        Some((
                            node.children.get(slot)?.row_key?,
                            item.children.get(slot)?.bounds.height,
                        ))
                    });
                (Some(target), None, None, grip)
            }
            _ => (None, None, None, None),
        };
        let radio = next
            .as_ref()
            .and_then(|target| scene.at_path(&target.path))
            .filter(|node| {
                matches!(
                    item_paint(node),
                    ItemPaint::Toggle(crate::item::ToggleStyle::Radio)
                )
            })
            .map(|node| (node.text("text").unwrap_or(""), radio_value(node)));
        let previous_radio = self
            .hovered_radio
            .as_ref()
            .map(|(label, value)| (label.as_str(), value.as_str()));
        let list_row = next.as_ref().and_then(|target| list_row(scene, target));
        let standard_button = next
            .as_ref()
            .and_then(|target| scene.at_path(&target.path))
            .and_then(Node::standard_button_kind);
        let tree_indicator = next.as_ref().is_some_and(|target| {
            scene
                .at_path(&target.path)
                .zip(layout.at_path(&target.path))
                .is_some_and(|(node, item)| tree_indicator_hit(node, item, point))
        });
        let body_column = next.as_ref().and_then(|target| {
            let (path, _) = table_hit_row(scene, &target.path)?;
            if scene.at_path(path)?.selection_target() == SelectionTarget::Rows {
                return None;
            }
            let item = layout.at_path(path)?;
            item.table
                .as_ref()?
                .body_column_at(item.map_from_window(point)?)
        });
        let mut table_grip = None;
        let mut table_column = None;
        if let Some(target) = &next
            && let Some(node) = scene.at_path(&target.path)
            && let Some(item) = layout.at_path(&target.path)
            && let Some(table) = &item.table
            && let Some(point) = item.map_from_window(point)
        {
            if let Some(index) = table.resize_at(node, item.clip, point) {
                let bounds = table.columns[index];
                table_grip = Some((index, bounds.width, table.mirrored()));
            } else if let Some(index) = table.column_at(point)
                && (node.selection_target() == SelectionTarget::Columns
                    || node
                        .table_view()
                        .header
                        .as_ref()
                        .is_some_and(|header| header.next_sort(index).is_some()))
            {
                table_column = Some(index);
            }
        }
        let changed = cancelled_delay
            || next != self.hovered
            || scroll_bar != self.hovered_scroll_bar
            || control_part != self.hovered_control_part
            || standard_button != self.hovered_standard_button
            || radio != previous_radio
            || list_row != self.hovered_list_row
            || tree_indicator != self.hovered_tree_indicator
            || table_column != self.hovered_table_column
            || table_grip != self.hovered_table_grip
            || row_grip != self.hovered_table_row_grip
            || body_column != self.hovered_body_column;
        if radio != previous_radio {
            self.hovered_radio = radio.map(|(label, value)| (label.to_owned(), value.to_owned()));
        }
        let split_hover = next.as_ref().and_then(|target| {
            let (path, _, handle) = split_target(target, scene, layout)?;
            if scene.at_path(&target.path)?.children.is_empty() {
                return None;
            }
            let state = scene.at_path(path)?.split_resize_handle()?;
            Some((state, handle.slot))
        });
        self.set_split_hover(split_hover);
        self.hovered = next;
        self.hovered_scroll_bar = scroll_bar;
        self.hovered_control_part = control_part;
        self.hovered_standard_button = standard_button;
        self.hovered_list_row = list_row;
        self.hovered_tree_indicator = tree_indicator;
        self.hovered_table_column = table_column;
        self.hovered_table_grip = table_grip;
        self.hovered_table_row_grip = row_grip;
        self.hovered_body_column = body_column;
        changed
    }

    pub fn pointer_leave(&mut self) -> bool {
        let cancelled_table_selection = self.cancel_table_drag_selection();
        let cancelled_row_move = self.cancel_table_row_move();
        self.cancel_window_move();
        let cancelled_delay = self
            .delay_hold
            .as_ref()
            .is_some_and(|hold| matches!(hold.source, DelaySource::Pointer));
        if cancelled_delay {
            self.cancel_delay();
        }
        let cancelled_repeat = self
            .button_hold
            .as_ref()
            .is_some_and(|repeat| matches!(repeat.source, DelaySource::Pointer));
        if cancelled_repeat {
            self.button_hold = None;
        }
        self.pointer = None;
        self.scene_texture_pointer = None;
        self.set_split_hover(None);
        self.tumbler_wheel = None;
        self.reset_wheel_adjustment();
        self.pointer_on_stack_slide = false;
        let tooltip_was_visible = self.tooltip.pointer_left();
        self.hovered_radio = None;
        self.hovered_list_row = None;
        self.hovered_tree_indicator = false;
        self.hovered_table_column = None;
        self.hovered_table_grip = None;
        self.hovered_table_row_grip = None;
        self.hovered_body_column = None;
        self.hovered_control_part = None;
        self.hovered_standard_button = None;
        let bar = self.hovered_scroll_bar.take().is_some();
        self.hovered.take().is_some()
            || bar
            || tooltip_was_visible
            || cancelled_delay
            || cancelled_repeat
            || cancelled_table_selection
            || cancelled_row_move
    }

    pub fn pointer_press(&mut self) {
        self.press(None, None, false);
    }

    pub fn pointer_press_in_scene(&mut self, scene: &Node, layout: &LayoutNode) {
        self.replay_tap_in_scene(scene, layout);
        if let Some(target) = self.pressed.clone() {
            self.start_button_contact(scene, target, ButtonContactSource::Pointer);
        }
    }

    /// Reuse click routing for a gesture that has already delivered its press lifecycle.
    pub fn replay_tap_in_scene(&mut self, scene: &Node, layout: &LayoutNode) {
        self.remember_focus_scope(scene, layout);
        let proxy = self
            .hovered
            .as_ref()
            .filter(|target| {
                scene
                    .at_path(&target.path)
                    .is_some_and(|node| matches!(item_paint(node), ItemPaint::FocusScope))
                    && valid(target, scene, layout)
            })
            .map(|target| {
                self.scope_focus
                    .choose(scene, layout, target.clone(), false, false)
            });

        let preserve_focus = self.hovered.as_ref().is_some_and(|target| {
            target.tab_close.is_some()
                || scene.at_path(&target.path).is_some_and(|node| {
                    node.kind.is_push_button() && !node.boolean("focus-on-click", true)
                })
        });
        self.press(proxy, Some(layout), preserve_focus);
        if self.table_resize.is_none() && self.table_row_resize.is_none() {
            self.table_column_move =
                self.pressed
                    .as_ref()
                    .zip(self.pointer)
                    .and_then(|(target, point)| {
                        Self::table_column_move_at(scene, layout, target, point)
                    });
        }
        if self.table_row_resize.is_none() && self.table_column_move.is_none() {
            self.table_row_move =
                self.pressed
                    .as_ref()
                    .zip(self.pointer)
                    .and_then(|(pressed, point)| {
                        Self::table_row_move_at(scene, layout, pressed, point)
                    });
        }
        self.remember_focus_scope(scene, layout);
    }

    pub(super) fn press(
        &mut self,
        proxy: Option<Target>,
        layout: Option<&LayoutNode>,
        preserve_focus: bool,
    ) {
        self.text_selection_scroll = None;
        self.editor_press = None;
        self.cancel_shortcut_sequence();
        self.reset_list_typeahead();
        self.reset_wheel_adjustment();
        self.cancel_delay();
        self.button_hold = None;
        self.pointer_activation_claimed = false;
        if self.pointer_on_stack_slide {
            return;
        }
        self.press_origin = self.pointer;
        self.tooltip.source = TooltipSource::Pointer;
        self.tooltip.dismiss();
        self.pressed = self.hovered.clone();
        self.pressed_scene_texture = self.pressed.as_ref().and_then(|target| {
            self.scene_texture_pointer
                .as_ref()
                .filter(|projection| target.path.starts_with(projection.capture.source_path()))
                .map(|projection| projection.capture.clone())
        });
        self.pressed_radio.clone_from(&self.hovered_radio);
        self.pressed_list_row = self.hovered_list_row.clone();
        self.pressed_tree_indicator = self.hovered_tree_indicator;
        self.pressed_table_column = self.hovered_table_column;
        self.table_column_move = None;
        self.table_row_move = None;
        self.table_drag_selection = None;
        self.pressed_body_column = self.hovered_body_column;
        self.pressed_control_part = self.hovered_control_part;
        self.pressed_standard_button = self.hovered_standard_button;
        self.table_resize = (|| {
            let (column, width, mirrored) = self.hovered_table_grip?;
            let target = self.pressed.clone()?;
            let pointer = self.pointer?;
            let point = match layout {
                Some(layout) => layout.at_path(&target.path)?.map_from_window(pointer)?,
                None => pointer,
            };
            Some(TableResize {
                target,
                column,
                pointer_x: point.x,
                width,
                mirrored,
            })
        })();
        self.table_row_resize = (|| {
            let (key, height) = self.hovered_table_row_grip?;
            let target = self.pressed.clone()?;
            let pointer = self.pointer?;
            let point = match layout {
                Some(layout) => layout.at_path(&target.path)?.map_from_window(pointer)?,
                None => pointer,
            };
            Some(TableRowResize {
                target,
                key,
                pointer_y: point.y,
                height,
            })
        })();
        self.range_pointer = RangePointerMotion::default();
        self.slider_fraction = None;
        self.clear_range_preview();
        self.spin_pressed = None;
        let focus = self.hovered.clone().and_then(|mut target| {
            if let Some(row) = &self.hovered_list_row {
                target.path.pop();
                target.set_element_id(row.view_id.clone());
                target.focus_target_id = row.view_focus;
                target.mounted_item = row.view_mount;
                target.focusable = true;
                target.row_key = None;
            }
            target.focusable.then_some(target)
        });
        if self.table_row_resize.is_none() && !preserve_focus {
            self.set_focus_with_reason(proxy.or(focus), xrack_runtime::FocusReason::PointerClick);
        }
        self.key_pressed = None;
    }

    pub fn split_press(&mut self, scene: &Node, layout: &LayoutNode) {
        self.clear_split_drag();
        self.split_drag = (|| {
            let target = self.pressed.as_ref()?;
            let (path, geometry, handle) = split_target(target, scene, layout)?;
            let orientation = geometry.orientation;
            let point = layout.at_path(path)?.map_from_window(self.pointer?)?;
            let position = axis_point(orientation, point);
            let state = scene.at_path(path)?.split_resize_handle();
            if let Some(state) = &state {
                state.publish_pressed(Some((handle.slot, handle.after_pane())));
            }
            Some(SplitDrag {
                target: target.clone(),
                orientation,
                mirrored: geometry.mirrored,
                after_pane: handle.after_pane(),
                grab_offset: position - handle.center(orientation),
                state,
            })
        })();
    }

    pub fn pointer_release_target(&mut self) -> Option<Target> {
        self.text_selection_scroll = None;
        self.pressed_scene_texture = None;
        if self.pressed.is_some() {
            self.last_editor_click = self.editor_press.take().filter(|press| {
                self.pressed.as_ref() == Some(&press.target)
                    && self.hovered.as_ref() == Some(&press.target)
                    && !self.pointer_activation_claimed
            });
        }
        self.finish_button_contact(
            ButtonContactSource::Pointer,
            self.pressed.is_some() && self.pressed == self.hovered,
        );
        if self
            .button_hold
            .as_ref()
            .is_some_and(|repeat| matches!(repeat.source, DelaySource::Pointer))
        {
            self.button_hold = None;
        }
        let split_resized = self.clear_split_drag();
        self.table_column_move = None;
        if self.cancel_table_row_move() {
            return None;
        }
        if self.cancel_table_drag_selection() {
            return None;
        }
        let claimed = std::mem::take(&mut self.pointer_activation_claimed);
        if self
            .delay_hold
            .as_ref()
            .is_some_and(|hold| matches!(hold.source, DelaySource::Pointer))
        {
            self.cancel_delay();
        }
        if self.finish_scroll_bar() {
            return None;
        }
        let pressed_radio = self.pressed_radio.take();
        let pressed_list = self.pressed_list_row.take();
        let pressed_column = self.pressed_table_column.take();
        let pressed_body_column = self.pressed_body_column.take();
        let pressed_control_part = self.pressed_control_part.take();
        let pressed_standard_button = self.pressed_standard_button.take();
        let resized = self.table_resize.take().is_some() | self.table_row_resize.take().is_some();
        let pressed = self.pressed.take()?;
        (!claimed
            && !resized
            && !split_resized
            && self.hovered.as_ref() == Some(&pressed)
            && pressed_radio == self.hovered_radio
            && pressed_list == self.hovered_list_row
            && self.pressed_tree_indicator == self.hovered_tree_indicator
            && pressed_column == self.hovered_table_column
            && pressed_body_column == self.hovered_body_column
            && pressed_control_part == self.hovered_control_part
            && pressed_standard_button == self.hovered_standard_button)
            .then_some(pressed)
    }

    pub fn table_sort_release(&mut self) -> Option<ControlInput> {
        let column = self.pressed_table_column?;
        let target = self.pointer_release_target()?;
        Some(ControlInput {
            path: target.path,
            action: ControlAction::SortColumn(column),
        })
    }

    pub fn table_header_release(
        &mut self,
        scene: &Node,
        operation: RowSelection,
        sort: bool,
    ) -> Option<ControlInput> {
        let mut input = self.table_sort_release()?;
        let ControlAction::SortColumn(column) = input.action else {
            return None;
        };
        let table = scene.interactive_at_path(&input.path)?;
        if table.selection_target() == SelectionTarget::Columns && !sort {
            input.action =
                ControlAction::TableSelection(TableSelectionAction::Column { column, operation });
        } else {
            table.table_view().header.as_ref()?.next_sort(column)?;
        }
        Some(input)
    }

    pub fn table_column_hovered(&self, path: &[usize], column: usize) -> bool {
        self.is_hovered(path) && self.hovered_table_column == Some(column)
    }

    /// Arm a mouse selection after the ordinary click and drag-source routes are resolved.
    pub fn arm_table_drag_selection(
        &mut self,
        scene: &Node,
        layout: &LayoutNode,
        additive: bool,
    ) -> bool {
        self.table_drag_selection = (|| {
            if self.drag.is_some() || self.table_row_resize.is_some() || self.table_resize.is_some()
            {
                return None;
            }
            self.table_selection_at(
                scene,
                layout,
                self.pressed.as_ref()?,
                self.pointer?,
                additive,
            )
            .filter(|drag| !drag.gesture.uses_hold(false))
        })();
        self.table_drag_selection.is_some()
    }
}
