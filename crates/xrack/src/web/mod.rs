//! Browser host for Rust views and ahead-of-time compiled XRack components.
//! Keep the returned handle alive. Dropping it disconnects the canvas.
mod accessibility;
#[doc(hidden)]
pub mod bindings;
pub mod services;

use crate::{
    Component, KeyEvent, KeyModifiers, Length, WheelEvent,
    layout::Point,
    renderer::{
        EmbeddedPointer, EmbeddedPresent, EmbeddedTouchPhase, EmbeddedView, Renderer, TextSystem,
    },
};
use std::sync::{
    Arc,
    atomic::{AtomicU32, Ordering},
};
use std::{cell::Cell, rc::Rc};
use wasm_bindgen::prelude::*;
use web_sys::{HtmlCanvasElement, OffscreenCanvas};

#[wasm_bindgen(module = "/src/web/host.js")]
extern "C" {
    type Controller;
    fn reserve(canvas: &HtmlCanvasElement) -> bool;
    fn release(canvas: &HtmlCanvasElement);
    #[wasm_bindgen(catch)]
    fn attach(canvas: &HtmlCanvasElement, session: CanvasSession) -> Result<Controller, JsValue>;
    #[wasm_bindgen(method)]
    fn schedule(this: &Controller);
    #[wasm_bindgen(method)]
    fn detach(this: &Controller);
}

/// The browser cannot enumerate system fonts. Supply font bytes (and face
/// indices for collections) or import fonts in the compiled .xr component.
#[derive(Default)]
pub struct Options {
    pub fonts: Vec<(Vec<u8>, u32)>,
    pub backend: Backend,
}

#[derive(Default, Clone, Copy, Debug, PartialEq, Eq)]
pub enum Backend {
    /// Prefer WebGPU. Choose WebGL 2 if the browser cannot supply a WebGPU adapter.
    #[default]
    Auto,
    WebGpu,
    WebGl2,
}

impl Backend {
    fn name(self) -> &'static str {
        match self {
            Self::WebGpu => "webgpu",
            Self::WebGl2 => "webgl2",
            Self::Auto => "auto",
        }
    }
}

// Reserve before the first await so competing mounts cannot reconfigure an
// existing surface. A failed or cancelled future releases its own reservation.
struct Reservation(HtmlCanvasElement);
impl Drop for Reservation {
    fn drop(&mut self) {
        release(&self.0);
    }
}

/// A live canvas. Call request_redraw after changing state outside XRack events.
#[wasm_bindgen]
pub struct WebApp {
    controller: Controller,
    submitted: Rc<Cell<u64>>,
    _canvas: Reservation,
    backend: Backend,
}

#[wasm_bindgen]
impl WebApp {
    pub fn request_redraw(&self) {
        self.controller.schedule();
    }

    /// Canvas submissions, independent of simulation steps and browser presentation.
    pub fn submitted_frames(&self) -> u64 {
        self.submitted.get()
    }

    pub fn backend(&self) -> String {
        self.backend.name().into()
    }
}

impl Drop for WebApp {
    fn drop(&mut self) {
        self.controller.detach();
    }
}

/// Mount one application into a canvas whose CSS size is controlled by its parent.
pub async fn mount(
    canvas: HtmlCanvasElement,
    component: impl Component + 'static,
    options: Options,
) -> Result<WebApp, JsValue> {
    if !reserve(&canvas) {
        return Err("This canvas already hosts an XRack application".into());
    }
    let reservation = Reservation(canvas.clone());
    let session = create_session(
        wgpu::SurfaceTarget::Canvas(canvas.clone()),
        [canvas.width().max(1), canvas.height().max(1)],
        component,
        options,
    )
    .await?;
    let backend = session.backend;
    let submitted = Rc::clone(&session.submitted);
    let controller = attach(&canvas, session)?;
    Ok(WebApp {
        controller,
        submitted,
        _canvas: reservation,
        backend,
    })
}

/// Create the session on the dedicated worker that owns the transferred canvas.
/// Both application state and GPU resources stay on that worker.
pub async fn offscreen(
    canvas: OffscreenCanvas,
    component: impl Component + 'static,
    options: Options,
) -> Result<CanvasSession, JsValue> {
    let pixels = [canvas.width().max(1), canvas.height().max(1)];
    create_session(
        wgpu::SurfaceTarget::OffscreenCanvas(canvas),
        pixels,
        component,
        options,
    )
    .await
}

