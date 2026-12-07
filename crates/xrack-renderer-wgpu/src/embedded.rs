use crate::{
    Renderer, Snapshot,
    preview::{ClipboardRequest, PointerContact, PreviewScene},
};
use std::{collections::BTreeMap, time::Duration};
use xrack_layout::{EditAction, Interaction, Point, PreparedFrame, Rect, Size, Target};
use xrack_runtime::{
    ColorScheme, Component, ControlAction, KeyEvent, LayoutDirection, PointerEvent, RangeAction,
    TextCommand, WheelEvent,
};

/// Mouse events in logical coordinates relative to the embedded viewport.
#[derive(Clone, Copy, Debug)]
pub enum EmbeddedPointer {
    Move(Point),
    Down(Point),
    Up(Point),
    Cancel,
    Leave,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EmbeddedTouchPhase {
    Begin,
    Move,
    End,
    Cancel,
}

/// Commands offered by the host's native text menu.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u32)]
pub enum EmbeddedTextCommand {
    Undo = 0,
    Redo = 1,
    Cut = 2,
    Copy = 3,
    Paste = 4,
    SelectAll = 5,
}

impl EmbeddedTextCommand {
    pub(crate) const ALL: [Self; 6] = [
        Self::Undo,
        Self::Redo,
        Self::Cut,
        Self::Copy,
        Self::Paste,
        Self::SelectAll,
    ];

    pub fn from_code(code: u32) -> Option<Self> {
        Self::ALL.get(code as usize).copied()
    }

    pub(crate) fn command(self) -> TextCommand {
        match self {
            Self::Undo => TextCommand::Undo,
            Self::Redo => TextCommand::Redo,
            Self::Cut => TextCommand::Cut,
            Self::Copy => TextCommand::Copy,
            Self::Paste => TextCommand::Paste,
            Self::SelectAll => TextCommand::SelectAll,
        }
    }
}

pub struct EmbeddedTextMenu {
    pub session: u64,
    pub commands: u32,
    pub anchor: Rect,
}

/// The outcome of presenting into a native embedded surface.
pub enum EmbeddedPresent {
    Presented,
    Retry,
    Occluded,
    Lost,
}

/// A semantic request from the host's accessibility service.
pub enum EmbeddedAccessAction<'a> {
    Focus,
    Activate,
    Edit(&'a str),
    Range(RangeAction),
    Control(ControlAction),
    Scroll([Option<f32>; 2]),
}

/// Keyboard traits shared by the native embedded hosts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum EmbeddedKeyboard {
    Text = 0,
    Password = 1,
    Number = 2,
    Decimal = 3,
    Search = 4,
    Email = 5,
    Url = 6,
    Tel = 7,
}

/// The committed value and UTF-16 selection for the active native editor.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EmbeddedEditor {
    pub session: u64,
    pub text: String,
    pub selection: [usize; 2],
    pub keyboard: EmbeddedKeyboard,
    pub multiline: bool,
}

/// A native buffer update. Marked text is displayed as preedit until committed.
pub struct EmbeddedTextEdit<'a> {
    pub session: u64,
    pub expected: &'a str,
    pub text: &'a str,
    pub selection: [usize; 2],
    pub marked: Option<[usize; 2]>,
}

/// Platform preferences for an embedded view and its prepared scene.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct EmbeddedAppearance {
    pub color_scheme: ColorScheme,
    pub layout_direction: LayoutDirection,
    pub text_scale: f32,
    pub increased_contrast: bool,
    pub bold_text: bool,
    pub reduce_motion: bool,
    pub switch_labels: bool,
    pub button_shapes: bool,
    pub differentiate_without_color: bool,
}

impl Default for EmbeddedAppearance {
    fn default() -> Self {
        Self {
            color_scheme: ColorScheme::System,
            layout_direction: LayoutDirection::LeftToRight,
            text_scale: 1.0,
            increased_contrast: false,
            bold_text: false,
            reduce_motion: false,
            switch_labels: false,
            button_shapes: false,
            differentiate_without_color: false,
        }
    }
}

