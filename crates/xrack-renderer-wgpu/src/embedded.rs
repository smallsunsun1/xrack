use crate::{
    Renderer, Snapshot,
    preview::{ClipboardRequest, PointerContact, PreviewScene},
};
use std::{
    cell::RefCell,
    collections::BTreeMap,
    rc::{Rc, Weak},
    time::Duration,
};
use web_time::Instant;
use xrack_layout::{
    AutofillField, AutofillForm, EditAction, FontScale, Interaction, Point, PreparedFrame, Rect,
    Size, Target,
};
use xrack_runtime::{
    ColorScheme, Component, ControlAction, InputPurpose, InputType, ItemKind, KeyEvent,
    KeyboardAssistance, LayoutDirection, Node, PointerEvent, RangeAction, ReturnKey, TextCommand,
    WheelEvent,
};

struct EmbeddedMeasurement {
    scene: Weak<Node>,
    bounds: [Option<f32>; 2],
    exact: [bool; 2],
    scale: FontScale,
    bold: bool,
    size: Size,
}

thread_local! {
    static EMBEDDED_MEASUREMENT: RefCell<Option<(crate::TextSystem, Option<EmbeddedMeasurement>)>>
        = const { RefCell::new(None) };
}

/// Measure before a native view has a drawable or a GPU renderer.
#[doc(hidden)]
pub fn measure_embedded_component(
    component: &impl Component,
    bounds: [Option<f32>; 2],
    exact: [bool; 2],
    scale: FontScale,
    bold: bool,
) -> Result<[f32; 2], String> {
    let scene = component.render_shared();
    EMBEDDED_MEASUREMENT.with(|cache| {
        let mut cache = cache.try_borrow_mut().map_err(|error| error.to_string())?;
        if cache.is_none() {
            *cache = Some((crate::TextSystem::system()?, None));
        }
        let (text, previous) = cache.as_mut().ok_or("missing embedded text measurer")?;
        if let Some(previous) = previous
            && previous.scene.as_ptr() == Rc::as_ptr(&scene)
            && previous.bounds == bounds
            && previous.exact == exact
            && previous.scale == scale
            && previous.bold == bold
        {
            return Ok([previous.size.width, previous.size.height]);
        }
        text.set_font_scale(scale.clone());
        text.set_system_bold_text(bold);
        let size = xrack_layout::measure_embedded_content(&scene, bounds, exact, text);
        *previous = Some(EmbeddedMeasurement {
            scene: Rc::downgrade(&scene),
            bounds,
            exact,
            scale,
            bold,
            size,
        });
        Ok([size.width, size.height])
    })
}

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

/// Requests a native keyboard visibility change without moving scene focus.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(i32)]
pub enum EmbeddedKeyboardRequest {
    Dismiss = 1,
    Show = 2,
}

impl EmbeddedKeyboard {
    pub(crate) fn for_node(node: &Node) -> Self {
        match (node.kind, node.input_type()) {
            (ItemKind::SpinBox, _) | (_, InputType::Number) => Self::Number,
            (ItemKind::DoubleSpinBox, _) | (_, InputType::Decimal) => Self::Decimal,
            (_, InputType::Password) => Self::Password,
            (ItemKind::SearchField, _) | (_, InputType::Search) => Self::Search,
            (_, InputType::Email) => Self::Email,
            (_, InputType::Url) => Self::Url,
            (_, InputType::Tel) => Self::Tel,
            (_, InputType::Text) => Self::Text,
        }
    }
}

/// The committed value and UTF-16 selection for the active native editor.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EmbeddedEditor {
    pub session: u64,
    pub text: String,
    pub selection: [usize; 2],
    pub keyboard: EmbeddedKeyboard,
    pub multiline: bool,
    pub return_key: ReturnKey,
    pub field_navigation: Option<[bool; 2]>,
    pub purpose: InputPurpose,
    pub assistance: KeyboardAssistance,
}

