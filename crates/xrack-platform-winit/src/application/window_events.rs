use super::*;

impl<C: Component> Application<C> {
    pub(super) fn canvas_callback_scope(
        &mut self,
    ) -> Option<xrack_renderer_wgpu::CanvasCallbackScope> {
        self.state.as_mut().map(|state| {
            state
                .renderer
                .set_canvas_device_scale(state.window.scale_factor() as f32);
            state
                .renderer
                .canvas_callback_scope(self.base_scene.clone())
        })
    }

    pub(super) fn window_event_at(&mut self, id: WindowId, event: WindowEvent, at: Instant) {
        #[cfg(target_os = "windows")]
        if matches!(event, WindowEvent::Moved(_))
            && let Some(state) = &self.state
            && state.window.id() == id
        {
            self.web_views.parent_moved();
        }
        let _canvas = self.canvas_callback_scope();
        let _scope = self.tasks.enter();
        let _focus = self.focus_requests.enter();
        let _scroll = self.scroll_requests.enter();
        let Some(state) = self.state.as_mut().filter(|state| state.window.id() == id) else {
            return;
        };
        #[cfg(not(any(target_os = "ios", target_os = "android")))]
        state.accessibility.process_event(&state.window, &event);
        let scale = state.window.scale_factor();
        let publish_hover = match &event {
            WindowEvent::CursorMoved { position, .. } => {
                self.hover_pointer =
                    (!matches!(self.scroll_contact, Some(ScrollContact::Touch(..))))
                        .then_some(*position);
                true
            }
            WindowEvent::CursorLeft { .. }
            | WindowEvent::Focused(false)
            | WindowEvent::Occluded(true) => {
                self.hover_pointer = None;
                true
            }
            WindowEvent::Touch(touch) if touch.phase == TouchPhase::Started => {
                self.hover_pointer = None;
                true
            }
            _ => false,
        };
        let point = self
            .hover_pointer
            .map(|position| {
                let logical = position.to_logical::<f32>(scale);
                Point {
                    x: logical.x,
                    y: logical.y,
                }
            })
            .or_else(|| self.input.pointer_position());
        if let WindowEvent::MouseInput {
            button: MouseButton::Left,
            state: button,
            ..
        } = &event
        {
            if std::mem::take(&mut self.inspection_press) && *button == ElementState::Released {
                return;
            }
            if *button == ElementState::Pressed
                && self.scroll_contact.is_none()
                && self.pointer_capture.is_none()
                && let Some((layout, point)) = self.frame.layout().zip(point)
                && let Some(inspector) = self.component.window_inspector(&self.base_scene)
                && (inspector.picking() || self.modifiers.alt_key())
            {
                let scene = self.frame.scene();
                let picked =
                    xrack_layout::inspection_scene_view(scene, layout, point, &mut Vec::new())
                        .is_some_and(|(view, item, local, path)| {
                            let point = xrack_runtime::Point2D::new(
                                xrack_runtime::Length((local.x - item.bounds.x).into()),
                                xrack_runtime::Length((local.y - item.bounds.y).into()),
                            );
                            let (hit, _, _) = xrack_runtime::scene3d::inspect_scene_view(
                                view,
                                [item.bounds.width.into(), item.bounds.height.into()],
                                point,
                                false,
                            );
                            hit.valid && inspector.pick_spatial(&path, &hit.object_id)
                        });
                if !picked {
                    let path = self.input.inspection_path(scene, layout, point);
                    inspector.pick(path.as_deref());
                }
                self.inspection_press = true;
                state.window.request_redraw();
                return;
            }
        }
        let mouse = match &event {
            WindowEvent::MouseInput { button, state, .. }
                if !matches!(self.scroll_contact, Some(ScrollContact::Touch(..))) =>
            {
                PointerContact::for_mouse(*button)
                    .zip(point)
                    .map(|(contact, point)| (contact, *state, point, Instant::now()))
            }
            _ => None,
        };
        let moved =
            matches!(&event, WindowEvent::CursorMoved { .. }) && self.hover_pointer.is_some();
        if matches!(
            &event,
            WindowEvent::Focused(false) | WindowEvent::Occluded(true)
        ) {
            #[cfg(target_os = "ios")]
            self.cancel_ios_pointer_button();
            self.cancel_all_pointers();
        } else if matches!(&event, WindowEvent::CursorLeft { .. })
            && self
                .pointer_capture
                .as_ref()
                .is_some_and(|capture| matches!(capture.contact, PointerContact::Mouse(_)))
        {
            self.cancel_pointer();
        }
        if let Some((contact, ElementState::Released, point, now)) = mouse {
            self.release_pointer(contact, point, now);
        }
        self.handle_window_event(event, at);
        if let Some((contact, ElementState::Pressed, point, now)) = mouse {
            self.start_pointer(contact, point, now);
        } else if moved && let Some(point) = point {
            self.move_mouse_pointer(point);
        }
        if publish_hover {
            self.publish_hover();
        }
    }
    #[cfg(target_os = "ios")]
    pub(super) fn ios_pointer_event(&mut self, event: ios::pointer::PointerInputEvent) {
        use ios::pointer::PointerInputEvent;

        let Some(state) = &self.state else { return };
        if !self.ios_application_active
            || matches!(self.scroll_contact, Some(ScrollContact::Touch(..)))
        {
            return;
        }
        let id = state.window.id();
        let scale = state.window.scale_factor();
        let device_id = DeviceId::dummy();
        match event {
            PointerInputEvent::Moved(position) => {
                if self.ios_pressed_button.is_none() {
                    self.window_event(
                        id,
                        WindowEvent::CursorMoved {
                            device_id,
                            position: position.to_physical(scale),
                        },
                    );
                }
            }
            PointerInputEvent::Left => {
                if self.ios_pressed_button.is_none() && self.hover_pointer.is_some() {
                    self.window_event(id, WindowEvent::CursorLeft { device_id });
                }
            }
            PointerInputEvent::Button {
                button,
                position,
                phase,
                modifiers,
                at,
            } => {
                let modifiers = modifiers | self.ios_held_modifiers.flags();
                let button = if phase == TouchPhase::Started {
                    if self.ios_pressed_button.is_some() {
                        return;
                    }
                    let routed = if button == MouseButton::Left && modifiers.control_key() {
                        MouseButton::Right
                    } else {
                        button
                    };
                    self.ios_pressed_button = Some(ios::pointer::ButtonPress {
                        physical: button,
                        routed,
                    });
                    routed
                } else {
                    let Some(press) = self
                        .ios_pressed_button
                        .filter(|press| press.physical == button)
                    else {
                        return;
                    };
                    press.routed
                };
                let position = position.to_physical(scale);
                let size = state.window.inner_size();
                self.modifiers = modifiers;
                self.window_event(
                    id,
                    WindowEvent::CursorMoved {
                        device_id,
                        position,
                    },
                );
                match phase {
                    TouchPhase::Started => self.window_event_at(
                        id,
                        WindowEvent::MouseInput {
                            device_id,
                            state: ElementState::Pressed,
                            button,
                        },
                        at,
                    ),
                    TouchPhase::Ended => {
                        self.ios_pressed_button = None;
                        self.window_event_at(
                            id,
                            WindowEvent::MouseInput {
                                device_id,
                                state: ElementState::Released,
                                button,
                            },
                            at,
                        );
                        if position.x < 0.0
                            || position.x >= f64::from(size.width)
                            || position.y < 0.0
                            || position.y >= f64::from(size.height)
                        {
                            self.window_event(id, WindowEvent::CursorLeft { device_id });
                        }
                    }
                    _ => {}
                }
            }
            PointerInputEvent::ButtonCancelled(button) => {
                if self
                    .ios_pressed_button
                    .is_some_and(|press| press.physical == button)
                {
                    self.cancel_ios_pointer_button();
                    self.window_event(id, WindowEvent::CursorLeft { device_id });
                    self.update_editor();
                }
            }
            PointerInputEvent::Transform {
                position,
                delta,
                phase,
            } => {
                if phase == TouchPhase::Started && self.hover_pointer.is_none() {
                    let Some((position, layout)) = position.zip(self.frame.layout()) else {
                        return;
                    };
                    self.input.pointer_move(
                        self.frame.scene(),
                        layout,
                        Point {
                            x: position.x as f32,
                            y: position.y as f32,
                        },
                    );
                }
                self.update_trackpad_gesture(device_id, phase, delta);
            }
            PointerInputEvent::Scroll {
                position,
                delta,
                phase,
                modifiers,
            } => {
                if delta.x != 0.0 || delta.y != 0.0 {
                    // A trackpad pan's gesture location can move with the scroll.
                    // Keep routing from the last actual pointer location when available.
                    if self.hover_pointer.is_none()
                        && let Some(layout) = self.frame.layout()
                    {
                        self.input.pointer_move(
                            self.frame.scene(),
                            layout,
                            Point {
                                x: position.x as f32,
                                y: position.y as f32,
                            },
                        );
                    }
                    // Dispatch with the keyboard state carried by this scroll event.
                    let modifiers = modifiers | self.ios_held_modifiers.flags();
                    let previous_modifiers = std::mem::replace(&mut self.modifiers, modifiers);
                    self.window_event(
                        id,
                        WindowEvent::MouseWheel {
                            device_id,
                            delta: MouseScrollDelta::PixelDelta(delta.to_physical(scale)),
                            phase,
                        },
                    );
                    self.modifiers = previous_modifiers;
                } else if matches!(phase, TouchPhase::Started | TouchPhase::Cancelled) {
                    self.input.reset_wheel_adjustment();
                }
            }
        }
    }

