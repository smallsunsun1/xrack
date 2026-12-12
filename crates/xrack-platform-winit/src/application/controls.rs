use super::*;

impl<C: Component> Application<C> {
    pub(crate) fn apply_control(&mut self, mut input: ControlInput) {
        if input.action == ControlAction::Dialog(xrack_runtime::DialogRole::Accept)
            && let Some(session) = self
                .frame
                .scene()
                .at_path(&input.path)
                .and_then(Node::picker_session_id)
            && let Some(wheel) = self.frame.layout().and_then(|layout| {
                self.input
                    .settle_time_picker_wheel(self.frame.scene(), layout, &input.path)
            })
        {
            self.apply_control(wheel);
            // The wheel writes a new draft. Confirm against that draft's scene
            // without letting the old activation reach a replacement dialog.
            if self
                .frame
                .scene()
                .at_path(&input.path)
                .and_then(Node::picker_session_id)
                != Some(session)
            {
                return;
            }
        }
        if let ControlAction::Spin(action) = input.action {
            let Some(action) =
                self.input
                    .resolve_spin_action(self.frame.scene(), &input.path, action)
            else {
                return;
            };
            input.action = ControlAction::Spin(action);
            if self.input.focused.as_ref().is_some_and(|target| {
                target.path == input.path && target.node_in(self.frame.scene()).is_some()
            }) {
                self.input.discard_spin_draft();
            }
        }
        let search = self
            .frame
            .scene()
            .at_path(&input.path)
            .is_some_and(|node| node.kind == ItemKind::SearchField);
        let changed = match input.action {
            ControlAction::TextCommand(command) => {
                self.input.focused.as_ref().is_some_and(|target| {
                    target.path == input.path
                        && target.row_key == self.frame.scene().row_key_at(&target.path)
                }) && self.run_text_command(command)
            }
            ControlAction::Select(index) if search => {
                self.pending_clipboard = None;
                self.input.select_search_suggestion(
                    &mut self.component,
                    self.frame.scene(),
                    index,
                    Instant::now(),
                )
            }
            ControlAction::ClearSearch if search => {
                self.pending_clipboard = None;
                self.input.clear_search(
                    &mut self.component,
                    self.frame.scene(),
                    &input.path,
                    Instant::now(),
                )
            }
            action => self
                .component
                .control_at(self.frame.scene(), &input.path, action),
        };
        if changed || self.component.scene_dirty() {
            self.refresh_scene();
        } else if self
            .frame
            .scene()
            .at_path(&input.path)
            .is_some_and(|node| node.list.is_some() || node.kind == ItemKind::TabBar)
        {
            self.relayout();
        } else {
            self.update_editor();
        }
    }

    pub(super) fn apply_accessible_layout_change(
        &mut self,
        input: ControlInput,
        reveal: impl FnOnce(&mut Interaction, &Node, &LayoutNode, &[usize]) -> bool,
    ) {
        if !self
            .component
            .control_at(self.frame.scene(), &input.path, input.action)
        {
            self.refresh_after_update_with_caret(false, false);
            return;
        }
        self.sync_base_scene();
        self.prepare_frame(self.transition_epoch.elapsed());
        // Reveal the affected control before UIKit receives the new accessibility tree.
        if let Some(layout) = self.frame.layout()
            && reveal(&mut self.input, self.frame.scene(), layout, &input.path)
        {
            self.prepare_frame(self.transition_epoch.elapsed());
        }
        self.layout_changed(false);
    }

    pub(super) fn commit_spin(&mut self) {
        if let Some(input) = self.input.commit_spin_draft() {
            self.apply_control(input);
        }
    }

    pub(super) fn apply_split_resize(&mut self, input: SplitResize) {
        let changed = if let Some(sizes) = &input.sizes {
            self.component
                .resize_split_sizes_at(self.frame.scene(), &input.path, sizes)
        } else {
            self.component
                .resize_split_at(self.frame.scene(), &input.path, &input.weights)
        };
        if changed {
            self.refresh_scene();
        }
    }

    pub(super) fn input_modifiers(&self) -> xrack_runtime::KeyModifiers {
        let control = self.modifiers.control_key();
        let meta = self.modifiers.super_key();
        xrack_runtime::KeyModifiers {
            control,
            shift: self.modifiers.shift_key(),
            alt: self.modifiers.alt_key(),
            meta,
            primary: if cfg!(any(target_os = "macos", target_os = "ios")) {
                meta
            } else {
                control
            },
        }
    }
}