/// A reactive, interactive XRack view driven by the caller's event loop.
///
/// The host chooses when to redraw and forwards input in logical pixels.
/// The view and its component stay on the owner's UI thread.
pub struct EmbeddedView {
    scene: PreviewScene,
    renderer: Renderer,
    pixels: [u32; 2],
    scale: f32,
    editor: Option<(Target, EmbeddedKeyboard, bool)>,
    editor_session: u64,
    native_preedit: Option<String>,
    touches: BTreeMap<u64, bool>,
}

impl EmbeddedView {
    pub fn new(
        component: impl Component + 'static,
        renderer: Renderer,
        pixels: [u32; 2],
        scale: f32,
    ) -> Result<Self, String> {
        let mut view = Self {
            scene: PreviewScene::new(Box::new(component)),
            renderer,
            pixels,
            scale,
            editor: None,
            editor_session: 0,
            native_preedit: None,
            touches: BTreeMap::new(),
        };
        view.resize(pixels, scale)?;
        Ok(view)
    }

    pub fn resize(&mut self, pixels: [u32; 2], scale: f32) -> Result<(), String> {
        crate::validate_extent(
            pixels[0],
            pixels[1],
            scale,
            self.renderer.device.limits().max_texture_dimension_2d,
        )?;
        let width = pixels[0] as f32 / scale;
        let height = pixels[1] as f32 / scale;
        if !width.is_finite() || !height.is_finite() {
            return Err("invalid embedded logical size".into());
        }
        self.pixels = pixels;
        self.scale = scale;
        self.scene.set_embedded_viewport(Size::new(width, height));
        self.scene.advance(&mut self.renderer);
        Ok(())
    }

    pub fn pixel_size(&self) -> [u32; 2] {
        self.pixels
    }

    /// Apply platform preferences before preparing the next frame.
    pub fn set_appearance(&mut self, appearance: EmbeddedAppearance) -> Result<(), String> {
        if !appearance.text_scale.is_finite() || appearance.text_scale <= 0.0 {
            return Err("invalid embedded text scale".into());
        }
        self.renderer
            .set_system_color_scheme(appearance.color_scheme);
        self.renderer
            .set_system_increased_contrast(appearance.increased_contrast);
        self.renderer.set_text_scale(appearance.text_scale);
        self.renderer.set_system_bold_text(appearance.bold_text);
        self.renderer
            .set_system_switch_labels(appearance.switch_labels);
        self.renderer
            .set_system_button_shapes(appearance.button_shapes);
        self.renderer
            .set_system_differentiate_without_color(appearance.differentiate_without_color);
        self.scene
            .set_system_layout_direction(appearance.layout_direction);
        self.scene.set_reduce_motion(appearance.reduce_motion);
        Ok(())
    }

    /// Supply logical insets in left, top, right, bottom order and a view-local keyboard rectangle.
    pub fn set_content_geometry(
        &mut self,
        insets: [f32; 4],
        keyboard: Option<Rect>,
    ) -> Result<(), String> {
        if insets
            .iter()
            .any(|inset| !inset.is_finite() || *inset < 0.0)
            || keyboard.is_some_and(|rect| {
                ![rect.x, rect.y, rect.width, rect.height]
                    .into_iter()
                    .all(f32::is_finite)
                    || rect.width <= 0.0
                    || rect.height <= 0.0
            })
        {
            return Err("invalid embedded window geometry".into());
        }
        self.scene.set_embedded_geometry(insets, keyboard);
        Ok(())
    }