impl EmbeddedEditor {
    #[doc(hidden)]
    pub fn purpose_code(&self) -> u8 {
        self.purpose as u8
    }

    #[doc(hidden)]
    pub fn return_key_code(&self) -> u8 {
        self.return_key as u8
    }

    #[doc(hidden)]
    pub fn navigation_flags(&self) -> u8 {
        self.field_navigation.map_or(0, |[previous, next]| {
            4 | u8::from(previous) | (u8::from(next) << 1)
        })
    }
}

/// An action delivered by the native input method for an active editor.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EmbeddedEditorAction {
    Submit,
    PreviousField,
    NextField,
}

impl EmbeddedEditorAction {
    #[doc(hidden)]
    pub fn from_code(code: u32) -> Option<Self> {
        Some(match code {
            0 => Self::Submit,
            1 => Self::PreviousField,
            2 => Self::NextField,
            _ => return None,
        })
    }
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
    // Retained layout, media and GPU state are large. Keep both allocations
    // stable as the view moves through async mounts, workers and foreign
    // handles. Passing them inline can overflow Wasm's linear stack in debug.
    scene: Box<PreviewScene>,
    system_appearance: xrack_runtime::SystemAppearanceContext,
    renderer: Box<Renderer>,
    pixels: [u32; 2],
    scale: f32,
    editor: Option<(Target, EmbeddedKeyboard, bool)>,
    editor_session: u64,
    native_preedit: Option<String>,
    autofill: AutofillForm,
    touches: BTreeMap<u64, bool>,
    presented: Option<PresentedFrame>,
    submitted_frames: u64,
}

struct PresentedFrame {
    scene: Weak<Node>,
    generation: u64,
    hovered: Option<Target>,
    pressed: Option<Target>,
    focused: Option<Target>,
}

