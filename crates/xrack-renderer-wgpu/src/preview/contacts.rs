//! Track press delays, multiple contacts, gestures, and drag sources.

use super::*;

impl PreviewScene {
    pub fn press_delay_key(&mut self, key: ActivationKey) -> bool {
        if self.delay_key.is_some()
            || self.pointer_capture.is_some()
            || !self.delay_keyboard_enabled()
        {
            return false;
        }
        let Some((scene, layout)) = self.frame.as_ref().map(PreparedFrame::parts) else {
            return false;
        };
        self.input.key_press_with_scene(scene, key);
        self.input
            .begin_key_delay(scene, layout, key, Instant::now());
        self.delay_key = Some(key);
        true
    }

    pub fn release_delay_key(&mut self, key: ActivationKey) -> bool {
        if self.delay_key != Some(key) {
            return false;
        }
        self.delay_key = None;
        let Some((scene, layout)) = self.frame.as_ref().map(PreparedFrame::parts) else {
            return false;
        };
        let _scroll = self.scroll.enter();
        let _focus = self.focus.enter();
        if let Some(ControlInput { path, action }) =
            self.input.advance_delay(scene, layout, Instant::now())
        {
            self.component.control_at(scene, &path, action);
        }
        if let Some(target) = self.input.key_release_with_scene(scene, key)
            && scene.interactive_at_path(&target.path).is_some_and(|node| {
                node.kind == ItemKind::DelayButton && node.boolean("checked", false)
            })
        {
            self.component.control_at(
                scene,
                &target.path,
                xrack_runtime::ControlAction::DelayButton(false),
            );
        }
        true
    }

    pub fn cancel_delay_key(&mut self) -> bool {
        if let Some(key) = self.delay_key.take() {
            self.input.key_release_target(key);
            return true;
        }
        false
    }

    pub fn press_contact(&mut self, contact: PointerContact, point: Point, pan: bool) -> bool {
        self.press_contact_at(contact, point, pan, Instant::now())
    }

    pub(crate) fn press_contact_at(
        &mut self,
        contact: PointerContact,
        point: Point,
        pan: bool,
        sampled_at: Instant,
    ) -> bool {
        self.host_fling_contact = None;
        self.input.cancel_host_fling_handoff();
        if self.touch_scale_rotate(contact, point, TouchPhase::Started) {
            return true;
        }
        let mut captured = false;
        if contact.primary {
            if contact.event.is_touch {
                self.leave();
            } else {
                self.hover_pointer = Some(point);
            }
            if pan {
                captured = self.begin_pan(point);
            } else if contact.event.button == PointerButton::Primary {
                captured = self.begin_pointer_for_device(
                    point,
                    contact.event.is_touch,
                    contact.event.modifiers.control || contact.event.modifiers.meta,
                );
                if contact.event.is_touch
                    && self.pointer_capture.is_none()
                    && let Some((scene, layout)) = self.frame.as_ref().map(PreparedFrame::parts)
                    && self.input.begin_scroll_gesture(
                        scene,
                        layout,
                        point,
                        sampled_at,
                        ScrollGestureKind::Touch,
                    )
                {
                    self.pointer_capture = Some(PointerCapture::ScrollGesture);
                    captured = true;
                }
            }
            self.widget_contact = self.pointer_capture.is_some().then_some(contact.id);
        }

        if matches!(
            self.pointer_capture,
            Some(
                PointerCapture::ScrollBar { .. }
                    | PointerCapture::TableSelection
                    | PointerCapture::TableResize
                    | PointerCapture::TableReorder
            )
        ) {
            return true;
        }
        let Some((scene, layout)) = self.frame.as_ref().map(PreparedFrame::parts) else {
            return captured;
        };
        let _scroll = self.scroll.enter();
        let _focus = self.focus.enter();
        if !contact.event.is_touch {
            self.input.pointer_move(scene, layout, point);
            if contact.primary && contact.event.button == PointerButton::Primary {
                if self.pointer_capture.is_none()
                    && !self.input.menu_open()
                    && !self.input.choice_open()
                    && let Some(caret) = self.input.hovered.as_ref().and_then(|target| {
                        PointerCaret::new(
                            &self.input,
                            scene,
                            layout,
                            target,
                            point,
                            point,
                            contact.event.modifiers.shift,
                        )
                    })
                {
                    self.input.pointer_press_in_scene(scene, layout);
                    self.input.spin_press(scene, layout);
                    let caret = caret.mouse_press(&mut self.input, Instant::now());
                    self.pointer_carets.clear();
                    self.pointer_carets.push(caret);
                    self.clipboard_edit = None;
                    self.pointer_capture = Some(PointerCapture::TextSelection);
                    return true;
                }
                self.input.arm_drag(scene, layout, point);
                self.drag_contact = self.input.drag_position().map(|_| DragContact {
                    id: contact.id,
                    requested: contact.event.modifiers.drag_action(),
                    captured: false,
                });
                if self.pointer_capture.is_none()
                    && self.input.press_table_drag_selection(
                        scene,
                        layout,
                        contact.event.modifiers.control || contact.event.modifiers.meta,
                    )
                {
                    self.input.spin_press(scene, layout);
                    self.pointer_capture = Some(PointerCapture::TableSelection);
                    return true;
                }
            }
        }
        let mut context = PointerContext {
            input: &mut self.input,
            component: &mut self.component,
            scene,
            layout,
        };
        self.direct_pointers
            .begin(&mut context, contact, point, Instant::now())
            || captured
    }

