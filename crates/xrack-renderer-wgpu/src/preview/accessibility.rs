//! Route accessibility and native selection, suggestion, and menu actions.

use super::*;

impl PreviewScene {
    pub(crate) fn embedded_accessibility_action(
        &mut self,
        target: xrack_layout::Target,
        action: crate::EmbeddedAccessAction<'_>,
    ) -> bool {
        use crate::EmbeddedAccessAction;
        let Some((scene, layout)) = self.embedded_accessibility_frame(&target) else {
            return false;
        };
        let (scene, layout) = (scene.clone(), layout.clone());
        let Some(node) = target.node_in(&scene) else {
            return false;
        };
        let _scroll = self.scroll.enter();
        let _focus = self.focus.enter();
        match action {
            EmbeddedAccessAction::Focus => {
                self.input.focus_target(&scene, &layout, target);
                true
            }
            EmbeddedAccessAction::Edit(value) => {
                self.input.focus_target(&scene, &layout, target);
                self.input.edit_text(
                    &mut self.component,
                    &scene,
                    EditAction::ReplaceAll(value),
                    EditSource::Atomic,
                    Instant::now(),
                )
            }
            EmbeddedAccessAction::Control(action) => self.apply_control(
                &scene,
                ControlInput {
                    path: target.path,
                    action,
                },
            ),
            EmbeddedAccessAction::Range(action) => {
                self.component.adjust_range_at(&scene, &target.path, action)
            }
            EmbeddedAccessAction::Scroll(offsets) => [
                xrack_runtime::Orientation::Horizontal,
                xrack_runtime::Orientation::Vertical,
            ]
            .into_iter()
            .zip(offsets)
            .fold(false, |moved, (axis, offset)| {
                offset.is_some_and(|offset| {
                    self.input
                        .accessibility_scroll_to(&layout, &target.path, axis, offset)
                }) || moved
            }),
            EmbeddedAccessAction::Activate => {
                if node.boolean("focus-on-click", true) {
                    self.input.accessibility_focus(target.clone());
                }
                if let Some(command) = self
                    .input
                    .dialog_button(&scene, &layout, &target)
                    .or_else(|| self.input.calendar_activate(&scene, &layout, &target))
                    .or_else(|| self.input.select_group_option(&scene, &layout, &target))
                {
                    self.apply_control(&scene, command)
                } else {
                    self.component.dispatch_at(&scene, &target.path, "clicked");
                    true
                }
            }
        }
    }

    pub(crate) fn begin_embedded_text_menu(
        &mut self,
        renderer: &mut Renderer,
        point: Point,
    ) -> Option<EmbeddedTextMenu> {
        self.refresh_native_editor(renderer);
        if self.embedded_selection_drag.is_some()
            || self.input.direct_pointer_claimed()
            || self.input.drag_position().is_some()
        {
            return None;
        }
        let (scene, layout) = self.prepared_frame()?.parts();
        let (scene, layout) = (scene.clone(), layout.clone());
        if self
            .input
            .touch_context_menu_target(&scene, &layout, point)
            .is_some()
        {
            return None;
        }
        let target = self.input.touch_text_target(&scene, &layout, point)?;
        self.cancel_touch_stream();
        let _scroll = self.scroll.enter();
        let _focus = self.focus.enter();
        if !renderer
            .text
            .hold_editor_at(&mut self.input, &scene, &layout, &target, point)
        {
            return None;
        }
        self.clipboard_request = None;
        self.clipboard_edit = None;
        self.prepare_embedded_text_menu(renderer, &scene, &layout, target, point)
    }

    pub(crate) fn embedded_committed_suggestion_at(&self, point: Point) -> bool {
        let Some((scene, layout)) = self.prepared_frame().map(PreparedFrame::parts) else {
            return false;
        };
        let Some(target) = &self.input.focused else {
            return false;
        };
        target
            .node_in(scene)
            .zip(layout.at_path(&target.path))
            .is_some_and(|(node, item)| {
                item.visible_window_bounds(item.bounds).contains(point)
                    && self.input.editor.as_ref().is_some_and(|editor| {
                        editor.has_committed_suggestion(&self.input.editor_value(node))
                    })
            })
    }

    pub(crate) fn embedded_selection_controls_active(&self) -> bool {
        self.embedded_text_menu.is_some() || self.embedded_selection_drag.is_some()
    }

    fn prepare_embedded_text_menu(
        &mut self,
        renderer: &Renderer,
        scene: &Node,
        layout: &LayoutNode,
        target: xrack_layout::Target,
        point: Point,
    ) -> Option<EmbeddedTextMenu> {
        if !self
            .input
            .open_touch_text_menu(scene, layout, target, point)
        {
            return None;
        }
        let menu = self.input.take_native_text_menu()?;
        let keyboard = self.input.floating_keyboard();
        let mut anchor =
            renderer
                .text
                .editor_menu_anchor(scene, layout, &mut self.input, keyboard)?;
        if !renderer
            .text
            .touch_selection_handles(scene, layout, &self.input)
            .is_empty()
        {
            // Keep the native toolbar outside the hit area of both selection knobs.
            anchor = Rect::new(
                anchor.x,
                anchor.y - 12.0,
                anchor.width,
                anchor.height + 24.0,
            )
            .intersect(layout.bounds);
        }
        let commands = EmbeddedTextCommand::ALL
            .into_iter()
            .filter(|action| {
                menu.commands()
                    .any(|(_, command)| command == action.command())
            })
            .fold(0, |mask, action| mask | (1 << action as u32));
        if commands == 0 {
            return None;
        }
        let session = menu.session();
        self.embedded_text_menu = Some(menu);
        Some(EmbeddedTextMenu {
            session,
            commands,
            anchor,
        })
    }

