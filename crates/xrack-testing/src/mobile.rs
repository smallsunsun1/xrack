use crate::{
    ApplicationState, ChoiceKey, Component, MenuKey, Rect, Size, TextMeasurer, UiDriver,
    WindowGeometry,
};
use xrack_layout::{WindowStackBack, resolve_window_geometry};

pub(crate) fn validate_geometry(
    size: Size,
    safe_area: [f32; 4],
    keyboard: Option<Rect>,
) -> Result<(), String> {
    if [size.width, size.height]
        .into_iter()
        .any(|d| !d.is_finite() || d <= 0.0)
    {
        return Err("viewport dimensions must be finite and positive".into());
    }
    if safe_area.into_iter().any(|d| !d.is_finite() || d < 0.0) {
        return Err("safe area insets must be finite and nonnegative".into());
    }
    if let Some(rect) = keyboard
        && (rect.width <= 0.0
            || rect.height <= 0.0
            || ![
                rect.x,
                rect.y,
                rect.width,
                rect.height,
                rect.x + rect.width,
                rect.y + rect.height,
            ]
            .into_iter()
            .all(f32::is_finite))
    {
        return Err("a keyboard needs finite coordinates and positive dimensions".into());
    }
    Ok(())
}

/// Pick a point in the largest exposed strip of a partially covered control.
pub(super) fn unobstructed_part(bounds: Rect, keyboard: Rect) -> Rect {
    let cover = bounds.intersect(keyboard);
    if cover.width <= 0.0 || cover.height <= 0.0 {
        return bounds;
    }
    let right = cover.x + cover.width;
    let bottom = cover.y + cover.height;
    [
        Rect::new(bounds.x, bounds.y, bounds.width, cover.y - bounds.y),
        Rect::new(
            bounds.x,
            bottom,
            bounds.width,
            bounds.y + bounds.height - bottom,
        ),
        Rect::new(bounds.x, bounds.y, cover.x - bounds.x, bounds.height),
        Rect::new(
            right,
            bounds.y,
            bounds.x + bounds.width - right,
            bounds.height,
        ),
    ]
    .into_iter()
    .fold(Rect::new(0.0, 0.0, 0.0, 0.0), |best, part| {
        if part.width * part.height > best.width * best.height {
            part
        } else {
            best
        }
    })
}

impl<C: Component, T: TextMeasurer> UiDriver<C, T> {
    /// Publish a full logical window, safe area (left, top, right, bottom)
    /// and optional keyboard in window coordinates without recreating the UI.
    pub fn set_window_geometry(
        &mut self,
        size: Size,
        safe_area: [f32; 4],
        keyboard: Option<Rect>,
    ) -> Result<(), String> {
        validate_geometry(size, safe_area, keyboard)?;
        let (geometry, floating, docked) = resolve_window_geometry(size, safe_area, keyboard);
        let previous = self.session.geometry();
        if self.session.publish_geometry(&self.component, geometry) {
            self.input.set_floating_keyboard(floating);
            self.reveal_editor = docked
                && (previous.size != geometry.size
                    || previous.content_insets != geometry.content_insets);
            self.refresh();
        }
        Ok(())
    }

    pub fn window_geometry(&self) -> WindowGeometry {
        self.session.geometry()
    }

    /// Change only the overlapping keyboard. None restores the safe content area.
    pub fn set_keyboard(&mut self, keyboard: Option<Rect>) -> Result<(), String> {
        let geometry = self.window_geometry();
        self.set_window_geometry(
            self.frame.viewport(),
            geometry.safe_area.map(|v| v as f32),
            keyboard,
        )
    }

    /// Deliver a mobile lifecycle transition, cancelling captured input on focus loss.
    pub fn set_application_state(&mut self, state: ApplicationState) {
        if self.application_state == Some(state) {
            return;
        }
        let _focus = self.focus_requests.enter();
        let _scroll = self.scroll_requests.enter();
        if state != ApplicationState::Active {
            self.cancel_contacts();
            self.input.cancel_press();
            self.input
                .cancel_text_composition_in(self.frame.scene(), None);
            self.input.suspend_scroll_motion();
        }
        self.application_state = Some(state);
        self.component.publish_application_state(state, true);
        self.refresh();
    }

    /// Press the focused editor's primary action without synthesizing a newline.
    /// The test controls keyboard geometry separately from editor focus.
    pub fn submit_editor(&mut self) -> bool {
        if self
            .application_state
            .is_some_and(|s| s != ApplicationState::Active)
        {
            return false;
        }
        if self
            .input
            .focused
            .as_ref()
            .is_some_and(|target| self.input.table_cell_editing(&target.path))
        {
            return matches!(
                self.finish_table_edit(),
                crate::TableEditCommit::Changed | crate::TableEditCommit::Unchanged
            );
        }
        let _focus = self.focus_requests.enter();
        let _scroll = self.scroll_requests.enter();
        let (scene, layout) = self.frame.parts();
        self.input.sync_editor(scene);
        let Some((submission, control)) =
            self.input
                .submit_editor(&mut self.component, scene, layout, None)
        else {
            self.refresh();
            return false;
        };
        if let Some(control) = control
            && !self
                .component
                .control_at(scene, &control.path, control.action)
        {
            self.refresh();
            return false;
        }
        self.refresh();
        let (scene, layout) = self.frame.parts();
        self.input
            .finish_editor_submission(scene, layout, submission);
        self.reveal_editor = true;
        self.refresh();
        true
    }

    /// Dispatch a Back request delivered to the application by the host.
    /// A guard veto or a blocking dialog consumes the request even without a pop.
    pub fn system_back(&mut self) -> bool {
        if self
            .application_state
            .is_some_and(|s| s != ApplicationState::Active)
        {
            return false;
        }
        if self.input.menu_open() {
            self.menu_key(MenuKey::Escape);
            return true;
        }
        if self.input.choice_open() {
            self.choice_key(ChoiceKey::Escape);
            return true;
        }
        let (scene, layout) = self.frame.parts();
        if self.input.cancel_table_edit() || self.input.dismiss_combo_completion(scene) {
            self.refresh();
            return true;
        }
        if self
            .input
            .editor
            .as_ref()
            .is_some_and(|e| !e.preedit.is_empty())
        {
            return true;
        }
        let action = if let Some(action) = self
            .input
            .dismiss_focused_swipe(scene, layout)
            .or_else(|| self.input.dialog_escape(scene, layout))
        {
            action
        } else {
            if self
                .input
                .overlay_layers(layout)
                .any(|path| self.input.allows_popup(layout, path))
            {
                return true;
            }
            match self.input.window_stack_back(scene, layout) {
                WindowStackBack::None => return false,
                WindowStackBack::Ambiguous => return true,
                WindowStackBack::Pop(action) => action,
            }
        };
        let _focus = self.focus_requests.enter();
        let _scroll = self.scroll_requests.enter();
        self.component
            .control_at(scene, &action.path, action.action);
        self.refresh();
        true
    }
}
