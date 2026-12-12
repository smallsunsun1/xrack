use super::*;

impl<C: Component> Application<C> {
    pub(crate) fn sync_window_effects(&mut self, now: Instant) {
        let effects = self
            .frame
            .prepared()
            .map_or_else(WindowEffects::default, PreparedFrame::window_effects);
        self.timers.sync(now, effects.timers());
        self.button_animations.sync(&effects.button_animations);
        self.native_dialogs.sync(&effects.dialogs());
        self.image_playback.sync(now, effects.playback());
        self.media.sync(effects.media());
    }

    pub(super) fn tick_image_playback(&mut self, now: Instant) {
        if self.image_playback.advance(now) {
            self.refresh_after_update(false);
        }
        for _ in 0..64 {
            let Some(delivery) = self.image_playback.next_finished() else {
                break;
            };
            if delivery.finish() {
                self.refresh_after_update(false);
            }
        }
    }

    pub(super) fn present_native_dialog(&mut self) {
        let (Some(state), Some(events)) = (&self.state, &self.events) else {
            return;
        };
        let Some(request) = self.native_dialogs.begin_next() else {
            return;
        };
        #[cfg(not(target_os = "android"))]
        let parent = state.window.clone();
        #[cfg(target_os = "android")]
        let parent = state.android_app.clone();
        #[cfg(target_os = "ios")]
        let queue = state.ios_modal_queue.clone();
        let events = events.clone();
        let id = request.id;
        if self
            .tasks
            .spawn(async move {
                if request.is_abandoned() {
                    events.post(UserEvent::NativeDialogFinished {
                        id,
                        result: NativeDialogResult::Abandoned,
                    });
                    return;
                }
                #[cfg(not(any(target_os = "android", target_os = "ios")))]
                let result = native_dialog::present(&parent, &request).await;
                #[cfg(target_os = "ios")]
                let result = match native_dialog::present(&parent, &request, queue).await {
                    native_dialog::IosDialogResult::Ready(result) => result,
                    native_dialog::IosDialogResult::ImportedFolders(folders) => {
                        events.post(UserEvent::IosFoldersImported { id, folders });
                        return;
                    }
                };
                #[cfg(target_os = "android")]
                let result = match native_dialog::present(&parent, &request).await {
                    native_dialog::AndroidDialogResult::Ready(result) => result,
                    native_dialog::AndroidDialogResult::Imported(files) => {
                        events.post(UserEvent::AndroidDocumentsImported { id, files });
                        return;
                    }
                };
                events.post(UserEvent::NativeDialogFinished { id, result });
            })
            .is_err()
        {
            self.process_user_event(UserEvent::NativeDialogFinished {
                id,
                result: NativeDialogResult::Failed("The UI executor is closed.".into()),
            });
        }
    }

    pub(super) fn tick_timers(&mut self, now: Instant) {
        for _ in 0..64 {
            let Some(delivery) = self.timers.next_due(now) else {
                break;
            };
            #[cfg(target_os = "macos")]
            let timing = (self.frame_presentation != PresentationProfile::Disabled)
                .then(|| (Instant::now(), self.base_scene.clone()));
            if delivery.fire() {
                // A callback may stop another due timer or remove its owning subtree.
                self.refresh_after_update(false);
                #[cfg(target_os = "macos")]
                if let Some((started, previous)) = timing {
                    self.timer_presentation
                        .delivered(started, &previous, &self.base_scene);
                }
            }
        }
    }

    pub(super) fn tick_table_hold(&mut self, now: Instant) {
        if self.frame.layout().is_some_and(|layout| {
            self.input
                .advance_table_touch_hold(self.frame.scene(), layout, now)
        }) {
            self.update_editor();
        }
    }

    pub(super) fn apply_inspection_input(
        &mut self,
        inspector: &xrack_runtime::WindowInspector,
        action: xrack_runtime::RecordedAction,
    ) -> Result<(), String> {
        use xrack_runtime::RecordedAction;
        if self.pointer_capture.is_some() || self.scroll_contact.is_some() {
            return Err("The window is already handling a pointer gesture".into());
        }
        let (id, allowed) = match &action {
            RecordedAction::Click { id } => (id, &[ItemKind::Button][..]),
            RecordedAction::Fill { id, .. } => (
                id,
                &[
                    ItemKind::SearchField,
                    ItemKind::LineEdit,
                    ItemKind::TextEdit,
                ][..],
            ),
            RecordedAction::Reload { .. } => return Err("Expected a pointer or text action".into()),
        };
        let path = inspector
            .input_path(self.frame.scene(), id)
            .ok_or_else(|| format!("Target {id} is absent, repeated, or ambiguous"))?;
        let node = self
            .frame
            .scene()
            .at_path(&path)
            .ok_or("Target disappeared")?;
        if !allowed.contains(&node.kind)
            || node.is_password()
            || matches!(action, RecordedAction::Fill { .. }) && node.text_read_only()
        {
            return Err(format!(
                "Target {id} does not support that inspection action"
            ));
        }
        let item = self
            .frame
            .layout()
            .and_then(|layout| layout.at_path(&path))
            .filter(|item| item.visible && item.enabled)
            .ok_or("Target is hidden or disabled")?;
        let bounds = item.visible_window_bounds(item.bounds);
        if bounds.width <= 0.0 || bounds.height <= 0.0 {
            return Err("Target is outside the visible window".into());
        }
        let point = Point {
            x: bounds.x + bounds.width * 0.5,
            y: bounds.y + bounds.height * 0.5,
        };
        let hit = self.frame.layout().and_then(|layout| {
            self.input.pointer_move(self.frame.scene(), layout, point);
            self.input.pointer_hover_target(self.frame.scene(), layout)
        });
        if !hit.is_some_and(|target| target.path == path) {
            return Err("Target center is covered by another control".into());
        }
        let contact = PointerContact::Mouse(PointerButton::Primary);
        self.left_pointer(ElementState::Pressed, None);
        self.start_pointer(contact, point, Instant::now());
        let now = Instant::now();
        self.release_pointer(contact, point, now);
        self.left_pointer(
            ElementState::Released,
            Some(PointerClick {
                touch_device: None,
                point,
                time: now,
            }),
        );
        self.publish_hover();
        if let RecordedAction::Fill { text, .. } = action {
            if !self
                .input
                .focused
                .as_ref()
                .is_some_and(|target| target.path == path)
            {
                return Err("The text target did not receive keyboard focus".into());
            }
            self.edit_text_from(EditAction::ReplaceAll(&text), EditSource::Atomic);
        }
        Ok(())
    }
}