    #[cfg(target_os = "ios")]
    pub(super) fn cancel_ios_pointer_button(&mut self) {
        let Some(press) = self.ios_pressed_button.take() else {
            return;
        };
        let button = press.routed;
        if let Some(contact) = PointerContact::for_mouse(button) {
            self.cancel_pointer_contact(contact);
        }
        if button == MouseButton::Left {
            self.inspection_press = false;
            self.cancel_drag();
            self.cancel_direct_scroll();
            self.input.cancel_press();
        }
    }

    pub(super) fn handle_window_event(&mut self, event: WindowEvent, at: Instant) {
        if matches!(
            &event,
            WindowEvent::MouseInput { .. }
                | WindowEvent::MouseWheel { .. }
                | WindowEvent::KeyboardInput { .. }
                | WindowEvent::Ime(_)
                | WindowEvent::Touch(_)
        ) {
            self.profile_input_at = Some(at);
        }
        if self.state.is_none() {
            return;
        }
        match event {
            WindowEvent::ThemeChanged(theme) => {
                self.update_system_appearance(color_scheme(Some(theme)), None);
            }
            change @ (WindowEvent::Resized(_) | WindowEvent::ScaleFactorChanged { .. }) => {
                let request_redraw: fn(&Window) =
                    if matches!(change, WindowEvent::ScaleFactorChanged { .. }) {
                        self.cancel_scale_rotate();
                        Window::request_redraw
                    } else {
                        request_resize_redraw
                    };
                self.publish_viewport();
                self.prepare_frame(self.transition_epoch.elapsed());
                self.refresh_editor_with_caret(CaretFollow::Viewports, request_redraw);
            }
            WindowEvent::RedrawRequested => {
                if let Err(error) = self.redraw(false) {
                    self.fail(error);
                }
            }
            #[cfg(not(target_os = "android"))]
            WindowEvent::Touch(touch) => {
                #[cfg(target_os = "ios")]
                if touch.phase == TouchPhase::Started {
                    self.cancel_ios_pointer_button();
                }
                self.touch_event(touch);
            }
            #[cfg(not(target_os = "android"))]
            WindowEvent::PinchGesture {
                device_id,
                delta,
                phase,
            } => {
                self.update_trackpad_gesture(
                    device_id,
                    phase,
                    scale_rotate::TrackpadDelta::Scale(delta),
                );
            }
            #[cfg(not(target_os = "android"))]
            WindowEvent::RotationGesture {
                device_id,
                delta,
                phase,
            } => {
                self.update_trackpad_gesture(
                    device_id,
                    phase,
                    scale_rotate::TrackpadDelta::Rotation(f64::from(delta)),
                );
            }
            WindowEvent::CursorMoved { position, .. } => {
                #[cfg(target_os = "macos")]
                if let Some(state) = self.state.as_mut()
                    && state.resize_drag.is_some()
                    && state.update_client_resize(self.frame.layout().is_some_and(|layout| {
                        self.input
                            .window_gestures_allowed(self.frame.scene(), layout)
                    }))
                {
                    return;
                }
                let Some(state) = self.state.as_ref() else {
                    return;
                };
                let p = position.to_logical::<f32>(state.window.scale_factor());
                let point = Point { x: p.x, y: p.y };
                if let Some(layout) = self.frame.layout()
                    && self
                        .input
                        .take_window_move(self.frame.scene(), layout, point)
                {
                    #[cfg(not(target_os = "android"))]
                    let _ = state.window.drag_window();
                    return;
                }
                match &mut self.scroll_contact {
                    Some(ScrollContact::Touch(..)) => return,
                    Some(
                        ScrollContact::MousePan(last)
                        | ScrollContact::MouseControl(last)
                        | ScrollContact::MouseViewport(last),
                    ) => {
                        *last = point;
                        self.move_direct_scroll(point, Instant::now());
                        return;
                    }
                    None => {
                        if self.move_direct_scroll(point, Instant::now()) {
                            self.scroll_contact = Some(ScrollContact::MouseViewport(point));
                            return;
                        }
                    }
                }
                if self.move_drag(point, Instant::now()) {
                    return;
                }
                let Some(state) = self.state.as_ref() else {
                    return;
                };
                if let Some(layout) = self.frame.layout() {
                    let before_resize = self.window_resize_cursor();
                    let changed = self.input.pointer_move(self.frame.scene(), layout, point);
                    if self.input.table_row_move_drag(layout, Instant::now()) {
                        state.window.request_redraw();
                        return;
                    }
                    let drag_was_claimed = self.input.table_drag_selection_claimed();
                    if self.input.move_table_drag_selection(layout, Instant::now()) {
                        if drag_was_claimed {
                            state.window.request_redraw();
                        } else {
                            self.update_editor();
                        }
                        return;
                    }
                    if changed || before_resize != self.window_resize_cursor() {
                        state.window.request_redraw();
                    }
                }
                if let Some(update) = self
                    .frame
                    .layout()
                    .and_then(|layout| self.input.scroll_bar_drag(self.frame.scene(), layout))
                {
                    self.apply_scroll_bar(update, false);
                    return;
                }
                if let Some(input) = self
                    .frame
                    .layout()
                    .and_then(|layout| self.input.split_drag(self.frame.scene(), layout))
                {
                    self.apply_split_resize(input);
                    return;
                }
                if let Some(input) = self.frame.layout().and_then(|layout| {
                    self.input
                        .table_resize_drag(self.frame.scene(), layout)
                        .or_else(|| self.input.table_row_resize_drag(self.frame.scene(), layout))
                }) {
                    self.apply_control(input);
                    return;
                }
                if self
                    .frame
                    .layout()
                    .is_some_and(|layout| self.input.table_column_move_drag(layout, Instant::now()))
                {
                    if let Some(state) = &self.state {
                        state.window.request_redraw();
                    }
                    return;
                }
                if self.input.pressed.is_some()
                    && self.input.pressed == self.input.focused
                    && self.input.focused.as_ref().is_some_and(|target| {
                        self.frame
                            .scene()
                            .at_path(&target.path)
                            .is_some_and(|node| self.input.is_text_editor(node, target))
                    })
                {
                    self.place_text_caret(point, true, None, true);
                    self.refresh_editor(false);
                }
                if let Some(input) = self
                    .frame
                    .layout()
                    .and_then(|layout| self.input.slider_drag(self.frame.scene(), layout))
                {
                    self.adjust_range(input);
                } else if self.input.has_slider_preview() {
                    if let Some(state) = &self.state {
                        state.window.request_redraw();
                    }
                }
            }
            WindowEvent::CursorLeft { .. } => {
                if matches!(self.scroll_contact, Some(ScrollContact::Touch(..))) {
                    return;
                }
                self.last_button_click = None;
                self.cancel_drag();
                self.input.pointer_leave();
                if let Some(state) = &self.state {
                    state.window.request_redraw();
                }
            }
            WindowEvent::MouseWheel { delta, phase, .. } => {
                if matches!(self.scroll_contact, Some(ScrollContact::Touch(..))) {
                    return;
                }
                self.cancel_direct_scroll();
                if matches!(phase, TouchPhase::Started | TouchPhase::Cancelled) {
                    self.input.reset_wheel_adjustment();
                }
                if self.input.cancel_delay() {
                    self.update_editor();
                }
                self.dismiss_tooltip();
                let Some(state) = self.state.as_ref() else {
                    return;
                };
                let scale = state.window.scale_factor();
                let (delta, lines) = match delta {
                    MouseScrollDelta::LineDelta(x, y) => (
                        Point {
                            x: -x * 28.0,
                            y: -y * 28.0,
                        },
                        Some(Point { x: -x, y: -y }),
                    ),
                    MouseScrollDelta::PixelDelta(position) => (
                        Point {
                            x: -(position.x / scale) as f32,
                            y: -(position.y / scale) as f32,
                        },
                        None,
                    ),
                };
                let rows = if delta.y == 0.0 {
                    0
                } else {
                    delta.y.signum() as isize * ((delta.y.abs() / 28.0).round() as isize).max(1)
                };
                if self.frame.layout().is_some_and(|layout| {
                    self.input.menu_scroll(self.frame.scene(), layout, rows)
                        || self.input.choice_scroll(self.frame.scene(), layout, rows)
                }) {
                    self.input.reset_wheel_adjustment();
                    self.update_editor();
                } else if !self.input.pointer_on_stack_slide() {
                    let event = self.wheel_event(delta, lines);
                    if self.dispatch_wheel(event) {
                        self.input.reset_wheel_adjustment();
                        return;
                    }
                    if self.adjust_wheel(event, Instant::now()) {
                        return;
                    }
                    if !self.modifiers.shift_key()
                        && delta.y.abs() > delta.x.abs()
                        && let Some(layout) = self.frame.layout()
                    {
                        let distance = lines.map_or(delta.y, |lines| lines.y);
                        match self.input.tumbler_scroll(
                            self.frame.scene(),
                            layout,
                            distance,
                            lines.is_some(),
                        ) {
                            TumblerScroll::Select(action) => {
                                self.apply_control(action);
                                return;
                            }
                            TumblerScroll::Pending => return,
                            TumblerScroll::Unhandled => {}
                        }
                    }
                    let remaining = self.scroll_text_area(delta);
                    if self.frame.layout().is_some_and(|layout| {
                        self.input.scroll_wheel_in_scene(
                            self.frame.scene(),
                            layout,
                            remaining,
                            self.modifiers.shift_key() && delta.x == 0.0,
                        )
                    }) {
                        self.relayout_with_caret(false);
                    } else if remaining != delta {
                        self.refresh_editor(false);
                    }
                }
            }
            WindowEvent::MouseInput {
                button: MouseButton::Right,
                state: ElementState::Released,
                ..
            } => {
                if self.input.pointer_on_stack_slide()
                    || matches!(self.scroll_contact, Some(ScrollContact::Touch(..)))
                {
                    return;
                }
                self.cancel_direct_scroll();
                self.dismiss_tooltip();
                if self.frame.layout().is_some_and(|layout| {
                    self.input
                        .pointer_context_menu_changes_focus(self.frame.scene(), layout)
                }) {
                    self.commit_spin();
                }
                if self.frame.layout().is_some_and(|layout| {
                    self.input
                        .open_context_menu(self.frame.scene(), layout, false)
                }) {
                    self.pending_clipboard = None;
                    self.update_editor();
                }
            }
            WindowEvent::MouseInput {
                button: button @ (MouseButton::Back | MouseButton::Forward),
                state: ElementState::Released,
                ..
            } => {
                self.cancel_direct_scroll();
                let key = if button == MouseButton::Back {
                    ShortcutKey::MouseBack
                } else {
                    ShortcutKey::MouseForward
                };
                let handled = MenuShortcut::new(key, ShortcutModifiers::default())
                    .is_some_and(|shortcut| self.route_shortcut(shortcut, false));
                if !handled && button == MouseButton::Back {
                    self.back_in_stack();
                }
            }
            WindowEvent::MouseInput {
                button: MouseButton::Middle,
                state,
                ..
            } => match (state, self.scroll_contact) {
                (ElementState::Pressed, None) if self.input.drag_position().is_none() => {
                    if let Some(point) = self.input.pointer_position() {
                        self.begin_direct_scroll(
                            ScrollContact::MousePan(point),
                            point,
                            Instant::now(),
                        );
                    }
                }
                (ElementState::Released, Some(ScrollContact::MousePan(point))) => {
                    self.end_direct_scroll(point, Instant::now());
                }
                _ => {}
            },
            WindowEvent::MouseInput {
                button: MouseButton::Left,
                state,
                ..
            } => match (state, self.scroll_contact) {
                (_, Some(ScrollContact::Touch(..))) => {}
                (
                    ElementState::Released,
                    Some(ScrollContact::MouseControl(point) | ScrollContact::MouseViewport(point)),
                ) => {
                    self.end_direct_scroll(point, Instant::now());
                }
                (ElementState::Pressed, None) => {
                    if self.window_chrome_press() {
                        return;
                    }
                    if let Some(point) = self.input.pointer_position() {
                        self.begin_direct_scroll(
                            ScrollContact::MouseControl(point),
                            point,
                            Instant::now(),
                        );
                    }
                    if self.scroll_contact.is_none() {
                        let click = self.input.pointer_position().map(|point| PointerClick {
                            touch_device: None,
                            point,
                            time: at,
                        });
                        self.left_pointer(state, click);
                        if !self.input.table_drag_selection_armed()
                            && let (Some(layout), Some(point)) =
                                (self.frame.layout(), self.input.pointer_position())
                        {
                            self.input.arm_mouse_viewport_pan(
                                self.frame.scene(),
                                layout,
                                point,
                                Instant::now(),
                            );
                        }
                    }
                }
                _ => {
                    if state == ElementState::Released
                        && (self.input.cancel_window_move()
                            || self
                                .state
                                .as_mut()
                                .is_some_and(WindowState::finish_client_resize))
                    {
                        self.layout_changed(false);
                        return;
                    }
                    self.cancel_direct_scroll();
                    let click = self.input.pointer_position().map(|point| PointerClick {
                        touch_device: None,
                        point,
                        time: at,
                    });
                    self.left_pointer(state, click);
                }
            },
            WindowEvent::ModifiersChanged(modifiers) => {
                self.modifiers = modifiers.state();
                if self.input.drag_action().is_some()
                    && let Some(point) = self.input.drag_position()
                {
                    self.move_drag(point, Instant::now());
                }
            }
            #[cfg(not(target_os = "android"))]
            WindowEvent::KeyboardInput {
                event,
                is_synthetic,
                ..
            } => {
                let event = KeyEvent::from(event);
                self.keyboard_input(&event, is_synthetic);
            }
            WindowEvent::Ime(Ime::Commit(value)) if !self.input.menu_open() => {
                if let Some(expected) = self.native_item_ime_focus.take()
                    && (self.input.focused.as_ref() != Some(&expected)
                        || expected.node_in(self.frame.scene()).is_none())
                {
                    return;
                }
                if self.input.send_text_event(
                    self.frame.scene(),
                    xrack_runtime::TextClientEvent::Commit(&value),
                ) {
                    self.refresh_scene();
                    return;
                }
                if let Some(expected) = self.list_ime_focus.take() {
                    if self.input.list_typeahead_focus(self.frame.scene()) == Some(&expected) {
                        self.list_typeahead_text(&value);
                    }
                } else if !self.list_typeahead_text(&value) {
                    self.edit_text_from(EditAction::Insert(&value), EditSource::Ime);
                }
            }
            WindowEvent::Ime(Ime::Preedit(value, cursor)) if !self.input.menu_open() => {
                if !value.is_empty() {
                    self.native_item_ime_focus = self
                        .input
                        .focused_text_client(self.frame.scene())
                        .and(self.input.focused.clone());
                }
                if self.input.send_text_event(
                    self.frame.scene(),
                    xrack_runtime::TextClientEvent::Preedit {
                        text: &value,
                        cursor,
                    },
                ) {
                    self.input.cancel_shortcut_sequence();
                    self.refresh_scene();
                    return;
                }
                self.pending_clipboard = None;
                if !value.is_empty() {
                    self.input.cancel_shortcut_sequence();
                    self.list_ime_focus =
                        self.input.list_typeahead_focus(self.frame.scene()).cloned();
                }
                if !value.is_empty() && self.input.editor.is_some() {
                    self.input.dismiss_choice();
                }
                if let Some(editor) = &mut self.input.editor {
                    editor.set_preedit(value, cursor);
                }
                self.update_editor();
            }
            WindowEvent::Ime(Ime::Disabled) => {
                self.native_item_ime_focus = None;
                if self
                    .input
                    .send_text_event(self.frame.scene(), xrack_runtime::TextClientEvent::Cancel)
                {
                    self.refresh_scene();
                }
                self.list_ime_focus = None;
                if let Some(editor) = &mut self.input.editor {
                    editor.set_preedit(String::new(), None);
                }
                if let Some(state) = &self.state {
                    state.window.request_redraw();
                }
            }
            WindowEvent::Focused(focused) => {
                self.focus_active = focused;
                #[cfg(any(target_os = "android", target_os = "ios"))]
                self.sync_permission_readiness();
                self.input.set_editor_window_active(focused);
                if !focused {
                    #[cfg(target_os = "ios")]
                    {
                        self.pending_text_drop = None;
                        self.ios_held_modifiers = Default::default();
                        self.ios_edit_menu_escape_pressed = false;
                    }
                    #[cfg(target_os = "android")]
                    {
                        self.modifiers = self.android_keyboard.clear();
                        self.media.suspend_playback(Instant::now());
                    }
                    self.cancel_scale_rotate();
                    if let Some(state) = &mut self.state {
                        state.finish_client_resize();
                    }
                    self.cancel_drag();
                    self.input.cancel_shortcut_sequence();
                    self.input.set_painted_combo_completion(None);
                    self.cancel_direct_scroll();
                    self.dismiss_tooltip();
                    #[cfg(target_os = "ios")]
                    let preserve_paste = self
                        .pending_clipboard
                        .as_ref()
                        .is_some_and(PendingClipboard::reads_text);
                    #[cfg(not(target_os = "ios"))]
                    let preserve_paste = false;
                    if !preserve_paste {
                        self.pending_clipboard = None;
                        self.commit_spin();
                        self.input.cancel_table_edit();
                    }
                    self.input.dismiss_choice();
                    self.input.dismiss_menu();
                    self.input.cancel_press();
                    self.input.pointer_leave();
                    if let Some(editor) = &mut self.input.editor {
                        editor.set_preedit(String::new(), None);
                    }
                }
                self.update_editor();
                if focused {
                    self.finish_deferred_paste();
                }
            }
            WindowEvent::Occluded(occluded) => {
                #[cfg(any(target_os = "macos", target_os = "windows", target_os = "linux"))]
                {
                    self.gamepad_occluded = occluded;
                }
                if occluded {
                    self.session.timers.reset_frame_baselines();
                    self.cancel_scale_rotate();
                    if let Some(state) = &mut self.state {
                        state.finish_client_resize();
                    }
                    self.input.cancel_window_move();
                    self.cancel_drag();
                    self.input.set_painted_combo_completion(None);
                    self.cancel_direct_scroll();
                    self.input.finish_scroll_bar();
                } else {
                    if let Some(state) = &self.state {
                        state.window.request_redraw();
                    }
                }
            }
            _ => {}
        }
    }
}
