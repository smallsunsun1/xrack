use super::*;

impl Interaction {
    pub fn reconcile(&mut self, scene: &Node, layout: &LayoutNode) {
        self.reconcile_with_native_editor(scene, layout, None);
    }

    /// Preserve a native first responder while its editor is temporarily clipped by the viewport.
    #[doc(hidden)]
    pub fn reconcile_with_native_editor(
        &mut self,
        scene: &Node,
        layout: &LayoutNode,
        native_editor: Option<&Target>,
    ) {
        self.reconcile_inner(scene, layout, native_editor, |target| {
            moved_row_target(target, scene, layout)
        });
    }

    #[doc(hidden)]
    pub fn reconcile_frame(
        &mut self,
        frame: &crate::PreparedFrame,
        native_editor: Option<&Target>,
    ) {
        let (scene, layout) = frame.parts();
        if self.source_generation != frame.source_generation {
            self.source_generation = frame.source_generation;
            self.restore_reloaded_editor(scene, layout);
        }
        self.reconcile_inner(scene, layout, native_editor, |target| {
            let mut moved = target.clone();
            moved.path = frame.resolve_target(target)?.path.into_owned();
            valid(&moved, scene, layout).then_some(moved)
        });
    }

    // A source reload mounts a new item tree. Recover only an unambiguous
    // named editor. Never transfer pointer captures, row editors or IME marks.
    fn restore_reloaded_editor(&mut self, scene: &Node, layout: &LayoutNode) {
        let Some(current) = self.focused.as_ref() else {
            return;
        };
        let (Some(name), Some(kind)) = (current.element_id(), current.source_kind) else {
            return;
        };
        if name.is_empty() || current.row_key.is_some() || !is_text_input(kind) {
            return;
        }
        let scope = self
            .focused_popup(layout)
            .or_else(|| self.active_dialog(layout))
            .unwrap_or_default();
        let mut candidates = focus_targets(scene, layout, scope)
            .into_iter()
            .filter(|target| {
                target.element_id() == Some(name)
                    && target.row_key.is_none()
                    && target.source_kind == Some(kind)
                    && target
                        .node_in(scene)
                        .is_some_and(|node| !node.text_read_only())
            });
        let Some(next) = candidates.next() else {
            return;
        };
        if candidates.next().is_none() {
            self.cancel_text_composition_in(scene, None);
            self.set_focus_with_reason(Some(next), xrack_runtime::FocusReason::LayoutChange);
        }
    }

