//! Bridge text and clipboard operations and publish window commands.

use super::*;

impl PreviewScene {
    pub(super) fn text_command(&mut self, scene: &Node, command: TextCommand) {
        match command {
            TextCommand::SelectAll
            | TextCommand::SelectWord
            | TextCommand::ClearSelection
            | TextCommand::SetSelection { .. } => {
                self.input.apply_text_selection(scene, command);
                self.reveal_editor_caret = true;
            }
            TextCommand::Undo | TextCommand::Redo => {
                self.input.replay_text_edit(
                    &mut self.component,
                    scene,
                    command == TextCommand::Redo,
                );
            }
            TextCommand::Cut | TextCommand::Copy | TextCommand::Paste => {
                self.request_text_clipboard(scene, command);
            }
        }
    }

    pub(super) fn request_text_clipboard(&mut self, scene: &Node, command: TextCommand) -> bool {
        self.clipboard_edit = None;
        self.input.break_text_edit_group();
        let Some(context) = TextEditContext::for_clipboard(&self.input, scene, command) else {
            return false;
        };
        let text = (command != TextCommand::Paste).then(|| context.clipboard_text());
        let html = text.as_ref().and_then(|_| context.selection_html(scene));
        let edit = (command != TextCommand::Copy).then_some(ClipboardEdit::Text {
            context,
            cut: command == TextCommand::Cut,
        });
        self.queue_clipboard(text, html, edit);
        true
    }

    pub(super) fn queue_clipboard(
        &mut self,
        text: Option<String>,
        html: Option<String>,
        edit: Option<ClipboardEdit>,
    ) {
        static NEXT: AtomicU64 = AtomicU64::new(1);
        let id = NEXT.fetch_add(1, Ordering::Relaxed);
        self.clipboard_request = Some((ClipboardRequest { id, text }, html));
        self.clipboard_edit = edit.map(|edit| (id, edit));
    }

    pub fn take_clipboard_request(&mut self) -> Option<ClipboardRequest> {
        self.take_clipboard_request_with_html()
            .map(|(request, _)| request)
    }

    /// Consume the same pending request as the plain API, including an
    /// optional text/html representation for an opt-in copy or cut.
    pub fn take_clipboard_request_with_html(
        &mut self,
    ) -> Option<(ClipboardRequest, Option<String>)> {
        self.clipboard_request.take()
    }

    /// Whether a pending paste can also receive HTML from the host.
    pub fn wants_formatted_paste(&self, id: u64) -> bool {
        let Some((
            pending,
            ClipboardEdit::Text {
                context,
                cut: false,
            },
        )) = &self.clipboard_edit
        else {
            return false;
        };
        *pending == id
            && self.frame.as_ref().is_some_and(|frame| {
                context.is_current(&self.input, frame.scene())
                    && context.wants_formatted_paste(frame.scene())
            })
    }

    pub fn finish_clipboard(&mut self, id: u64, success: bool, text: &str) -> bool {
        self.finish_clipboard_with_html(id, success, text, None)
    }

    /// Finish the same request once, using plain text whenever the optional
    /// HTML is not supported or differs from the clipboard's plain text.
    pub fn finish_clipboard_with_html(
        &mut self,
        id: u64,
        success: bool,
        text: &str,
        html: Option<&str>,
    ) -> bool {
        let Some((_, edit)) = self.clipboard_edit.take_if(|(pending, _)| *pending == id) else {
            return false;
        };
        let Some((scene, layout)) = self
            .frame
            .as_ref()
            .filter(|_| success)
            .map(PreparedFrame::parts)
        else {
            return false;
        };
        match edit {
            ClipboardEdit::Text { context, cut } if context.is_current(&self.input, scene) => {
                if !cut
                    && let Some(fragment) =
                        html.and_then(|html| context.formatted_paste(scene, text, html))
                {
                    let _scroll = self.scroll.enter();
                    let _focus = self.focus.enter();
                    self.reveal_editor_caret = true;
                    return self.input.insert_formatted_text(
                        &mut self.component,
                        scene,
                        &fragment,
                        Instant::now(),
                    );
                }
                let action = if cut {
                    EditAction::Delete
                } else if !text.is_empty() {
                    EditAction::Insert(text)
                } else {
                    return false;
                };
                self.edit_from(
                    action,
                    if cut {
                        EditSource::Atomic
                    } else {
                        EditSource::Paste
                    },
                );
                true
            }
            ClipboardEdit::Table { destination, apply }
                if self.input.table_paste_target(scene, layout).as_ref() == Some(&destination) =>
            {
                let _scroll = self.scroll.enter();
                let _focus = self.focus.enter();
                apply(text)
            }
            _ => false,
        }
    }