async fn create_session(
    target: wgpu::SurfaceTarget<'static>,
    pixels: [u32; 2],
    component: impl Component + 'static,
    options: Options,
) -> Result<CanvasSession, JsValue> {
    let text = if options.fonts.is_empty() {
        TextSystem::bundled_only()
    } else {
        TextSystem::from_fonts(options.fonts)?
    };
    if options.backend == Backend::WebGl2 && !cfg!(feature = "webgl") {
        return Err("WebGL 2 requires the webgl feature".into());
    }
    let mut descriptor = wgpu::InstanceDescriptor::new_without_display_handle();
    descriptor.backends = match options.backend {
        Backend::Auto => wgpu::Backends::BROWSER_WEBGPU | wgpu::Backends::GL,
        Backend::WebGpu => wgpu::Backends::BROWSER_WEBGPU,
        Backend::WebGl2 => wgpu::Backends::GL,
    };
    if (options.backend == Backend::WebGpu || !cfg!(feature = "webgl"))
        && !wgpu::util::is_browser_webgpu_supported().await
    {
        return Err("WebGPU requires a secure context and a compatible adapter".into());
    }
    let instance = if options.backend == Backend::Auto && cfg!(feature = "webgl") {
        wgpu::util::new_instance_with_webgpu_detection(descriptor).await
    } else {
        wgpu::Instance::new(descriptor)
    };
    let surface = instance
        .create_surface(target)
        .map_err(|e| JsValue::from_str(&format!("XRack canvas creation failed: {e}")))?;
    let renderer = Renderer::with_text(instance, Some(&surface), text).await?;
    let backend = match renderer.gpu_capabilities().info.backend {
        wgpu::Backend::BrowserWebGpu => Backend::WebGpu,
        wgpu::Backend::Gl => Backend::WebGl2,
        _ => return Err("unexpected browser rendering backend".into()),
    };
    if options.backend != Backend::Auto && backend != options.backend {
        return Err("requested browser backend is not available".into());
    }
    let mut view = EmbeddedView::new(component, renderer, pixels, 1.)?;
    view.set_display_synchronized_scroll(true);
    Ok(CanvasSession {
        surface,
        view,
        backend,
        submitted: Rc::default(),
        outstanding: Arc::default(),
        configured: false,
        semantics: accessibility::Tree::default(),
    })
}

/// An embedded view driven by the browser host or its dedicated rendering worker.
#[wasm_bindgen]
pub struct CanvasSession {
    surface: wgpu::Surface<'static>,
    view: EmbeddedView,
    configured: bool,
    backend: Backend,
    submitted: Rc<Cell<u64>>,
    outstanding: Arc<AtomicU32>,
    semantics: accessibility::Tree,
}

fn modifiers(bits: u8) -> KeyModifiers {
    KeyModifiers {
        control: bits & 1 != 0,
        alt: bits & 2 != 0,
        shift: bits & 4 != 0,
        meta: bits & 8 != 0,
        primary: bits & 16 != 0,
    }
}

#[wasm_bindgen]
impl CanvasSession {
    pub fn backend(&self) -> String {
        self.backend.name().into()
    }

    /// WebGPU submissions still awaiting queue completion. This is independent
    /// of when the compositor presents the canvas.
    pub fn pending_frames(&self) -> u32 {
        self.outstanding.load(Ordering::Relaxed)
    }

    pub fn submitted_frames(&self) -> u64 {
        self.view.submitted_frame_count()
    }

    pub fn resize(&mut self, width: u32, height: u32, scale: f32) -> Result<(), JsValue> {
        if !self.configured
            || self.view.pixel_size() != [width, height]
            || self.view.scale() != scale
        {
            self.view.resize([width, height], scale)?;
            self.view.configure_surface(&self.surface)?;
            self.configured = true;
        }
        Ok(())
    }

    /// Delay until the next timer or animation, in milliseconds. A negative
    /// value leaves a static canvas idle until the next host notification.
    pub fn frame(&mut self) -> Result<f64, JsValue> {
        // Worker animation callbacks can outrun the GPU. Keep the latest UI
        // state and retry at the next refresh rather than queuing stale frames.
        if self.pending_frames() >= 2 {
            return Ok(0.);
        }
        let before = self.view.submitted_frame_count();
        let result = self.view.present_display_frame(&self.surface, false)?;
        let after = self.view.submitted_frame_count();
        self.submitted.set(after);
        if self.backend == Backend::WebGpu
            && after != before
            && let Some((_, _, renderer)) = self.view.frame_context()
        {
            let outstanding = Arc::clone(&self.outstanding);
            outstanding.fetch_add(1, Ordering::Relaxed);
            renderer.queue.on_submitted_work_done(move || {
                outstanding.fetch_sub(1, Ordering::Relaxed);
            });
        }
        match result {
            Some(EmbeddedPresent::Lost) => return Err("XRack lost its canvas surface".into()),
            Some(EmbeddedPresent::Retry) => return Ok(0.),
            Some(EmbeddedPresent::Occluded) => return Ok(100.),
            _ => {}
        }
        Ok(self
            .view
            .next_display_frame_delay()
            .map_or(-1., |d| d.as_secs_f64() * 1000.))
    }