    fn reconcile_inner(
        &mut self,
        scene: &Node,
        layout: &LayoutNode,
        native_editor: Option<&Target>,
        resolve: impl Fn(&Target) -> Option<Target>,
    ) {
        if let Some(motion) = &self.system_back
            && !self.back_target_matches(
                scene,
                layout,
                &motion.path,
                motion.revision,
                &motion.lease.0,
            )
        {
            self.discard_system_back();
        }
        if self
            .swipe_page_motion
            .as_ref()
            .is_some_and(|motion| !motion.is_current(scene, layout))
        {
            self.swipe_page_motion = None;
        }
        if self.table_drag_selection.as_ref().is_some_and(|drag| {
            drag.claimed
                && self
                    .pointer
                    .and_then(|point| self.table_drag_route(scene, layout, drag, point))
                    .is_none()
        }) {
            self.cancel_table_drag_selection();
        }
        if let Some(drag) = self
            .scroll_gesture
            .as_mut()
            .and_then(|gesture| gesture.tumbler.as_mut())
            && !drag.is_current(scene, layout)
        {
            drag.cancel();
        }
        if self.tumbler_flick.as_ref().is_some_and(|flick| {
            flick.active() && !self.tumbler_flick_is_current(flick, scene, layout)
        }) {
            self.interrupt_tumbler_flick();
        }
        if let Some(drag) = self
            .scroll_gesture
            .as_mut()
            .and_then(|gesture| gesture.switch.as_mut())
            && !drag.is_current(scene, layout)
        {
            drag.position = None;
            drag.cancelled = true;
        }
        self.scope_focus.reconcile(scene, layout);
        self.page_focus.reconcile(scene);
        self.remember_focus_scope(scene, layout);
        self.reconcile_dialogs(scene, layout);
        self.finish_calendar_page_focus(scene, layout);
        if self.overscroll.has_offset() {
            let scope = self.active_dialog(layout).unwrap_or_default();
            self.overscroll.reconcile(layout.at_path(scope));
        }
        let route = self
            .scroll_gesture
            .as_ref()
            .map(|gesture| &gesture.route)
            .or_else(|| self.scroll_fling.as_ref().map(|fling| &fling.route));
        if let Some(route) = route
            && self.scroll_route_is_current(scene, layout, route)
        {
            self.viewport_motion.reconcile(layout, route.pan_device);
        } else {
            self.viewport_motion.clear();
        }
        self.stack_focus.retain(|key, _| {
            scene
                .at_path(&key.path)
                .is_some_and(|view| view.kind == ItemKind::StackView)
                && scene.row_key_at(&key.path) == key.row
        });
        if self.scroll_bar_press.as_ref().is_some_and(|press| {
            !press.cancelled
                && (press.node(scene).is_none()
                    || self
                        .scroll_bar_for_target(scene, layout, &press.target)
                        .is_none_or(|bar| bar.reversed() != press.reversed))
        }) && let Some(press) = &mut self.scroll_bar_press
        {
            press.cancelled = true;
        }
        if self.split_drag.as_ref().is_some_and(|drag| {
            !split_target(&drag.target, scene, layout).is_some_and(|(path, geometry, handle)| {
                drag.matches(geometry, handle)
                    && scene
                        .at_path(path)
                        .and_then(|node| node.split_resize_handle())
                        .as_ref()
                        == drag.state.as_ref()
            })
        }) {
            self.clear_split_drag();
            self.pressed = None;
        }
        let unavailable = |target: &Target, column, mirrored| {
            layout
                .at_path(&target.path)
                .and_then(|item| item.table.as_ref())
                .is_none_or(|table| {
                    !table.is_column_visible(column) || table.mirrored() != mirrored
                })
        };
        if self
            .table_resize
            .as_ref()
            .is_some_and(|drag| unavailable(&drag.target, drag.column, drag.mirrored))
            || self
                .table_column_move
                .as_ref()
                .is_some_and(|drag| unavailable(&drag.target, drag.column, drag.mirrored))
        {
            self.cancel_press();
        }
        let covered = self.reconcile_page_viewports(scene);
        self.scroll_offsets.retain(|path, value| {
            if covered.contains(path) {
                return true;
            }
            if let Some(scroll) = layout.at_path(path).and_then(|node| node.scroll) {
                *value = scroll.offset;
                true
            } else {
                false
            }
        });
        self.horizontal_scroll_offsets.retain(|path, value| {
            if covered.contains(path) {
                return true;
            }
            if let Some(scroll) = layout
                .at_path(path)
                .and_then(|node| node.scroll_on(Orientation::Horizontal))
                && scroll.max_offset > 0.0
            {
                *value = scroll.offset;
                true
            } else {
                false
            }
        });
        self.tree_scroll_roots = self
            .scroll_offsets
            .keys()
            .filter_map(|path| {
                if covered.contains(path) {
                    return Some((path.clone(), *self.tree_scroll_roots.get(path)?));
                }
                Some((
                    path.clone(),
                    scene
                        .at_path(path)?
                        .tree_view()
                        .snapshot
                        .as_ref()?
                        .root_identity(),
                ))
            })
            .collect();
        let mut anchors = capture_list_anchors(scene, layout, &self.scroll_anchors);
        for path in &covered {
            if let Some(anchor) = self.scroll_anchors.remove(path) {
                anchors.insert(path.clone(), anchor);
            }
        }
        self.scroll_anchors = anchors;
        for (path, anchor) in &self.scroll_anchors {
            if anchor.scope.is_none()
                && anchor.offset > 0.0
                && !self.scroll_offsets.contains_key(path)
            {
                self.scroll_offsets.insert(path.clone(), anchor.offset);
            }
        }
        self.remember_page_viewports(scene);
        // Preserve the user's scroll between selection and grid reflow changes.
        self.scroll_selections = self
            .scroll_offsets
            .keys()
            .chain(self.horizontal_scroll_offsets.keys())
            .filter_map(|path| {
                if covered.contains(path) {
                    return Some((path.clone(), self.scroll_selections.get(path)?.clone()));
                }
                let view = scene.at_path(path).filter(|node| {
                    matches!(
                        node.kind,
                        ItemKind::TabBar
                            | ItemKind::TabWidget
                            | ItemKind::StandardListView
                            | ItemKind::GridView
                    ) || matches!(item_paint(node), ItemPaint::TableView)
                        && node.boolean("follow-current", false)
                })?;
                let item = layout.at_path(path)?;
                let cells = ViewCells::new(view, item.bounds.width);
                Some((
                    path.clone(),
                    ScrollSelection::new(
                        view,
                        cells.columns,
                        item.layout_direction,
                        layout.popup_typography().scale(),
                    ),
                ))
            })
            .collect();
        if self
            .pressed
            .as_ref()
            .is_some_and(|t| !valid(t, scene, layout))
        {
            self.pressed = self
                .pressed
                .as_ref()
                .filter(|target| target.mounted_item().is_some())
                .and_then(&resolve);
            self.table_resize = None;
        }
        if let Some(current) = self
            .focused
            .as_ref()
            .filter(|t| {
                !valid(t, scene, layout)
                    && !self.drawer_retains_focus(t, scene, layout)
                    && !self.native_editor_retains_focus(t, native_editor, scene, layout)
            })
            .cloned()
        {
            if let Some(next) = self.restore_stack_focus(&current, scene, layout) {
                self.set_focus_with_reason(Some(next), xrack_runtime::FocusReason::LayoutChange);
            } else if let Some(moved) = resolve(&current) {
                if let Some(offset) = self.text_offsets.remove(&current.path) {
                    self.text_offsets.insert(moved.path.clone(), offset);
                }
                if let Some(edit) = &mut self.table_edit
                    && edit.target == current
                {
                    edit.target = moved.clone();
                }
                self.move_composition(&current, &moved);
                self.focused = Some(moved);
                self.range_keys.clear();
            } else {
                let scope = self
                    .focused_popup(layout)
                    .or_else(|| self.active_dialog(layout))
                    .unwrap_or_default();
                let page = self.page_focus.restore(&current, scene, layout, scope);
                let fallback = page.or_else(|| {
                    let stops = focus_targets(scene, layout, scope);
                    attached_radio_tab_stop(scene, &current.path, &stops)
                        .map(|index| stops[index].clone())
                        .filter(|target| target.row_key == current.row_key)
                });
                let fallback = fallback.or_else(|| {
                    (0..current.path.len()).rev().find_map(|length| {
                        let path = &current.path[..length];
                        let node = scene.at_path(path)?;
                        if scene
                            .row_key_at(path)
                            .is_some_and(|key| Some(key) != current.row_key)
                        {
                            return None;
                        }
                        let item = layout.at_path(path)?;
                        let mut target = match (crate::item::layout(node), item_paint(node)) {
                            (
                                ItemLayout::Rows(
                                    RowLayout::List
                                    | RowLayout::Grid
                                    | RowLayout::StandardList
                                    | RowLayout::Table
                                    | RowLayout::Tree,
                                )
                                | ItemLayout::Pages(
                                    crate::item::PageLayout::Swipe | crate::item::PageLayout::Stack,
                                )
                                | ItemLayout::SwipeDelegate,
                                _,
                            )
                            | (_, ItemPaint::GroupHeader { .. })
                                if eligible(node, item) =>
                            {
                                Target::from_node(path.to_vec(), node, true, None)
                            }
                            (_, ItemPaint::Tabs { .. } | ItemPaint::RadioGroup) => {
                                group_focus(node, item, path)?
                            }
                            (
                                ItemLayout::Overlay(
                                    crate::item::OverlayLayout::Modal
                                    | crate::item::OverlayLayout::Drawer,
                                ),
                                _,
                            ) => dialog_entry_focus(scene, layout, path)?,
                            (_, ItemPaint::FocusScope) => {
                                let target = crate::focus_scope::target_at(scene, layout, path)?;
                                self.scope_focus.choose(scene, layout, target, false, false)
                            }
                            _ => return None,
                        };
                        target.row_key = scene.row_key_at(&target.path);
                        Some(target)
                    })
                });
                self.set_focus_with_reason(fallback, xrack_runtime::FocusReason::LayoutChange);
            }
            self.key_pressed = None;
            self.remember_focus_scope(scene, layout);
        }
        if self
            .table_edit
            .as_ref()
            .is_some_and(|edit| edit.current_cell(scene).is_none())
        {
            self.cancel_table_edit();
        }
        if let Some(draft) = &self.spin_draft
            && !self
                .focused
                .as_ref()
                .and_then(|target| scene.interactive_at_path(&target.path))
                .is_some_and(|node| draft.mode.is_current(node))
        {
            self.discard_spin_draft();
        }
        self.text_offsets.retain(|path, (key, _)| {
            scene
                .at_path(path)
                .is_some_and(|node| is_multiline_text_input(node.kind))
                && scene.row_key_at(path) == *key
        });
        self.retained_selections.retain_mut(|selection| {
            let source = &mut selection.source;
            if !valid(&source.target, scene, layout)
                && let Some(target) = resolve(&source.target)
            {
                source.target = target;
            }
            let keep = valid(&source.target, scene, layout)
                && source
                    .target
                    .node_in(scene)
                    .is_some_and(|node| source.matches(node));
            if !keep && let Some(handle) = source.handle() {
                handle.clear_text_state();
            }
            keep
        });
        if self
            .choice
            .as_mut()
            .is_some_and(|popup| !popup.reconcile(scene, layout))
        {
            Self::clear_choice(&mut self.choice);
        }
        self.reconcile_search_choice(scene, layout);
        self.reconcile_text_menu(scene, layout);
        if self
            .menu
            .as_mut()
            .is_some_and(|popup| !popup.reconcile(scene, layout))
        {
            self.dismiss_menu();
        }
        if let Some(mut pending) = self.pending_shortcut.take()
            && !self.shortcuts_blocked()
        {
            let scope = self.shortcut_scope(layout);
            let active = shortcut::bindings(
                scene,
                layout,
                scope,
                self.menu.as_ref(),
                self.focused.as_ref(),
            );
            if pending.retain_active(scope, &active) {
                self.pending_shortcut = Some(pending);
            }
        }
        if let Some(point) = self.pointer {
            // Keyboard highlight should survive a layout pass with a stationary cursor.
            if !self.choice_open() && !self.menu_open() {
                self.pointer_move(scene, layout, point);
            } else {
                self.set_split_hover(None);
            }
        }
        if let Some(handle) = &self.range_position_handle
            && self
                .pressed
                .as_ref()
                .and_then(|target| {
                    let (_, node) = slider_target(target, scene, layout)?;
                    node.range_position_handle()
                })
                .as_ref()
                != Some(handle)
        {
            self.slider_fraction = None;
            self.clear_range_preview();
        }
        self.publish_button_presses(scene, layout);
    }
}