    pub(crate) fn touch_scroll_axes(&self, id: u64) -> Option<[bool; 2]> {
        if self.widget_contact != Some(id)
            || !matches!(self.pointer_capture, Some(PointerCapture::ScrollGesture))
            || self.direct_pointers.contains(id)
            || self
                .scale_rotate
                .observes_touch(scale_rotate_gestures::ContactId((), id))
            || self.embedded_selection_drag.is_some()
        {
            return None;
        }
        let (scene, layout) = self.frame.as_ref()?.parts();
        self.input.touch_scroll_axes(scene, layout)
    }

    pub(crate) fn set_host_scroll_axes(&mut self, id: u64, axes: [bool; 2]) {
        if self.widget_contact == Some(id) {
            self.input.set_host_scroll_axes(axes);
            self.host_fling_contact = axes.contains(&true).then_some(id);
        }
    }

    pub(crate) fn take_host_scroll(&mut self, id: u64) -> [f32; 4] {
        if self.widget_contact == Some(id) {
            self.input.take_host_scroll()
        } else {
            [0.0; 4]
        }
    }

    pub(crate) fn host_scroll_fling(&self, id: u64, sampled_at: Instant) -> [f32; 2] {
        if self.widget_contact == Some(id) {
            self.input.host_scroll_fling(sampled_at)
        } else {
            [0.0; 2]
        }
    }

    pub(crate) fn take_host_fling_handoff(&mut self, id: u64) -> (bool, Option<[f32; 4]>) {
        if self.host_fling_contact != Some(id) {
            return (false, None);
        }
        let (pending, sample) = self.input.take_host_fling_handoff();
        if !pending {
            self.host_fling_contact = None;
        }
        (pending, sample)
    }

    pub(crate) fn cancel_host_fling(&mut self, id: u64) {
        if self.host_fling_contact == Some(id) {
            self.host_fling_contact = None;
            self.input.cancel_scroll_gesture();
        }
    }

    pub fn move_contact(&mut self, contact: PointerContact, point: Point) -> bool {
        self.move_contact_at(contact, point, Instant::now())
    }

    pub(crate) fn move_contact_at(
        &mut self,
        contact: PointerContact,
        point: Point,
        sampled_at: Instant,
    ) -> bool {
        if self.touch_scale_rotate(contact, point, TouchPhase::Moved)
            || self.move_drag_contact(contact, point)
        {
            return true;
        }
        let mut changed = contact.primary && self.move_pointer_at(point, sampled_at);
        if !contact.event.is_touch {
            changed |= self.hover(point);
        }
        let Some((scene, layout)) = self.frame.as_ref().map(PreparedFrame::parts) else {
            return changed;
        };
        let _scroll = self.scroll.enter();
        let _focus = self.focus.enter();
        let mut context = PointerContext {
            input: &mut self.input,
            component: &mut self.component,
            scene,
            layout,
        };
        self.direct_pointers.advance(&mut context, contact, point) || changed
    }

    pub fn finish_contact(
        &mut self,
        contact: PointerContact,
        point: Point,
        click: bool,
        canceled: bool,
    ) -> bool {
        self.finish_contact_at(contact, point, click, canceled, Instant::now())
    }

