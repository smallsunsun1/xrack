//! Window, display-link and submission events. Preserve platform-specific redraw timing.
use super::*;

impl<C: Component> Application<C> {
    #[cfg(target_os = "macos")]
    pub(super) fn event_frame_retired(&mut self) {
        if let Some(state) = &self.state
            && state.game_pacer.is_some()
        {
            self.animation_wake = None;
            state.window.request_redraw();
        }
    }

    #[cfg(target_os = "macos")]
    pub(super) fn event_drawable_ready(
        &mut self,
        signal: std::sync::Arc<metal_presentation::DrawableSignal>,
    ) {
        if let Some(state) = &self.state
            && (state
                .ui_acquire
                .as_ref()
                .is_some_and(|job| job.matches(&signal))
                || state
                    .game_pacer
                    .as_ref()
                    .and_then(|p| p.drawable.as_ref())
                    .is_some_and(|wait| wait.task.matches(&signal)))
        {
            state.window.request_redraw();
        }
    }

    #[cfg(target_os = "ios")]
    pub(super) fn event_ios_keyboard_transition(&mut self, duration: Option<Duration>) {
        if self.ios_application_active
            && let Some(state) = &mut self.state
        {
            state.ios_keyboard_deadline = duration
                .filter(|duration| !duration.is_zero())
                .and_then(|duration| Instant::now().checked_add(duration));
            if state.ios_keyboard_deadline.is_some() {
                state.request_display_frame(&mut self.animation_wake);
            }
            self.publish_viewport();
            self.relayout();
        }
    }

    #[cfg(target_os = "ios")]
    pub(super) fn event_ios_accessibility_preferences_changed(&mut self) {
        if self.sync_ios_accessibility_preferences() {
            self.relayout();
        }
    }

    #[cfg(target_os = "ios")]
    pub(super) fn event_ios_scene_active(&mut self, active: bool) {
        if !active && let Some(monitor) = &mut self.submission_monitor {
            monitor.reset();
        }
        self.set_ios_application_active(active);
        if active
            && self.screen_orientation != ScreenOrientation::System
            && let Some(state) = &self.state
        {
            state.apply_screen_orientation(self.screen_orientation);
        }
    }

    #[cfg(any(target_os = "android", target_os = "ios"))]
    pub(super) fn event_set_animation_frame_rate(&mut self, rate: u16) {
        if let Some(monitor) = &mut self.submission_monitor {
            monitor.reset();
        }
        self.animation_frame_rate = rate;
        if let Some(state) = &mut self.state
            && state.animation_rate.set(rate)
        {
            state.request_animation_frame(&mut self.animation_wake);
        }
    }

    #[cfg(target_os = "ios")]
    pub(super) fn event_ios_display_frame(&mut self) {
        if self.ios_application_active
            && let Some(state) = &mut self.state
            && let Some(clock) = &state.ios_frame_clock
            && state
                ._ios_scene_binding
                .as_mut()
                .is_some_and(|b| b.display_tick())
        {
            clock.request();
            return;
        }
        if self.ios_application_active {
            self.advance_ios_keyboard_geometry();
        }
        if self.ios_application_active && self.ios_frame_callbacks.is_none() {
            self.ios_frame_callbacks = self.mobile_display_frame();
            if self.ios_frame_callbacks.is_some() && self.state.is_some() {
                // The display link already delivered this frame to the
                // event loop. Requesting a UIKit paint can wait another
                // refresh. Consume the same prepared callbacks once.
                if self.render_on_display_link {
                    if let Err(error) = self.redraw(false) {
                        self.fail(error);
                    }
                } else if let Some(state) = &self.state {
                    state.window.request_redraw();
                }
            }
        }
    }

    #[cfg(target_os = "android")]
    pub(super) fn event_android_geometry(
        &mut self,
        token: i64,
        insets: android::text::WindowInsets,
    ) {
        if let Some(state) = self.state.as_mut()
            && state
                .android_text
                .as_ref()
                .is_some_and(|input| input.owns_token(token))
            && state.android_insets != insets
        {
            state.android_insets = insets;
            self.publish_viewport();
            self.relayout();
        }
    }

    #[cfg(target_os = "android")]
    pub(super) fn event_android_appearance(
        &mut self,
        token: i64,
        appearance: EmbeddedAppearance,
        font_scale: Option<xrack_layout::FontScale>,
    ) {
        if self.state.as_ref().is_some_and(|state| {
            state
                .android_text
                .as_ref()
                .is_some_and(|input| input.owns_token(token))
        }) {
            self.update_android_appearance(appearance, font_scale);
        }
    }
}
