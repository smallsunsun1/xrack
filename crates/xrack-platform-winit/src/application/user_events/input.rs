//! Input and focus events, including cancellation of stale Android tokens.
use super::*;

impl<C: Component> Application<C> {
    pub(super) fn event_web_view(&mut self, command: web_view::Command) {
        let window = self.state.as_ref().map(|state| state.window.as_ref());
        self.web_views.command(window, command);
        if let Some(window) = window {
            if let Some(layout) = self.frame.layout() {
                self.web_views.sync(
                    self.frame.scene(),
                    layout,
                    &self.input,
                    window.scale_factor(),
                );
            }
            window.request_redraw();
        }
    }

    #[cfg(any(target_os = "android", target_os = "ios"))]
    pub(super) fn event_file_drag(&mut self, command: file_drag::Command) {
        self.file_drags.command(command);
        if let Some(state) = &self.state {
            if let Some(layout) = self.frame.layout() {
                self.file_drags
                    .sync(&state.window, self.frame.scene(), layout, &self.input);
            }
            state.window.request_redraw();
        }
    }

    #[cfg(target_os = "ios")]
    pub(super) fn event_ios_text_menu(&mut self, session: u64, item: Option<usize>) {
        let menu = self
            .state
            .as_ref()
            .and_then(|state| state.ios_edit_menu.as_ref())
            .and_then(|menu| menu.take(session));
        if let Some(menu) = menu {
            if let (Some(layout), Some(item)) = (self.frame.layout(), item)
                && self.ios_application_active
                && let Some(action) =
                    self.input
                        .native_text_menu_input(menu, self.frame.scene(), layout, item)
            {
                self.apply_control(action);
            } else {
                self.update_accessibility();
            }
        }
    }

    #[cfg(target_os = "ios")]
    pub(super) fn event_ios_control_key(
        &mut self,
        event: KeyEvent,
        modifiers: ModifiersState,
        modifier_key: Option<ios::keyboard::ModifierKey>,
    ) {
        self.modifiers = modifiers;
        if let Some(key) = modifier_key {
            self.ios_held_modifiers.update(key, event.state);
            let flag = key.flag();
            self.modifiers
                .set(flag, self.ios_held_modifiers.flags().contains(flag));
        }
        self.keyboard_input(&event, false);
    }

    #[cfg(target_os = "ios")]
    pub(super) fn event_ios_key_cancelled(&mut self) {
        self.modifiers = ModifiersState::empty();
        self.ios_held_modifiers = Default::default();
        self.ios_edit_menu_escape_pressed = false;
        self.input.cancel_press();
        self.update_editor();
    }

    #[cfg(target_os = "ios")]
    pub(super) fn event_ios_scroll_to_top(&mut self) {
        if self.ios_application_active
            && let Some(layout) = self.frame.layout()
            && self.input.scroll_to_top(self.frame.scene(), layout)
        {
            self.relayout_with_caret(false);
        }
    }

    #[cfg(target_os = "ios")]
    pub(super) fn event_ios_back_requested(&mut self, request: AccessibilityEscape) {
        if self.ios_application_active {
            self.perform_accessibility_escape(request);
        }
    }

    #[cfg(target_os = "ios")]
    pub(super) fn event_ios_back_gesture(&mut self, gesture: ios::back::Gesture) {
        let changed = match gesture {
            ios::back::Gesture::Move {
                request,
                displacement,
            } if self.ios_application_active
                && self.accessibility_escape().as_ref() == Some(&request) =>
            {
                match request {
                    AccessibilityEscape::Control {
                        target,
                        action: ControlAction::StackBack { .. },
                    } => self.input.follow_system_back(
                        self.frame.scene(),
                        &target.path,
                        displacement,
                    ),
                    _ => false,
                }
            }
            ios::back::Gesture::Move { .. } => self.input.discard_system_back(),
            ios::back::Gesture::End(request) => {
                let changed = if self.ios_application_active {
                    self.input.finish_system_back(request.is_some())
                } else {
                    self.input.discard_system_back()
                };
                if self.ios_application_active
                    && let Some(request) = request
                {
                    self.perform_accessibility_escape(request);
                }
                changed
            }
        };
        if changed && let Some(state) = &self.state {
            state.window.request_redraw();
        }
    }

    #[cfg(target_os = "android")]
    pub(super) fn event_android_back(&mut self, token: i64, phase: i32, progress: f32) {
        let current = self.state.as_ref().is_some_and(|state| {
            state
                .android_text
                .as_ref()
                .is_some_and(|input| input.owns_token(token))
        });
        if !current {
            return;
        }
        match phase {
            0 => {
                self.discard_android_back_gesture();
                self.android_back_gesture =
                    self.android_back_target().map(|target| AndroidBackGesture {
                        target,
                        contact: None,
                        system_progress: false,
                    });
                if self.android_back_gesture.is_some() {
                    self.cancel_drag();
                    self.cancel_direct_scroll();
                    self.cancel_scale_rotate();
                    self.cancel_all_pointers();
                }
            }
            1 => {
                self.finish_android_back_gesture(false);
            }
            2 => {
                if let Some(target) = self.finish_android_back_gesture(true)
                    && self.android_back_target().as_ref() == Some(&target)
                {
                    self.perform_android_back(target);
                }
            }
            3 => {
                if let Some(target) = self.android_back_target() {
                    self.perform_android_back(target);
                } else if let Some(input) = self
                    .state
                    .as_ref()
                    .and_then(|state| state.android_text.as_ref())
                    && let Err(error) = input.finish_system_back()
                {
                    eprintln!("XRack Android back: {error}");
                }
            }
            4 => self.android_back_progress(progress),
            _ => {}
        }
    }

    #[cfg(target_os = "ios")]
    pub(super) fn event_ios_files_copied(
        &mut self,
        window: WindowId,
        input: xrack_layout::FileDragInput,
        directory: Arc<tempfile::TempDir>,
    ) {
        if self.update_native_file_drag(window, input)
            && let Some(bridge) = self
                .state
                .as_mut()
                .and_then(|state| state.file_drop.as_mut())
        {
            bridge.keep(directory);
        }
    }

    #[cfg(target_os = "ios")]
    pub(super) fn event_ios_text_drag_started(&mut self, window: WindowId) {
        if let Some(state) = self
            .state
            .as_ref()
            .filter(|state| state.window.id() == window)
        {
            if let Some(menu) = &state.ios_edit_menu {
                menu.dismiss();
            }
            self.cancel_drag();
            self.cancel_direct_scroll();
        }
    }

    #[cfg(target_os = "ios")]
    pub(super) fn event_ios_selected_text_held(
        &mut self,
        window: WindowId,
        target: Target,
        context: xrack_layout::TextEditContext,
        point: Point,
    ) {
        if self.ios_application_active
            && self
                .state
                .as_ref()
                .is_some_and(|state| state.window.id() == window && state.window.has_focus())
            && context.is_current(&self.input, self.frame.scene())
        {
            self.cancel_drag();
            self.cancel_direct_scroll();
            self.input.set_touch_selection_handles(true);
            self.open_touch_selection_menu(target, point);
            self.update_editor();
        }
    }

    #[cfg(target_os = "android")]
    pub(super) fn event_android_accessibility(
        &mut self,
        token: i64,
        event: accesskit_winit::Event,
    ) {
        if self
            .state
            .as_ref()
            .is_some_and(|state| state.accessibility.owns_token(token))
        {
            self.accessibility_event(event);
        }
    }
}