    pub(crate) fn finish_contact_at(
        &mut self,
        contact: PointerContact,
        point: Point,
        click: bool,
        canceled: bool,
        sampled_at: Instant,
    ) -> bool {
        let phase = if canceled {
            TouchPhase::Cancelled
        } else {
            TouchPhase::Ended
        };
        if self.widget_contact == Some(contact.id) {
            self.widget_contact = None;
        }
        if self.touch_scale_rotate(contact, point, phase)
            || self.finish_drag_contact(contact, point, canceled)
        {
            self.last_button_click = None;
            self.discard_direct_contact(contact, point);
            return true;
        }
        if !self.direct_pointers.contains(contact.id) {
            if !contact.primary {
                return false;
            }
            if contact.event.button == PointerButton::Primary {
                self.direct_pointers.clear_click();
            }
            return if canceled {
                self.last_button_click = None;
                self.cancel_widget_capture()
            } else {
                self.release_pointer_with_modifiers(
                    point,
                    click && contact.event.button == PointerButton::Primary,
                    contact.event.modifiers,
                    contact.event.is_touch,
                    sampled_at,
                )
            };
        }
        if contact.primary {
            self.last_button_click = None;
        }
        if !canceled && contact.primary {
            self.move_pointer_at(point, sampled_at);
            if !contact.event.is_touch {
                self.hover(point);
            }
        }
        let Some((scene, layout)) = self.frame.as_ref().map(PreparedFrame::parts) else {
            return false;
        };
        let _scroll = self.scroll.enter();
        let _focus = self.focus.enter();
        let mut context = PointerContext {
            input: &mut self.input,
            component: &mut self.component,
            scene,
            layout,
        };
        let Some(release) = self
            .direct_pointers
            .release(&mut context, contact, point, canceled)
        else {
            return false;
        };
        let activate = if contact.primary
            && matches!(self.pointer_capture, Some(PointerCapture::ScrollGesture))
        {
            self.pointer_capture = None;
            if canceled {
                self.input.cancel_scroll_table_drag();
                self.input.cancel_scroll_gesture();
                false
            } else {
                let end = self.input.end_scroll_gesture_sample(
                    scene,
                    layout,
                    point,
                    sampled_at,
                    Instant::now(),
                );
                if let Some(ControlInput { path, action }) = end.control {
                    self.component.control_at(scene, &path, action);
                }
                end.tap
            }
        } else if !contact.event.is_touch && contact.event.button == PointerButton::Primary {
            self.input.pointer_release_target() == release.target
        } else {
            false
        };
        if activate && let Some(target) = release.target {
            let mut context = PointerContext {
                input: &mut self.input,
                component: &mut self.component,
                scene,
                layout,
            };
            self.direct_pointers
                .click(&mut context, &target, contact, point, Instant::now());
            if contact.primary && contact.event.is_touch {
                self.note_text_editor_tap(point);
            }
        } else if contact.primary && contact.event.button == PointerButton::Primary {
            self.direct_pointers.clear_click();
        }
        true
    }

    pub(super) fn note_text_editor_tap(&mut self, point: Point) {
        if let Some((scene, layout)) = self.frame.as_ref().map(PreparedFrame::parts) {
            self.tapped_text_editor = self
                .input
                .touch_text_target(scene, layout, point)
                .is_some_and(|target| self.input.focused.as_ref() == Some(&target));
            if self.tapped_text_editor {
                self.input.set_touch_selection_handles(true);
            }
        }
    }

    pub(crate) fn take_touch_keyboard_request(&mut self) -> Option<EmbeddedKeyboardRequest> {
        let tapped_editor = std::mem::take(&mut self.tapped_text_editor);
        if self.input.take_scroll_keyboard_dismissal() {
            Some(EmbeddedKeyboardRequest::Dismiss)
        } else if tapped_editor {
            Some(EmbeddedKeyboardRequest::Show)
        } else {
            None
        }
    }

    fn cancel_contact_capture<const N: usize>(&mut self, contacts: [u64; N]) {
        if self
            .widget_contact
            .is_none_or(|owner| contacts.contains(&owner))
        {
            self.cancel_widget_capture();
        }
        let Some((scene, layout)) = self.frame.as_ref().map(PreparedFrame::parts) else {
            return;
        };
        let mut context = PointerContext {
            input: &mut self.input,
            component: &mut self.component,
            scene,
            layout,
        };
        for id in contacts {
            self.direct_pointers.cancel(&mut context, id);
        }
        self.direct_pointers.clear_click();
    }

    fn discard_direct_contact(&mut self, contact: PointerContact, point: Point) {
        let Some((scene, layout)) = self.frame.as_ref().map(PreparedFrame::parts) else {
            return;
        };
        let mut context = PointerContext {
            input: &mut self.input,
            component: &mut self.component,
            scene,
            layout,
        };
        self.direct_pointers
            .release(&mut context, contact, point, true);
    }

    fn touch_scale_rotate(
        &mut self,
        contact: PointerContact,
        point: Point,
        phase: TouchPhase,
    ) -> bool {
        if !contact.event.is_touch {
            return false;
        }
        let Some((scene, layout)) = self.frame.as_ref().map(PreparedFrame::parts) else {
            return false;
        };
        let scene = scene.clone();
        let _scroll = self.scroll.enter();
        let _focus = self.focus.enter();
        let (consumed, deliveries) = self.scale_rotate.touch(
            &scale_rotate_gestures::Context {
                scene: &scene,
                layout,
                input: &self.input,
            },
            scale_rotate_gestures::ContactId((), contact.id),
            phase,
            point,
        );
        if deliveries
            .iter()
            .flatten()
            .any(|event| event.event == "started")
            && let scale_rotate_gestures::GrabHandoff::Contacts(pair) =
                self.scale_rotate.exclusive_handoff()
        {
            let contacts = pair.map(|id| id.1);
            if self
                .drag_contact
                .as_ref()
                .is_some_and(|drag| contacts.contains(&drag.id))
            {
                self.drag_contact = None;
                let update = self.input.cancel_drag();
                self.dispatch_drag(update, &scene);
            }
            self.cancel_contact_capture(contacts);
        }
        for delivery in deliveries.into_iter().flatten() {
            delivery.apply(&mut self.component, &scene);
        }
        consumed
    }