impl EmbeddedView {
    pub fn new(
        component: impl Component + 'static,
        renderer: Renderer,
        pixels: [u32; 2],
        scale: f32,
    ) -> Result<Self, String> {
        let system_appearance = xrack_runtime::SystemAppearanceContext::default();
        component.set_system_appearance_context(system_appearance.clone());
        let mut view = Self {
            scene: Box::new(PreviewScene::new(Box::new(component))),
            system_appearance,
            renderer: Box::new(renderer),
            pixels,
            scale,
            editor: None,
            editor_session: 0,
            native_preedit: None,
            autofill: AutofillForm::default(),
            touches: BTreeMap::new(),
            presented: None,
            submitted_frames: 0,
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
        self.invalidate_presentation();
        self.pixels = pixels;
        self.scale = scale;
        self.scene.set_embedded_viewport(Size::new(width, height));
        self.scene.advance(&mut self.renderer);
        Ok(())
    }

    /// Release regenerable renderer caches while retaining this view and its input state.
    pub fn trim_render_caches(&mut self) {
        self.invalidate_presentation();
        self.renderer.trim_render_caches();
    }

    #[doc(hidden)]
    pub fn invalidate_presentation(&mut self) {
        self.presented = None;
    }

    #[doc(hidden)]
    pub fn submitted_frame_count(&self) -> u64 {
        self.submitted_frames
    }

    pub fn pixel_size(&self) -> [u32; 2] {
        self.pixels
    }

    /// Apply platform preferences before preparing the next frame.
    pub fn set_appearance(&mut self, appearance: EmbeddedAppearance) -> Result<(), String> {
        let scale = xrack_layout::FontScale::linear(appearance.text_scale)
            .ok_or("invalid embedded text scale")?;
        self.set_appearance_with_font_scale(appearance, scale);
        Ok(())
    }

    /// Apply preferences with the host's size-dependent font scale.
    pub fn set_appearance_with_font_scale(
        &mut self,
        appearance: EmbeddedAppearance,
        scale: xrack_layout::FontScale,
    ) {
        self.system_appearance
            .update(xrack_runtime::SystemAppearance {
                color_scheme: appearance.color_scheme,
                layout_direction: appearance.layout_direction,
                increased_contrast: appearance.increased_contrast,
                reduce_motion: appearance.reduce_motion,
            });
        self.renderer
            .set_system_color_scheme(appearance.color_scheme);
        self.renderer
            .set_system_increased_contrast(appearance.increased_contrast);
        self.renderer.set_font_scale(scale);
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
        self.present_display_frame(surface, true)
            .map(|result| result.unwrap_or(EmbeddedPresent::Presented))
    }

    fn can_reuse_presentation(&self) -> bool {
        let (Some(previous), Some((frame, input, _))) = (&self.presented, self.frame_context())
        else {
            return false;
        };
        previous.generation == frame.generation()
            && previous.scene.as_ptr() == Rc::as_ptr(frame.scene())
            && previous.hovered == input.hovered
            && previous.pressed == input.pressed
            && previous.focused == input.focused
            && !self.renderer.needs_redraw()
            && self.scene.embedded_presentation_is_idle()
    }

    /// Advance a display callback on the current surface. Returns `None`
    /// when leaving the current presentation in place. Host redraws force an update.
    #[doc(hidden)]
    pub fn present_display_frame(
        &mut self,
        surface: &wgpu::Surface<'_>,
        force: bool,
    ) -> Result<Option<EmbeddedPresent>, String> {
        use crate::embedded_profile::{Phase, span};
        let sampled = !force
            && self.scene.embedded_frame_animations_active()
            && self.can_reuse_presentation();
        if sampled {
            {
                let _advance = span(Phase::Scene);
                self.scene.advance(&mut self.renderer);
            }
            if self.can_reuse_presentation() {
                return Ok(None);
            }
        }
        self.invalidate_presentation();
        let texture = {
            let _acquire = span(Phase::Acquire);
            surface.get_current_texture()
        };
        let (frame, suboptimal) = match texture {
            wgpu::CurrentSurfaceTexture::Success(frame) => (frame, false),
            wgpu::CurrentSurfaceTexture::Suboptimal(frame) => (frame, true),
            wgpu::CurrentSurfaceTexture::Timeout => return Ok(Some(EmbeddedPresent::Retry)),
            wgpu::CurrentSurfaceTexture::Occluded => return Ok(Some(EmbeddedPresent::Occluded)),
            wgpu::CurrentSurfaceTexture::Outdated => {
                self.configure_surface(surface)?;
                return Ok(Some(EmbeddedPresent::Retry));
            }
            wgpu::CurrentSurfaceTexture::Lost => return Ok(Some(EmbeddedPresent::Lost)),
            wgpu::CurrentSurfaceTexture::Validation => {
                return Err("native embedded surface validation failed".into());
            }
        };
        self.draw_surface_frame(&frame.texture, !sampled)?;
        {
            let _present = span(Phase::Present);
            self.renderer.queue.present(frame);
        }
        self.submitted_frames = self.submitted_frames.saturating_add(1);
        if suboptimal {
            self.configure_surface(surface)?;
            return Ok(Some(EmbeddedPresent::Retry));
        }
        self.presented = self
            .frame_context()
            .map(|(frame, input, _)| PresentedFrame {
                scene: Rc::downgrade(frame.scene()),
                generation: frame.generation(),
                hovered: input.hovered.clone(),
                pressed: input.pressed.clone(),
                focused: input.focused.clone(),
            });
        Ok(Some(EmbeddedPresent::Presented))
    }

    /// Allocate compatible render targets and order subsequent copies on this view's queue.
    pub fn gpu(&self) -> (&wgpu::Device, &wgpu::Queue) {
        (&self.renderer.device, &self.renderer.queue)
    }

    /// Draw into a texture created on the renderer's device, at the current pixel size.
    pub fn draw(&mut self, target: &wgpu::Texture) -> Result<(), String> {
        self.draw_surface_frame(target, true)
    }

    fn draw_surface_frame(&mut self, target: &wgpu::Texture, advance: bool) -> Result<(), String> {
        if [target.width(), target.height()] != self.pixels {
            return Err("embedded texture dimensions must match the view".into());
        }
        if advance {
            let _advance = crate::embedded_profile::span(crate::embedded_profile::Phase::Scene);
            self.scene.advance(&mut self.renderer);
        }
        let _paint = crate::embedded_profile::span(crate::embedded_profile::Phase::Paint);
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
        let _canvas = self.scene.canvas_callback_scope(&mut self.renderer);
        match event {
            EmbeddedPointer::Move(point) => self.scene.move_pointer(point),
            EmbeddedPointer::Down(point) => {
                self.finish_native_preedit_for_pointer(point);
                self.scene.begin_pointer(point)
            }
            EmbeddedPointer::Up(point) => self.scene.release_pointer(point, true),
            EmbeddedPointer::Cancel if self.touches.is_empty() => self.scene.cancel_pointer(),
            EmbeddedPointer::Cancel => {
                self.touches.clear();
                self.scene.cancel_touch_stream()
            }
            EmbeddedPointer::Leave => self.scene.leave(),
        }
    }

    /// Route a physical mouse or pen through the same contact stream as the
    /// desktop preview. TouchArea handlers need the original modifier state.
    pub fn mouse_contact(
        &mut self,
        id: u64,
        event: EmbeddedPointer,
        modifiers: xrack_runtime::KeyModifiers,
    ) -> bool {
        let contact = PointerContact {
            id,
            primary: true,
            event: PointerEvent {
                modifiers,
                ..PointerEvent::default()
            },
        };
        let _canvas = self.scene.canvas_callback_scope(&mut self.renderer);
        match event {
            EmbeddedPointer::Down(point) => {
                self.finish_native_preedit_for_pointer(point);
                self.scene.press_contact(contact, point, false)
            }
            EmbeddedPointer::Move(point) => self.scene.move_contact(contact, point),
            EmbeddedPointer::Up(point) => self.scene.finish_contact(contact, point, true, false),
            EmbeddedPointer::Cancel => {
                self.scene
                    .finish_contact(contact, Point::default(), false, true)
            }
            EmbeddedPointer::Leave => self.scene.leave(),
        }
    }

    /// Route a touch contact using host-local coordinates and an ID stable until its terminal event.
    pub fn touch(&mut self, id: u64, phase: EmbeddedTouchPhase, point: Point) -> bool {
        self.touch_at(id, phase, point, Instant::now())
    }

    /// Use the native sample time for motion, even when the UI thread processes
    /// several queued events in the same frame.
    pub fn touch_at(
        &mut self,
        id: u64,
        phase: EmbeddedTouchPhase,
        point: Point,
        sampled_at: Instant,
    ) -> bool {
        self.touch_with_modifiers_at(id, phase, point, sampled_at, Default::default())
    }

    pub fn touch_with_modifiers_at(
        &mut self,
        id: u64,
        phase: EmbeddedTouchPhase,
        point: Point,
        sampled_at: Instant,
        modifiers: xrack_runtime::KeyModifiers,
    ) -> bool {
        let _ = self.scene.take_touch_keyboard_request();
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
                modifiers,
                ..PointerEvent::default()
            },
        };
        let _canvas = self.scene.canvas_callback_scope(&mut self.renderer);
        if self
            .scene
            .embedded_selection_touch(&mut self.renderer, contact, phase, point)
        {
            if primary && phase == EmbeddedTouchPhase::Begin {
                self.discard_native_preedit();
            }
            return true;
        }
        match phase {
            EmbeddedTouchPhase::Begin => {
                if primary {
                    self.finish_native_preedit_for_pointer(point);
                }
                self.scene
                    .press_contact_at(contact, point, false, sampled_at)
            }
            EmbeddedTouchPhase::Move => self.scene.move_contact_at(contact, point, sampled_at),
            EmbeddedTouchPhase::End | EmbeddedTouchPhase::Cancel => {
                let canceled = phase == EmbeddedTouchPhase::Cancel;
                self.scene
                    .finish_contact_at(contact, point, !canceled, canceled, sampled_at)
            }
        }
    }

    /// Consume the keyboard request made by the most recent touch event.
    pub fn take_touch_keyboard_request(&mut self) -> Option<EmbeddedKeyboardRequest> {
        let request = self.scene.take_touch_keyboard_request();
        if self.native_preedit.is_some() {
            return None;
        }
        request
    }

    pub fn cancel_touches(&mut self) -> bool {
        !self.touches.is_empty() && self.pointer(EmbeddedPointer::Cancel)
    }

    /// Check after touch begin, before the host chooses the native scroll route.
    #[doc(hidden)]
    pub fn touch_scroll_axes(&self, id: u64) -> Option<[bool; 2]> {
        if self.touches.len() == 1 && self.touches.get(&id) == Some(&true) {
            self.scene.touch_scroll_axes(id)
        } else {
            None
        }
    }

    #[doc(hidden)]
    pub fn set_host_scroll_axes(&mut self, id: u64, axes: [bool; 2]) {
        self.scene.set_host_scroll_axes(id, axes);
    }

    #[doc(hidden)]
    pub fn take_host_scroll(&mut self, id: u64) -> [f32; 4] {
        self.scene.take_host_scroll(id)
    }

    #[doc(hidden)]
    pub fn host_scroll_fling(&self, id: u64) -> [f32; 2] {
        self.host_scroll_fling_at(id, Instant::now())
    }

    #[doc(hidden)]
    pub fn host_scroll_fling_at(&self, id: u64, sampled_at: Instant) -> [f32; 2] {
        self.scene.host_scroll_fling(id, sampled_at)
    }

    #[doc(hidden)]
    pub fn take_host_fling_handoff(&mut self, id: u64) -> (bool, Option<[f32; 4]>) {
        self.scene.take_host_fling_handoff(id)
    }

    #[doc(hidden)]
    pub fn cancel_host_fling(&mut self, id: u64) {
        self.scene.cancel_host_fling(id);
    }

    pub fn wheel(&mut self, position: Point, event: WheelEvent) {
        self.try_wheel(position, event);
    }

    /// Let an embedding document scroll when the XRack view did not consume the wheel.
    pub fn try_wheel(&mut self, position: Point, event: WheelEvent) -> bool {
        self.scene
            .wheel_input(position, event, Some(&mut self.renderer))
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

    #[doc(hidden)]
    pub fn back_mode(&self) -> i32 {
        self.scene.back_mode()
    }

    /// Capture the prepared Back target at the beginning of a system gesture.
    pub fn begin_back_gesture(&mut self) {
        self.scene.begin_back_gesture();
    }

    /// The eligible leading edge for an app-defined Back gesture.
    pub fn edge_back_direction(&self) -> Option<LayoutDirection> {
        self.scene.edge_back_direction()
    }

    /// Update the current page's visual offset, in logical pixels of finger travel.
    pub fn update_back_gesture(&mut self, displacement: f32) -> bool {
        self.scene.update_back_gesture(displacement)
    }

    /// Signed platform progress, relative to the active stack's width.
    pub fn update_back_progress(&mut self, progress: f32) -> bool {
        self.scene.update_back_progress(progress)
    }

    /// Release the gesture without dispatching a Back action.
    pub fn cancel_back_gesture(&mut self) {
        self.scene.cancel_back_gesture();
    }

    /// Dispatch Back only if the captured target is still current.
    pub fn commit_back_gesture(&mut self) {
        self.scene.commit_back_gesture(&mut self.renderer);
    }

    /// Handle one system Back, or return false for the host to continue its navigation.
    pub fn handle_back(&mut self) -> bool {
        self.scene.handle_back(&mut self.renderer)
    }

    pub fn set_focused(&mut self, focused: bool) {
        let _canvas = self.scene.canvas_callback_scope(&mut self.renderer);
        self.scene.set_window_active(focused);
        if !focused {
            self.scene.cancel_back_gesture();
            #[cfg(any(target_os = "android", target_os = "ios"))]
            self.scene.suspend_embedded_playback();
            self.touches.clear();
            self.discard_native_preedit();
            self.editor = None;
        }
    }

    /// Resolve deferred pointer carets while the browser still permits focusing
    /// an editable DOM element from the current user gesture.
    #[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
    pub fn sync_text_focus(&mut self) -> bool {
        self.scene.refresh_native_editor(&mut self.renderer);
        self.scene.native_editor().is_some()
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

    /// Apply a keyboard action only to the editor session that supplied its traits.
    pub fn native_editor_action(&mut self, session: u64, action: EmbeddedEditorAction) -> bool {
        let _canvas = self.scene.canvas_callback_scope(&mut self.renderer);
        self.scene.refresh_native_editor(&mut self.renderer);
        if !self
            .editor()
            .is_some_and(|editor| editor.session == session)
            || self.native_preedit.is_some()
        {
            return false;
        }
        self.scene.native_editor_action(&mut self.renderer, action)
    }

    /// The currently eligible native autofill fields and their live values.
    #[doc(hidden)]
    pub fn autofill_fields(&mut self) -> Vec<AutofillField> {
        if !self.scene.window_status().active {
            return Vec::new();
        }
        self.scene.refresh_native_editor(&mut self.renderer);
        let Some(frame) = self.scene.prepared_frame() else {
            return Vec::new();
        };
        self.autofill
            .fields(self.scene.interaction(), frame.scene(), frame.layout())
    }

    /// Use the original field identity and recheck it after earlier edits in the batch.
    #[doc(hidden)]
    pub fn autofill_text(&mut self, id: i32, value: &str) -> bool {
        self.scene.refresh_native_editor(&mut self.renderer);
        let Some(frame) = self.scene.prepared_frame() else {
            return false;
        };
        let Some(target) =
            self.autofill
                .resolve(id, self.scene.interaction(), frame.scene(), frame.layout())
        else {
            return false;
        };
        let _canvas = self.scene.canvas_callback_scope(&mut self.renderer);
        self.scene.autofill_text(&target, value)
    }

    fn discard_native_preedit(&mut self) {
        if self.native_preedit.take().is_some() {
            self.scene.clear_native_preedit();
            self.editor_session = self.editor_session.wrapping_add(1);
        }
    }

    fn finish_native_preedit_for_pointer(&mut self, point: Point) {
        if point.x.is_finite()
            && point.y.is_finite()
            && self.refresh_native_preedit()
            && let Some(commit) = self.scene.preedit_commit_for_pointer(point)
        {
            self.finish_native_preedit(commit);
        }
    }

    fn refresh_native_preedit(&mut self) -> bool {
        if self.native_preedit.is_none() {
            return false;
        }
        // The focused item or its committed value may have changed since the IME update.
        self.scene.refresh_native_editor(&mut self.renderer);
        let _ = self.editor();
        self.native_preedit.is_some()
    }

    fn finish_native_preedit(&mut self, commit: bool) {
        let Some(expected) = self.native_preedit.take() else {
            return;
        };
        if !commit
            || !self
                .scene
                .commit_native_preedit(&mut self.renderer, self.editor_session, &expected)
        {
            self.scene.clear_native_preedit();
        }
        // Late IME updates from this composition must not edit the newly focused field.
        self.editor_session = self.editor_session.wrapping_add(1);
    }

    pub fn insert_text(&mut self, text: &str) {
        self.scene.edit(EditAction::Insert(text));
    }

    pub fn begin_composition(&mut self, id: u64) -> bool {
        self.scene.begin_text_composition(&mut self.renderer, id)
    }

    pub fn update_composition(&mut self, id: u64, text: String) -> bool {
        self.scene.refresh_native_editor(&mut self.renderer);
        self.scene.update_text_composition(id, text)
    }

    pub fn commit_composition(&mut self, id: u64, text: &str) -> bool {
        self.scene.refresh_native_editor(&mut self.renderer);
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

    /// Get a clipboard request with optional HTML on outgoing rich copies.
    /// Always write the plain representation and acknowledge the same ID.
    pub fn take_clipboard_request_with_html(
        &mut self,
    ) -> Option<(ClipboardRequest, Option<String>)> {
        self.scene.take_clipboard_request_with_html()
    }

    #[doc(hidden)]
    pub fn begin_native_dialog(&mut self) -> Option<xrack_runtime::NativeDialogPresentation> {
        self.scene.begin_native_dialog()
    }

    #[doc(hidden)]
    pub fn native_dialog_is_current(&mut self, id: u64) -> bool {
        let _canvas = self.scene.canvas_callback_scope(&mut self.renderer);
        self.scene.refresh_native_dialogs(&mut self.renderer);
        self.scene.native_dialog_is_current(id)
    }

    #[doc(hidden)]
    pub fn finish_native_dialog(
        &mut self,
        id: u64,
        result: xrack_runtime::NativeDialogResult,
    ) -> bool {
        let _canvas = self.scene.canvas_callback_scope(&mut self.renderer);
        self.scene.refresh_native_dialogs(&mut self.renderer);
        self.scene.finish_native_dialog(id, result)
    }

    pub fn finish_clipboard(&mut self, id: u64, success: bool, text: &str) -> bool {
        self.finish_clipboard_with_html(id, success, text, None)
    }

    pub fn wants_formatted_paste(&self, id: u64) -> bool {
        self.scene.wants_formatted_paste(id)
    }

    pub fn finish_clipboard_with_html(
        &mut self,
        id: u64,
        success: bool,
        text: &str,
        html: Option<&str>,
    ) -> bool {
        let _canvas = self.scene.canvas_callback_scope(&mut self.renderer);
        self.scene.refresh_native_editor(&mut self.renderer);
        self.scene
            .finish_clipboard_with_html(id, success, text, html)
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

    /// Use display-frame sampling when the host schedules drawing through vsync.
    #[doc(hidden)]
    pub fn set_display_synchronized_scroll(&mut self, enabled: bool) {
        self.scene.set_display_synchronized_scroll(enabled);
    }

    /// Stop scrolling and exclude hidden time from the next animation delta.
    pub fn pause_frame_animations(&mut self) {
        self.scene.pause_frame_animations();
    }

    /// Delay before requesting a display callback. Zero means the next refresh.
    pub fn next_display_frame_delay(&self) -> Option<Duration> {
        self.next_display_frame_delay_at_rate(0)
    }

    /// Schedule automatic animation refreshes at up to the requested rate.
    /// Zero keeps display-synchronized scheduling with no additional limit.
    pub fn next_display_frame_delay_at_rate(&self, animation_rate: u16) -> Option<Duration> {
        self.scene.next_display_frame_delay(animation_rate)
    }

    pub fn accessibility_action(
        &mut self,
        target: Target,
        action: EmbeddedAccessAction<'_>,
    ) -> bool {
        let _canvas = self.scene.canvas_callback_scope(&mut self.renderer);
        if matches!(action, EmbeddedAccessAction::Activate)
            && target.focusable
            && self.refresh_native_preedit()
            && self.scene.interaction().focused.as_ref() != Some(&target)
            && self
                .scene
                .embedded_accessibility_frame(&target)
                .and_then(|(scene, _)| target.node_in(scene))
                .is_some_and(|node| node.boolean("focus-on-click", true))
        {
            self.finish_native_preedit(true);
        }
        // Committing may run an edited callback that disables or removes the target.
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