    /// Create a surface with the graphics instance used by this view.
    ///
    /// # Safety
    /// The target must satisfy `wgpu::Instance::create_surface_unsafe` and
    /// stay valid until the returned surface is dropped.
    pub unsafe fn create_surface(
        &self,
        target: wgpu::SurfaceTargetUnsafe,
    ) -> Result<wgpu::Surface<'static>, String> {
        // SAFETY: The caller owns the native surface target and its lifetime.
        unsafe { self.renderer.instance.create_surface_unsafe(target) }
            .map_err(|error| error.to_string())
    }

    /// Configure an attached surface at the view's current pixel size.
    pub fn configure_surface(&self, surface: &wgpu::Surface<'_>) -> Result<(), String> {
        let adapter = &self.renderer.adapter;
        let mut config = surface
            .get_default_config(adapter, self.pixels[0], self.pixels[1])
            .ok_or("XRack's graphics device cannot present to this view")?;
        let capabilities = surface.get_capabilities(adapter);
        // The painter emits display-encoded colors.
        if let Some(format) = capabilities
            .formats
            .into_iter()
            .find(|format| !format.is_srgb())
        {
            config.format = format;
        }
        config.present_mode = wgpu::PresentMode::AutoVsync;
        surface.configure(&self.renderer.device, &config);
        Ok(())
    }

    /// Draw and present directly to a configured surface on this view's device.
    pub fn present(&mut self, surface: &wgpu::Surface<'_>) -> Result<EmbeddedPresent, String> {
        let (frame, suboptimal) = match surface.get_current_texture() {
            wgpu::CurrentSurfaceTexture::Success(frame) => (frame, false),
            wgpu::CurrentSurfaceTexture::Suboptimal(frame) => (frame, true),
            wgpu::CurrentSurfaceTexture::Timeout => return Ok(EmbeddedPresent::Retry),
            wgpu::CurrentSurfaceTexture::Occluded => return Ok(EmbeddedPresent::Occluded),
            wgpu::CurrentSurfaceTexture::Outdated => {
                self.configure_surface(surface)?;
                return Ok(EmbeddedPresent::Retry);
            }
            wgpu::CurrentSurfaceTexture::Lost => return Ok(EmbeddedPresent::Lost),
            wgpu::CurrentSurfaceTexture::Validation => {
                return Err("native embedded surface validation failed".into());
            }
        };
        self.draw(&frame.texture)?;
        self.renderer.queue.present(frame);
        if suboptimal {
            self.configure_surface(surface)?;
            return Ok(EmbeddedPresent::Retry);
        }
        Ok(EmbeddedPresent::Presented)
    }

    /// Draw into a texture created on the renderer's device, at the current pixel size.
    pub fn draw(&mut self, target: &wgpu::Texture) -> Result<(), String> {
        if [target.width(), target.height()] != self.pixels {
            return Err("embedded texture dimensions must match the view".into());
        }
        self.scene.advance(&mut self.renderer);
        self.scene
            .draw_embedded(&mut self.renderer, target, self.scale)
    }

    /// Read back RGBA8 pixels for native hosts with a different graphics API.
    pub fn snapshot(&mut self) -> Result<Snapshot, String> {
        self.scene.advance(&mut self.renderer);
        self.scene
            .snapshot_embedded(&mut self.renderer, self.pixels, self.scale)
    }

    pub fn pointer(&mut self, event: EmbeddedPointer) -> bool {
        if matches!(event, EmbeddedPointer::Down(_)) {
            self.discard_native_preedit();
        }
        let _canvas = self.scene.canvas_callback_scope(&mut self.renderer);
        match event {
            EmbeddedPointer::Move(point) => self.scene.move_pointer(point),
            EmbeddedPointer::Down(point) => self.scene.begin_pointer(point),
            EmbeddedPointer::Up(point) => self.scene.release_pointer(point, true),
            EmbeddedPointer::Cancel if self.touches.is_empty() => self.scene.cancel_pointer(),
            EmbeddedPointer::Cancel => {
                self.touches.clear();
                self.scene.cancel_touch_stream()
            }
            EmbeddedPointer::Leave => self.scene.leave(),
        }
    }

    /// Route a touch contact using host-local coordinates and an ID stable until its terminal event.
    pub fn touch(&mut self, id: u64, phase: EmbeddedTouchPhase, point: Point) -> bool {
        if !self.scene.window_status().active || !point.x.is_finite() || !point.y.is_finite() {
            return false;
        }
        let primary = match phase {
            EmbeddedTouchPhase::Begin => {
                if self.touches.contains_key(&id) {
                    return false;
                }
                let primary = self.touches.is_empty();
                self.touches.insert(id, primary);
                if primary {
                    self.discard_native_preedit();
                }
                primary
            }
            EmbeddedTouchPhase::Move => match self.touches.get(&id) {
                Some(&primary) => primary,
                None => return false,
            },
            EmbeddedTouchPhase::End | EmbeddedTouchPhase::Cancel => {
                match self.touches.remove(&id) {
                    Some(primary) => primary,
                    None => return false,
                }
            }
        };
        let contact = PointerContact {
            id,
            primary,
            event: PointerEvent {
                is_touch: true,
                ..PointerEvent::default()
            },
        };
        let _canvas = self.scene.canvas_callback_scope(&mut self.renderer);
        if self
            .scene
            .embedded_selection_touch(&mut self.renderer, contact, phase, point)
        {
            return true;
        }
        match phase {
            EmbeddedTouchPhase::Begin => self.scene.press_contact(contact, point, false),
            EmbeddedTouchPhase::Move => self.scene.move_contact(contact, point),
            EmbeddedTouchPhase::End => self.scene.finish_contact(contact, point, true, false),
            EmbeddedTouchPhase::Cancel => self.scene.finish_contact(contact, point, false, true),
        }
    }

    pub fn cancel_touches(&mut self) -> bool {
        !self.touches.is_empty() && self.pointer(EmbeddedPointer::Cancel)
    }

    pub fn wheel(&mut self, position: Point, event: WheelEvent) {
        self.scene
            .wheel_event_with_renderer(&mut self.renderer, position, event);
    }

    pub fn keyboard(&mut self, event: &KeyEvent, pressed: bool) -> bool {
        if !self.scene.window_status().active {
            return false;
        }
        self.scene.refresh_native_editor(&mut self.renderer);
        let _canvas = self.scene.canvas_callback_scope(&mut self.renderer);
        self.scene.keyboard(&mut self.renderer, event, pressed)
    }

    /// Clear held keys after delivery is cancelled, without activating a pressed control.
    pub fn cancel_keyboard(&mut self) {
        self.scene.cancel_keyboard();
    }

    /// Whether the last prepared scene can handle or block a host Back action.
    pub fn can_handle_back(&self) -> bool {
        self.scene.can_handle_back()
    }

    /// Handle one system Back, or return false for the host to continue its navigation.
    pub fn handle_back(&mut self) -> bool {
        self.scene.handle_back(&mut self.renderer)
    }

    pub fn set_focused(&mut self, focused: bool) {
        let _canvas = self.scene.canvas_callback_scope(&mut self.renderer);
        self.scene.set_window_active(focused);
        if !focused {
            #[cfg(any(target_os = "android", target_os = "ios"))]
            self.scene.suspend_embedded_playback();
            self.touches.clear();
            self.discard_native_preedit();
            self.editor = None;
        }
    }

    pub fn editor(&mut self) -> Option<EmbeddedEditor> {
        let (key, current) = self
            .scene
            .native_editor()
            .map_or((None, None), |(target, editor)| {
                (
                    Some((target.clone(), editor.keyboard, editor.multiline)),
                    Some(editor),
                )
            });
        if self.editor != key {
            self.discard_native_preedit();
            self.editor_session = self.editor_session.wrapping_add(1);
            self.editor = key;
        } else if self.native_preedit.as_ref().is_some_and(|expected| {
            current
                .as_ref()
                .is_none_or(|editor| editor.text != *expected)
        }) {
            self.discard_native_preedit();
        }
        current.map(|mut editor| {
            editor.session = self.editor_session;
            editor
        })
    }

    pub fn native_text_edit(&mut self, edit: EmbeddedTextEdit<'_>) -> bool {
        let _canvas = self.scene.canvas_callback_scope(&mut self.renderer);
        self.scene.refresh_native_editor(&mut self.renderer);
        if !self
            .editor()
            .is_some_and(|editor| editor.session == edit.session && editor.text == edit.expected)
        {
            return false;
        }
        if edit.marked.is_some()
            && edit.text == edit.expected
            && self.scene.embedded_selection_controls_active()
        {
            // An IME can mark already committed text for suggestions while an endpoint is being dragged.
            return false;
        }
        let expected = edit.marked.map(|_| edit.expected);
        let accepted = self.scene.apply_native_edit(&mut self.renderer, edit);
        if accepted {
            self.native_preedit = expected.map(str::to_owned);
        } else {
            self.discard_native_preedit();
        }
        accepted
    }

    fn discard_native_preedit(&mut self) {
        if self.native_preedit.take().is_some() {
            self.scene.clear_native_preedit();
            self.editor_session = self.editor_session.wrapping_add(1);
        }
    }

    pub fn insert_text(&mut self, text: &str) {
        self.scene.edit(EditAction::Insert(text));
    }

    pub fn begin_composition(&mut self, id: u64) -> bool {
        self.scene.begin_text_composition(&mut self.renderer, id)
    }

    pub fn update_composition(&mut self, id: u64, text: String) -> bool {
        self.scene.update_text_composition(id, text)
    }

    pub fn commit_composition(&mut self, id: u64, text: &str) -> bool {
        self.scene.finish_text_composition(id, text)
    }

    pub fn cancel_composition(&mut self, id: u64) -> bool {
        self.scene.cancel_text_composition(id)
    }

    pub fn ime_area(&self) -> Option<Rect> {
        self.scene.ime_area()
    }

    pub fn edit(&mut self, action: EditAction<'_>) {
        self.scene.edit(action);
    }

    pub fn take_clipboard_request(&mut self) -> Option<ClipboardRequest> {
        self.scene.take_clipboard_request()
    }

    pub fn finish_clipboard(&mut self, id: u64, success: bool, text: &str) -> bool {
        let _canvas = self.scene.canvas_callback_scope(&mut self.renderer);
        self.scene.refresh_native_editor(&mut self.renderer);
        self.scene.finish_clipboard(id, success, text)
    }

    pub fn begin_text_menu(&mut self, point: Point) -> Option<EmbeddedTextMenu> {
        if self.touches.len() != 1
            || !self.scene.window_status().active
            || !point.x.is_finite()
            || !point.y.is_finite()
        {
            return None;
        }
        if self.native_preedit.is_some() && self.scene.embedded_committed_suggestion_at(point) {
            self.discard_native_preedit();
        }
        let _canvas = self.scene.canvas_callback_scope(&mut self.renderer);
        let menu = self
            .scene
            .begin_embedded_text_menu(&mut self.renderer, point)?;
        self.touches.clear();
        Some(menu)
    }

    pub fn dismiss_text_menu(&mut self, session: u64) {
        self.scene.dismiss_embedded_text_menu(session);
    }

    pub fn text_menu_is_current(&self, session: u64) -> bool {
        self.scene.embedded_text_menu_is_current(session)
    }

    pub fn take_text_menu(&mut self) -> Option<EmbeddedTextMenu> {
        self.scene.take_embedded_text_menu()
    }

    pub fn text_menu_command(&mut self, session: u64, command: EmbeddedTextCommand) -> bool {
        let _canvas = self.scene.canvas_callback_scope(&mut self.renderer);
        self.scene.refresh_native_editor(&mut self.renderer);
        self.scene.embedded_text_menu_command(session, command)
    }

    pub fn next_frame_delay(&self) -> Option<Duration> {
        self.scene.next_frame_delay()
    }

    pub fn accessibility_action(
        &mut self,
        target: Target,
        action: EmbeddedAccessAction<'_>,
    ) -> bool {
        let _canvas = self.scene.canvas_callback_scope(&mut self.renderer);
        self.scene.embedded_accessibility_action(target, action)
    }

    /// The frame, input state, and renderer for an external accessibility adapter.
    pub fn frame_context(&self) -> Option<(&PreparedFrame, &Interaction, &Renderer)> {
        Some((
            self.scene.prepared_frame()?,
            self.scene.interaction(),
            &self.renderer,
        ))
    }

    /// Apply a native file drop interaction against the last prepared scene.
    /// Returns whether this event delivered a completed batch to its original target.
    pub fn native_file_drag(&mut self, event: xrack_layout::FileDragInput) -> bool {
        if matches!(
            event,
            xrack_layout::FileDragInput::Copied { .. } | xrack_layout::FileDragInput::Failed { .. }
        ) {
            self.scene.advance(&mut self.renderer);
        }
        let _canvas = self.scene.canvas_callback_scope(&mut self.renderer);
        self.scene.native_file_drag(event)
    }

    /// Invalidate the native drag session when the input surface is detached.
    pub fn clear_native_file_drag(&mut self) {
        self.scene.clear_native_file_drag();
    }

    pub fn scale(&self) -> f32 {
        self.scale
    }
}