    fn move_drag_contact(&mut self, contact: PointerContact, point: Point) -> bool {
        let Some(drag) = self
            .drag_contact
            .as_mut()
            .filter(|drag| drag.id == contact.id)
        else {
            return false;
        };
        let Some((scene, layout)) = self.frame.as_ref().map(PreparedFrame::parts) else {
            return false;
        };
        let scene = scene.clone();
        drag.requested = contact.event.modifiers.drag_action();
        let update = self
            .input
            .drag_motion(&scene, layout, point, drag.requested);
        let started = update.captured && !drag.captured;
        drag.captured |= update.captured;
        let captured = drag.captured;
        let _scroll = self.scroll.enter();
        let _focus = self.focus.enter();
        if started {
            self.cancel_contact_capture([contact.id]);
        }
        self.dispatch_drag(update, &scene);
        captured
    }

    fn finish_drag_contact(
        &mut self,
        contact: PointerContact,
        point: Point,
        canceled: bool,
    ) -> bool {
        if !self
            .drag_contact
            .as_ref()
            .is_some_and(|drag| drag.id == contact.id)
        {
            return false;
        }
        let Some(drag) = self.drag_contact.take() else {
            return false;
        };
        let Some((scene, layout)) = self.frame.as_ref().map(PreparedFrame::parts) else {
            return drag.captured;
        };
        let scene = scene.clone();
        let update = if canceled {
            self.input.cancel_drag()
        } else {
            self.input
                .finish_drag(&scene, layout, point, contact.event.modifiers.drag_action())
        };
        let captured = drag.captured || update.captured;
        let _scroll = self.scroll.enter();
        let _focus = self.focus.enter();
        self.dispatch_drag(update, &scene);
        captured
    }

    pub(super) fn dispatch_drag(&mut self, update: DragUpdate, scene: &Node) -> bool {
        let mut changed = update.captured;
        for event in update.events {
            changed |= event.apply(&mut self.component, scene);
        }
        changed
    }

    pub fn file_drag(
        &mut self,
        sequence: u64,
        point: Point,
        paths: Vec<String>,
        drop: bool,
    ) -> bool {
        let Some((scene, layout)) = self.frame.as_ref().map(PreparedFrame::parts) else {
            return false;
        };
        let scene = scene.clone();
        let paths: std::sync::Arc<[String]> = paths.into();
        let event = if drop {
            let Some(target) = self
                .input
                .file_drop_scope(layout)
                .target(&scene, layout, point, &paths)
            else {
                return self.leave_file_drag(sequence);
            };
            FileDragInput::Dropped {
                sequence,
                point,
                paths,
                target,
            }
        } else {
            FileDragInput::Moved {
                sequence,
                point,
                paths,
            }
        };
        let update = self.input.file_drag_event(&scene, layout, event);
        let _scroll = self.scroll.enter();
        let _focus = self.focus.enter();
        self.dispatch_drag(update, &scene)
    }

    pub fn leave_file_drag(&mut self, sequence: u64) -> bool {
        let Some((scene, layout)) = self.frame.as_ref().map(PreparedFrame::parts) else {
            return false;
        };
        let scene = scene.clone();
        let update = self
            .input
            .file_drag_event(&scene, layout, FileDragInput::Left { sequence });
        let _scroll = self.scroll.enter();
        let _focus = self.focus.enter();
        self.dispatch_drag(update, &scene)
    }

    pub(crate) fn native_file_drag(&mut self, event: FileDragInput) -> bool {
        let Some((scene, layout)) = self.frame.as_ref().map(PreparedFrame::parts) else {
            return false;
        };
        let scene = scene.clone();
        let update = self.input.file_drag_event(&scene, layout, event);
        let dropped = update
            .events
            .iter()
            .any(|event| matches!(event.event, xrack_runtime::DragEvent::FilesDropped(_)));
        let _scroll = self.scroll.enter();
        let _focus = self.focus.enter();
        self.dispatch_drag(update, &scene);
        dropped
    }

    pub(crate) fn clear_native_file_drag(&mut self) {
        self.input.clear_file_drag();
    }

    pub fn begin_pointer(&mut self, point: Point) -> bool {
        self.begin_pointer_for_device(point, false, false)
    }
}