    pub(crate) fn dismiss_embedded_text_menu(&mut self, session: u64) {
        self.embedded_text_menu
            .take_if(|menu| menu.session() == session);
        self.pending_text_menu
            .take_if(|menu| menu.session == session);
    }

    pub(crate) fn take_embedded_text_menu(&mut self) -> Option<EmbeddedTextMenu> {
        self.pending_text_menu
            .take()
            .filter(|menu| self.embedded_text_menu_is_current(menu.session))
    }

    pub(crate) fn embedded_selection_touch(
        &mut self,
        renderer: &mut Renderer,
        contact: PointerContact,
        phase: EmbeddedTouchPhase,
        point: Point,
    ) -> bool {
        if let Some((owner, drag)) = self.embedded_selection_drag.take() {
            if owner != contact.id {
                self.embedded_selection_drag = Some((owner, drag));
                return true;
            }
            self.update_embedded_selection_drag(renderer, owner, drag, phase, point);
            return true;
        }
        if phase != EmbeddedTouchPhase::Begin
            || !contact.primary
            || self.input.touch_selection_target().is_none()
        {
            return false;
        }
        self.refresh_native_editor(renderer);
        let Some(frame) = &self.frame else {
            return false;
        };
        let (scene, layout) = frame.parts();
        let drag = TouchSelectionDrag::begin(&renderer.text, &mut self.input, scene, layout, point);
        if let Some(drag) = drag {
            self.embedded_text_menu = None;
            self.pending_text_menu = None;
            self.clipboard_request = None;
            self.clipboard_edit = None;
            self.embedded_selection_drag = Some((contact.id, drag));
            true
        } else {
            self.input.set_touch_selection_handles(false);
            false
        }
    }

    fn update_embedded_selection_drag(
        &mut self,
        renderer: &mut Renderer,
        owner: u64,
        drag: TouchSelectionDrag,
        phase: EmbeddedTouchPhase,
        point: Point,
    ) {
        self.refresh_native_editor(renderer);
        let valid = self
            .frame
            .as_ref()
            .is_some_and(|frame| drag.is_current(&self.input, frame.scene()));
        if valid
            && matches!(phase, EmbeddedTouchPhase::Move | EmbeddedTouchPhase::End)
            && let Some(frame) = &self.frame
        {
            let (scene, layout) = frame.parts();
            let (scene, layout) = (scene.clone(), layout.clone());
            drag.update(&renderer.text, &mut self.input, &scene, &layout, point);
            self.focus_observers.sync_text_editor(&self.input, &scene);
            if phase == EmbeddedTouchPhase::End {
                self.pending_text_menu =
                    self.prepare_embedded_text_menu(renderer, &scene, &layout, drag.target, point);
                self.input.finish_touch_selection_scroll();
                return;
            }
        } else {
            self.input.finish_touch_selection_scroll();
            if !valid {
                self.input.set_touch_selection_handles(false);
            }
        }
        if phase == EmbeddedTouchPhase::Move {
            self.embedded_selection_drag = Some((owner, drag));
        }
    }

    pub(crate) fn embedded_text_menu_is_current(&self, session: u64) -> bool {
        self.embedded_text_menu.as_ref().is_some_and(|menu| {
            menu.session() == session
                && self
                    .prepared_frame()
                    .map(PreparedFrame::parts)
                    .is_some_and(|(scene, layout)| {
                        self.input.native_text_menu_is_current(menu, scene, layout)
                    })
        })
    }

    pub(crate) fn embedded_text_menu_command(
        &mut self,
        session: u64,
        command: EmbeddedTextCommand,
    ) -> bool {
        // A stale callback or a command omitted by the host must not
        // consume a different, still-usable menu. Consume an accepted
        // command before dispatch so reentrant callbacks cannot run it twice.
        let Some((entry, _)) = self
            .embedded_text_menu
            .as_ref()
            .filter(|menu| menu.session() == session)
            .and_then(|menu| {
                menu.commands()
                    .find(|(_, candidate)| *candidate == command.command())
            })
        else {
            return false;
        };
        let Some(menu) = self.embedded_text_menu.take() else {
            return false;
        };
        let Some((scene, layout)) = self.prepared_frame().map(PreparedFrame::parts) else {
            return false;
        };
        let scene = scene.clone();
        let Some(action) = self
            .input
            .native_text_menu_input(menu, &scene, layout, entry)
        else {
            return false;
        };
        let _scroll = self.scroll.enter();
        let _focus = self.focus.enter();
        self.apply_control(&scene, action)
    }
}

pub(super) fn embedded_text_offsets(text: &str, positions: [usize; 2]) -> Option<[usize; 2]> {
    let byte = |position| {
        let mut utf16 = 0;
        for (offset, character) in text.char_indices() {
            if utf16 == position {
                return Some(offset);
            }
            utf16 += character.len_utf16();
            if utf16 > position {
                return None;
            }
        }
        (utf16 == position).then_some(text.len())
    };
    Some([byte(positions[0])?, byte(positions[1])?])
}