    pub fn semantics(&mut self) -> Result<JsValue, JsValue> {
        self.semantics.update(&self.view)
    }

    pub fn access(&mut self, revision: u32, index: u32, action: &str, value: &str) -> bool {
        self.semantics
            .dispatch(&mut self.view, revision, index, action, value)
    }

    pub fn focus(&mut self, focused: bool) {
        if !focused {
            self.view.cancel_touches();
            self.view.pointer(EmbeddedPointer::Cancel);
            self.view.cancel_keyboard();
        }
        self.view.set_focused(focused);
    }

    pub fn pause(&mut self) {
        self.view.pause_frame_animations();
    }

    pub fn pointer(&mut self, kind: &str, id: i32, touch: bool, x: f32, y: f32, mask: u8) {
        let p = Point { x, y };
        if touch {
            let phase = match kind {
                "pointerdown" => EmbeddedTouchPhase::Begin,
                "pointermove" => EmbeddedTouchPhase::Move,
                "pointerup" => EmbeddedTouchPhase::End,
                "pointercancel" => EmbeddedTouchPhase::Cancel,
                _ => return,
            };
            self.view.touch_with_modifiers_at(
                id as u64,
                phase,
                p,
                web_time::Instant::now(),
                modifiers(mask),
            );
        } else {
            self.view.mouse_contact(
                id as u64,
                match kind {
                    "pointerdown" => EmbeddedPointer::Down(p),
                    "pointermove" => EmbeddedPointer::Move(p),
                    "pointerup" => EmbeddedPointer::Up(p),
                    "pointerleave" => EmbeddedPointer::Leave,
                    "pointercancel" => EmbeddedPointer::Cancel,
                    _ => return,
                },
                modifiers(mask),
            );
        }
    }

    pub fn key(
        &mut self,
        key: String,
        text: String,
        mask: u8,
        repeat: bool,
        pressed: bool,
    ) -> bool {
        self.view.keyboard(
            &KeyEvent {
                key,
                text,
                modifiers: modifiers(mask),
                repeat,
            },
            pressed,
        )
    }

    pub fn editing(&mut self) -> bool {
        self.view.sync_text_focus()
    }

    pub fn composition(&mut self, phase: &str, text: &str) {
        // The browser has one active composition per focused editor.
        match phase {
            "compositionstart" => {
                // A key or paste can change the model before the next animation frame.
                self.view.sync_text_focus() && self.view.begin_composition(1)
            }
            "compositionupdate" => self.view.update_composition(1, text.to_owned()),
            "compositionend" => self.view.commit_composition(1, text),
            _ => self.view.cancel_composition(1),
        };
    }

    /// Forward only the clipboard data provided by a user gesture. A cut is
    /// committed after the browser has accepted the selected text.
    pub fn clipboard(
        &mut self,
        command: &str,
        transfer: &web_sys::DataTransfer,
    ) -> Result<bool, JsValue> {
        let key = match command {
            "copy" => "c",
            "cut" => "x",
            "paste" => "v",
            _ => return Ok(false),
        };
        let event = KeyEvent {
            key: key.into(),
            modifiers: KeyModifiers {
                control: true,
                primary: true,
                ..Default::default()
            },
            ..Default::default()
        };
        let handled = self.view.keyboard(&event, true);
        self.view.keyboard(&event, false);
        let Some((request, html)) = self.view.take_clipboard_request_with_html() else {
            return Ok(handled);
        };
        let result = if let Some(text) = request.text {
            transfer.set_data("text/plain", &text).map(|()| {
                // A browser can accept plain text and refuse optional types.
                if let Some(html) = html {
                    let _ = transfer.set_data("text/html", &html);
                }
                String::new()
            })
        } else {
            transfer.get_data("text/plain")
        };
        let paste_html = if result.as_ref().is_ok_and(|plain| !plain.is_empty())
            && self.view.wants_formatted_paste(request.id)
        {
            transfer.get_data("text/html").ok()
        } else {
            None
        };
        self.view.finish_clipboard_with_html(
            request.id,
            result.is_ok(),
            result.as_deref().unwrap_or_default(),
            paste_html.as_deref(),
        );
        result.map(|_| true)
    }

    pub fn insert(&mut self, text: &str) {
        self.view.insert_text(text);
    }

    pub fn wheel(&mut self, x: f32, y: f32, dx: f64, dy: f64, lines: bool, mask: u8) -> bool {
        let unit = if lines { 32. } else { 1. };
        self.view.try_wheel(
            Point { x, y },
            WheelEvent {
                delta_x: Length(-dx * unit),
                delta_y: Length(-dy * unit),
                lines_x: if lines { -dx } else { 0. },
                lines_y: if lines { -dy } else { 0. },
                is_line: lines,
                modifiers: modifiers(mask),
                ..Default::default()
            },
        )
    }
}
