//! Keep routing exhaustive for each target. Input handlers manage their own
//! redraw. Only ready tasks and completed dialogs request a model refresh here.
use super::*;
#[cfg(any(target_os = "android", target_os = "ios"))]
mod dialogs;
#[cfg(any(target_os = "macos", target_os = "android", target_os = "ios"))]
mod frames;
mod input;
#[cfg(any(target_os = "android", target_os = "ios"))]
mod services;

impl<C: Component> Application<C> {
    pub(crate) fn process_user_event(&mut self, event: UserEvent) {
        let processed = match event {
            #[cfg(target_os = "macos")]
            UserEvent::FrameRetired => return self.event_frame_retired(),
            #[cfg(target_os = "macos")]
            UserEvent::MacDisplayOptionsChanged => return self.sync_mac_display_options(),
            #[cfg(target_os = "macos")]
            UserEvent::DrawableReady(signal) => return self.event_drawable_ready(signal),
            #[cfg(not(any(target_os = "android", target_os = "ios", target_family = "wasm")))]
            UserEvent::WindowSubmitted(signal) => {
                if let Some(state) = &mut self.state
                    && state.pipeline.matches(&signal)
                {
                    match state.pipeline.drain() {
                        Ok(Some(timing)) => {
                            if timing.deferred_redraws > 0 {
                                state.window.request_redraw();
                            }
                            if let Some(profiler) = &mut self.frame_profiler {
                                profiler.pipeline_complete(timing);
                            }
                        }
                        Ok(None) => {}
                        Err(error) => self.fail(error),
                    }
                }
                return;
            }
            UserEvent::PollTasks => self.tasks.poll_ready(),
            UserEvent::WebView(command) => return self.event_web_view(command),
            UserEvent::Clipboard(reply) => {
                self.finish_clipboard(reply);
                return;
            }
            #[cfg(any(target_os = "android", target_os = "ios"))]
            UserEvent::FileDrag(command) => return self.event_file_drag(command),
            #[cfg(target_os = "ios")]
            UserEvent::IosReadClipboard(id) => {
                self.read_ios_clipboard(id);
                return;
            }
            #[cfg(target_os = "ios")]
            UserEvent::IosText(edit) => {
                self.commit_ios_text(edit);
                return;
            }
            #[cfg(target_os = "ios")]
            UserEvent::IosTextMenu(session, item) => {
                return self.event_ios_text_menu(session, item);
            }
            #[cfg(target_os = "ios")]
            UserEvent::IosControlKey(event, modifiers, modifier_key) => {
                return self.event_ios_control_key(event, modifiers, modifier_key);
            }
            #[cfg(target_os = "ios")]
            UserEvent::IosKeyCancelled => return self.event_ios_key_cancelled(),
            #[cfg(target_os = "ios")]
            UserEvent::IosPointer(event) => {
                self.ios_pointer_event(event);
                return;
            }
            #[cfg(target_os = "ios")]
            UserEvent::IosContentGeometryChanged => {
                self.publish_viewport();
                self.relayout();
                return;
            }
            #[cfg(target_os = "ios")]
            UserEvent::IosKeyboardTransition(duration) => {
                return self.event_ios_keyboard_transition(duration);
            }
            #[cfg(target_os = "ios")]
            UserEvent::IosAccessibilityPreferencesChanged => {
                return self.event_ios_accessibility_preferences_changed();
            }
            #[cfg(target_os = "ios")]
            UserEvent::IosAppearanceChanged => {
                self.sync_ios_appearance();
                return;
            }
            #[cfg(target_os = "ios")]
            UserEvent::IosSceneActive(active) => return self.event_ios_scene_active(active),
            #[cfg(any(target_os = "android", target_os = "ios"))]
            UserEvent::ObserveSubmissions(monitor) => {
                self.submission_monitor = monitor;
                return;
            }
            #[cfg(any(target_os = "android", target_os = "ios"))]
            UserEvent::SetAnimationFrameRate(rate) => {
                return self.event_set_animation_frame_rate(rate);
            }
            #[cfg(target_os = "ios")]
            UserEvent::RenderOnDisplayLink(enabled) => {
                self.render_on_display_link = enabled;
                return;
            }
            #[cfg(target_os = "ios")]
            UserEvent::IosDisplayFrame => return self.event_ios_display_frame(),
            #[cfg(target_os = "ios")]
            UserEvent::IosScrollToTop => return self.event_ios_scroll_to_top(),
            #[cfg(target_os = "ios")]
            UserEvent::IosBackRequested(request) => return self.event_ios_back_requested(request),
            #[cfg(target_os = "ios")]
            UserEvent::IosBackGesture(gesture) => return self.event_ios_back_gesture(gesture),
            #[cfg(target_os = "ios")]
            UserEvent::IosTransfer(request) => return self.event_ios_transfer(request),
            #[cfg(target_os = "ios")]
            UserEvent::IosSelectDirectory(request) => {
                return self.event_ios_select_directory(request);
            }
            #[cfg(target_os = "ios")]
            UserEvent::IosOpenDocument(request) => return self.event_ios_open_document(request),
            #[cfg(any(target_os = "android", target_os = "ios"))]
            UserEvent::SelectContact(request) => return self.event_select_contact(request),
            #[cfg(any(target_os = "android", target_os = "ios"))]
            UserEvent::ScanBarcode(request) => return self.event_scan_barcode(request),
            #[cfg(any(target_os = "android", target_os = "ios"))]
            UserEvent::PrintPdf(request) => return self.event_print_pdf(request),
            #[cfg(any(target_os = "android", target_os = "ios"))]
            UserEvent::PreviewFile(request) => return self.event_preview_file(request),
            #[cfg(any(target_os = "android", target_os = "ios"))]
            UserEvent::EditCalendarEvent(request) => {
                return self.event_edit_calendar_event(request);
            }
            #[cfg(any(target_os = "android", target_os = "ios"))]
            UserEvent::SelectDateTime(request) => return self.event_select_date_time(request),
            #[cfg(any(target_os = "android", target_os = "ios"))]
            UserEvent::SelectMedia(request) => return self.event_select_media(request),
            #[cfg(target_os = "ios")]
            UserEvent::IosSelectColor(request) => return self.event_ios_select_color(request),
            UserEvent::NativeDialogFinished { id, result } => {
                self.native_dialogs.complete(id, result)
            }
            #[cfg(target_os = "ios")]
            UserEvent::IosFoldersImported { id, folders } => {
                self.event_ios_folders_imported(id, folders)
            }
            #[cfg(target_os = "android")]
            UserEvent::AndroidDocumentsImported { id, files } => {
                self.event_android_documents_imported(id, files)
            }
            #[cfg(target_os = "android")]
            UserEvent::AndroidSystem(request) => return self.event_android_system(request),
            #[cfg(any(target_os = "android", target_os = "ios"))]
            UserEvent::MobilePermission(request) => return self.event_mobile_permission(request),
            #[cfg(any(target_os = "android", target_os = "ios"))]
            UserEvent::ObservePermission(request) => return self.event_observe_permission(request),
            #[cfg(any(target_os = "android", target_os = "ios"))]
            UserEvent::LocationAuthorization(reply) => {
                return self.event_location_authorization(reply);
            }
            #[cfg(any(target_os = "android", target_os = "ios"))]
            UserEvent::NotificationSettings(reply) => {
                return self.event_notification_settings(reply);
            }
            #[cfg(any(target_os = "android", target_os = "ios"))]
            UserEvent::RefreshPermissions => return self.event_refresh_permissions(),
            #[cfg(any(target_os = "android", target_os = "ios"))]
            UserEvent::AuthenticateDevice(request) => {
                return self.event_authenticate_device(request);
            }
            #[cfg(any(target_os = "android", target_os = "ios"))]
            UserEvent::CurrentLocation(request) => return self.event_current_location(request),
            #[cfg(any(target_os = "android", target_os = "ios"))]
            UserEvent::WatchLocation(request) => return self.event_watch_location(request),
            #[cfg(any(target_os = "android", target_os = "ios"))]
            UserEvent::MobileNavigation(request) => return self.event_mobile_navigation(request),
            #[cfg(any(target_os = "android", target_os = "ios"))]
            UserEvent::HapticFeedback(feedback) => return self.event_haptic_feedback(feedback),
            #[cfg(any(target_os = "android", target_os = "ios"))]
            UserEvent::ScreenOrientation(orientation) => {
                return self.event_screen_orientation(orientation);
            }
            #[cfg(any(target_os = "android", target_os = "ios"))]
            UserEvent::MobileSystemBars(options) => return self.event_mobile_system_bars(options),
            #[cfg(any(target_os = "android", target_os = "ios"))]
            UserEvent::ScreenPrivacy(enabled) => return self.event_screen_privacy(enabled),
            #[cfg(any(target_os = "android", target_os = "ios"))]
            UserEvent::CapturePhoto(request) => return self.event_capture_photo(request),
            #[cfg(any(target_os = "android", target_os = "ios"))]
            UserEvent::RecordVideo(request) => return self.event_record_video(request),
            #[cfg(any(target_os = "android", target_os = "ios"))]
            UserEvent::SaveToPhotoLibrary(request) => {
                return self.event_save_to_photo_library(request);
            }
            #[cfg(any(target_os = "android", target_os = "ios"))]
            UserEvent::LocalNotification(request) => return self.event_local_notification(request),
            #[cfg(target_os = "android")]
            UserEvent::AndroidText(edit) => {
                self.commit_android_text(edit);
                return;
            }
            #[cfg(target_os = "android")]
            UserEvent::AndroidAutofill { token, changes } => {
                self.commit_android_autofill(token, changes);
                return;
            }
            #[cfg(target_os = "android")]
            UserEvent::AndroidGeometry { token, insets } => {
                return self.event_android_geometry(token, insets);
            }
            #[cfg(target_os = "android")]
            UserEvent::AndroidAppearance {
                token,
                appearance,
                font_scale,
            } => return self.event_android_appearance(token, appearance, font_scale),
            #[cfg(target_os = "android")]
            UserEvent::AndroidBack {
                token,
                phase,
                progress,
            } => return self.event_android_back(token, phase, progress),
            #[cfg(any(target_os = "macos", target_os = "ios"))]
            UserEvent::NativeFileDrag { window, input } => {
                self.update_native_file_drag(window, input);
                return;
            }
            #[cfg(target_os = "android")]
            UserEvent::AndroidFileDrop(token, event) => {
                self.android_file_drop(token, event);
                return;
            }
            #[cfg(target_os = "ios")]
            UserEvent::IosFilesCopied {
                window,
                input,
                directory,
            } => return self.event_ios_files_copied(window, input, directory),
            #[cfg(target_os = "ios")]
            UserEvent::IosTextDropStarted {
                window,
                sequence,
                point,
                target,
            } => {
                self.start_ios_text_drop(window, sequence, point, target);
                return;
            }
            #[cfg(target_os = "ios")]
            UserEvent::IosTextDropLoaded {
                window,
                sequence,
                text,
            } => {
                self.finish_ios_text_drop(window, sequence, text);
                return;
            }
            #[cfg(target_os = "ios")]
            UserEvent::IosTextDragStarted(window) => {
                return self.event_ios_text_drag_started(window);
            }
            #[cfg(target_os = "ios")]
            UserEvent::IosSelectedTextHeld {
                window,
                target,
                context,
                point,
            } => return self.event_ios_selected_text_held(window, target, context, point),
            #[cfg(not(target_os = "android"))]
            UserEvent::Accessibility(event) => {
                self.accessibility_event(event);
                return;
            }
            #[cfg(target_os = "android")]
            UserEvent::AndroidAccessibility(token, event) => {
                return self.event_android_accessibility(token, event);
            }
            #[cfg(target_os = "android")]
            UserEvent::AndroidAccessibilitySelection(request) => {
                self.apply_android_accessibility_selection(request);
                return;
            }
        };
        if processed {
            self.refresh_after_update(false);
        }
    }
}