    #[doc(hidden)]
    pub fn set_window_active(&mut self, active: bool) {
        self.window_selected = active;
        self.publish_window_status(self.window_status);
    }

    pub(super) fn publish_window_status(&mut self, mut status: xrack_runtime::WindowStatus) {
        status.active = self.window_selected && status.minimized != Some(true);
        let deactivated = self.window_status.active && !status.active;
        if deactivated {
            self.ime_area = None;
            self.discard_back_gesture();
            self.release_gamepads();
            self.clipboard_request = None;
            self.clipboard_edit = None;
            self.embedded_text_menu = None;
            self.input.set_touch_selection_handles(false);
            self.cancel_composition_session(None);
            self.cancel_touch_stream();
            self.direct_pointers.clear();
            self.drag_contact = None;
            self.cancel_delay_key();
            self.input.cancel_press();
            self.leave();
            self.input.dismiss_tooltip();
        }
        self.window_status = status;
        self.input.set_editor_window_active(status.active);
        self.component.publish_window_status(status);
        if deactivated && let Some(frame) = &self.frame {
            let (scene, layout) = frame.parts();
            // Clear reactive focus and deliver loss before the next frame's
            // animations can use input held by the previous active window.
            let _scroll = self.scroll.enter();
            let _focus = self.focus.enter();
            for event in self.focus_observers.sync(&self.input, scene, layout, false) {
                event.apply(&mut self.component, scene);
            }
        }
    }

    pub fn window_status(&self) -> xrack_runtime::WindowStatus {
        self.window_status
    }

    pub fn request_window_restore(&mut self) {
        let mut status = self.window_status;
        status.minimized = Some(false);
        status.maximized = false;
        status.full_screen = false;
        self.publish_window_status(status);
    }

    pub(super) fn apply_window_commands(&mut self) -> bool {
        use xrack_runtime::WindowCommand::*;
        let mut status = self.window_status;
        for command in self.component.take_window_commands() {
            match command {
                Minimize => status.minimized = Some(true),
                Maximize | Restore | ToggleMaximized => {
                    status.maximized = match command {
                        Maximize => true,
                        Restore => false,
                        _ => status.full_screen || !status.maximized,
                    };
                    status.minimized = Some(false);
                    status.full_screen = false;
                }
                SetFullScreen(_) | ToggleFullScreen => {
                    status.full_screen = match command {
                        SetFullScreen(enabled) => enabled,
                        _ => !status.full_screen,
                    };
                    if status.full_screen {
                        status.minimized = Some(false);
                    }
                }
            }
        }
        if status == self.window_status {
            return false;
        }
        self.publish_window_status(status);
        true
    }

    pub fn window_closed(&self) -> bool {
        self.window_closed
    }

    pub fn begin_native_dialog(&mut self) -> Option<NativeDialogPresentation> {
        if self.window_closed {
            return None;
        }
        self.dialogs.begin_next()
    }

    pub fn finish_native_dialog(&mut self, id: u64, result: NativeDialogResult) -> bool {
        let _scroll = self.scroll.enter();
        let _focus = self.focus.enter();
        self.dialogs.complete(id, result)
    }

    pub(crate) fn native_dialog_is_current(&self, id: u64) -> bool {
        self.dialogs.is_active_request_live(id)
    }

    pub(crate) fn refresh_native_dialogs(&mut self, renderer: &mut Renderer) {
        if self.component.scene_dirty() {
            self.refresh_input_frame(renderer);
            if let Some(frame) = &self.frame {
                self.dialogs.sync(&frame.window_effects().dialogs());
            }
        }
    }

    pub(super) fn sync_window_effects(&mut self, frame: &PreparedFrame) -> bool {
        let effects = self
            .session
            .sync_effects(Some(frame), self.manual_time.unwrap_or_else(Instant::now));
        self.button_animations.sync(&effects.button_animations);
        self.dialogs.sync(&effects.dialogs());
        let media_changed = self.media.sync(effects.media());
        self.image_playback
            .sync(self.clock + self.sampled_at, effects.playback())
            || media_changed
    }
}
