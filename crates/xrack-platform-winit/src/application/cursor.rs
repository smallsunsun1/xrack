use super::*;

impl<C: Component> Application<C> {
    pub(super) fn update_pointer_cursor(&self) {
        #[cfg(not(target_os = "android"))]
        {
            let Some(state) = &self.state else {
                return;
            };
            #[cfg(target_os = "ios")]
            let cursor = if self.hover_pointer.is_some() {
                self.pointer_cursor()
            } else {
                CursorIcon::Default
            };
            #[cfg(not(target_os = "ios"))]
            let cursor = self.pointer_cursor();
            if state.applied_cursor.get() != Some(cursor) {
                #[cfg(target_os = "ios")]
                if let Some(pointer) = &state.ios_pointer {
                    pointer.set_cursor(cursor);
                }
                #[cfg(not(target_os = "ios"))]
                state.window.set_cursor(cursor);
                state.applied_cursor.set(Some(cursor));
            }
        }
    }

    #[cfg(any(not(target_os = "android"), test))]
    pub(crate) fn pointer_cursor(&self) -> CursorIcon {
        if let Some(action) = self.input.drag_action() {
            match action {
                DragAction::None => CursorIcon::NoDrop,
                DragAction::Copy => CursorIcon::Copy,
                DragAction::Move => CursorIcon::Move,
                DragAction::Link => CursorIcon::Alias,
            }
        } else if let Some(orientation) = self.input.split_orientation(self.frame.scene()) {
            match orientation {
                Orientation::Horizontal => CursorIcon::ColResize,
                Orientation::Vertical => CursorIcon::RowResize,
            }
        } else if self.input.table_row_resize_cursor() {
            CursorIcon::RowResize
        } else if self.input.table_resize_cursor() {
            CursorIcon::ColResize
        } else if let Some(edge) = self.window_resize_cursor() {
            resize_direction(edge).into()
        } else if self.input.menu_open() || self.input.choice_open() {
            CursorIcon::Default
        } else {
            let hit = self.input.hovered.as_ref().and_then(|target| {
                if self
                    .frame
                    .layout()
                    .is_some_and(|layout| !self.input.allows_popup(layout, &target.path))
                {
                    return None;
                }
                let node = self.frame.scene().interactive_at_path(&target.path)?;
                (self.frame.scene().row_key_at(&target.path) == target.row_key)
                    .then_some((target, node))
            });
            if self.hover_pointer.is_some() {
                let direct = hit
                    .filter(|(_, node)| node.kind != ItemKind::TouchArea)
                    .and_then(|(_, node)| native_cursor_shape(node.cursor_shape()));
                if let Some(cursor) =
                    direct.or_else(|| native_cursor_shape(self.hover_observers.cursor_shape()))
                {
                    return cursor;
                }
            }
            match hit {
                Some((_, node)) if node.kind == ItemKind::ColorPlane => CursorIcon::Crosshair,
                Some((target, node)) if self.pointer_over_text(target, node) => CursorIcon::Text,
                Some(_) => CursorIcon::Pointer,
                None => CursorIcon::Default,
            }
        }
    }

    #[cfg(any(not(target_os = "android"), test))]
    fn pointer_over_text(&self, target: &Target, node: &Node) -> bool {
        if !(self.input.is_text_editor(node, target) || spin_editable(node)) {
            return false;
        }
        if !matches!(
            node.kind,
            ItemKind::ComboBox
                | ItemKind::SearchField
                | ItemKind::SpinBox
                | ItemKind::DoubleSpinBox
        ) {
            return true;
        }
        let Some((item, point)) = self
            .frame
            .layout()
            .and_then(|layout| layout.at_path(&target.path))
            .zip(self.input.pointer_position())
        else {
            return false;
        };
        let entry = match node.kind {
            ItemKind::ComboBox => {
                ComboGeometry::for_control(node, item.bounds, item.layout_direction).entry
            }
            ItemKind::SearchField => xrack_layout::SearchGeometry::for_layout(item).entry,
            _ => SpinGeometry::for_layout(item, node).text,
        };
        item.map_from_window(point)
            .is_some_and(|point| entry.contains(point))
    }

    pub(super) fn window_resize_cursor(&self) -> Option<xrack_layout::WindowResizeEdge> {
        let state = self.state.as_ref()?;
        #[cfg(target_os = "macos")]
        if let Some(drag) = &state.resize_drag {
            return Some(drag.edge());
        }
        if state.presentation.observed().maximized
            || state.presentation.observed().full_screen
            || state.is_native_full_screen()
            || state.presentation.is_switching_full_screen()
        {
            return None;
        }
        self.input
            .window_resize_edge(self.frame.scene(), self.frame.layout()?)
    }

    pub(super) fn dismiss_tooltip(&mut self) -> bool {
        let visible = self.input.dismiss_tooltip();
        if visible && let Some(state) = &self.state {
            state.window.request_redraw();
        }
        visible
    }
}
